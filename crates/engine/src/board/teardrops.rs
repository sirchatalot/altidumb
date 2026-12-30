//! Teardrops: copper that widens a track where it meets a pad, a via or another track.
//!
//! They are regions with a flag. Nothing in a file links them to what they belong to, so where they
//! are has to tell. Their shape is that of the 201 that Altium made on `USB2CAN.PcbDoc`:
//!
//! - The length counts from where the edges of the track leave the pad.
//! - The sides are quadratic curves. They leave the pad along its edge, and end along the track's.
//! - Where three tracks meet, one region has a curve between each two neighbors.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::drc::Check;
use super::rules::Subject;
use super::{Item, keepouts, keeps_out};
use crate::Page;
use crate::copper::{At, Copper, Index, Outline, gap};

/// Length and width in percent.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Size {
    pub length: f64,
    pub width: f64,
}

/// The Teardrops dialog. Kinds without a size get none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeardropOptions {
    /// Whether to take them away instead.
    pub remove: bool,
    /// Only for these pads, vias and tracks.
    pub objects: Option<Vec<u32>>,
    pub curved: bool,
    /// Adds them to vias and pads although a rule is violated.
    pub force: bool,
    /// Makes them smaller until no rule is violated.
    pub adjust: bool,
    /// For vias and round pads through the board, in percent of their diameter.
    pub vias: Option<Size>,
    /// For other pads, in percent of the track's width.
    pub pads: Option<Size>,
    /// For tracks that get narrower, in percent of the narrow one. The wide end is as wide as the
    /// other track.
    pub tracks: Option<f64>,
    /// For tracks that meet another one, in percent of the other one's width.
    pub junctions: Option<Size>,
}

impl Default for TeardropOptions {
    /// What Altium's documentation and its files say.
    fn default() -> Self {
        let size = |length, width| Some(Size { length, width });
        Self {
            remove: false,
            objects: None,
            curved: true,
            force: false,
            adjust: true,
            vias: size(30.0, 70.0),
            pads: size(100.0, 200.0),
            tracks: Some(100.0),
            junctions: size(100.0, 300.0),
        }
    }
}

/// A new teardrop.
#[derive(Debug, Clone, PartialEq)]
pub struct Teardrop {
    pub net: Option<u32>,
    pub layer: i32,
    pub points: Vec<At>,
}

/// A place that got none, and why.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Failed {
    pub object: u32,
    pub name: String,
    pub at: At,
    pub reason: &'static str,
}

/// What adding teardrops comes to.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Teardrops {
    pub added: Vec<Teardrop>,
    pub failed: Vec<Failed>,
    /// The polygons that have to make room, by their positions.
    pub polygons: BTreeSet<usize>,
}

/// Where the end of a track meets something wider.
struct Site<'a> {
    /// The end of the track, and which way it goes from there.
    end: At,
    way: At,
    width: f64,
    /// How long the track is.
    room: f64,
    /// What it meets, and how large the teardrop should be.
    target: Outline,
    object: u32,
    length: f64,
    across: f64,
    is_pad: bool,
    track: &'a Copper,
    /// Where tracks meet instead of ending on something: all of them, by their angles.
    meeting: Vec<Way>,
}

/// A track that goes away from where several meet.
#[derive(Debug, Clone, Copy)]
struct Way {
    /// Which way it goes, and how far.
    way: At,
    room: f64,
    width: f64,
    /// How far its teardrop goes past the corner with its neighbors.
    reach: f64,
}

/// Altium's teardrops begin a little inside of pads.
const INSET: f64 = 0.12;
/// How many lines a curve has.
const STEPS: i32 = 10;

const TOO_SHORT: &str = "The track is too short";
const TOO_CLOSE: &str = "Something else is too close";
/// How much smaller teardrops may get.
const SCALES: [f64; 4] = [1.0, 0.8, 0.6, 0.4];

fn dot(at: At) -> Outline {
    Outline::line(vec![at], 0.0)
}

fn holds(area: &Outline, at: At) -> bool {
    area.distance(&dot(at), 1.0) <= 0.0
}

impl Site<'_> {
    /// A point by how far it is along the track, and beside it.
    fn at(&self, along: f64, beside: f64) -> At {
        let [x, y] = self.way;
        [
            self.end[0] + x * along - y * beside,
            self.end[1] + y * along + x * beside,
        ]
    }

    /// How far along the track the target ends, on a line beside it.
    fn exit(&self, beside: f64) -> Option<f64> {
        let bounds = self.target.bounds();
        let reach = gap([bounds[0], bounds[1]], [bounds[2], bounds[3]]);
        let is_in = |along: f64| holds(&self.target, self.at(along, beside));
        const PLACES: i32 = 80;
        let place = |step: i32| reach * f64::from(step) / f64::from(PLACES);
        let last = (-PLACES..=PLACES).rev().find(|s| is_in(place(*s)))?;
        let (mut inner, mut outer) = (place(last), place(last + 1));
        for _ in 0..24 {
            let middle = (inner + outer) / 2.0;
            if is_in(middle) {
                inner = middle;
            } else {
                outer = middle;
            }
        }
        Some(inner)
    }

    /// Where one side of the teardrop begins, and which way it leaves the pad: how much further
    /// along the track it gets for each mil towards it. `side` is 1 or -1.
    fn base(&self, side: f64, wanted: f64) -> Option<(f64, f64, f64)> {
        const NEAR: f64 = 0.02;
        let half = self.width / 2.0;
        let inset = if self.is_round() { 0.0 } else { INSET };
        // A narrow pad can't have a wider teardrop than it is.
        let (mut inner, mut outer) = (half, wanted + inset);
        if self.exit(side * outer).is_none() {
            self.exit(side * inner)?;
            for _ in 0..16 {
                let middle = (inner + outer) / 2.0;
                match self.exit(side * middle) {
                    Some(_) => inner = middle,
                    None => outer = middle,
                }
            }
            outer = inner;
        }
        let beside = outer - inset;
        if beside <= half * 1.02 {
            return Some((self.exit(side * half)? - inset, half, 0.0));
        }
        let along = self.exit(side * beside)?;
        let slope = (self.exit(side * (beside - NEAR))? - along) / NEAR;
        Some((along - inset, beside, slope))
    }

    /// Whether the teardrop begins right at the edge: at round pads, and at the ends of tracks.
    fn is_round(&self) -> bool {
        !self.is_pad || self.target.points.len() == 1
    }

    /// The outline of the teardrop, or why there can't be one. Nothing if the track is as wide.
    fn outline(
        &self,
        scale: f64,
        options: &TeardropOptions,
    ) -> Result<Option<Vec<At>>, &'static str> {
        if !self.meeting.is_empty() {
            return self.junction(scale, options);
        }
        let half = self.width / 2.0;
        let Some(middle) = self.exit(0.0) else {
            return Ok(None);
        };
        if middle >= self.room {
            return Ok(None); // The track doesn't leave the pad.
        }
        let edges = [1.0, -1.0].map(|side| self.exit(side * half * 0.999));
        let edge = edges.into_iter().flatten().fold(f64::MIN, f64::max);
        let edge = if edge > f64::MIN { edge } else { middle };
        let edge = if self.is_round() { edge } else { edge - INSET };
        let wanted = half + (self.across / 2.0 - half) * scale;
        let bases = [1.0, -1.0].map(|side| self.base(side, wanted));
        let [Some(left), Some(right)] = bases else {
            return Ok(None);
        };
        if left.1 <= half && right.1 <= half {
            return Ok(None);
        }
        let mut tip = edge + self.length * scale;
        if tip > self.room {
            if !options.adjust || self.room - edge < half / 2.0 {
                return Err(TOO_SHORT);
            }
            tip = self.room;
        }
        if left.0.max(right.0) >= tip {
            return Err(TOO_SHORT);
        }
        // From the pad to the tip on one side, and back on the other.
        let side = |(along, beside, slope): (f64, f64, f64), way: f64| {
            let bend = (along + slope * (beside - half)).clamp(along, tip);
            let points = [[along, beside], [bend, half], [tip, half]];
            let points = curve(points, options.curved).into_iter();
            points
                .map(|p| self.at(p[0], way * p[1]))
                .collect::<Vec<_>>()
        };
        let mut points = side(left, 1.0);
        points.extend(side(right, -1.0).into_iter().rev());
        Ok(Some(points))
    }

    /// The area between tracks that meet in a point.
    fn junction(
        &self,
        scale: f64,
        options: &TeardropOptions,
    ) -> Result<Option<Vec<At>>, &'static str> {
        let mut points = Vec::new();
        for (i, one) in self.meeting.iter().enumerate() {
            let two = &self.meeting[(i + 1) % self.meeting.len()];
            // The edges that face each other: left of the first, and right of the second.
            let edge = |way: &Way, side: f64, along: f64| {
                let ([x, y], beside) = (way.way, side * way.width / 2.0);
                [
                    self.end[0] + x * along - y * beside,
                    self.end[1] + y * along + x * beside,
                ]
            };
            let sin = one.way[0] * two.way[1] - one.way[1] * two.way[0];
            let cos = one.way[0] * two.way[0] + one.way[1] * two.way[1];
            // Behind the tracks, or between two that go on straight, there is no corner to fill.
            if sin < 0.05 {
                points.push(edge(one, 1.0, 0.0));
                points.push(edge(two, -1.0, 0.0));
                continue;
            }
            // How far from the middle the edges cross, along each of the two.
            let (a, b) = (one.width / 2.0, two.width / 2.0);
            let corner = [(b + a * cos) / sin, (a + b * cos) / sin];
            let mut ends = [
                corner[0].max(0.0) + one.reach * scale,
                corner[1].max(0.0) + two.reach * scale,
            ];
            for (end, way) in ends.iter_mut().zip([one, two]) {
                if *end > way.room {
                    if !options.adjust {
                        return Err(TOO_SHORT);
                    }
                    *end = way.room;
                }
            }
            if ends[0] <= corner[0] || ends[1] <= corner[1] {
                return Err(TOO_SHORT);
            }
            let bend = edge(one, 1.0, corner[0]);
            let sides = [edge(one, 1.0, ends[0]), bend, edge(two, -1.0, ends[1])];
            points.extend(curve(sides, options.curved));
        }
        Ok(Some(points))
    }
}

/// A curve from the first point to the last, drawn towards the middle one. Or a straight line.
fn curve([from, bend, to]: [At; 3], is_curved: bool) -> Vec<At> {
    if !is_curved {
        return vec![from, to];
    }
    let point = |n: i32| {
        let t = f64::from(n) / f64::from(STEPS);
        let u = 1.0 - t;
        let mix = |i: usize| u * u * from[i] + 2.0 * u * t * bend[i] + t * t * to[i];
        [mix(0), mix(1)]
    };
    (0..=STEPS).map(point).collect()
}

/// Works out the teardrops of a board.
pub(super) fn find(check: &Check, options: &TeardropOptions) -> Teardrops {
    let (board, page) = (check.board, check.page);
    let mut pieces = page.copper().to_vec();
    // Polygons are poured again around new teardrops, and old teardrops are replaced.
    pieces.retain(|p| page.polygon_of(p.object).is_none() && !is_teardrop(board, p.object));
    let blocked = keepouts(&board.parts, &board.items, &page.objects, keeps_out::COPPER);
    let own = pieces.len();
    pieces.extend(blocked.into_iter().map(|(copper, _)| copper));
    let index = Index::new(&pieces);
    let wanted: Option<BTreeSet<u32>> = options.objects.as_ref().map(|o| {
        // A component stands for its pads.
        o.iter().flat_map(|o| page.members(*o)).collect()
    });
    let mut found = Teardrops::default();
    for site in sites(check, &pieces[..own], &index, options) {
        let is_wanted =
            |w: &BTreeSet<u32>| w.contains(&site.object) || w.contains(&site.track.object);
        if !wanted.as_ref().is_none_or(is_wanted) {
            continue;
        }
        let mut reason = None;
        let scales = if options.adjust {
            &SCALES[..]
        } else {
            &SCALES[..1]
        };
        let mut first = None;
        let mut best = None;
        for &scale in scales {
            match site.outline(scale, options) {
                Ok(Some(points)) if points.iter().flatten().any(|v| !v.is_finite()) => break,
                Ok(Some(points)) => {
                    let area = Outline::area(points.clone(), Vec::new());
                    if fits(check, &site, area, &pieces, &index) {
                        best = Some(points);
                        break;
                    }
                    first.get_or_insert(points);
                    reason = Some(TOO_CLOSE);
                }
                Ok(None) => break,
                Err(why) => {
                    reason = reason.or(Some(why));
                }
            }
        }
        if options.force && site.is_pad {
            best = best.or(first);
        }
        if let Some(points) = best {
            found.added.push(Teardrop {
                net: site.track.net,
                layer: site.track.layers.trailing_zeros() as i32 + super::layers::TOP,
                points,
            });
        } else if let Some(reason) = reason {
            found.failed.push(Failed {
                object: site.object,
                name: page.objects[site.object as usize].name.clone(),
                at: site.end,
                reason,
            });
        }
    }
    found.polygons = in_the_way(check, &found.added);
    found
}

/// The polygons whose copper is closer to new teardrops than it may be.
fn in_the_way(check: &Check, added: &[Teardrop]) -> BTreeSet<usize> {
    let page = check.page;
    let mut poured = page.copper().to_vec();
    poured.retain(|p| page.polygon_of(p.object).is_some());
    let index = Index::new(&poured);
    let limit = check.largest_clearance();
    let mut found = BTreeSet::new();
    let mut close = Vec::new();
    for drop in added {
        let area = Outline::area(drop.points.clone(), Vec::new());
        let bit = 1 << (drop.layer - super::layers::TOP);
        let own = Copper::new(u32::MAX, drop.net, bit, area, Vec::new());
        index.near(own.bounds, limit, &mut close);
        let near = close.iter().map(|&i| &poured[i as usize]);
        let near = near.filter(|p| p.net != drop.net && own.distance(p, limit).is_some());
        found.extend(near.filter_map(|p| page.polygon_of(p.object)));
    }
    found
}

pub(super) fn is_teardrop(board: &super::Board, object: u32) -> bool {
    let item = board.items.get(object as usize);
    matches!(item, Some(Item::Region(i)) if board.parts.regions[*i].is_teardrop)
}

/// Whether a teardrop keeps its distance from everything else.
fn fits(check: &Check, site: &Site, area: Outline, pieces: &[Copper], index: &Index) -> bool {
    let net = check.page.net_name(site.track.object).unwrap_or_default();
    let layer = site.track.layers.trailing_zeros() as i32 + super::layers::TOP;
    let subject = Subject {
        kind: "Region",
        ..check.subject_of(net, layer)
    };
    let limit = check.largest_clearance();
    let own = Copper::new(
        u32::MAX,
        site.track.net,
        site.track.layers,
        area,
        Vec::new(),
    );
    let mut close = Vec::new();
    index.near(own.bounds, limit, &mut close);
    let is_clear = close.iter().all(|&at| {
        let other = &pieces[at as usize];
        if other.net.is_some() && other.net == own.net {
            return true;
        }
        let rule = check.rule_among("Clearance", &subject, &check.describe(other.object));
        let wanted = rule.and_then(|r| r.clearance(&subject, &check.describe(other.object)));
        let distance = own.distance(other, limit);
        distance.is_none_or(|d| d > 0.0 && d >= wanted.unwrap_or(0.0) - super::drc::SLACK)
    });
    is_clear
        && check.board.edges.iter().enumerate().all(|(number, ring)| {
            let Some(gap) = check.edge_clearance(&subject, number > 0) else {
                return true;
            };
            let sides = ring.iter().zip(ring.iter().cycle().skip(1));
            let mut sides = sides.map(|(a, b)| Outline::line(vec![*a, *b], 0.0));
            sides.all(|side| own.outline.distance(&side, gap + 1.0) >= gap - super::drc::SLACK)
        })
}

/// The ends of all tracks that meet something wider.
fn sites<'a>(
    check: &Check,
    pieces: &'a [Copper],
    index: &Index,
    options: &TeardropOptions,
) -> Vec<Site<'a>> {
    let page = check.page;
    let kind = |p: &Copper| page.objects[p.object as usize].kind;
    let mut sites = Vec::new();
    let mut close = Vec::new();
    for track in pieces
        .iter()
        .filter(|p| kind(p) == "Track" && p.net.is_some())
    {
        let &[a, b] = &track.outline.points[..] else {
            continue;
        };
        let room = gap(a, b);
        if room < 0.01 {
            continue;
        }
        let width = track.outline.radius * 2.0;
        for (end, far) in [(a, b), (b, a)] {
            let way = [(far[0] - end[0]) / room, (far[1] - end[1]) / room];
            let bounds = [end[0], end[1], end[0], end[1]];
            index.near(bounds, 1.0, &mut close);
            let near: Vec<&Copper> = close
                .iter()
                .filter_map(|&i| pieces.get(i as usize))
                .filter(|p| p.net == track.net && p.layers & track.layers != 0)
                .filter(|p| p.object != track.object && holds(&p.outline, end))
                .collect();
            let site = |target: Outline, object, size: Size, of: f64, is_pad| Site {
                end,
                way,
                width,
                room,
                target,
                object,
                length: size.length / 100.0 * of,
                across: size.width / 100.0 * of,
                is_pad,
                track,
                meeting: Vec::new(),
            };
            if let Some(pad) = near.iter().find(|p| matches!(kind(p), "Pad" | "Via")) {
                let [left, bottom, right, top] = pad.bounds;
                let (wide, high) = (right - left, top - bottom);
                let is_round = pad.outline.points.len() == 1;
                let is_through = pad.layers.count_ones() > 1;
                let size = match is_round && (is_through || kind(pad) == "Via") {
                    true => options.vias.map(|size| (size, wide.max(high))),
                    false => options.pads.map(|size| (size, width)),
                };
                let new = |(size, of)| site(pad.outline.clone(), pad.object, size, of, true);
                sites.extend(size.map(new));
                continue;
            }
            let others = near.iter().filter(|p| kind(p) == "Track");
            let others: Vec<_> = others
                .filter_map(|p| match p.outline.points[..] {
                    [from, to] if gap(from, to) > 0.01 => Some((*p, from, to)),
                    _ => None,
                })
                .collect();
            // Those that end here too, with where they come from.
            let tolerance = width / 10.0;
            let ends = others.iter().filter_map(|&(p, from, to)| {
                let here = gap(from, end) < tolerance;
                let there = gap(to, end) < tolerance;
                (here || there).then_some((p, if here { to } else { from }))
            });
            let ends: Vec<_> = ends.collect();
            let towards = |to: At| {
                let length = gap(end, to);
                [(to[0] - end[0]) / length, (to[1] - end[1]) / length]
            };
            let along = |a: At, b: At| a[0] * b[0] + a[1] * b[1];
            // Something that goes straight on past the end of this track, in one piece or two.
            let through = others
                .iter()
                .find(|(p, ..)| !ends.iter().any(|(e, _)| e.object == p.object));
            let through = through.map(|(p, from, to)| (*p, *from, *to));
            // All tracks that go away from here.
            let mut others: Vec<(&Copper, At)> = ends.iter().map(|(p, from)| (*p, *from)).collect();
            others.extend(
                through
                    .iter()
                    .flat_map(|(p, from, to)| [(*p, *from), (*p, *to)]),
            );
            // Stubs that hardly leave this place don't go anywhere.
            others.retain(|(_, to)| gap(end, *to) > tolerance);
            if others.len() > 1 && room > tolerance {
                // Each place comes up once for each track that ends there.
                let first = ends.iter().map(|(p, _)| p.object).min();
                if first.is_some_and(|first| first < track.object) {
                    continue;
                }
                let new = |size: Size| {
                    let all = others.iter().map(|(p, to)| (*p, *to)).chain([(track, far)]);
                    let mut meeting: Vec<Way> = all
                        .map(|(p, to)| Way {
                            way: towards(to),
                            room: gap(end, to),
                            width: p.outline.radius * 2.0,
                            reach: 0.0,
                        })
                        .collect();
                    let angle = |way: &Way| way.way[1].atan2(way.way[0]);
                    meeting.sort_by(|a, b| angle(a).total_cmp(&angle(b)));
                    for i in 0..meeting.len() {
                        let own = meeting[i].way;
                        // Tracks that go on straight on the other side are widened half as much.
                        let is_straight = meeting.iter().any(|w| along(own, w.way) < -0.99);
                        let percent = if is_straight {
                            size.width / 6.0
                        } else {
                            size.length
                        };
                        meeting[i].reach = percent / 100.0 * meeting[i].width;
                    }
                    let object = others[0].0.object;
                    Site {
                        meeting,
                        ..site(dot(end), object, size, width, false)
                    }
                };
                sites.extend(options.junctions.map(new));
            } else if let [(wider, _)] = ends[..] {
                let full = wider.outline.radius * 2.0;
                if full > width * 1.02 {
                    let new = |length| Site {
                        length: length / 100.0 * width,
                        // A little less, because the end of the track is round.
                        across: full * 0.999,
                        ..site(
                            wider.outline.clone(),
                            wider.object,
                            Size { length, width: 0.0 },
                            width,
                            false,
                        )
                    };
                    sites.extend(options.tracks.map(new));
                }
            }
        }
    }
    sites
}

/// Teardrops that don't belong to anything any more, because the pad, via or track is gone or has
/// changed since. `before` is the board as it was.
pub(super) fn stale(board: &super::Board, page: &Page, before: &Page) -> Vec<u32> {
    let objects = 0..page.objects.len() as u32;
    let drops: BTreeSet<u32> = objects.filter(|o| is_teardrop(board, *o)).collect();
    if drops.is_empty() {
        return Vec::new();
    }
    let key = |page: &Page, piece: &Copper| {
        let near = |v: f64| (v * 100.0).round() as i64;
        let points = piece.outline.points.iter().flatten().map(|v| near(*v));
        let net = page.net_name(piece.object).map(str::to_owned);
        let points: Vec<_> = points.collect();
        (net, piece.layers, near(piece.outline.radius), points)
    };
    let is_solid = |page: &Page, piece: &Copper| {
        let kind = page.objects[piece.object as usize].kind;
        matches!(kind, "Track" | "Pad" | "Via")
    };
    let now = page.copper();
    let kept: BTreeSet<_> = now
        .iter()
        .filter(|p| is_solid(page, p))
        .map(|p| key(page, p))
        .collect();
    let mut gone = before.copper().to_vec();
    gone.retain(|p| is_solid(before, p) && !kept.contains(&key(before, p)));
    let index = Index::new(&gone);
    let mut close = Vec::new();
    let own = now.iter().filter(|p| drops.contains(&p.object));
    let is_stale = |drop: &&Copper| {
        index.near(drop.bounds, 1.0, &mut close);
        close.iter().any(|&i| gone[i as usize].touches(drop))
    };
    own.filter(is_stale).map(|p| p.object).collect()
}
