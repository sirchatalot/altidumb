//! File, Export, STEP: a board with its parts, for mechanical design.

use std::collections::BTreeMap;

use i_overlay::core::overlay_rule::OverlayRule;
use serde::{Deserialize, Serialize};

use super::pour;
use super::solid::{Body, Hole};
use crate::pcb::StackLayer;
use crate::step::write::{Prism, Standing, write};
use crate::{Page, copper};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StepOptions {
    /// Without parts it is only the board.
    pub parts: bool,
    /// Holes that are smaller than this are left out, in mils. Vias would make the file many times larger.
    pub smallest_hole: f64,
}

impl Default for StepOptions {
    fn default() -> Self {
        Self {
            parts: true,
            smallest_hole: 0.6 / 0.0254,
        }
    }
}

const BOARD: [u8; 3] = [26, 97, 46];

type Point = [f64; 2];
/// A round hole: its middle and its radius.
type Drill = (Point, f64);

fn points(ring: &[f32]) -> Vec<Point> {
    let points = ring.as_chunks::<2>().0.iter();
    points.map(|p| p.map(f64::from)).collect()
}

/// The outline of a hole of any shape.
fn outline(hole: &Hole) -> Vec<Point> {
    const AROUND: usize = 12;
    let [w, h] = hole.size.map(|v| f64::from(v) / 2.0);
    let corner = f64::from(hole.corner).min(w).min(h);
    let (sin, cos) = f64::from(hole.angle).sin_cos();
    let mut points = Vec::new();
    for (quarter, [x, y]) in [[1.0, 1.0], [-1.0, 1.0], [-1.0, -1.0], [1.0, -1.0]]
        .into_iter()
        .enumerate()
    {
        let middle = [x * (w - corner), y * (h - corner)];
        let steps = if corner > 0.0 { AROUND } else { 0 };
        for step in 0..=steps {
            let part = if steps == 0 {
                0.0
            } else {
                step as f64 / steps as f64
            };
            let angle = (quarter as f64 + part) * std::f64::consts::FRAC_PI_2;
            let own = [
                middle[0] + corner * angle.cos(),
                middle[1] + corner * angle.sin(),
            ];
            points.push([
                f64::from(hole.at[0]) + own[0] * cos - own[1] * sin,
                f64::from(hole.at[1]) + own[0] * sin + own[1] * cos,
            ]);
        }
    }
    points
}

/// The distance from a point to the nearest side of some rings.
fn to_rings(at: Point, rings: &[Vec<Point>]) -> f64 {
    let sides = rings
        .iter()
        .flat_map(|r| r.iter().zip(r.iter().cycle().skip(1)));
    let away = sides.map(|(a, b)| copper::gap(at, copper::nearest((*a, *b), at)));
    away.fold(f64::MAX, f64::min)
}

/// Splits holes into round ones that touch nothing, and the rings that are left of the board after all others.
fn cut(rings: Vec<Vec<Point>>, holes: &[&Hole]) -> (Vec<pour::Area>, Vec<Drill>) {
    const ROOM: f64 = 0.5;
    let place = |h: &Hole| h.at.map(f64::from);
    let reach = |h: &Hole| f64::from(h.size[0].max(h.size[1])) / 2.0;
    let is_free = |i: usize| {
        let hole = holes[i];
        let is_round = (hole.size[0] - hole.size[1]).abs() < 0.01
            && (hole.corner * 2.0 - hole.size[0]).abs() < 0.02;
        let (at, own) = (place(hole), reach(hole));
        is_round
            && copper::inside(&rings[0], at)
            && to_rings(at, &rings) > own + ROOM
            && (0..holes.len())
                .all(|j| j == i || copper::gap(at, place(holes[j])) > own + reach(holes[j]) + ROOM)
    };
    let (round, others): (Vec<_>, Vec<_>) = (0..holes.len()).partition(|&i| is_free(i));
    let drills = round
        .iter()
        .map(|&i| (place(holes[i]), reach(holes[i])))
        .collect();
    if others.is_empty() {
        return (vec![rings], drills);
    }
    // Areas have their outlines counterclockwise, and their holes the other way.
    let mut rings = rings;
    for (i, ring) in rings.iter_mut().enumerate() {
        let next = ring.iter().cycle().skip(1);
        let twice: f64 = ring
            .iter()
            .zip(next)
            .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
            .sum();
        if (twice > 0.0) != (i == 0) {
            ring.reverse();
        }
    }
    let away: Vec<_> = others.iter().map(|&i| outline(holes[i])).collect();
    let left = pour::combined(&[rings], &pour::merged(&away), OverlayRule::Difference);
    (left, drills)
}

/// Where a body stands: the bottom of the board is at 0.
fn prism(body: &Body, name: &str, thickness: f64) -> Prism {
    let [low, high] = match body.is_bottom {
        true => [-body.high, -body.low],
        false => [thickness + body.low, thickness + body.high],
    };
    Prism {
        name: name.to_owned(),
        color: body.color,
        low,
        high,
        rings: body.shape.rings.iter().map(|r| points(r)).collect(),
        drills: Vec::new(),
    }
}

/// Writes a board as a STEP file, and says what isn't in it as it should be.
pub fn export_step(page: &Page, stack: &[StackLayer], how: &StepOptions) -> (Vec<u8>, Vec<String>) {
    let (solid, thickness) = page.solid().stacked(stack);
    let mut warnings = Vec::new();
    let rings: Vec<Vec<Point>> = solid.board.rings.iter().map(|r| points(r)).collect();
    let mut prisms = Vec::new();
    if rings.is_empty() {
        warnings.push("The board has no shape, so only its parts are in the file".to_owned());
    } else {
        // Holes that end inside the board can't be seen in a shape with one height.
        let is_wanted = |h: &&Hole| {
            let is_through = h.from == 0.0 && h.to.is_none();
            is_through && f64::from(h.size[0].min(h.size[1])) >= how.smallest_hole
        };
        let holes: Vec<&Hole> = solid.holes.iter().filter(is_wanted).collect();
        let (areas, drills) = cut(rings, &holes);
        for (number, rings) in areas.into_iter().enumerate() {
            let is_mine = |(at, _): &&Drill| {
                let inside = |r: &Vec<Point>| copper::inside(r, *at);
                rings.first().is_some_and(inside) && !rings[1..].iter().any(inside)
            };
            prisms.push(Prism {
                name: if number == 0 {
                    "Board".into()
                } else {
                    format!("Board {}", number + 1)
                },
                color: BOARD,
                low: 0.0,
                high: thickness,
                drills: drills.iter().filter(is_mine).copied().collect(),
                rings,
            });
        }
    }
    let bodies = if how.parts { &solid.bodies[..] } else { &[] };
    let name_of = |body: &Body| {
        let object = page.object(body.object);
        object
            .map(|o| o.name.clone())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "3D Body".into())
    };
    let ids: Vec<String> = bodies
        .iter()
        .filter_map(|b| Some(b.model.as_ref()?.id.clone()))
        .collect();
    let texts = page.model_texts(&ids);
    let numbers: BTreeMap<&str, usize> = texts
        .iter()
        .enumerate()
        .map(|(i, (id, _))| (id.as_str(), i))
        .collect();
    let mut parts = Vec::new();
    // The body that stands for each part if its model can't be used.
    let mut plain = Vec::new();
    for body in bodies {
        let name = name_of(body);
        let number = body.model.as_ref().and_then(|m| numbers.get(m.id.as_str()));
        let (Some(model), Some(&number)) = (&body.model, number) else {
            prisms.push(prism(body, &name, thickness));
            continue;
        };
        let mut frame = model.frame;
        frame[3][2] += if body.is_bottom { 0.0 } else { thickness };
        plain.push((number, prism(body, &name, thickness)));
        parts.push(Standing {
            name,
            model: number,
            frame,
        });
    }
    let models: Vec<Vec<u8>> = texts.into_iter().map(|(_, text)| text).collect();
    let name = page.name.trim_end_matches(".PcbDoc");
    let (file, missing) = write(name, &prisms, &models, &parts);
    if missing.is_empty() {
        return (file, warnings);
    }
    // Once more, with outlines instead of those.
    let instead = plain
        .into_iter()
        .filter(|(number, _)| missing.contains(number));
    let before = prisms.len();
    prisms.extend(instead.map(|(_, prism)| prism));
    warnings.push(format!(
        "{} parts are only outlines with a height, because their models can't be read",
        prisms.len() - before
    ));
    let (file, _) = write(name, &prisms, &models, &parts);
    (file, warnings)
}
