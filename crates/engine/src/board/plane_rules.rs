//! Checks the distances that internal planes keep: between the parts of a split plane, and to the edges
//! of the board.
//!
//! Planes have no objects of their own, so the other checks, which go by objects, don't see them.

use super::drc::{Check, SLACK, mil};
use super::planes::{PRECISION, Part, gaps, pullback};
use super::pour::Area;
use super::rules::Subject;
use crate::check::Mark;
use crate::copper::{At, Copper, Outline};

const CLEARANCE: &str = "Clearance";
const EDGE: &str = "BoardOutlineClearance";

/// A part of a plane, ready for measuring.
struct Plane<'a> {
    part: &'a Part,
    subject: Subject,
    name: String,
    /// All of it, without the room around holes. It has few corners, and nothing of the copper is outside.
    whole: Copper,
    copper: Vec<Copper>,
}

fn piece(area: &Area) -> Option<Copper> {
    let (outer, holes) = area.split_first()?;
    let outline = Outline::area(outer.clone(), holes.to_vec());
    Some(Copper::new(0, None, u32::MAX, outline, Vec::new()))
}

impl Plane<'_> {
    /// How far its copper is from something, and where, if that is less than a limit.
    fn nearest(&self, others: &[Copper], limit: f64) -> Option<(f64, At, At)> {
        let pairs = self
            .copper
            .iter()
            .flat_map(|own| others.iter().map(move |other| (own, other)));
        let near = pairs.filter_map(|(own, other)| Some((own.distance(other, limit)?, own, other)));
        let (distance, own, other) = near.min_by(|a, b| a.0.total_cmp(&b.0))?;
        let (from, to) = own
            .place_apart(other, distance)
            .unwrap_or_else(|| own.outline.nearest_points(&other.outline));
        Some((distance, from, to))
    }
}

/// Curves are cut with short lines, which leaves the copper a little closer than what it was cut with.
/// That is no mistake in the design, so the size of what cut it counts.
fn exact(measured: f64, cut: f64) -> f64 {
    if measured < cut && cut - measured <= PRECISION {
        cut
    } else {
        measured
    }
}

impl Check<'_> {
    pub fn planes(&mut self) {
        let board = self.board;
        if board.planes.is_empty() || !self.is_on(CLEARANCE) && !self.is_on(EDGE) {
            return;
        }
        let planes: Vec<_> = board
            .planes
            .iter()
            .filter_map(|part| {
                let net = part.net.and_then(|n| self.page.nets.get(n as usize));
                let net = net.map_or("", |n| n.name.as_str());
                let layer = self.layer_name(part.layer);
                let shown = if net.is_empty() { "No Net" } else { net };
                Some(Plane {
                    part,
                    // No other kind, so that rules for regions or polygons aren't taken for these.
                    subject: Subject {
                        kind: "Split Plane",
                        ..self.subject_of(net, part.layer)
                    },
                    name: format!("Split Plane ({shown}) on {layer}"),
                    whole: piece(&part.area)?,
                    copper: part.copper.iter().filter_map(piece).collect(),
                })
            })
            .collect();
        if self.is_on(CLEARANCE) {
            self.split_planes(&planes);
        }
        if self.is_on(EDGE) {
            self.plane_edges(&planes);
        }
    }

    /// Parts of one plane that are on different nets, and too close together.
    fn split_planes(&mut self, planes: &[Plane]) {
        for (i, plane) in planes.iter().enumerate() {
            for other in &planes[..i] {
                let (a, b) = (other.part, plane.part);
                if a.layer != b.layer || a.net == b.net {
                    continue;
                }
                let rule = self.rule_among(CLEARANCE, &other.subject, &plane.subject);
                let wanted = rule.and_then(|r| r.clearance(&other.subject, &plane.subject));
                let Some(wanted) = wanted else { continue };
                // The copper can't be closer than the parts are.
                if other.whole.distance(&plane.whole, wanted).is_none() {
                    continue;
                }
                let Some((distance, from, to)) = other.nearest(&plane.copper, wanted) else {
                    continue;
                };
                let across = Outline::line(vec![from, to], 0.0);
                let cuts = gaps(self.board, a.layer).into_iter();
                let cuts = cuts.filter(|gap| gap.distance(&across, PRECISION) <= 0.0);
                let cut = cuts.map(|gap| gap.radius * 2.0).reduce(f64::min);
                let distance = exact(distance, cut.unwrap_or(0.0));
                if distance >= wanted - SLACK {
                    continue;
                }
                let text = format!(
                    "Clearance Constraint: ({} < {}) Between {} And {}",
                    mil(distance),
                    mil(wanted),
                    other.name,
                    plane.name
                );
                let mark = Mark {
                    from,
                    to,
                    layer: a.layer,
                    limit: Some((wanted, false)),
                };
                self.add(CLEARANCE, text, Vec::new(), Some(mark));
            }
        }
    }

    /// Planes that come too close to the edge of the board or of a cutout.
    fn plane_edges(&mut self, planes: &[Plane]) {
        // The outline comes first, and then the cutouts.
        let edges = self.board.edges.iter().enumerate().map(|(i, ring)| {
            let line = ring.iter().chain(ring.first()).copied().collect();
            let line = Copper::new(0, None, u32::MAX, Outline::line(line, 0.0), Vec::new());
            (i > 0, [line])
        });
        let edges: Vec<_> = edges.collect();
        for plane in planes {
            let layer = plane.part.layer;
            let pullback = pullback(self.board, layer);
            for is_cutout in [false, true] {
                let wanted = self.edge_clearance(&plane.subject, is_cutout);
                // It keeps its own distance everywhere.
                let Some(wanted) = wanted.filter(|w| pullback < w - SLACK) else {
                    continue;
                };
                let edges = edges.iter().filter(|(cutout, _)| *cutout == is_cutout);
                let near = edges.filter_map(|(_, edge)| plane.nearest(edge, wanted));
                let Some((distance, from, to)) = near.min_by(|a, b| a.0.total_cmp(&b.0)) else {
                    continue;
                };
                let distance = exact(distance, pullback);
                if distance >= wanted - SLACK {
                    continue;
                }
                // In the words of the check for other copper.
                let (edge, what) = match is_cutout {
                    true => ("Cutout Edge", "Board Cutout"),
                    false => ("Outline Edge", "Board Edge"),
                };
                let text = format!(
                    "Board Outline Clearance({edge}): ({} < {}) Between {what} And {}",
                    mil(distance),
                    mil(wanted),
                    plane.name
                );
                let mark = Mark {
                    from,
                    to,
                    layer,
                    limit: Some((wanted, false)),
                };
                self.add(EDGE, text, Vec::new(), Some(mark));
            }
        }
    }
}
