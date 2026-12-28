//! A board as a solid: its outline with a thickness, and what stands on it. Parts are drawn by the outlines
//! and heights of their 3D bodies. The exact shapes of STEP models aren't read.

use std::collections::HashMap;

use serde::Serialize;

use super::{Board, Item, layers};

/// A flat shape as triangles, with the rings around it. Positions are in mils, x before y.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Flat {
    /// The outline, and then the holes in it.
    pub rings: Vec<Vec<f32>>,
    /// Three points for each triangle.
    pub triangles: Vec<f32>,
}

/// Something that stands on a side of the board.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Body {
    /// Its component, or itself if it belongs to none.
    pub object: u32,
    pub shape: Flat,
    /// How far from the board it begins and ends.
    pub low: f64,
    pub high: f64,
    pub color: [u8; 3],
    pub opacity: f64,
    pub is_bottom: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Solid {
    pub board: Flat,
    pub bodies: Vec<Body>,
}

/// Flatter than this can't be seen, and would flicker.
const THIN: f64 = 0.5;

fn flat(rings: &[Vec<[f32; 2]>]) -> Flat {
    Flat {
        rings: rings
            .iter()
            .map(|r| r.iter().flatten().copied().collect())
            .collect(),
        triangles: scene::triangles(rings)
            .into_iter()
            .flatten()
            .flatten()
            .collect(),
    }
}

pub(super) fn solid(board: &Board) -> Solid {
    let ring = |r: &Vec<[f64; 2]>| r.iter().map(|p| [p[0] as f32, p[1] as f32]).collect();
    let rings: Vec<Vec<[f32; 2]>> = board.edges.iter().map(ring).collect();
    let items = board.items.iter().enumerate();
    let components: HashMap<i32, u32> = items
        .filter_map(|(object, item)| match item {
            Item::Component(i) => Some((*i as i32, object as u32)),
            _ => None,
        })
        .collect();
    let items = board.items.iter().enumerate();
    let bodies = items.filter_map(|(object, item)| {
        let Item::Body(i) = *item else { return None };
        let body = &board.parts.bodies[i];
        let outline: Vec<_> = body.outline.iter().map(|p| super::mils(*p)).collect();
        let (low, high) = (
            body.standoff_height.to_mils(),
            body.overall_height.to_mils(),
        );
        if outline.len() < 3 || high - low < THIN {
            return None;
        }
        let component = usize::try_from(body.component_index).ok();
        let component = component.and_then(|c| board.parts.components.get(c));
        let [r, g, b, _] = body.body_color_3d.to_le_bytes();
        Some(Body {
            object: components
                .get(&body.component_index)
                .copied()
                .unwrap_or(object as u32),
            shape: flat(&[outline]),
            low,
            high,
            color: [r, g, b],
            opacity: if body.body_opacity_3d > 0.0 {
                body.body_opacity_3d.min(1.0)
            } else {
                1.0
            },
            is_bottom: component.is_some_and(|c| c.layer == layers::BOTTOM),
        })
    });
    Solid {
        board: flat(&rings),
        bodies: bodies.collect(),
    }
}
