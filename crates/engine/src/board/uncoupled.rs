//! Checks how far the nets of a differential pair go without their partner.
//!
//! Altium's documentation has the limit, but doesn't say what counts as uncoupled. Its reports call the check "Differential
//! Pairs Uncoupled Length using the Gap Constraints", and have one violation for each pair. So here it is the part of a
//! net's tracks that has no track of the other net within the largest gap of the rule, on the same layer.

use std::collections::BTreeMap;

use super::drc::{Check, SLACK, layer_key, mil};
use super::{Item, arc_line, place};
use crate::check::Mark;
use crate::copper::{At, Copper, between, gap, nearest};

const KIND: &str = "DiffPairsRouting";
/// Tracks that were routed with the largest gap can be a little further apart, because their ends are on a grid.
/// In `novena_pvt2_a.PcbDoc` it is 0.01 mil. Curves are made of short lines here, which adds as much.
const ROUNDING: f64 = 0.05;

/// A track or an arc of one of the two nets.
struct Line {
    object: u32,
    layer: i32,
    width: f64,
    points: Vec<At>,
}

impl Line {
    fn sides(&self) -> impl Iterator<Item = (At, At)> + '_ {
        self.points.windows(2).map(|p| (p[0], p[1]))
    }
}

/// What a net has without a partner.
#[derive(Default)]
struct Alone {
    limit: f64,
    length: f64,
    objects: Vec<u32>,
    /// The longest piece, with its layer.
    longest: (f64, At, At, i32),
}

impl Alone {
    fn add(&mut self, line: &Line, from: At, to: At) {
        let length = gap(from, to);
        self.length += length;
        if length > SLACK && self.objects.last() != Some(&line.object) {
            self.objects.push(line.object);
        }
        if length > self.longest.0 {
            self.longest = (length, from, to, line.layer);
        }
    }

    fn join(&mut self, other: Self) {
        self.length = self.length.max(other.length);
        self.objects.extend(other.objects);
        if other.longest.0 > self.longest.0 {
            self.longest = other.longest;
        }
    }
}

/// A point of a side, from 0 at its start to 1 at its end.
fn along((from, to): (At, At), t: f64) -> At {
    [0, 1].map(|i| from[i] + (to[i] - from[i]) * t)
}

/// The part of a side that is at most so far from another one, from 0 at its start to 1 at its end.
/// How far it is can only go down and then up again along a side, so this is always one part.
fn beside(side: (At, At), other: (At, At), reach: f64) -> Option<[f64; 2]> {
    if between(side, other) > reach {
        return None;
    }
    let apart = |t: f64| {
        let at = along(side, t);
        gap(at, nearest(other, at))
    };
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..60 {
        let third = (high - low) / 3.0;
        if apart(low + third) <= apart(high - third) {
            high -= third;
        } else {
            low += third;
        }
    }
    let middle = (low + high) / 2.0;
    // From the nearest point to an end, it is only once that it gets too far.
    let last = |end: f64| {
        if apart(end) <= reach {
            return end;
        }
        let (mut near, mut far) = (middle, end);
        for _ in 0..40 {
            let half = (near + far) / 2.0;
            if apart(half) <= reach {
                near = half;
            } else {
                far = half;
            }
        }
        near
    };
    Some([last(0.0), last(1.0)])
}

/// What is left between 0 and 1 without some parts.
fn without(mut parts: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    parts.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let mut left = Vec::new();
    let mut from = 0.0;
    for [start, end] in parts {
        if start > from {
            left.push([from, start]);
        }
        from = end.max(from);
    }
    if from < 1.0 {
        left.push([from, 1.0]);
    }
    left
}

impl Check<'_> {
    /// The tracks and arcs of a net. Those of hatched polygons aren't routes.
    fn lines_of(&self, pieces: &[Copper], net: &str) -> Vec<Line> {
        let parts = &self.board.parts;
        let mut nets = self.page.nets.iter();
        let Some(net) = nets.position(|n| n.name.eq_ignore_ascii_case(net)) else {
            return Vec::new();
        };
        let is_own = |p: &&Copper| p.net == Some(net as u32) && p.anchors.len() == 2;
        let line = |piece: &Copper| {
            let (layer, width, points) = match *self.board.items.get(piece.object as usize)? {
                Item::Track(i) => {
                    let track = &parts.tracks[i];
                    let points = vec![place(track.start), place(track.end)];
                    (track.layer, track.width.to_mils(), points)
                }
                Item::Arc(i) => {
                    let arc = &parts.arcs[i];
                    (arc.layer, arc.width.to_mils(), arc_line(arc))
                }
                _ => return None,
            };
            Some(Line {
                object: piece.object,
                layer,
                width,
                points,
            })
        };
        pieces.iter().filter(is_own).filter_map(line).collect()
    }

    /// Finds pairs whose nets go further without each other than a rule allows.
    pub fn uncoupled(&mut self, pieces: &[Copper]) {
        if !self.is_on(KIND) {
            return;
        }
        for pair in self.pairs() {
            let [positive, negative] = [&pair.positive, &pair.negative];
            let lines = [positive, negative].map(|net| self.lines_of(pieces, net));
            // A net that isn't routed yet has nothing to go beside.
            if lines.iter().any(Vec::is_empty) {
                continue;
            }
            let mut alone = self.alone(&lines[0], &lines[1]);
            for (rule, other) in self.alone(&lines[1], &lines[0]) {
                match alone.get_mut(&rule) {
                    // What counts is the net that is further without the other. Both are shown.
                    Some(own) => own.join(other),
                    None => _ = alone.insert(rule, other),
                }
            }
            for found in alone.into_values() {
                if found.length <= found.limit + SLACK {
                    continue;
                }
                let text = format!(
                    "Differential Pairs Routing: Between Net {positive} And Net {negative} \
                     [Uncoupled Length = {}], [Maximum Uncoupled Length = {}]",
                    mil(found.length),
                    mil(found.limit),
                );
                let (_, from, to, layer) = found.longest;
                let mark = Mark {
                    from,
                    to,
                    layer,
                    limit: Some((found.limit, true)),
                };
                self.add(KIND, text, found.objects, Some(mark));
            }
        }
    }

    /// What one net has without the other, by the priority of the rule, because parts of a net can have a rule of
    /// their own, such as in a room.
    fn alone(&mut self, own: &[Line], other: &[Line]) -> BTreeMap<i32, Alone> {
        let mut alone: BTreeMap<i32, Alone> = BTreeMap::new();
        for line in own {
            let Some(rule) = self.rule_for(KIND, line.object) else {
                continue;
            };
            let most = rule.length(&format!("{}_MAXGAP", layer_key(line.layer)));
            let most = most.or_else(|| rule.length("MAXLIMIT"));
            let (Some(most), Some(limit)) = (most, rule.length("MAXUNCOUPLEDLENGTH")) else {
                continue;
            };
            let found = alone.entry(rule.priority).or_default();
            found.limit = limit;
            for side in line.sides() {
                let partners = other.iter().filter(|o| o.layer == line.layer);
                let parts = partners.flat_map(|o| {
                    let reach = most + (line.width + o.width) / 2.0 + ROUNDING;
                    o.sides().filter_map(move |s| beside(side, s, reach))
                });
                for part in without(parts.collect()) {
                    let [from, to] = part.map(|t| along(side, t));
                    found.add(line, from, to);
                }
            }
        }
        alone
    }
}
