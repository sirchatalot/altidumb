//! Routes both nets of a differential pair at once.
//!
//! A way for the middle between them is found as if they were one wide track. The two tracks are
//! drawn beside it, and come together or apart at pads and vias. What comes out has been checked
//! against the real shapes, each track for itself.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use super::drc::Check;
use super::push::{Distances, Layout, OWN, OWN_VIA, Role};
use super::route::{
    Conflicts, Obstacles, SLACK, ViaSize, corner, layer_bit, search, straighten, tighten,
};
use crate::copper::{At, Copper, Outline, between, gap};

/// How far from a pad that was clicked the other one can be, in mils.
const APART: f64 = 300.0;
const PATIENCE: usize = 4_000;
/// How far both may go straight out of their pads before they come together.
const STRAIGHT: [f64; 6] = [0.0, 12.0, 25.0, 40.0, 60.0, 90.0];

/// Two tracks to find.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairRequest {
    /// Either net of the pair.
    pub net: String,
    /// What was clicked first.
    pub from: At,
    pub to: At,
    pub layer: i32,
    #[serde(default)]
    pub conflicts: Conflicts,
    #[serde(default)]
    pub slanted_first: bool,
    /// Whether both end with a via.
    #[serde(default)]
    pub via: bool,
    /// Where the last pieces ended, and which way they went.
    #[serde(default)]
    pub goes_on: Option<PairEnd>,
    /// As for single tracks: see [`super::route::Request`].
    #[serde(default)]
    pub replaces: Option<[Vec<At>; 2]>,
    /// Whether the live preview also draws the active clearance boundary around the pair.
    #[serde(default)]
    pub boundaries: bool,
    /// Optional width, gap, and via overrides set via Tab during interactive pair routing (#51).
    #[serde(default)]
    pub width: Option<f64>,
    #[serde(default)]
    pub gap: Option<f64>,
    #[serde(default)]
    pub via_size: Option<ViaSize>,
}

/// The ends of the two tracks, the positive one first.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PairEnd {
    pub ends: [At; 2],
    /// The direction, one long.
    pub heading: At,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct PairRoute {
    /// The positive net and the negative one.
    pub nets: [String; 2],
    /// The corners of both tracks. Empty if there is no way.
    pub lines: [Vec<At>; 2],
    pub width: f64,
    pub gap: f64,
    /// Whether it gets to the pads that were asked for.
    pub reached: bool,
    /// The vias at both ends, if there is room for them.
    pub via: Option<ViaSize>,
    pub end: Option<PairEnd>,
    /// Tracks and vias that this makes needless.
    pub loops: Vec<u32>,
    /// Why there is no way.
    pub problem: Option<&'static str>,
}

fn plus(a: At, b: At, by: f64) -> At {
    [a[0] + b[0] * by, a[1] + b[1] * by]
}

fn middle([a, b]: [At; 2]) -> At {
    [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
}

/// The direction from one point to another, one long.
fn toward(from: At, to: At) -> Option<At> {
    let length = gap(from, to);
    (length > 1e-6).then(|| [(to[0] - from[0]) / length, (to[1] - from[1]) / length])
}

/// A quarter turn to the left.
fn left([x, y]: At) -> At {
    [-y, x]
}

/// The nearest of the eight directions that tracks go in.
fn snapped([x, y]: At) -> At {
    let eighth = std::f64::consts::FRAC_PI_4;
    let (sin, cos) = ((y.atan2(x) / eighth).round() * eighth).sin_cos();
    [cos, sin]
}

/// Whether a path never turns by more than a quarter.
fn is_gentle(points: &[At]) -> bool {
    let legs: Vec<_> = points
        .windows(2)
        .filter_map(|p| toward(p[0], p[1]))
        .collect();
    legs.windows(2)
        .all(|l| l[0][0] * l[1][0] + l[0][1] * l[1][1] > -1e-6)
}

/// A line beside another, `by` to its left. `None` if a piece is too short for that.
fn beside(points: &[At], by: f64) -> Option<Vec<At>> {
    let legs: Vec<_> = points
        .windows(2)
        .map(|p| toward(p[0], p[1]))
        .collect::<Option<_>>()?;
    let mut out = vec![plus(points[0], left(*legs.first()?), by)];
    for (i, pair) in legs.windows(2).enumerate() {
        let [a, b] = [left(pair[0]), left(pair[1])];
        // Where the two sides beside it meet.
        let both = 1.0 + a[0] * b[0] + a[1] * b[1];
        if both < 1e-6 {
            return None;
        }
        out.push(plus(points[i + 1], [a[0] + b[0], a[1] + b[1]], by / both));
    }
    out.push(plus(*points.last()?, left(*legs.last()?), by));
    let goes_on = |(line, leg): (&[At], &At)| {
        let [x, y] = [line[1][0] - line[0][0], line[1][1] - line[0][1]];
        x * leg[0] + y * leg[1] > -1e-6
    };
    out.windows(2).zip(&legs).all(goes_on).then_some(out)
}

/// What both nets and every try have in common.
struct Router<'a> {
    check: &'a Check<'a>,
    layout: &'a Layout,
    nets: [u32; 2],
    distances: [Distances<'a>; 2],
    layer: u32,
    width: f64,
    /// From the middle to each track's middle.
    half: f64,
    conflicts: Conflicts,
    slanted_first: bool,
    strict: bool,
}

/// Where two tracks come together. Seen from the middle, outwards.
#[derive(Clone, Copy)]
struct Gather {
    /// The pads or vias.
    ends: [At; 2],
    /// Where they are at the right distance, and a little further on, where they may turn.
    points: [At; 2],
    /// Whether the positive track is on the left, looking away from the ends.
    is_left: bool,
}

impl Router<'_> {
    fn obstacles(&self, who: usize, width: f64, layer: u32) -> Obstacles<'_> {
        Obstacles {
            layout: self.layout,
            distances: &self.distances[who],
            who: OWN,
            net: Some(self.nets[who]),
            partner: (!self.strict).then_some(self.nets[1 - who]),
            layer,
            width,
            reach: self.check.largest_clearance(),
            only_fixed: false,
            gone: HashSet::new(),
            pushers: Vec::new(),
            patience: PATIENCE,
        }
    }

    /// The ways out from two ends, across the line between them. Both go straight for a while first.
    fn gathers(&self, ends: [At; 2], straight: f64) -> Vec<Gather> {
        self.gathers_with(ends, straight, self.half)
    }

    /// `turn` is how far they go on straight before they may turn.
    fn gathers_with(&self, ends: [At; 2], straight: f64, turn: f64) -> Vec<Gather> {
        let Some(across) = toward(ends[1], ends[0]) else {
            return Vec::new();
        };
        let along = snapped([across[1], -across[0]]);
        let slant = (gap(ends[0], ends[1]) / 2.0 - self.half).abs();
        let way = |(heading, is_left): (At, bool)| {
            let first = plus(middle(ends), heading, slant + straight);
            Gather {
                ends,
                points: [first, plus(first, heading, turn)],
                is_left,
            }
        };
        [(along, true), ([-along[0], -along[1]], false)]
            .map(way)
            .to_vec()
    }

    /// Whether both tracks have room up to where they come together.
    fn is_open(&self, gather: &Gather) -> bool {
        let heading = toward(gather.points[0], gather.points[1]).unwrap_or([1.0, 0.0]);
        [0, 1].into_iter().all(|who| {
            let is_left = (who == 0) == gather.is_left;
            let side = if is_left { self.half } else { -self.half };
            let coupled = plus(gather.points[0], left(heading), side);
            let from = gather.ends[who];
            !self.is_blocked(
                who,
                &straighten(vec![from, corner(from, coupled, false), coupled]),
            )
        })
    }

    /// A way for the middle between two points.
    fn path(&self, before: At, from: At, to: At, after: Option<At>) -> Option<(Vec<At>, bool)> {
        let whole = |points: &[At]| {
            let all = std::iter::once(before)
                .chain(points.iter().copied())
                .chain(after);
            straighten(all.collect())
        };
        let orders = [self.slanted_first, !self.slanted_first];
        let direct = orders.map(|first| vec![from, corner(from, to, first), to]);
        let mut gentle = direct.iter().filter(|p| is_gentle(&whole(p)));
        if self.conflicts == Conflicts::Ignore {
            return gentle.next().map(|p| (whole(p), true));
        }
        // Either net may have the larger clearance.
        let wide =
            [0, 1].map(|who| self.obstacles(who, 2.0 * (self.half + self.width / 2.0), self.layer));
        let is_free = |points: &[At]| {
            let mut legs = points.windows(2);
            !legs.any(|p| wide.iter().any(|o| o.is_blocked(p[0], p[1])))
        };
        if let Some(points) = gentle.find(|p| is_free(p)) {
            return Some((whole(points), true));
        }
        if self.conflicts == Conflicts::Stop {
            return None;
        }
        let (points, reached) = search(&wide[0], from, to);
        let points = tighten(&wide[0], points);
        let is_good = points.len() > 1 && is_free(&points) && is_gentle(&whole(&points));
        is_good.then(|| (whole(&points), reached))
    }

    /// Whether one of the tracks is too close to something, or to a pad of the other net.
    fn is_blocked(&self, who: usize, line: &[At]) -> bool {
        if self.conflicts == Conflicts::Ignore {
            return false;
        }
        let obstacles = self.obstacles(who, self.width, self.layer);
        let partner = self.nets[1 - who];
        let pads: Vec<_> = self.pads(partner, self.layer).collect();
        line.windows(2).any(|p| {
            let own = Outline::line(p.to_vec(), self.width);
            let is_close = |pad: &&Copper| {
                let wanted = obstacles.distances.between(OWN, pad.object) - SLACK;
                own.distance(&pad.outline, wanted) < wanted
            };
            obstacles.is_blocked(p[0], p[1]) || pads.iter().any(is_close)
        })
    }

    /// Pads and vias of a net. They have one anchor, and tracks have two.
    fn pads(&self, net: u32, layer: u32) -> impl Iterator<Item = &Copper> {
        let pieces = self.layout.pieces.iter();
        pieces.filter(move |p| p.net == Some(net) && p.layers & layer != 0 && p.anchors.len() == 1)
    }

    /// What of one net counts at the start and the end: everything but poured copper.
    fn pieces(&self, who: usize) -> impl Iterator<Item = &Copper> {
        let pieces = self.layout.pieces.iter().enumerate();
        let own = pieces.filter(move |(i, p)| {
            let is_own = p.net == Some(self.nets[who]) && p.layers & self.layer != 0;
            is_own && self.layout.roles[*i] != Role::Poured
        });
        own.map(|(_, piece)| piece)
    }

    /// The ends of both nets at a point: what is there, and the nearest of the other net. That of a
    /// pad or via is one too, if possible.
    fn ends(&self, at: At, not: &[At]) -> Option<[At; 2]> {
        let point = Outline::line(vec![at], 0.0);
        let nearest = |pieces: &mut dyn Iterator<Item = &Copper>, at: At, reach: f64| {
            let anchors = pieces.flat_map(|p| &p.anchors);
            let free = anchors.filter(|a| not.iter().all(|n| gap(**a, *n) > 0.1));
            let near = free
                .map(|a| (gap(*a, at), *a))
                .filter(|(away, _)| *away <= reach);
            near.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, a)| a)
        };
        let is_pad = |p: &&Copper| p.anchors.len() == 1;
        let found = [0, 1].into_iter().find_map(|who| {
            let touched = |p: &&Copper| p.outline.distance(&point, 1.0) <= 0.0;
            let here: Vec<_> = self.pieces(who).filter(touched).collect();
            let pads = nearest(&mut here.iter().copied().filter(is_pad), at, f64::MAX);
            let own = pads.or_else(|| nearest(&mut here.iter().copied(), at, f64::MAX))?;
            Some((who, own, pads.is_some()))
        });
        let (who, own, on_pad) = found?;
        let partner = || self.pieces(1 - who);
        let pad = nearest(&mut partner().filter(is_pad), own, APART).filter(|_| on_pad);
        let other = pad.or_else(|| nearest(&mut partner(), own, APART))?;
        Some(if who == 0 { [own, other] } else { [other, own] })
    }

    /// Both tracks beside a way for the middle.
    fn lines(
        &self,
        path: &[At],
        start: Option<&Gather>,
        is_left: bool,
        end: Option<[At; 2]>,
    ) -> Option<[Vec<At>; 2]> {
        let mut lines = [Vec::new(), Vec::new()];
        for (who, line) in lines.iter_mut().enumerate() {
            let side = if (who == 0) == is_left {
                self.half
            } else {
                -self.half
            };
            let coupled = beside(path, side)?;
            let mut points = Vec::new();
            if let Some(start) = start {
                let from = start.ends[who];
                points.extend([from, corner(from, coupled[0], false)]);
            }
            points.extend(&coupled);
            if let Some(end) = end {
                let last = *coupled.last()?;
                points.extend([corner(last, end[who], true), end[who]]);
            }
            *line = straighten(points);
        }
        Some(lines)
    }

    /// Whether both tracks have room, also from each other.
    fn is_fine(&self, lines: &[Vec<At>; 2], spacing: f64) -> bool {
        if self.conflicts == Conflicts::Ignore {
            return true;
        }
        let wanted = self.width + spacing - SLACK;
        let sides = |line: &[At]| line.windows(2).map(|p| (p[0], p[1])).collect::<Vec<_>>();
        let [ones, others] = [sides(&lines[0]), sides(&lines[1])];
        let is_apart = ones
            .iter()
            .all(|a| others.iter().all(|b| between(*a, *b) >= wanted));
        is_apart && !self.is_blocked(0, &lines[0]) && !self.is_blocked(1, &lines[1])
    }
}

/// The widths and the gap that the rules prefer for a pair.
pub(super) fn sizes(check: &Check, net: &str, layer: i32) -> (f64, f64, ViaSize) {
    let sizes = check.sizes_for(net, layer);
    let subject = check.subject_of(net, layer);
    let rule = check.rule_of("DiffPairsRouting", &subject);
    let get = |key: &str| rule.and_then(|r| r.length(key)).filter(|v| *v > 0.0);
    // Layers can have sizes of their own, because the same impedance needs others on each.
    let own = |key: &str| get(&format!("{}_{key}", super::drc::layer_key(layer)));
    let width = own("PREFWIDTH");
    let gap = own("PREFGAP")
        .or_else(|| get("MOSTFREQGAP"))
        .or_else(|| get("MINLIMIT"));
    (width.unwrap_or(sizes.width), gap.unwrap_or(10.0), sizes.via)
}

pub(super) fn route(
    check: &Check,
    layout: &Layout,
    request: &PairRequest,
    part: impl Fn(u32) -> Option<super::attached::Part>,
) -> PairRoute {
    // Old tracks of the pair usually go, so they aren't in the way. If one stays, they are.
    let route = with_loops(
        check,
        layout,
        request,
        find(check, layout, request, false),
        &part,
    );
    // Until it gets there, all of them stay, and crossing them can't be helped.
    let is_done = route.reached && request.conflicts != Conflicts::Ignore;
    if !is_done || !hits_old_tracks(check, layout, request, &route) {
        return route;
    }
    with_loops(
        check,
        layout,
        request,
        find(check, layout, request, true),
        &part,
    )
}

fn number(check: &Check, net: &str) -> Option<u32> {
    let mut nets = check.page.nets.iter();
    let at = nets.position(|n| n.name.eq_ignore_ascii_case(net))?;
    Some(at as u32)
}

/// Whether a track comes too close to one of the other net that stays.
fn hits_old_tracks(
    check: &Check,
    layout: &Layout,
    request: &PairRequest,
    route: &PairRoute,
) -> bool {
    [0, 1].into_iter().any(|who| {
        let partner = number(check, &route.nets[1 - who]);
        let distances = Distances::new(check, check.subject_of(&route.nets[who], request.layer));
        let layer = layer_bit(request.layer);
        let pieces = layout.pieces.iter().enumerate();
        let mut old = pieces.filter(|(i, p)| {
            let counts = layout.roles[*i] != Role::Poured && !route.loops.contains(&p.object);
            counts && p.net == partner && p.layers & layer != 0
        });
        let own = route.lines[who].windows(2);
        let own: Vec<_> = own
            .map(|p| Outline::line(p.to_vec(), route.width))
            .collect();
        old.any(|(_, piece)| {
            let wanted = distances.between(OWN, piece.object) - SLACK;
            own.iter()
                .any(|o| o.distance(&piece.outline, wanted) < wanted)
        })
    })
}

/// Adds what isn't needed any more once this route is there.
fn with_loops(
    check: &Check,
    layout: &Layout,
    request: &PairRequest,
    mut route: PairRoute,
    part: &impl Fn(u32) -> Option<super::attached::Part>,
) -> PairRoute {
    let Some(own) = &request.replaces else {
        return route;
    };
    for who in [0, 1] {
        let Some(net) = number(check, &route.nets[who]) else {
            continue;
        };
        let piece = |layers: u32, points: &[At], width: f64| {
            let outline = Outline::line(points.to_vec(), width);
            Copper::new(OWN, Some(net), layers, outline, points.to_vec())
        };
        let line = &route.lines[who];
        let sides = line.windows(2);
        let mut new: Vec<_> = sides
            .map(|s| piece(layer_bit(request.layer), s, route.width))
            .collect();
        if let (Some(via), Some(end)) = (route.via, line.last()) {
            new.push(piece(u32::MAX, &[*end], via.diameter));
        }
        let on_plane = check.is_on_plane(net);
        let gone = super::attached::loops(layout, net, new, &own[who], on_plane, part);
        route.loops.extend(gone);
    }
    route
}

/// With `strict`, old tracks of the pair itself are in the way too.
fn find(check: &Check, layout: &Layout, request: &PairRequest, strict: bool) -> PairRoute {
    let failed = |problem| PairRoute {
        problem: Some(problem),
        ..PairRoute::default()
    };
    let Some(pair) = check.pairs().iter().find(|p| p.has(&request.net)) else {
        return failed("this net isn't part of a differential pair");
    };
    let names = [pair.positive.clone(), pair.negative.clone()];
    let (Some(positive), Some(negative)) = (number(check, &names[0]), number(check, &names[1]))
    else {
        return failed("one net of the pair isn't on the board");
    };
    let (default_width, default_spacing, default_via) = sizes(check, &names[0], request.layer);
    let width = request.width.filter(|&w| w > 0.0).unwrap_or(default_width);
    let spacing = request.gap.filter(|&g| g > 0.0).unwrap_or(default_spacing);
    let via = request.via_size.unwrap_or(default_via);
    let distances = |net: &String| Distances::new(check, check.subject_of(net, request.layer));
    let router = Router {
        check,
        layout,
        nets: [positive, negative],
        strict,
        distances: [distances(&names[0]), distances(&names[1])],
        layer: layer_bit(request.layer),
        width,
        half: (width + spacing) / 2.0,
        conflicts: request.conflicts,
        slanted_first: request.slanted_first,
    };
    // Pads can be closer together than the tracks should be, but not than the rules allow.
    let own = [0, 1].map(|who| check.subject_of(&names[who], request.layer));
    let rule = check.rule_among("Clearance", &own[0], &own[1]);
    let least = rule.and_then(|r| r.clearance(&own[0], &own[1]));
    let least = least.unwrap_or(spacing).min(spacing);
    let starts = match request.goes_on {
        Some(end) => Some(end.ends),
        None => router.ends(request.from, &[]),
    };
    let Some(starts) = starts else {
        return failed("there is no pad or track of the other net nearby on this layer");
    };
    // Pads are often between others, so that both have to go straight before they come together.
    let lengths = match request.conflicts {
        Conflicts::Ignore => &STRAIGHT[..1],
        _ => &STRAIGHT[..],
    };
    let router = &router;
    let all = |ends: [At; 2]| lengths.iter().flat_map(move |l| router.gathers(ends, *l));
    let mut gathers: Vec<_> = all(starts).collect();
    if let Some(end) = request.goes_on {
        // Half of a right angle takes less room than a whole one.
        let turns = [router.half, 0.42 * router.half];
        let ways = turns.map(|turn| router.gathers_with(starts, 0.0, turn));
        gathers = ways.concat();
        // Back over what was just drawn is no way.
        let ahead = |g: &Gather| {
            let heading = toward(middle(g.ends), g.points[1]).unwrap_or(end.heading);
            heading[0] * end.heading[0] + heading[1] * end.heading[1] > 0.0
        };
        gathers.retain(ahead);
    }
    // Those that run into something right away aren't worth looking for a way.
    gathers.retain(|g| router.is_open(g));
    let goals = router.ends(request.to, &starts);
    // Each way out from the start, and the way in that keeps both on their side.
    let mut best: Option<(f64, PairRoute)> = None;
    let landings: Vec<_> = match goals {
        Some(ends) => all(ends).filter(|g| router.is_open(g)).map(Some).collect(),
        None => vec![None],
    };
    // Seen from the goal, what is left is on the right.
    let fits =
        |start: &Gather, goal: &Option<Gather>| goal.is_none_or(|g| g.is_left != start.is_left);
    // Whether the sides that face each other have both nets the same way around.
    let is_twisted = goals.is_some_and(|goals| {
        let facing = |ends: [At; 2], other: [At; 2]| {
            let away = toward(middle(ends), middle(other)).unwrap_or([1.0, 0.0]);
            let toward_it = |g: &Gather| {
                let out = toward(g.points[0], g.points[1]).unwrap_or(away);
                out[0] * away[0] + out[1] * away[1]
            };
            let ways = router.gathers(ends, 0.0).into_iter();
            ways.max_by(|a, b| toward_it(a).total_cmp(&toward_it(b)))
        };
        let facing = facing(starts, goals).zip(facing(goals, starts));
        facing.is_some_and(|(start, goal)| start.is_left == goal.is_left)
    });
    let ways = gathers
        .iter()
        .flat_map(|start| landings.iter().map(move |goal| (start, *goal)));
    for (start, goal) in ways.filter(|(start, goal)| fits(start, goal)) {
        let to = goal.map_or(request.to, |g| g.points[1]);
        let after = goal.map(|g| g.points[0]);
        let Some((path, reached)) = router.path(start.points[0], start.points[1], to, after) else {
            continue;
        };
        let is_there = reached && goal.is_some();
        let Some(last) = path.last_chunk::<2>().and_then(|[a, b]| toward(*a, *b)) else {
            continue;
        };
        // Vias need more room than tracks, so they are further apart.
        let mut vias = None;
        if request.via && !is_there {
            let room = check.largest_clearance();
            let subjects = names
                .each_ref()
                .map(|name| super::route::via_subject(check, name));
            let gap = check
                .rule_among("HoleToHoleClearance", &subjects[0], &subjects[1])
                .and_then(|r| r.length("GAP"))
                .unwrap_or(0.);
            let apart = router
                .half
                .max((via.diameter + room).max(via.hole + gap) / 2.0);
            let center = plus(*path.last().unwrap_or(&to), last, apart - router.half);
            let across = left(last);
            let side = if start.is_left { apart } else { -apart };
            let ends = [plus(center, across, side), plus(center, across, -side)];
            let is_free = |who: usize| {
                let own = Obstacles {
                    who: OWN_VIA,
                    ..router.obstacles(who, via.diameter, u32::MAX)
                };
                !own.is_blocked(ends[who], ends[who])
                    && super::route::drill_fits(check, layout, &subjects[who], ends[who], via.hole)
            };
            if request.conflicts == Conflicts::Ignore || is_free(0) && is_free(1) {
                vias = Some(ends);
            }
        }
        let end = match goal {
            Some(goal) if is_there => Some(goal.ends),
            _ => vias,
        };
        // Without the last bit, if it only got near the goal.
        let path = if goal.is_some() && !is_there {
            &path[..path.len() - 1]
        } else {
            &path[..]
        };
        let Some(lines) = router.lines(path, Some(start), start.is_left, end) else {
            continue;
        };
        if !router.is_fine(&lines, least) {
            continue;
        }
        let ends = [0, 1].map(|who| lines[who].last().copied().unwrap_or(to));
        let length = |line: &[At]| line.windows(2).map(|p| gap(p[0], p[1])).sum::<f64>();
        // What is left counts double, so that getting there is worth a longer way.
        let cost = length(&lines[0])
            + length(&lines[1])
            + 4.0 * gap(middle(ends), goal.map_or(to, |g| middle(g.ends)));
        if best.as_ref().is_some_and(|(b, _)| *b <= cost) {
            continue;
        }
        let route = PairRoute {
            nets: names.clone(),
            lines,
            width,
            gap: spacing,
            reached: is_there,
            via: vias.map(|_| via),
            end: Some(PairEnd {
                ends,
                heading: last,
            }),
            ..PairRoute::default()
        };
        best = Some((cost, route));
    }
    best.map_or_else(
        || PairRoute {
            nets: names,
            width,
            gap: spacing,
            problem: Some(match is_twisted {
                true => "both nets are the other way around there, so they would have to cross",
                false => "there is no room for both tracks here",
            }),
            ..PairRoute::default()
        },
        |(_, route)| route,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_beside_a_path_keep_their_distance() {
        let path = [[0.0, 0.0], [100.0, 0.0], [150.0, 50.0], [150.0, 120.0]];
        let lines = [10.0, -10.0].map(|by| beside(&path, by).unwrap());
        assert!(gap(lines[0][0], [0.0, 10.0]) < 1e-9);
        assert!(gap(lines[1][3], [160.0, 120.0]) < 1e-9);
        for (a, b) in lines[0].windows(2).zip(lines[1].windows(2)) {
            assert!((between((a[0], a[1]), (b[0], b[1])) - 20.0).abs() < 1e-9);
        }
        // The inner one would have to go backwards.
        assert_eq!(
            beside(&[[0.0, 0.0], [100.0, 0.0], [100.0, 5.0], [0.0, 5.0]], 10.0),
            None
        );
        assert!(is_gentle(&path));
        assert!(!is_gentle(&[[0.0, 0.0], [100.0, 0.0], [50.0, 50.0]]));
    }
}
