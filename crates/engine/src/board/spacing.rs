//! Checks that components have room next to each other.

use std::collections::BTreeMap;

use super::drc::{Check, SLACK, mil};
use super::{Item, arc_line, place};
use crate::check::Mark;
use crate::copper::{At, Copper, Index, Outline, inside};
use crate::layers;

const KIND: &str = "ComponentClearance";

/// Part of a component: what it covers of the board, and from which to which height.
struct Prism {
    component: u32,
    is_top: bool,
    outline: Outline,
    height: [f64; 2],
    /// Whether it only stands for a model that can have any shape inside.
    is_model: bool,
}

impl Prism {
    /// Whether something is above, below or in a model, which can have room for it there. Much larger models, such as
    /// connectors, can also have some at their rim: Altium looks at their real shape, and here only its outline
    /// is known.
    fn may_hold(&self, other: &Self) -> bool {
        const MUCH: f64 = 10.0;
        let size = |o: &Outline| {
            let [left, bottom, right, top] = o.bounds();
            (right - left) * (top - bottom)
        };
        let is_in = |p: &At| inside(&self.outline.points, *p);
        let mut points = other.outline.points.iter();
        let is_small = size(&other.outline) * MUCH < size(&self.outline);
        self.is_model
            && if is_small {
                points.any(is_in)
            } else {
                points.all(is_in)
            }
    }
}

impl Check<'_> {
    pub fn component_clearance(&mut self, pieces: &[Copper]) {
        let limit = self.largest(KIND, "GAP");
        if !self.is_on(KIND) || limit <= 0.0 {
            return;
        }
        let prisms = self.prisms(pieces);
        let flat = prisms.iter().map(|p| {
            let side = if p.is_top { 1 } else { 2 };
            Copper::new(p.component, None, side, p.outline.clone(), Vec::new())
        });
        let flat: Vec<_> = flat.collect();
        let index = Index::new(&flat);
        // The nearest parts of each pair of components.
        let mut found: BTreeMap<(u32, u32), (f64, f64, usize, usize)> = BTreeMap::new();
        let mut close = Vec::new();
        for (i, one) in flat.iter().enumerate() {
            index.near(one.bounds, limit, &mut close);
            for j in close.iter().map(|j| *j as usize).take_while(|j| *j < i) {
                let other = &flat[j];
                if one.object == other.object {
                    continue;
                }
                let Some(distance) = one.distance(other, limit) else {
                    continue;
                };
                let (a, b) = (other.object, one.object);
                let Some(rule) = self.rule_between(KIND, a, b) else {
                    continue;
                };
                let length = |key: &str| rule.length(key).unwrap_or(0.0);
                let (gap, up) = (length("GAP"), length("VERTICALGAP"));
                // Negative values turn the check off.
                let apart = apart(prisms[i].height, prisms[j].height);
                let (p, q) = (&prisms[i], &prisms[j]);
                let is_unknown = p.may_hold(q) || q.may_hold(p);
                if gap < 0.0 || up < 0.0 || distance >= gap - SLACK || apart >= up || is_unknown {
                    continue;
                }
                let pair = (a.min(b), a.max(b));
                let new = (distance, gap, i, j);
                found
                    .entry(pair)
                    .and_modify(|old| *old = if distance < old.0 { new } else { *old })
                    .or_insert(new);
            }
        }
        for ((a, b), (distance, gap, i, j)) in found {
            let text = match distance <= SLACK {
                true => "Collision".to_owned(),
                false => mil(distance),
            };
            let text = format!(
                "Component Clearance Constraint: ({text} < {}) Between {} And {}",
                mil(gap),
                self.name(a),
                self.name(b)
            );
            let (from, to) = prisms[i].outline.nearest_points(&prisms[j].outline);
            let layer = match prisms[i].is_top {
                true => layers::TOP,
                false => layers::BOTTOM,
            };
            let limit = Some((gap, false));
            let mark = Mark {
                from,
                to,
                layer,
                limit,
            };
            self.add(KIND, text, vec![a, b], Some(mark));
        }
    }

    /// The 3D bodies of all components, or the area around the primitives of those without any.
    fn prisms(&self, pieces: &[Copper]) -> Vec<Prism> {
        let (parts, page) = (&self.board.parts, self.page);
        let mut prisms = Vec::new();
        // What belongs to each component without bodies, turned as if it weren't rotated.
        let mut areas: Vec<Option<[f64; 4]>> = vec![None; self.board.items.len()];
        let mut has_body = vec![false; self.board.items.len()];
        let component = |object: usize| {
            let own = page.objects[object]
                .record
                .and(page.objects[object].owner)?;
            match self.board.items[own as usize] {
                Item::Component(i) => Some((own as usize, &parts.components[i])),
                _ => None,
            }
        };
        let is_top = |c: &altium::pcb::Component| c.layer != layers::BOTTOM;
        for (object, item) in self.board.items.iter().enumerate() {
            let Item::Body(i) = *item else { continue };
            let (Some((own, c)), body) = (component(object), &parts.bodies[i]) else {
                continue;
            };
            if body.outline.len() < 3 {
                continue;
            }
            has_body[own] = true;
            let points = body.outline.iter().map(|p| place(*p)).collect();
            prisms.push(Prism {
                component: own as u32,
                is_top: is_top(c),
                outline: Outline::area(points, Vec::new()),
                height: [body.standoff_height, body.overall_height].map(|h| h.to_mils()),
                is_model: body.model_embed,
            });
        }
        let mut add = |object: usize, points: Vec<At>, radius: f64| {
            let Some((own, c)) = component(object).filter(|(own, _)| !has_body[*own]) else {
                return;
            };
            let area = areas[own].get_or_insert([f64::MAX, f64::MAX, f64::MIN, f64::MIN]);
            for [x, y] in points.into_iter().map(|p| turned(p, -c.rotation)) {
                *area = [
                    area[0].min(x - radius),
                    area[1].min(y - radius),
                    area[2].max(x + radius),
                    area[3].max(y + radius),
                ];
            }
        };
        for piece in pieces {
            let outline = &piece.outline;
            add(
                piece.object as usize,
                outline.points.clone(),
                outline.radius,
            );
        }
        for (object, item) in self.board.items.iter().enumerate() {
            let (points, radius) = match *item {
                Item::Track(i) => {
                    let track = &parts.tracks[i];
                    let ends = vec![place(track.start), place(track.end)];
                    (ends, track.width.to_mils() / 2.0)
                }
                Item::Arc(i) => (
                    arc_line(&parts.arcs[i]),
                    parts.arcs[i].width.to_mils() / 2.0,
                ),
                Item::Region(i) => {
                    let outline = parts.regions[i].outline.iter();
                    (outline.map(|p| place(*p)).collect(), 0.0)
                }
                Item::Fill(i) => {
                    let fill = &parts.fills[i];
                    (vec![place(fill.corner1), place(fill.corner2)], 0.0)
                }
                _ => continue,
            };
            add(object, points, radius);
        }
        for (own, area) in areas.into_iter().enumerate() {
            let (Some([left, bottom, right, top]), Item::Component(i)) =
                (area, &self.board.items[own])
            else {
                continue;
            };
            let c = &parts.components[*i];
            let corners = [[left, bottom], [right, bottom], [right, top], [left, top]];
            prisms.push(Prism {
                component: own as u32,
                is_top: is_top(c),
                outline: Outline::area(corners.map(|p| turned(p, c.rotation)).to_vec(), Vec::new()),
                height: [0.0, c.height.to_mils()],
                is_model: false,
            });
        }
        prisms
    }
}

/// How far apart two ranges are.
fn apart(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[1]).max(b[0] - a[1]).max(0.0)
}

fn turned([x, y]: At, degrees: f64) -> At {
    let (sin, cos) = degrees.to_radians().sin_cos();
    [x * cos - y * sin, x * sin + y * cos]
}
