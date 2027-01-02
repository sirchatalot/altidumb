//! A board as a solid: its outline with a thickness, and what stands on it. Parts are drawn by the outlines
//! and heights of their 3D bodies, or by their models, which [`crate::step`] reads.

use std::collections::HashMap;
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use altium::pcb::{ComponentBody, Model3d, model3d};
use altium::sch::binary::{LARGEST_UNPACKED, unpack};
use flate2::Compression;
use flate2::write::ZlibEncoder;
use i_overlay::core::overlay_rule::OverlayRule;
use serde::Serialize;

use super::pour;
use super::{Board, Item, layers};
use crate::footprint::model;
use crate::pcb::StackLayer;
use crate::step::{self, Frame, Model};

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
    pub model: Option<Placed>,
}

/// Where the model of a body is.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Placed {
    /// Its id, for [`Page::models`](crate::Page::models).
    pub id: String,
    /// Where the model's X, Y and Z point, and then where its middle is. Heights are from the side of the
    /// board that the body is on, and go down on the bottom side.
    pub frame: [[f64; 3]; 4],
}

/// The 3D models in a file by their ids, compressed as they are there. They are read when they are shown.
#[derive(Clone, Default)]
pub(crate) struct Models(Arc<HashMap<String, Vec<u8>>>);

impl Models {
    /// From the `Models` storage of a board or library, given what is in its streams.
    pub fn from_streams<'a>(
        stream: impl Fn(&str) -> Option<&'a Vec<u8>>,
        is_wanted: impl Fn(&str) -> bool,
    ) -> Self {
        let ids = stream("Models/Data").map(|data| model3d::model_ids(data));
        let ids = ids.unwrap_or_default().into_iter().enumerate();
        let models = ids
            .filter(|(_, id)| is_wanted(id))
            .filter_map(|(place, id)| {
                let data = stream(&format!("Models/{place}"))?;
                Some((id, data.clone()))
            });
        Self(Arc::new(models.collect()))
    }

    /// Those that are in memory already.
    pub fn from_library(models: &[Model3d]) -> Self {
        let packed = |text: &str| {
            let mut packed = ZlibEncoder::new(Vec::new(), Compression::fast());
            packed.write_all(text.as_bytes()).ok()?;
            packed.finish().ok()
        };
        let models = models.iter();
        let models = models.filter_map(|m| Some((m.id.to_uppercase(), packed(&m.step_data)?)));
        Self(Arc::new(models.collect()))
    }

    /// The STEP files themselves, each once.
    pub fn texts(&self, ids: &[String]) -> Vec<(String, Vec<u8>)> {
        let ids: std::collections::BTreeSet<&String> = ids.iter().collect();
        // All of them are in the memory at once.
        let mut left = 2 * LARGEST_UNPACKED;
        let texts = ids.into_iter().filter_map(|id| {
            let packed = self.0.get(&id.to_uppercase())?;
            let text = unpack(packed, left.min(LARGEST_UNPACKED)).ok()?;
            left -= text.len() as u64;
            Some((id.clone(), text))
        });
        texts.collect()
    }

    pub fn read(&self, ids: &[String]) -> Vec<(String, Model)> {
        let own = ids
            .iter()
            .filter_map(|id| Some((id, self.0.get(&id.to_uppercase())?)));
        let own: Vec<_> = own.collect();
        // Some take longer than all others together, so each thread takes the next one.
        let next = AtomicUsize::new(0);
        let triangles = AtomicUsize::new(0);
        let found = Mutex::new(Vec::new());
        std::thread::scope(|scope| {
            for _ in 0..4.min(own.len()) {
                scope.spawn(|| {
                    while let Some((id, packed)) = own.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let text = unpack(packed, LARGEST_UNPACKED / 2).ok();
                        let model = text.and_then(|text| step::read(&text));
                        // All of them are in the memory at once.
                        let more = model.iter().flat_map(|m| &m.patches);
                        let more = more.map(|p| p.points.len() / 3).sum();
                        if triangles.fetch_add(more, Ordering::Relaxed) > MOST_TRIANGLES {
                            continue;
                        }
                        if let (Some(model), Ok(mut found)) = (model, found.lock()) {
                            found.push((id.to_string(), model));
                        }
                    }
                });
            }
        });
        found.into_inner().unwrap_or_default()
    }
}

/// Of all models of a board together. Each needs about 70 bytes, here and in the window.
const MOST_TRIANGLES: usize = 20_000_000;

/// Bodies of this type have a STEP model. Others are an outline with a height, or a simple shape.
pub(super) const WITH_MODEL: i32 = 1;

/// Where a model goes: it is turned around X, Y and then Z, and raised. On the bottom side it is turned
/// over around X. Then it is turned with its part, and moved to its place. Proven by the outlines and
/// heights that Altium stored for hundreds of them.
fn placed(body: &ComponentBody, is_bottom: bool) -> Option<Placed> {
    let id = body
        .model_id
        .as_ref()
        .filter(|_| body.model_type == WITH_MODEL)?;
    let around = [
        body.model_3d_rot_x,
        body.model_3d_rot_y,
        body.model_3d_rot_z,
    ];
    let over = |[x, y, z]: [f64; 3]| if is_bottom { [x, -y, -z] } else { [x, y, z] };
    let whole = |p: [f64; 3]| {
        let p = model::turned(p, around);
        model::turn(2, body.model_2d_rotation, over(p))
    };
    let Frame { x, y, z, .. } = Frame::HOME;
    let [across, up] = [body.model_2d_location.x, body.model_2d_location.y].map(|c| c.to_mils());
    let [_, _, raised] = over([0.0, 0.0, body.model_3d_dz.to_mils()]);
    Some(Placed {
        id: id.to_uppercase(),
        frame: [whole(x), whole(y), whole(z), [across, up, raised]],
    })
}

/// What was drilled or milled for a pad or a via.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Hole {
    pub object: u32,
    pub at: [f32; 2],
    /// Its length and width, and how far it is turned, in radians.
    pub size: [f32; 2],
    pub angle: f32,
    /// The radius of its corners.
    pub corner: f32,
    pub plated: bool,
    /// The copper layers it is between, if it doesn't go through the board.
    #[serde(skip)]
    pub between: Option<[i32; 2]>,
    /// How far below the top side it begins and ends, in mils. Without an end it goes through.
    pub from: f64,
    pub to: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Solid {
    pub board: Flat,
    pub bodies: Vec<Body>,
    pub holes: Vec<Hole>,
}

/// What boards usually have, for those that don't say, in mils.
const USUAL_THICKNESS: f64 = 62.0;

impl Solid {
    /// Gives holes that don't go through their depths, and says how thick the board is, in mils.
    pub fn stacked(mut self, stack: &[StackLayer]) -> (Self, f64) {
        let mut depth = 0.0;
        // Where each copper layer begins and ends.
        let mut copper: HashMap<i32, [f64; 2]> = HashMap::new();
        for layer in stack {
            let from = depth;
            depth += layer.thickness.unwrap_or(0.0);
            let number = layer.id.and_then(|id| layers::from_v7(id.into()));
            if let Some(number) = number.filter(|_| layer.kind.is_copper()) {
                copper.insert(number, [from, depth]);
            }
        }
        if depth <= 1.0 {
            return (self, USUAL_THICKNESS);
        }
        for hole in &mut self.holes {
            let ends = hole.between.map(|ends| ends.map(|l| copper.get(&l)));
            let Some([Some(&a), Some(&b)]) = ends else {
                continue;
            };
            let (first, last) = if a[0] <= b[0] { (a, b) } else { (b, a) };
            // Solder mask and the like are over the outer copper, but holes are open there.
            let is_outer = |layer| hole.between.is_some_and(|ends| ends.contains(&layer));
            hole.from = if is_outer(layers::TOP) { 0.0 } else { first[0] };
            hole.to = (!is_outer(layers::BOTTOM)).then_some(last[1]);
        }
        (self, depth)
    }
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

/// The border of a board and its cutouts. Those that overlap become one, because where two of them are
/// would count as board again.
fn without_overlaps(edges: &[Vec<[f64; 2]>]) -> Vec<Vec<[f64; 2]>> {
    let Some((outline, holes @ [_, _, ..])) = edges.split_first() else {
        return edges.to_vec();
    };
    let one_way = |ring: &Vec<[f64; 2]>| {
        let next = ring.iter().cycle().skip(1);
        let twice = ring
            .iter()
            .zip(next)
            .map(|(a, b)| a[0] * b[1] - b[0] * a[1]);
        let mut ring = ring.clone();
        if twice.sum::<f64>() < 0.0 {
            ring.reverse();
        }
        ring
    };
    let holes: Vec<_> = holes.iter().map(one_way).collect();
    let whole = [vec![one_way(outline)]];
    let left = pour::combined(&whole, &pour::merged(&holes), OverlayRule::Difference);
    left.into_iter().flatten().collect()
}

pub(super) fn solid(board: &Board) -> Solid {
    let ring = |r: &Vec<[f64; 2]>| r.iter().map(|p| [p[0] as f32, p[1] as f32]).collect();
    let rings: Vec<Vec<[f32; 2]>> = without_overlaps(&board.edges).iter().map(ring).collect();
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
        let is_bottom = component.is_some_and(|c| c.layer == layers::BOTTOM);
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
            is_bottom,
            model: placed(body, is_bottom),
        })
    });
    Solid {
        board: flat(&rings),
        bodies: bodies.collect(),
        holes: holes(board),
    }
}

fn holes(board: &Board) -> Vec<Hole> {
    let through = [layers::TOP, layers::BOTTOM];
    let items = (0u32..).zip(&board.items);
    let holes = items.filter_map(|(object, item)| match *item {
        Item::Pad(i) => {
            let pad = &board.parts.pads[i];
            let (size, angle, corner) = super::hole_of(pad)?;
            Some(Hole {
                object,
                at: super::mils(pad.location),
                size,
                angle,
                corner,
                plated: pad.is_plated,
                between: None,
                from: 0.0,
                to: None,
            })
        }
        Item::Via(i) => {
            let via = &board.parts.vias[i];
            let size = via.hole_size.to_mils() as f32;
            let ends = [via.start_layer, via.end_layer];
            (size > 0.0).then(|| Hole {
                object,
                at: super::mils(via.location),
                size: [size; 2],
                angle: 0.0,
                corner: size / 2.0,
                plated: true,
                between: (ends != through).then_some(ends),
                from: 0.0,
                to: None,
            })
        }
        _ => None,
    });
    holes.collect()
}
