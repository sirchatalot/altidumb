//! What files say about internal planes, beside the layer stack: the tracks and arcs along the edge
//! that keep copper away from it, and a record for each part that a plane is split into. Altium makes
//! both by itself, and so do we, after anything that they depend on has changed.

use std::collections::BTreeSet;
use std::rc::Rc;

use altium_io::{Params, Record};

use super::contour::{Contour, Corner, Side};
use super::polygon::SPLIT_PLANE;
use super::stack::{BOARD, LayerKind, MULTIPLE, NO_NET, old_number};
use super::{Board, IN_POLYGON, Id, POLYGON, POLYGONS, build};
use crate::edit::{Fault, FieldValue};
use crate::footprint::{Shape, kind};
use crate::library::Outcomes;
use crate::{ItemKind, NewItem, PlanePart};

type At = [f64; 2];

/// The number in place of a polygon's that says an object belongs to the edge of a plane.
pub(crate) const EDGE: u16 = 0xFFFE;

/// Rounding in files, in mils.
const SLACK: f64 = 0.01;

/// What the board's own record says about planes, and where its border is.
#[derive(Debug)]
pub(crate) struct EdgeState {
    /// Their layers and pullbacks.
    planes: Vec<(i32, f64)>,
    nets: Vec<String>,
    border: String,
    record: Record,
}

impl EdgeState {
    /// Whether the lines along the edges of planes are the same.
    pub fn has_edges_of(&self, other: &Self) -> bool {
        self.planes == other.planes && self.border == other.border
    }
}

/// Everything that the records about planes depend on.
#[derive(Debug)]
pub(crate) struct PlaneState {
    edges: Rc<EdgeState>,
    /// Tracks and arcs on planes, as they are in the file.
    lines: [Vec<Vec<u8>>; 2],
    /// The nets of the parts that planes are split into.
    nets: Vec<String>,
}

impl PartialEq for PlaneState {
    fn eq(&self, other: &Self) -> bool {
        self.edges.has_edges_of(&other.edges)
            && self.edges.nets == other.edges.nets
            && self.lines == other.lines
            && self.nets == other.nets
    }
}

/// Something along the edge, as what it takes to find or make it.
#[derive(Debug, Clone, PartialEq)]
struct Piece {
    kind: u8,
    /// The ends of a track, or the center of an arc and its two ends.
    points: Vec<At>,
    width: f64,
}

impl Piece {
    fn of(side: &Side, width: f64) -> Self {
        match *side {
            Side::Line(from, to) => Self {
                kind: kind::TRACK,
                points: vec![from, to],
                width,
            },
            Side::Arc { center, from, to } => Self {
                kind: kind::ARC,
                points: vec![center, from, to],
                width,
            },
        }
    }

    fn read(shape: &Shape) -> Self {
        let mils = |at: usize| f64::from(shape.int(at)) / 10_000.0;
        let first = [mils(13), mils(17)];
        if shape.kind() == kind::TRACK {
            return Self {
                kind: kind::TRACK,
                points: vec![first, [mils(21), mils(25)]],
                width: mils(29),
            };
        }
        let radius = mils(21);
        let point = |at: usize| {
            let (sin, cos) = shape.double(at).to_radians().sin_cos();
            [first[0] + radius * cos, first[1] + radius * sin]
        };
        Self {
            kind: kind::ARC,
            points: vec![first, point(25), point(33)],
            width: mils(41),
        }
    }

    fn is_like(&self, other: &Self) -> bool {
        let near = |a: &At, b: &At| (a[0] - b[0]).hypot(a[1] - b[1]) < SLACK;
        let same = |a: &[At], b: &[At]| a.iter().zip(b).all(|(a, b)| near(a, b));
        let turned: Vec<At> = other.points.iter().rev().copied().collect();
        let is_line = self.kind == kind::TRACK;
        self.kind == other.kind
            && (self.width - other.width).abs() < SLACK
            && (same(&self.points, &other.points) || is_line && same(&self.points, &turned))
    }

    /// Whether it is so short that Altium's can be left alone, and ours needn't be there.
    fn is_dot(&self) -> bool {
        let [.., a, b] = self.points[..] else {
            return true;
        };
        self.kind == kind::TRACK && (a[0] - b[0]).hypot(a[1] - b[1]) < 0.1
    }

    fn item(&self, layer: i32) -> NewItem {
        let (item, points) = match self.kind {
            kind::TRACK => (ItemKind::Track, self.points.clone()),
            // The second point only says how large it is.
            _ => {
                let [center, from, to] = [self.points[0], self.points[1], self.points[2]];
                (ItemKind::Arc, vec![center, from, from, to])
            }
        };
        NewItem {
            kind: item,
            points,
            motions: Vec::new(),
            fields: vec![
                ("Layer".to_owned(), FieldValue::Choice(layer)),
                ("Width".to_owned(), FieldValue::Length(self.width)),
            ],
        }
    }
}

/// Whether a record is on an internal plane.
fn is_on_plane(record: &Record) -> bool {
    let layer = record.blocks.first().and_then(|b| b.data.first());
    layer.is_some_and(|l| (39..=54).contains(l))
}

impl Board<'_> {
    /// The internal planes of the stack: their layers and how far they end from the edge.
    fn planes(&mut self) -> Outcomes<Vec<(i32, f64)>> {
        Ok(self.edge_state()?.planes.clone())
    }

    /// Everything that the records about planes depend on. `None` if there are no planes.
    pub fn plane_state(&mut self) -> Outcomes<Option<PlaneState>> {
        let edges = self.edge_state()?;
        if edges.planes.is_empty() {
            return Ok(None);
        }
        let mut lines = [Vec::new(), Vec::new()];
        for (storage, lines) in ["Tracks6", "Arcs6"].into_iter().zip(&mut lines) {
            let items = self.list(storage)?.items.iter();
            let own = items.filter(|r| is_on_plane(r));
            lines.extend(own.map(|r| r.blocks[0].data.clone()));
        }
        let polygons = self.polygons()?;
        let parts = polygons.iter().filter(|f| !Self::is_pour(f));
        let nets = parts.map(|f| f.get("NET").unwrap_or_default()).collect();
        Ok(Some(PlaneState { edges, lines, nets }))
    }

    /// What the lines along the edges of planes are made from: the planes with their pullback, and the
    /// border.
    pub fn edge_state(&mut self) -> Outcomes<Rc<EdgeState>> {
        let record = self.list(BOARD)?.items.first();
        let record = record.ok_or(Fault::Missing)?.clone();
        if let Some(known) = self.edges.as_ref().filter(|e| e.record == record) {
            return Ok(Rc::clone(known));
        }
        // Boards that have no stack we can read have no planes we know of.
        let stack = self.stack().unwrap_or_default();
        let planes = stack.iter().filter(|l| l.kind == LayerKind::Plane);
        let planes = planes.filter_map(|l| Some((old_number(l.id?)?, l.pullback.unwrap_or(20.0))));
        let planes: Vec<_> = planes.collect();
        let fields = self.fields(BOARD, 0)?;
        let nets = planes
            .iter()
            .map(|(layer, _)| fields.get(&net_field(*layer)));
        let state = Rc::new(EdgeState {
            nets: nets.map(Option::unwrap_or_default).collect(),
            border: format!("{:?}", Contour::read(&fields).corners),
            planes,
            record,
        });
        self.edges = Some(Rc::clone(&state));
        Ok(state)
    }

    /// Makes the records about planes fit the parts that there are now. Returns the objects and
    /// polygons that are gone. The lines along the edges are only made again if `has_other_edges`, because
    /// Altium also has some around cutouts, which we don't make.
    pub fn sync_planes(&mut self, parts: &[PlanePart], has_other_edges: bool) -> Outcomes<Vec<Id>> {
        let mut gone = match has_other_edges {
            true => self.sync_edges()?,
            false => Vec::new(),
        };
        let mut stale: BTreeSet<usize> = BTreeSet::new();
        for (at, fields) in self.polygons()?.iter().enumerate() {
            if !Self::is_pour(fields) && !parts.iter().any(|p| p.polygon == Some(at)) {
                stale.insert(at);
            }
        }
        for part in parts {
            let net = match &part.net {
                Some(name) => self.net_named(name)?,
                None => None,
            };
            match part.polygon {
                Some(at) => self.change_part(at, part, net)?,
                None => self.add_part(part, net)?,
            }
        }
        for (layer, _) in self.planes()? {
            let own: BTreeSet<_> = parts
                .iter()
                .filter(|p| p.layer == layer)
                .map(|p| &p.net)
                .collect();
            let net = match own.len() {
                0 => continue,
                1 => own.first().and_then(|n| n.as_deref()).unwrap_or(NO_NET),
                _ => MULTIPLE,
            };
            self.set_plane(layer - 38, Some(net))?;
        }
        let stale: Vec<_> = stale.into_iter().map(|at| Id(POLYGON, at)).collect();
        self.remove(&stale)?;
        gone.extend(stale);
        Ok(gone)
    }

    /// The tracks and arcs along the edge of planes.
    pub fn plane_edges(&mut self) -> Outcomes<Vec<Id>> {
        let mut found = Vec::new();
        for (kind, storage) in [(kind::TRACK, "Tracks6"), (kind::ARC, "Arcs6")] {
            let records = self.list(storage)?.items.iter().enumerate();
            let is_edge = |r: &Record| {
                let link = r
                    .blocks
                    .first()
                    .and_then(|b| b.data.get(IN_POLYGON..IN_POLYGON + 2));
                link == Some(&EDGE.to_le_bytes()[..])
            };
            let own = records.filter(|(_, r)| is_on_plane(r) && is_edge(r));
            found.extend(own.map(|(at, _)| Id(kind, at)));
        }
        Ok(found)
    }

    /// Makes the tracks and arcs along the edge what they should be.
    fn sync_edges(&mut self) -> Outcomes<Vec<Id>> {
        let sides = Contour::read(&self.fields(BOARD, 0)?).sides();
        let planes = self.planes()?;
        let (mut gone, mut new) = (Vec::new(), Vec::new());
        let mut own = Vec::new();
        for (kind, storage) in [(kind::TRACK, "Tracks6"), (kind::ARC, "Arcs6")] {
            for (at, record) in self.list(storage)?.items.iter().enumerate() {
                let shape = Shape(record.clone());
                if is_on_plane(record) && shape.main().get(5..7) == Some(&EDGE.to_le_bytes()) {
                    let layer = i32::from(shape.main()[0]);
                    own.push((layer, Id(kind, at), Piece::read(&shape)));
                }
            }
        }
        for &(layer, pullback) in &planes {
            // It is as wide on the outside of the edge, where there is nothing.
            let wanted = sides.iter().map(|s| Piece::of(s, 2.0 * pullback));
            let wanted: Vec<_> = wanted.filter(|p| !p.is_dot()).collect();
            let old: Vec<_> = own
                .iter()
                .filter(|o| o.0 == layer && !o.2.is_dot())
                .collect();
            let is_there = |w: &Piece| old.iter().any(|o| o.2.is_like(w));
            if old.len() == wanted.len() && wanted.iter().all(is_there) {
                continue;
            }
            gone.extend(own.iter().filter(|o| o.0 == layer).map(|o| o.1));
            new.extend(wanted.iter().map(|w| w.item(layer)));
        }
        // Those of planes that aren't there any more.
        let is_left = |o: &&(i32, Id, Piece)| !planes.iter().any(|p| p.0 == o.0);
        gone.extend(own.iter().filter(is_left).map(|o| o.1));
        let mut things = Vec::new();
        for item in &new {
            let mut thing = build(item)?;
            thing.set_links(None, None, None);
            thing.shape.put(IN_POLYGON, &EDGE.to_le_bytes());
            things.push(thing);
        }
        self.remove(&gone)?;
        self.add(things)?;
        Ok(gone)
    }

    fn change_part(&mut self, at: usize, part: &PlanePart, net: Option<usize>) -> Outcomes<()> {
        self.change_fields(POLYGONS, at, |fields| {
            if !is_alike(&Contour::read(fields), &part.outline) {
                outline_of(part).write(fields);
            }
            set_net(fields, net);
        })
    }

    fn add_part(&mut self, part: &PlanePart, net: Option<usize>) -> Outcomes<()> {
        let keepout = if self.is_newer()? {
            "KEEPOUT=FALSE|"
        } else {
            ""
        };
        let list = self.list(POLYGONS)?;
        let first = list.items.first().and_then(|r| r.blocks.first());
        let bar = first.is_none_or(|b| b.data.starts_with(b"|"));
        let text = format!(
            "{}SELECTION=FALSE|LAYER=PLANE{}|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|\
             {keepout}UNIONINDEX=0|PRIMITIVELOCK=TRUE|POLYGONTYPE={SPLIT_PLANE}\0",
            if bar { "|" } else { "" },
            part.layer - 38
        );
        let mut fields = Params::parse(text.as_bytes());
        outline_of(part).write(&mut fields);
        set_net(&mut fields, net);
        let list = self.list(POLYGONS)?;
        let at = list.items.len();
        list.items.push(Record::from_params(&fields));
        self.add_guid(POLYGON, at);
        Ok(())
    }

    /// Connects a part of an internal plane to a net.
    pub fn set_plane_net(&mut self, part: &PlanePart, net: Option<&str>) -> Outcomes<()> {
        let index = match net {
            Some(name) => {
                let unknown = || Fault::Field("Net".to_owned());
                Some(self.net_named(name)?.ok_or_else(unknown)?)
            }
            None => None,
        };
        if !part.is_split {
            self.set_plane(part.layer - 38, net)?;
        }
        match part.polygon {
            Some(at) => self.change_fields(POLYGONS, at, |fields| set_net(fields, index)),
            None if part.is_split => self.add_part(part, index),
            None => Ok(()),
        }
    }
}

pub(super) fn net_field(layer: i32) -> String {
    format!("PLANE{}NETNAME", layer - 38)
}

fn set_net(fields: &mut Params, net: Option<usize>) {
    match net {
        Some(net) => fields.set("NET", &net.to_string()),
        None => {
            fields.remove("NET");
        }
    }
}

fn outline_of(part: &PlanePart) -> Contour {
    let corners = part.outline.iter().map(|at| Corner {
        at: *at,
        sweep: 0.0,
    });
    Contour {
        corners: corners.collect(),
    }
}

/// Whether a stored outline is close enough to stay. Altium's curves have other corners than ours.
fn is_alike(stored: &Contour, outline: &[At]) -> bool {
    let stored: Vec<At> = stored.corners.iter().map(|c| c.at).collect();
    let bounds = |ring: &[At]| {
        ring.iter()
            .fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| {
                [
                    b[0].min(p[0]),
                    b[1].min(p[1]),
                    b[2].max(p[0]),
                    b[3].max(p[1]),
                ]
            })
    };
    let area = |ring: &[At]| {
        let next = ring.iter().cycle().skip(1);
        let sum: f64 = ring
            .iter()
            .zip(next)
            .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
            .sum();
        (sum / 2.0).abs()
    };
    let (a, b) = (bounds(&stored), bounds(outline));
    let near = a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.6);
    near && (area(&stored) - area(outline)).abs() < 0.001 * area(outline)
}
