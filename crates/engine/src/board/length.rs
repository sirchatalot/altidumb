//! How long the tracks of nets are, whether that fits the rules, and making them longer.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use super::Item;
use super::drc::Check;
use super::push::{Distances, Layout, OWN, Pushed, Role};
use super::route::{Obstacles, SLACK, straighten};
use super::rules::Rule;
use crate::copper::{At, Copper, Outline, gap, nearest};
use crate::layers;
use crate::pcb::StackLayer;

const MATCHED: &str = "MatchedLengths";

/// How long a net is, in mils, and how long it should be.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct NetLength {
    pub net: String,
    pub length: f64,
    /// What the rules ask for, if any do.
    pub least: Option<f64>,
    pub most: Option<f64>,
}

/// What lengths need to know about a board.
#[derive(Debug, Default)]
pub(super) struct Stack {
    pub layers: Vec<StackLayer>,
    /// How long signals take, in picoseconds for each mil, by the number of the layer.
    pub delays: BTreeMap<i32, f64>,
}

impl Stack {
    /// How far it is through the board between two copper layers, from the middle of one to that of
    /// the other.
    fn height(&self, from: i32, to: i32) -> f64 {
        let number = |l: &StackLayer| l.id.and_then(crate::pcb::old_number);
        let place = |layer| self.layers.iter().position(|l| number(l) == Some(layer));
        let (Some(a), Some(b)) = (place(from), place(to)) else {
            return 0.0;
        };
        let (a, b) = (a.min(b), a.max(b));
        let thickness = |i: usize| self.layers[i].thickness.unwrap_or(0.0);
        let between: f64 = (a + 1..b).map(thickness).sum();
        between + (thickness(a) + thickness(b)) / 2.0
    }
}

/// The routed length of a net, and how long a signal takes in picoseconds if that is known.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Measure {
    pub length: f64,
    /// How much of that is the height of vias.
    pub height: f64,
    delay: Option<f64>,
}

impl Check<'_> {
    /// The lengths of all nets that have tracks, by their numbers.
    pub(super) fn measured(&self, pieces: &[Copper]) -> BTreeMap<u32, Measure> {
        let (parts, stack) = (&self.board.parts, &self.board.stack);
        let mut lengths: BTreeMap<u32, Measure> = BTreeMap::new();
        for piece in pieces {
            let Some(net) = piece.net else { continue };
            // Tracks of a hatched polygon.
            if piece.anchors.is_empty() {
                continue;
            }
            let (length, layer) = match self.board.items.get(piece.object as usize) {
                // Planes are no objects.
                Some(&Item::Track(i)) => {
                    let track = &parts.tracks[i];
                    (
                        gap(super::place(track.start), super::place(track.end)),
                        track.layer,
                    )
                }
                Some(&Item::Arc(i)) => {
                    let arc = &parts.arcs[i];
                    let turn = (arc.end_angle - arc.start_angle).rem_euclid(360.0);
                    let turn = if turn < 1e-6 { 360.0 } else { turn };
                    (arc.radius.to_mils() * turn.to_radians(), arc.layer)
                }
                _ => continue,
            };
            let own = lengths.entry(net).or_insert(Measure {
                length: 0.0,
                height: 0.0,
                delay: Some(0.0),
            });
            own.length += length;
            let speed = stack.delays.get(&layer);
            own.delay = own
                .delay
                .zip(speed)
                .map(|(all, speed)| all + length * speed);
        }
        // Through vias, as far as the tracks go that end there.
        let mut ends: HashMap<u32, Vec<&Copper>> = HashMap::new();
        for piece in pieces.iter().filter(|p| p.anchors.len() == 2) {
            if let Some(net) = piece.net {
                ends.entry(net).or_default().push(piece);
            }
        }
        for via in pieces {
            let is_via = matches!(
                self.board.items.get(via.object as usize),
                Some(Item::Via(_))
            );
            let Some(net) = via.net.filter(|_| is_via) else {
                continue;
            };
            let ends = ends.get(&net).into_iter().flatten();
            let touches = |p: &&&Copper| {
                let is_on = |at: &At| gap(*at, via.anchors[0]) <= via.outline.radius;
                p.layers.count_ones() == 1 && p.anchors.iter().any(is_on)
            };
            let layers = ends
                .filter(touches)
                .map(|p| p.layers.trailing_zeros() as i32 + layers::TOP);
            let layers: Vec<_> = layers.collect();
            let (Some(top), Some(bottom)) = (layers.iter().min(), layers.iter().max()) else {
                continue;
            };
            if let Some(own) = lengths.get_mut(&net).filter(|_| top != bottom) {
                let height = stack.height(*top, *bottom);
                own.length += height;
                own.height += height;
                // How fast signals are in vias isn't known.
                own.delay = None;
            }
        }
        lengths
    }

    /// The nets that a rule wants to be equally long, in groups. Each has a name for messages.
    fn matched(&self, rule: &Rule, lengths: &BTreeMap<u32, Measure>) -> Vec<Vec<u32>> {
        let nets = &self.page.nets;
        let fits = |net: &u32| {
            let subject = self.subject_of(&nets[*net as usize].name, layers::TOP);
            rule.scopes[0].fits(&subject, &self.board.design.classes)
        };
        let own: Vec<u32> = lengths.keys().copied().filter(fits).collect();
        // Older files don't say what is compared.
        let is_on = |key: &str| !rule.has(key) || rule.flag(key);
        let pair_of = |net: u32| {
            let name = &nets[net as usize].name;
            self.pairs().iter().position(|p| p.has(name))
        };
        let mut groups = Vec::new();
        if is_on("CHECKOTHERS") {
            groups.push(
                own.iter()
                    .copied()
                    .filter(|n| pair_of(*n).is_none())
                    .collect(),
            );
        }
        if is_on("CHECKDIFFPAIRVSDIFFPAIR") {
            groups.push(
                own.iter()
                    .copied()
                    .filter(|n| pair_of(*n).is_some())
                    .collect(),
            );
        }
        if is_on("CHECKNETSINDIFFPAIR") {
            let in_pair = |pair| {
                own.iter()
                    .copied()
                    .filter(|n| pair_of(*n) == Some(pair))
                    .collect()
            };
            groups.extend((0..self.pairs().len()).map(in_pair));
        }
        groups.retain(|g: &Vec<u32>| g.len() > 1);
        groups
    }

    /// The rules for matched lengths, all of which count, with how far off nets may be.
    fn matched_rules(&self) -> Vec<(&Rule, f64, bool)> {
        let rules = self.board.design.rules.iter().filter(|r| r.kind == MATCHED);
        let tolerance = |rule: &'_ Rule| {
            let in_time = rule.flag("USEDELAYUNITS");
            let key = if in_time {
                "DELAYTOLERANCE"
            } else {
                "TOLERANCE"
            };
            Some((rule.length(key)?, in_time))
        };
        rules
            .filter_map(|r| tolerance(r).map(|(t, in_time)| (r, t, in_time)))
            .collect()
    }

    /// Finds nets that are shorter than others by more than a rule allows.
    pub fn matched_lengths(&mut self, pieces: &[Copper]) {
        if !self.is_on(MATCHED) {
            return;
        }
        let rules = self.matched_rules();
        if rules.is_empty() {
            return;
        }
        let lengths = self.measured(pieces);
        let mut found = Vec::new();
        for (rule, tolerance, in_time) in rules {
            for group in self.matched(rule, &lengths) {
                let value = |net: &u32| match in_time {
                    true => lengths[net].delay,
                    false => Some(lengths[net].length),
                };
                // Without knowing how fast signals are, time can't be checked.
                let Some(values) = group.iter().map(value).collect::<Option<Vec<f64>>>() else {
                    continue;
                };
                let longest = (0..group.len()).max_by(|a, b| values[*a].total_cmp(&values[*b]));
                let Some(longest) = longest else { continue };
                for (net, own) in group.iter().zip(&values) {
                    let missing = values[longest] - own;
                    if missing > tolerance {
                        found.push((
                            *net,
                            group[longest],
                            *own,
                            values[longest],
                            tolerance,
                            in_time,
                        ));
                    }
                }
            }
        }
        for (net, longest, own, most, tolerance, in_time) in found {
            let name = |net: u32| &self.page.nets[net as usize].name;
            let text = |value: f64| match in_time {
                true => format!("Delay:{value:.3}ps"),
                false => format!("Length:{value:.3}mil"),
            };
            let unit = if in_time { "ps" } else { "mil" };
            let text = format!(
                "Matched Net Lengths: Between Net {} And Net {}, {} is not within {tolerance}{unit} \
                 tolerance of {} ({:.3}{unit} smaller)",
                name(net),
                name(longest),
                text(own),
                text(most),
                most - own - tolerance,
            );
            let objects = pieces
                .iter()
                .filter(|p| p.net == Some(net) && p.anchors.len() == 2);
            let objects = objects.map(|p| p.object).collect();
            self.add(MATCHED, text, objects, None);
        }
    }

    /// The lengths of all nets with tracks, and what the rules ask for.
    pub fn net_lengths(&self, pieces: &[Copper]) -> Vec<NetLength> {
        let lengths = self.measured(pieces);
        let mut limits: BTreeMap<u32, (f64, f64)> = BTreeMap::new();
        for (rule, tolerance, in_time) in self.matched_rules() {
            for group in self.matched(rule, &lengths) {
                let longest = group.iter().map(|n| lengths[n].length).fold(0.0, f64::max);
                for net in &group {
                    // A time as the length it takes on the layers this net is on.
                    let speed = lengths[net].delay.map(|d| d / lengths[net].length);
                    let tolerance = match (in_time, speed) {
                        (true, Some(speed)) => tolerance / speed,
                        (true, None) => continue,
                        _ => tolerance,
                    };
                    let own = (longest - tolerance, longest);
                    let limit = limits.entry(*net).or_insert(own);
                    *limit = (limit.0.max(own.0), limit.1.min(own.1));
                }
            }
        }
        let nets = lengths.into_iter().map(|(net, own)| NetLength {
            net: self.page.nets[net as usize].name.clone(),
            length: own.length,
            least: limits.get(&net).map(|l| l.0),
            most: limits.get(&net).map(|l| l.1),
        });
        nets.collect()
    }
}

/// Bends to put into a track so that it gets longer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TuneRequest {
    /// A track of the connection.
    pub object: u32,
    /// Between these two points along it.
    pub from: At,
    pub to: At,
    /// How far bends may go to a side, at most.
    pub amplitude: f64,
    /// From the middle of one bend to that of the next.
    pub space: f64,
    /// How much of a corner is cut off, from 0 to 1.
    pub miter: f64,
    #[serde(default)]
    pub single_side: bool,
    /// Which side comes first.
    #[serde(default)]
    pub flipped: bool,
    /// How long the net should be, or as long as it gets.
    #[serde(default)]
    pub target: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Tuned {
    pub net: String,
    /// The tracks to replace, and by what.
    pub lines: Vec<Pushed>,
    /// How long the net is without and with them.
    pub before: f64,
    pub length: f64,
}

/// One bend: where it begins along a track, and how far it goes to the left or, below 0, to the right.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Bend {
    at: f64,
    height: f64,
}

/// A track with bends as a line. `space` is how wide each of them is.
fn bent([from, to]: [At; 2], bends: &[Bend], space: f64, miter: f64) -> Vec<At> {
    let length = gap(from, to);
    let along = [(to[0] - from[0]) / length, (to[1] - from[1]) / length];
    let place = |x: f64, y: f64| {
        [
            from[0] + along[0] * x - along[1] * y,
            from[1] + along[1] * x + along[0] * y,
        ]
    };
    let mut points = vec![[0.0, 0.0]];
    for bend in bends {
        let (start, end) = (bend.at, bend.at + space);
        points.extend([
            [start, 0.0],
            [start, bend.height],
            [end, bend.height],
            [end, 0.0],
        ]);
    }
    points.push([length, 0.0]);
    // Two bends on different sides share a leg, and what is straight has no corner.
    let points = straighten(points);
    let mut out = vec![points[0]];
    for corner in points.windows(3) {
        let [a, b, c] = [corner[0], corner[1], corner[2]];
        // No corner takes more than half of a side, so that there is room for the next one.
        let cut = (miter * space / 2.0)
            .min(gap(a, b) / 2.0)
            .min(gap(b, c) / 2.0);
        let toward = |p: At| {
            let part = cut / gap(b, p);
            [b[0] + (p[0] - b[0]) * part, b[1] + (p[1] - b[1]) * part]
        };
        out.extend([toward(a), toward(c)]);
    }
    out.extend(points.last());
    let out = straighten(out);
    out.into_iter().map(|[x, y]| place(x, y)).collect()
}

fn length_of(line: &[At]) -> f64 {
    line.windows(2).map(|p| gap(p[0], p[1])).sum()
}

/// Puts bends into the connection that a track belongs to. `None` for anything but a free track.
pub(super) fn tune(check: &Check, layout: &Layout, request: &TuneRequest) -> Option<Tuned> {
    let mut pieces = layout.pieces.iter();
    let first = pieces.position(|p| p.object == request.object)?;
    let own = &layout.pieces[first];
    let net = own.net?;
    if layout.roles[first] == Role::Poured || own.anchors.len() != 2 || own.layers.count_ones() != 1
    {
        return None;
    }
    let chain = match layout.roles[first] {
        Role::Free => layout.chain(first as u32).0,
        _ => vec![first as u32],
    };
    let name = check.page.nets[net as usize].name.clone();
    let before = check.measured(&layout.pieces).get(&net)?.length;
    let layer = own.layers.trailing_zeros() as i32 + layers::TOP;
    let width = 2.0 * own.outline.radius;
    let distances = Distances::new(check, check.subject_of(&name, layer));
    let obstacles = Obstacles {
        layout,
        distances: &distances,
        who: OWN,
        net: Some(net),
        partner: None,
        layer: own.layers,
        width,
        reach: check.largest_clearance(),
        only_fixed: false,
        gone: HashSet::new(),
        pushers: Vec::new(),
        patience: 0,
    };
    // Places along the whole connection, from its first corner.
    let mut start = 0.0;
    let mut sides = Vec::new();
    for (i, &piece) in chain.iter().enumerate() {
        let [a, b] = layout.pieces[piece as usize].anchors[..] else {
            return None;
        };
        // Each begins where the one before it ends.
        let next = chain
            .get(i + 1)
            .map(|n| &layout.pieces[*n as usize].anchors);
        let last = sides.last().map(|s: &(u32, [At; 2], f64)| s.1[1]);
        let is_forward = match (last, next) {
            (Some(last), _) => gap(a, last) <= gap(b, last),
            (None, Some(next)) => {
                let away = |p: At| next.iter().map(|n| gap(*n, p)).fold(f64::MAX, f64::min);
                away(b) <= away(a)
            }
            _ => true,
        };
        let ends = if is_forward { [a, b] } else { [b, a] };
        sides.push((piece, ends, start));
        start += gap(a, b);
    }
    let along = |at: At| {
        let places = sides.iter().map(|(_, [a, b], start)| {
            let on = nearest((*a, *b), at);
            (gap(on, at), start + gap(*a, on))
        });
        places
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, place)| place)
    };
    let (from, to) = (along(request.from)?, along(request.to)?);
    let (from, to) = (from.min(to), from.max(to));
    let space = request.space.max(width + 1.0);
    let miter = request.miter.clamp(0.0, 1.0);
    let mut length = before;
    let mut lines = Vec::new();
    // What is there already, besides the track that gets bends: bends mustn't touch it.
    let clearance = distances.between(OWN, request.object).max(1.0) - SLACK;
    let mut made: Vec<Outline> = Vec::new();
    for (piece, ends, start) in &sides {
        let size = gap(ends[0], ends[1]);
        // Half a bend away from both ends, for the corners there.
        let (low, high) = (
            (from - start).max(space / 2.0),
            (to - start).min(size - space / 2.0),
        );
        if high - low < space {
            continue;
        }
        let others = layout.pieces.iter().enumerate().filter(|(i, p)| {
            let is_own = p.net == Some(net) && p.layers & own.layers != 0;
            is_own && *i as u32 != *piece && layout.roles[*i] != Role::Poured
        });
        let others: Vec<_> = others.map(|(_, p)| &p.outline).collect();
        let is_free = |bend: Bend| {
            // Only what sticks out, because the track itself touches its neighbours.
            let line = bent(*ends, &[bend], space, miter);
            let side = Outline::line(line[1..line.len() - 1].to_vec(), width);
            let is_apart = |o: &&Outline| side.distance(o, clearance) >= clearance;
            let has_room = line.windows(2).all(|p| !obstacles.is_blocked(p[0], p[1]));
            has_room && others.iter().all(is_apart) && made.iter().all(|o| is_apart(&o))
        };
        let mut bends: Vec<Bend> = Vec::new();
        let count = ((high - low) / space + 1e-9).floor() as usize;
        let mut side = if request.flipped { -1.0 } else { 1.0 };
        // Smaller than this it is no bend.
        let least = 1.0;
        for i in 0..count {
            let at = low + i as f64 * space;
            let now = |height: f64| Bend {
                at,
                height: side * height,
            };
            let with = |height: f64| {
                let bends = [&bends[..], &[now(height)]].concat();
                length_of(&bent(*ends, &bends, space, miter)) - size
            };
            // A bend beside another on the same side has to leave room between them.
            let is_beside = bends
                .last()
                .is_some_and(|b| b.at + space > at - 1e-6 && b.height * side > 0.0);
            let mut height = if is_beside { 0.0 } else { request.amplitude };
            if height > 0.0 && !is_free(now(height)) {
                let (mut good, mut bad) = (0.0, height);
                for _ in 0..12 {
                    let middle = (good + bad) / 2.0;
                    if is_free(now(middle)) {
                        good = middle
                    } else {
                        bad = middle
                    }
                }
                height = good;
            }
            // No more than what is missing.
            if let Some(target) = request.target
                && length + with(height) > target
            {
                let (mut low, mut high) = (0.0, height);
                for _ in 0..40 {
                    let middle = (low + high) / 2.0;
                    if length + with(middle) > target {
                        high = middle
                    } else {
                        low = middle
                    }
                }
                height = low;
            }
            if height >= least {
                bends.push(now(height));
            }
            if !request.single_side {
                side = -side;
            }
        }
        if bends.is_empty() {
            continue;
        }
        let points = bent(*ends, &bends, space, miter);
        length += length_of(&points) - size;
        made.push(Outline::line(points.clone(), width));
        lines.push(Pushed {
            objects: vec![layout.pieces[*piece as usize].object],
            points,
        });
    }
    Some(Tuned {
        net: name,
        lines,
        before,
        length,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bends_add_twice_their_height() {
        let track = [[0.0, 0.0], [100.0, 0.0]];
        let bends = [
            Bend {
                at: 20.0,
                height: 15.0,
            },
            Bend {
                at: 30.0,
                height: -10.0,
            },
        ];
        let square = bent(track, &bends, 10.0, 0.0);
        assert_eq!(length_of(&square), 100.0 + 2.0 * 15.0 + 2.0 * 10.0);
        // The leg between them goes through, without a corner on the track.
        assert_eq!(square.len(), 8);
        // Each of the six corners gets shorter by the same.
        let cut = bent(track, &bends, 10.0, 0.6);
        let less = 6.0 * (6.0 - 18f64.sqrt());
        assert!((length_of(&square) - length_of(&cut) - less).abs() < 1e-9);
        assert_eq!(cut.first(), square.first());
        assert_eq!(cut.last(), square.last());
    }
}
