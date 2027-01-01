//! What is on a board as plain geometry: copper, keepouts, and edges.

use super::*;

/// The copper of a board, for finding out what is connected.
pub(super) fn copper_of(
    parts: &Parts,
    items: &[Item],
    objects: &[Object],
    info: &BoardLayers,
) -> Vec<Copper> {
    // Boards inside a panel are finished, and their nets are their own.
    let mut pieces = all_copper(parts, items, objects);
    pieces.retain(|p| objects[p.object as usize].record.is_some());
    // Separate the real signal layers before grouping touching copper. Splitting
    // every bit of a Multi-Layer pad would invent missing routes on unused layers.
    let separate = |p: &Copper| {
        let Item::Pad(i) = items[p.object as usize] else {
            return false;
        };
        let pad = &parts.pads[i];
        p.net.is_some()
            && pad.layer == layers::MULTI
            && (!pad.is_plated || pad.hole_size.to_raw() <= 0)
    };
    if !pieces.iter().any(separate) {
        return pieces;
    }
    let layers = info.copper();
    let mut result = Vec::with_capacity(pieces.len());
    for piece in pieces {
        if !separate(&piece) {
            result.push(piece);
            continue;
        }
        for &layer in &layers {
            let bit = 1 << (layer - layers::TOP);
            if piece.layers & bit != 0 {
                let mut face = piece.clone();
                face.layers = bit;
                face.joins_layers = false;
                result.push(face);
            }
        }
    }
    result
}

/// The same, with that of boards inside a panel.
pub(super) fn all_copper(parts: &Parts, items: &[Item], objects: &[Object]) -> Vec<Copper> {
    let at = |p: CoordPoint| [p.x.to_mils(), p.y.to_mils()];
    let on = |layer: i32| match layer {
        layers::TOP..=layers::BOTTOM => 1u32 << (layer - layers::TOP),
        _ => 0,
    };
    let mut pieces = Vec::new();
    for (number, (item, object)) in items.iter().zip(objects).enumerate() {
        let is_poured = parts.polygon_of(item).is_some();
        let mut add = |layers: u32, outline: Outline, anchors: Vec<copper::At>| {
            if layers != 0 && !outline.points.is_empty() {
                let number = number as u32;
                // Copper that a pour leaves by itself needs no connection.
                let anchors = if is_poured { Vec::new() } else { anchors };
                pieces.push(Copper::new(number, object.net, layers, outline, anchors));
            }
        };
        match *item {
            Item::Track(i) => {
                let track = &parts.tracks[i];
                let ends = vec![at(track.start), at(track.end)];
                if !track.is_keepout {
                    let outline = Outline::line(ends.clone(), track.width.to_mils());
                    add(
                        on(layers::of_object(track.layer, track.layer_v7)),
                        outline,
                        ends,
                    );
                }
            }
            Item::Arc(i) => {
                let arc = &parts.arcs[i];
                let points = arc_points(
                    mils(arc.center),
                    arc.radius.to_mils(),
                    arc.start_angle,
                    arc.end_angle,
                );
                let points: Vec<_> = points.into_iter().map(|p| p.map(f64::from)).collect();
                let ends = points.first().into_iter().chain(points.last());
                let ends = ends.copied().collect();
                if !arc.is_keepout {
                    let outline = Outline::line(points, arc.width.to_mils());
                    add(
                        on(layers::of_object(arc.layer, arc.layer_v7)),
                        outline,
                        ends,
                    );
                }
            }
            Item::Via(i) => {
                let via = &parts.vias[i];
                let (from, to) = (via.start_layer.max(1), via.end_layer.min(layers::BOTTOM));
                let layers = (from..=to).map(on).fold(0, |a, b| a | b);
                let size = via.diameter.to_mils();
                let center = at(via.location);
                let outline = Outline::rounded(center, [size; 2], 0.0, size / 2.0);
                add(layers, outline, vec![center]);
            }
            Item::Pad(i) => {
                let pad = &parts.pads[i];
                let sides = if pad.layer != layers::MULTI {
                    vec![(on(pad.layer), pad.size_top, pad.shape_top, 0)]
                } else if pad.mode == 0 {
                    vec![(u32::MAX, pad.size_top, pad.shape_top, 0)]
                } else {
                    let (top, bottom) = (on(layers::TOP), on(layers::BOTTOM));
                    vec![
                        (top, pad.size_top, pad.shape_top, 0),
                        (!(top | bottom), pad.size_middle, pad.shape_middle, 1),
                        (bottom, pad.size_bottom, pad.shape_bottom, 31),
                    ]
                };
                for (layers, size, shape, index) in sides {
                    let size = [size.x.to_mils(), size.y.to_mils()];
                    if size[0] <= 0.0 || size[1] <= 0.0 {
                        continue;
                    }
                    let center = at(pad.location);
                    let offset = [
                        pad.offset_x_from_hole_center[index],
                        pad.offset_y_from_hole_center[index],
                    ];
                    let [x, y] = offset.map(|v| Coord::from_raw(v).to_mils());
                    let (sin, cos) = pad.rotation.to_radians().sin_cos();
                    let middle = [center[0] + x * cos - y * sin, center[1] + x * sin + y * cos];
                    let short = size[0].min(size[1]);
                    let corner = match shape {
                        PadShape::Round => short / 2.0,
                        PadShape::RoundedRectangle => {
                            f64::from(pad.corner_radius_percentage.clamp(0, 100)) / 200.0 * short
                        }
                        _ => 0.0,
                    };
                    let cut = match shape {
                        PadShape::Octagonal => short / 4.0,
                        PadShape::ChamferedRectangle => {
                            f64::from(pad.corner_radius_percentage.clamp(0, 100)) / 200.0 * short
                        }
                        _ => 0.0,
                    };
                    let outline = if cut > 0.0 {
                        Outline::cut(middle, size, pad.rotation, cut)
                    } else {
                        Outline::rounded(middle, size, pad.rotation, corner)
                    };
                    add(layers, outline, vec![center]);
                }
            }
            Item::Fill(i) => {
                let fill = &parts.fills[i];
                if !fill.is_keepout {
                    let outline = area_of(fill);
                    let middle = outline.middle();
                    add(on(fill.layer), outline, vec![middle]);
                }
            }
            Item::Region(i) => {
                let region = &parts.regions[i];
                let is_copper = region.kind == RegionKind::Copper && !region.is_board_cutout;
                if is_copper && !region.is_keepout {
                    let ring = |points: &[CoordPoint]| points.iter().map(|p| at(*p)).collect();
                    let outline: Vec<_> = ring(&region.outline);
                    let holes = region.holes.iter().map(|h| ring(h)).collect();
                    // Without anchors, because copper that a pour leaves by itself needs no connection.
                    add(on(region.layer), Outline::area(outline, holes), Vec::new());
                }
            }
            Item::Component(_)
            | Item::Text(_)
            | Item::Body(_)
            | Item::Polygon(_)
            | Item::Room(_)
            | Item::Array(_)
            | Item::Dimension(_) => {}
        }
    }
    pieces
}

pub(super) fn edges(outline: &[Point], parts: &Parts) -> Vec<Vec<[f64; 2]>> {
    let at = |p: &CoordPoint| [p.x.to_mils(), p.y.to_mils()];
    let cutouts = parts.regions.iter().filter(|r| r.is_board_cutout);
    let cutouts = cutouts.map(|r| r.outline.iter().map(at).collect());
    let outline = outline.iter().map(|p| p.map(f64::from)).collect();
    let all = std::iter::once(outline).chain(cutouts);
    all.filter(|ring: &Vec<_>| ring.len() > 2).collect()
}

/// Object hotspots on a board, for attracting the pointer during routing and placement.
pub(super) fn connections(parts: &Parts) -> Vec<crate::document::Connection> {
    let at = |p: CoordPoint| [p.x.to_mils(), p.y.to_mils()];
    let mut out = Vec::new();
    for p in parts.pads.iter() {
        out.push(crate::document::Connection {
            points: vec![at(p.location)],
            line: false,
            layers: (p.layer != layers::MULTI).then_some((p.layer, p.layer)),
            kind: "pads",
        });
    }
    for v in parts.vias.iter() {
        out.push(crate::document::Connection {
            points: vec![at(v.location)],
            line: false,
            layers: Some((
                v.start_layer.min(v.end_layer),
                v.start_layer.max(v.end_layer),
            )),
            kind: "vias",
        });
    }
    for (i, t) in parts.tracks.iter().enumerate() {
        if parts.polygon_of(&Item::Track(i)).is_some() {
            continue;
        }
        out.push(crate::document::Connection {
            points: vec![at(t.start), at(t.end)],
            line: true,
            layers: Some((t.layer, t.layer)),
            kind: "tracks",
        });
    }
    for (i, a) in parts.arcs.iter().enumerate() {
        if parts.polygon_of(&Item::Arc(i)).is_some() {
            continue;
        }
        let center = at(a.center);
        let r = a.radius.to_mils();
        let endpoint = |deg: f64| {
            let (s, c) = deg.to_radians().sin_cos();
            [center[0] + r * c, center[1] + r * s]
        };
        let mut points = vec![center];
        if (a.end_angle - a.start_angle).abs() < 360.0 {
            points.push(endpoint(a.start_angle));
            points.push(endpoint(a.end_angle));
        }
        out.push(crate::document::Connection {
            points,
            line: false,
            layers: Some((a.layer, a.layer)),
            kind: "arcs",
        });
    }
    for (i, r) in parts.regions.iter().enumerate() {
        if parts.polygon_of(&Item::Region(i)).is_some() || r.outline.is_empty() {
            continue;
        }
        out.push(crate::document::Connection {
            points: r.outline.iter().map(|p| at(*p)).collect(),
            line: false,
            layers: Some((r.layer, r.layer)),
            kind: "regions",
        });
    }
    for poly in parts.polygons.iter() {
        if poly.vertices.is_empty() {
            continue;
        }
        out.push(crate::document::Connection {
            points: poly.vertices.iter().map(|v| at(v.point)).collect(),
            line: false,
            layers: Some((poly.layer, poly.layer)),
            kind: "polygons",
        });
    }
    for f in parts.fills.iter() {
        let a = at(f.corner1);
        let b = at(f.corner2);
        let mid = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
        out.push(crate::document::Connection {
            points: vec![a, b, [a[0], b[1]], [b[0], a[1]], mid],
            line: false,
            layers: Some((f.layer, f.layer)),
            kind: "fills",
        });
    }
    for c in parts.components.iter() {
        out.push(crate::document::Connection {
            points: vec![[c.x.to_mils(), c.y.to_mils()]],
            line: false,
            layers: Some((c.layer, c.layer)),
            kind: "components",
        });
    }
    for t in parts.texts.iter() {
        out.push(crate::document::Connection {
            points: vec![at(t.location)],
            line: false,
            layers: Some((t.layer, t.layer)),
            kind: "texts",
        });
    }
    out
}

pub(super) fn area_of(fill: &Fill) -> Outline {
    let at = |p: CoordPoint| [p.x.to_mils(), p.y.to_mils()];
    let ([ax, ay], [bx, by]) = (at(fill.corner1), at(fill.corner2));
    let middle = [(ax + bx) / 2.0, (ay + by) / 2.0];
    let size = [(bx - ax).abs(), (by - ay).abs()];
    Outline::rounded(middle, size, fill.rotation, 0.0)
}

/// What a keepout can keep out, as bits.
pub(super) mod keeps_out {
    pub const VIAS: u8 = 1;
    pub const TRACKS: u8 = 2;
    /// Poured copper, regions and fills.
    pub const COPPER: u8 = 4;
    /// Pads on one side.
    pub const SMD_PADS: u8 = 8;
    /// Pads with a hole.
    pub const HOLE_PADS: u8 = 16;
    pub const EVERYTHING: u8 = 31;

    /// How Altium's Properties panel calls them, and the fields that change them.
    pub const NAMES: [(u8, &str, &str); 5] = [
        (VIAS, "Via", "KeepoutVias"),
        (TRACKS, "Track", "KeepoutTracks"),
        (COPPER, "Copper", "KeepoutCopper"),
        (SMD_PADS, "SMD Pad", "KeepoutSmdPads"),
        (HOLE_PADS, "TH Pad", "KeepoutThPads"),
    ];
}

/// What a keepout keeps out, if its record says so. Those of older files don't, and keep out everything.
pub(super) fn restrictions(parts: &Parts, item: &Item) -> Option<u8> {
    let of_record = |raw: &Option<Vec<u8>>, at: usize| raw.as_ref()?.get(at).copied();
    match *item {
        Item::Track(i) => of_record(&parts.tracks[i].raw_record, 45),
        Item::Arc(i) => of_record(&parts.arcs[i].raw_record, 56),
        Item::Fill(i) => of_record(&parts.fills[i].raw_record, 46),
        Item::Region(i) => {
            let fields = parts.regions[i].additional_parameters.as_ref()?;
            fields.get("KEEPOUTRESTRICTIONS")?.trim().parse().ok()
        }
        _ => None,
    }
}

/// Areas that something may not enter, as copper without a net, and what they keep out. `what` has bits of
/// `keeps_out`.
pub(super) fn keepouts(parts: &Parts, items: &[Item], page: &Page, what: u8) -> Vec<(Copper, u8)> {
    let at = |p: CoordPoint| [p.x.to_mils(), p.y.to_mils()];
    let on = |layer: i32, is_keepout: bool| match layer {
        KEEP_OUT => u32::MAX,
        layers::TOP..=layers::BOTTOM if is_keepout => 1u32 << (layer - layers::TOP),
        _ => 0,
    };
    let mut pieces = Vec::new();
    for (number, (item, object)) in items.iter().zip(&page.objects).enumerate() {
        let (layers, outline) = match *item {
            Item::Track(i) => {
                let track = &parts.tracks[i];
                let ends = vec![at(track.start), at(track.end)];
                let outline = Outline::line(ends, track.width.to_mils());
                (on(track.layer, track.is_keepout), outline)
            }
            Item::Arc(i) => {
                let arc = &parts.arcs[i];
                let (center, radius) = (mils(arc.center), arc.radius.to_mils());
                let points = arc_points(center, radius, arc.start_angle, arc.end_angle);
                let points = points.into_iter().map(|p| p.map(f64::from)).collect();
                let outline = Outline::line(points, arc.width.to_mils());
                (on(arc.layer, arc.is_keepout), outline)
            }
            Item::Region(i) => {
                let region = &parts.regions[i];
                let points = region.outline.iter().map(|p| at(*p)).collect();
                let ring = |hole: &Vec<CoordPoint>| hole.iter().map(|p| at(*p)).collect();
                let holes = region.holes.iter().map(ring).collect();
                let layers = on(region.layer, region.is_keepout);
                (layers, Outline::area(points, holes))
            }
            Item::Fill(i) => {
                let fill = &parts.fills[i];
                (on(fill.layer, fill.is_keepout), area_of(fill))
            }
            // A drill crosses the board even if the pad has copper on just one face.
            Item::Pad(i) => {
                let pad = &parts.pads[i];
                let Some((outline, _)) = drill(pad) else {
                    continue;
                };
                // A pad already protects the drill only on layers where it contains
                // both ends. A slot can be longer than the short side of the pad.
                let covered = copper::of_object(page.copper(), number as u32)
                    .filter(|p| p.outline.ring_around(&outline) >= -drc::SLACK)
                    .fold(0, |layers, p| layers | p.layers);
                (!covered, outline)
            }
            _ => continue,
        };
        let bits = restrictions(parts, item).unwrap_or(keeps_out::EVERYTHING);
        if layers != 0 && bits & what != 0 && object.record.is_some() && !outline.points.is_empty()
        {
            let copper = Copper::new(number as u32, None, layers, outline, Vec::new());
            pieces.push((copper, bits));
        }
    }
    pieces
}

/// The machined opening, followed by the width and full length in mils.
pub(super) fn drill(pad: &Pad) -> Option<(Outline, [f64; 2])> {
    let width = pad.hole_size.to_mils();
    if width <= 0.0 {
        return None;
    }
    let length = match pad.hole_type {
        PadHoleType::Slot => Coord::from_raw(pad.hole_slot_length).to_mils().max(width),
        _ => width,
    };
    let corner = if pad.hole_type == PadHoleType::Square {
        0.0
    } else {
        width / 2.0
    };
    let angle = pad.rotation + pad.hole_rotation;
    let outline = Outline::rounded(place(pad.location), [length, width], angle, corner);
    Some((outline, [width, length]))
}

/// Use the strokes and triangles plotted in the Gerbers. For inverted text the
/// background is solid and the letters are cut out of it.
pub(super) fn lettering(
    shapes: &[Shape],
    items: &[Item],
    objects: &[Object],
) -> Vec<(u32, Outline)> {
    use i_overlay::core::overlay_rule::OverlayRule;
    let mut result = Vec::new();
    let at = |p: [f32; 2]| p.map(f64::from);
    for group in shapes.chunk_by(|a, b| a.object == b.object) {
        let object = group[0].object;
        let i = object as usize;
        if !matches!(items.get(i), Some(Item::Text(_))) || objects[i].record.is_none() {
            continue;
        }
        let mut ink = Vec::new();
        let mut clear = Vec::new();
        for shape in group {
            if let Some((from, to, width)) = shape.as_line() {
                result.push((object, Outline::line(vec![at(from), at(to)], width.into())));
            } else if let Some(triangle) = shape.as_triangle() {
                let ring = pour::turned(triangle.map(at).to_vec(), true);
                if shape.color[..3] == [0, 0, 0] {
                    clear.push(ring)
                } else {
                    ink.push(ring)
                }
            }
        }
        if !ink.is_empty() {
            let mut areas = pour::merged(&ink);
            if !clear.is_empty() {
                areas = pour::combined(&areas, &pour::merged(&clear), OverlayRule::Difference);
            }
            for mut area in areas {
                let holes = area.split_off(1);
                result.push((object, Outline::area(area.remove(0), holes)));
            }
        }
    }
    result
}
