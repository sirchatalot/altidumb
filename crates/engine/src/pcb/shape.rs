//! The shape of a board. It is in the file twice: with real arcs among the fields of `Board6`, and
//! as a region with short lines in `BoardRegions`.

use altium_io::Params;

use super::contour::{self, Contour};
use super::place::move_polygon;
use super::regions::BendsOfRegion;
use super::{Board, COMPONENT, Id, data, outline};
use crate::edit::Fault;
use crate::footprint::{Shape, kind, mil, scientific};
use crate::library::Outcomes;
use crate::symbol::{Motion, raw};

type At = [f64; 2];

pub(super) const BOARD: &str = "Board6";
pub(super) const REGIONS: &str = "BoardRegions";
/// The fields of each corner.
pub(super) const CORNER: [&str; 8] = ["KIND", "VX", "VY", "CX", "CY", "SA", "EA", "R"];
/// Ends closer than this belong together, in mils.
const TOGETHER: f64 = 1.0;

/// A side of the shape, from its corner to the next one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Side {
    pub from: At,
    pub to: At,
    pub arc: Option<Arc>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Arc {
    pub center: At,
    pub radius: f64,
    /// In degrees. Always counterclockwise, whichever way the side goes.
    pub start: f64,
    pub end: f64,
}

pub(super) fn gap(a: At, b: At) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

impl Arc {
    /// What straight sides have instead of an arc.
    const NONE: Self = Self {
        center: [0.0; 2],
        radius: 0.0,
        start: 0.0,
        end: 0.0,
    };

    /// Counterclockwise from one point to another.
    pub(super) fn between(center: At, from: At, to: At) -> Self {
        let angle = |p: At| {
            let degrees = (p[1] - center[1]).atan2(p[0] - center[0]).to_degrees();
            degrees.rem_euclid(360.0)
        };
        Self {
            center,
            radius: gap(center, from),
            start: angle(from),
            end: angle(to),
        }
    }

    fn point(&self, degrees: f64) -> At {
        let (sin, cos) = degrees.to_radians().sin_cos();
        [
            self.center[0] + self.radius * cos,
            self.center[1] + self.radius * sin,
        ]
    }

    /// Points along it without its ends, never further than a quarter of a mil from the curve.
    fn points(&self, from: At) -> Vec<At> {
        let sweep = match (self.end - self.start).rem_euclid(360.0) {
            0.0 => 360.0,
            sweep => sweep,
        };
        let step = 2.0 * (1.0 - 0.25 / self.radius.max(0.5)).acos().to_degrees();
        let count = (sweep / step).ceil().max(1.0) as usize;
        let at = |i: usize| self.point(self.start + sweep * i as f64 / count as f64);
        let mut points: Vec<_> = (1..count).map(at).collect();
        if gap(from, self.point(self.end)) < gap(from, self.point(self.start)) {
            points.reverse();
        }
        points
    }
}

/// Points around the sides, with short lines instead of arcs.
pub(super) fn points(sides: &[Side]) -> Vec<At> {
    let all = sides.iter().flat_map(|side| {
        let between = side.arc.map(|a| a.points(side.from)).unwrap_or_default();
        std::iter::once(side.from).chain(between)
    });
    all.collect()
}

impl Side {
    fn turned(self) -> Self {
        Self {
            from: self.to,
            to: self.from,
            ..self
        }
    }

    /// Writes it as records of regions have it: a mark for arcs, the corner, and the arc.
    fn put(&self, into: &mut Vec<u8>) {
        let arc = self.arc.unwrap_or(Arc::NONE);
        into.push(self.arc.is_some().into());
        let lengths = self.from.iter().chain(&arc.center).chain([&arc.radius]);
        into.extend(lengths.flat_map(|v| raw(*v).to_le_bytes()));
        into.extend([arc.start, arc.end].iter().flat_map(|v| v.to_le_bytes()));
    }
}

/// Puts sides in order, end to end. `None` if they don't go around once.
fn ring(mut sides: Vec<Side>) -> Option<Vec<Side>> {
    let mut ring = vec![sides.pop()?];
    while !sides.is_empty() {
        let end = ring.last()?.to;
        let far = |s: &Side| gap(s.from, end).min(gap(s.to, end));
        let order = |a: &usize, b: &usize| far(&sides[*a]).total_cmp(&far(&sides[*b]));
        let next = (0..sides.len()).min_by(order)?;
        let side = sides.swap_remove(next);
        if far(&side) > TOGETHER {
            return None;
        }
        let turned = gap(side.to, end) < gap(side.from, end);
        ring.push(if turned { side.turned() } else { side });
    }
    (gap(ring.last()?.to, ring[0].from) <= TOGETHER && ring.len() > 1).then_some(ring)
}

impl Board<'_> {
    /// Gives the board a shape with straight sides.
    pub fn set_shape(&mut self, points: &[At]) -> Outcomes<()> {
        let next = points.iter().cycle().skip(1);
        let sides = points.iter().zip(next).map(|(from, to)| Side {
            from: *from,
            to: *to,
            arc: None,
        });
        let sides: Vec<_> = sides.filter(|s| gap(s.from, s.to) > 1e-4).collect();
        self.put_shape(&sides)
    }

    /// Gives the board the shape that tracks and arcs have, along their middles.
    pub fn set_shape_from(&mut self, ids: &[Id]) -> Outcomes<()> {
        let sides = self.sides_of(ids)?;
        self.put_shape(&sides)
    }

    /// The points around the shape that tracks and arcs have.
    pub fn points_of(&mut self, ids: &[Id]) -> Outcomes<Vec<At>> {
        Ok(points(&self.sides_of(ids)?))
    }

    /// The border as it is, with its corners and sides.
    pub fn border(&mut self) -> Outcomes<Contour> {
        Ok(Contour::read(&self.fields(BOARD, 0)?))
    }

    /// Changes corners and sides of the border. What stays keeps its digits.
    pub fn change_border(
        &mut self,
        change: impl FnOnce(&mut Contour) -> Outcomes<()>,
    ) -> Outcomes<()> {
        let mut border = self.border()?;
        let old = border.points();
        change(&mut border)?;
        self.put_border(&border, &old)
    }

    /// `old` is how the outline was for what bends.
    fn put_border(&mut self, border: &Contour, old: &[At]) -> Outcomes<()> {
        if border.corners.len() < 2 {
            return Err(Fault::Points);
        }
        let sides = sides_of_contour(border);
        let region = self.shaped_region(&sides, old)?;
        self.change_fields(BOARD, 0, |fields| border.write(fields))?;
        self.put_region(region)
    }

    /// Moves, turns or mirrors the border, and with it the lines along which the board is bent.
    pub fn move_border(&mut self, motions: &[Motion]) -> Outcomes<()> {
        if self.has_regions()? {
            return Err(Fault::Regions);
        }
        let mut records = self.region_records()?;
        self.move_bends(motions)?;
        self.change_fields(BOARD, 0, |fields| {
            motions.iter().for_each(|m| move_polygon(fields, *m));
        })?;
        let outline = self.border()?.points();
        // They moved with it, so they only have to be measured from another corner.
        let bends = self.fit_bends(&outline, &outline)?;
        let Some(region) = records.items.first_mut() else {
            return self.sync_packed_region();
        };
        let mut shape = Shape(region.clone());
        move_region(&mut shape, motions)?;
        if let Some(bends) = bends {
            shape.change_params(|fields| bends.write(fields));
        }
        *region = shape.0;
        self.put_region(Some(records.to_bytes()))
    }

    fn put_region(&mut self, region: Option<Vec<u8>>) -> Outcomes<()> {
        if let Some(bytes) = region {
            self.streams.insert(data(REGIONS), bytes);
        }
        self.sync_packed_region()
    }

    pub(super) fn border_sides(&mut self) -> Outcomes<Vec<Side>> {
        Ok(sides_of_contour(&self.border()?))
    }

    fn sides_of(&mut self, ids: &[Id]) -> Outcomes<Vec<Side>> {
        match ids {
            [body @ Id(kind::BODY, _)] => return self.sides_of_body(*body),
            [Id(COMPONENT, at)] => return self.sides_of_component(*at),
            _ => {}
        }
        let mut sides = Vec::new();
        for &id in ids {
            let shape = self.thing(id)?.shape;
            let mils = |at: usize| f64::from(shape.int(at)) / 10_000.0;
            match id.0 {
                kind::TRACK => {
                    let (from, to) = ([mils(13), mils(17)], [mils(21), mils(25)]);
                    // Dots don't lead anywhere.
                    if gap(from, to) > 1e-4 {
                        sides.push(Side {
                            from,
                            to,
                            arc: None,
                        });
                    }
                }
                kind::ARC => {
                    let whole = Arc {
                        center: [mils(13), mils(17)],
                        radius: mils(21),
                        start: shape.double(25),
                        end: shape.double(33),
                    };
                    let half = whole.start + 180.0;
                    let is_circle = (whole.end - whole.start).rem_euclid(360.0) < 1e-6;
                    let parts = if is_circle {
                        vec![(whole.start, half), (half, whole.start + 360.0)]
                    } else {
                        vec![(whole.start, whole.end)]
                    };
                    for (start, end) in parts {
                        let arc = Arc {
                            start: start.rem_euclid(360.0),
                            end: end.rem_euclid(360.0),
                            ..whole
                        };
                        sides.push(Side {
                            from: arc.point(start),
                            to: arc.point(end),
                            arc: Some(arc),
                        });
                    }
                }
                _ => return Err(Fault::Shape),
            }
        }
        ring(sides).ok_or(Fault::Shape)
    }

    fn put_shape(&mut self, sides: &[Side]) -> Outcomes<()> {
        let is_curved = sides.iter().any(|s| s.arc.is_some());
        if sides.len() < 2 || sides.len() < 3 && !is_curved {
            return Err(Fault::Shape);
        }
        let old = self.border()?.points();
        let region = self.shaped_region(sides, &old)?;
        self.change_fields(BOARD, 0, |fields| write(fields, sides))?;
        self.put_region(region)
    }

    /// The stream with the region in its new shape. `None` if the board has no such stream. What bends is fitted into it.
    fn shaped_region(&mut self, sides: &[Side], old: &[At]) -> Outcomes<Option<Vec<u8>>> {
        if self.has_regions()? {
            return Err(Fault::Regions);
        }
        let mut records = self.region_records()?;
        let [region] = &mut records.items[..] else {
            return Ok(None);
        };
        let points = points(sides);
        let bends = self.fit_bends(old, &points)?;
        let mut shape = Shape(region.clone());
        reshape_region(&mut shape, sides, &points, bends.as_ref())?;
        *region = shape.0;
        Ok(Some(records.to_bytes()))
    }
}

/// Where the points around the region of a board begin and end. Holes would follow, but nobody has seen any here.
fn points_in(shape: &Shape) -> Outcomes<(usize, usize)> {
    let start = shape.after_fields().ok_or(Fault::Unreadable)?;
    let main = shape.main();
    let count = main.get(start..start + 4).and_then(|b| b.try_into().ok());
    let count = count.map(u32::from_le_bytes).ok_or(Fault::Unreadable)? as usize;
    let end = count
        .checked_mul(16)
        .and_then(|size| size.checked_add(start + 4));
    let end = end
        .filter(|end| *end <= main.len())
        .ok_or(Fault::Unreadable)?;
    if main[14..16] != [0, 0] {
        return Err(Fault::ReadOnly);
    }
    Ok((start, end))
}

/// Moves the region of a board, whose second outline comes after the points, and not instead of them.
fn move_region(shape: &mut Shape, motions: &[Motion]) -> Outcomes<()> {
    let (start, end) = points_in(shape)?;
    let main = shape.main_mut();
    let rest = main.split_off(end);
    let mut second = Shape(shape.0.clone());
    motions.iter().for_each(|m| shape.apply(*m));
    if !rest.is_empty() {
        let main = second.main_mut();
        main.truncate(start);
        main.extend(rest);
        motions.iter().for_each(|m| outline::apply(&mut second, *m));
        shape.main_mut().extend(&second.main()[start..]);
    }
    Ok(())
}

/// Gives the region of a board another outline. Some have a second one behind it, with arcs as arcs.
fn reshape_region(
    shape: &mut Shape,
    sides: &[Side],
    points: &[At],
    bends: Option<&BendsOfRegion>,
) -> Outcomes<()> {
    if let Some(bends) = bends {
        shape.change_params(|fields| bends.write(fields));
    }
    let (start, end) = points_in(shape)?;
    let main = shape.main_mut();
    let has_second = main.len() > end;
    main.truncate(start);
    main.extend((points.len() as u32).to_le_bytes());
    for value in points.iter().flatten() {
        main.extend(f64::from(raw(*value)).to_le_bytes());
    }
    if has_second {
        main.extend((sides.len() as u32).to_le_bytes());
        // The first corner is there again at the end, and isn't counted.
        sides
            .iter()
            .chain(sides.first())
            .for_each(|side| side.put(main));
    }
    Ok(())
}

/// The outline of a region or a body, from the record that has its arcs as arcs.
pub(super) fn corners_of(twin: &Shape) -> Option<Vec<Side>> {
    const SIZE: usize = 37;
    let rest = twin.main().get(twin.after_fields()?..)?;
    let (count, rest) = rest.split_first_chunk()?;
    let count = u32::from_le_bytes(*count) as usize;
    // One more than there are, because the first is there again.
    let corners = rest.as_chunks::<SIZE>().0.get(..count.checked_add(1)?)?;
    let read = |corner: &[u8; SIZE]| {
        let length = |at: usize| {
            let bytes = corner.get(at..at + 4)?.try_into().ok()?;
            Some(f64::from(i32::from_le_bytes(bytes)) / 10_000.0)
        };
        let angle = |at: usize| {
            let bytes = corner.get(at..at + 8)?.try_into().ok()?;
            Some(f64::from_le_bytes(bytes)).filter(|v| v.is_finite())
        };
        let arc = Arc {
            center: [length(9)?, length(13)?],
            radius: length(17)?,
            start: angle(21)?,
            end: angle(29)?,
        };
        Some(([length(1)?, length(5)?], (corner[0] != 0).then_some(arc)))
    };
    let corners: Vec<_> = corners.iter().map(read).collect::<Option<_>>()?;
    let sides = corners.windows(2).map(|c| Side {
        from: c[0].0,
        to: c[1].0,
        arc: c[0].1,
    });
    Some(sides.collect())
}

/// The sides of an outline, from each corner to the next.
fn sides_of_contour(outline: &Contour) -> Vec<Side> {
    let next = outline.corners.iter().cycle().skip(1);
    let ends = outline.corners.iter().zip(next);
    let sides = ends.zip(outline.sides()).map(|((from, to), side)| Side {
        from: from.at,
        to: to.at,
        arc: match side {
            contour::Side::Line(..) => None,
            contour::Side::Arc { center, from, to } => Some(Arc::between(center, from, to)),
        },
    });
    sides.collect()
}

/// Replaces the corners among the fields of the board. The first one is repeated at the end.
fn write(fields: &mut Params, sides: &[Side]) {
    let last = sides.first().map(|s| Side { arc: None, ..*s });
    let corners = sides.iter().chain(&last).map(|side| {
        let arc = side.arc.unwrap_or(Arc::NONE);
        [
            i32::from(side.arc.is_some()).to_string(),
            mil(side.from[0]),
            mil(side.from[1]),
            mil(arc.center[0]),
            mil(arc.center[1]),
            scientific(arc.start),
            scientific(arc.end),
            mil(arc.radius),
        ]
    });
    put_corners(fields, &corners.collect::<Vec<_>>());
}

/// Replaces the corners among some fields, at the same place.
pub(super) fn put_corners(fields: &mut Params, corners: &[[String; 8]]) {
    let is_corner = |key: &String| {
        let digits = key.trim_start_matches(|c: char| !c.is_ascii_digit());
        let name = &key[..key.len() - digits.len()];
        !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) && CORNER.contains(&name)
    };
    let keys: Vec<_> = fields.keys().collect();
    let next = keys
        .iter()
        .rposition(is_corner)
        .and_then(|i| keys.get(i + 1));
    let next = next.cloned().unwrap_or_default();
    for key in keys.iter().filter(|k| is_corner(k)) {
        fields.remove(key);
    }
    for (i, values) in corners.iter().enumerate() {
        for (key, value) in CORNER.iter().zip(values) {
            fields.insert_before(&next, &format!("{key}{i}"), value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use altium_io::{Layout, Package, Records};

    /// Where the text of a region starts, after its length.
    const TEXT: usize = 22;

    /// Writing the shape that a board has gives the fields that Altium wrote, and nearly the same
    /// region.
    #[test]
    fn shapes_match_altiums() {
        let corpus = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus");
        for file in [
            "altiumsharp/TestData/MAX5719 Breakout.PcbDoc",
            "altiumsharp/TestData/Power Adapter Panel.PcbDoc",
            "snes-tap/altium/maxout_conn.PcbDoc",
            "usb2can/circuit/USB2CAN.PcbDoc",
            "odrive/v3/PCB.PcbDoc",
        ] {
            let package = Package::open(std::fs::read(corpus.join(file)).unwrap()).unwrap();
            let mut board = Board::new(&package);
            let fields = board.fields(BOARD, 0).unwrap();
            let number = |key: String| {
                let text = fields.get(&key)?;
                text.trim().trim_end_matches("mil").parse::<f64>().ok()
            };
            let corner = |i: usize| {
                let of = |key: &str| number(format!("{key}{i}"));
                let arc = Arc {
                    center: [of("CX")?, of("CY")?],
                    radius: of("R")?,
                    start: of("SA")?,
                    end: of("EA")?,
                };
                Some(([of("VX")?, of("VY")?], (of("KIND")? != 0.0).then_some(arc)))
            };
            let corners: Vec<_> = (0..).map_while(corner).collect();
            let sides: Vec<_> = corners
                .windows(2)
                .map(|c| Side {
                    from: c[0].0,
                    to: c[1].0,
                    arc: c[0].1,
                })
                .collect();
            board.put_shape(&sides).unwrap();
            let now = board.fields(BOARD, 0).unwrap();
            assert_eq!(now.to_bytes(), fields.to_bytes(), "{file}");

            // Both regions are the same area, though not made of the same points.
            let outline = |bytes: &[u8]| -> Vec<At> {
                let records = Records::parse(Layout::Primitives, bytes).unwrap();
                let main = &records.items[0].blocks[0].data;
                let start = TEXT + u32::from_le_bytes(main[18..22].try_into().unwrap()) as usize;
                let values = main[start + 4..].as_chunks::<8>().0.iter();
                let values: Vec<_> = values.map(|b| f64::from_le_bytes(*b) / 1e4).collect();
                values.as_chunks::<2>().0.to_vec()
            };
            let area = |ring: &[At]| {
                let next = ring.iter().cycle().skip(1);
                let sum: f64 = ring
                    .iter()
                    .zip(next)
                    .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
                    .sum();
                sum / 2.0
            };
            let old = outline(&package.contents().streams["/BoardRegions/Data"]);
            let new = outline(&board.changed()["/BoardRegions/Data"]);
            let (a, b) = (area(&old).abs(), area(&new).abs());
            // Altium's short lines are up to this far off themselves.
            assert!((a - b).abs() / a < 3e-4, "{file}: {a} and {b}");
            assert!(
                new.len() <= 2 * old.len(),
                "{file}: {} for {}",
                new.len(),
                old.len()
            );
        }
    }

    #[test]
    fn sides_are_put_in_order() {
        let side = |from: At, to: At| Side {
            from,
            to,
            arc: None,
        };
        let sides = vec![
            side([0.0, 0.0], [10.0, 0.0]),
            side([10.0, 10.0], [0.0, 10.2]),
            side([10.0, 0.3], [10.0, 10.0]),
            side([0.0, 0.0], [0.0, 10.0]),
        ];
        let found = ring(sides.clone()).unwrap();
        assert!(
            found
                .windows(2)
                .all(|s| gap(s[0].to, s[1].from) <= TOGETHER)
        );
        assert_eq!(ring(sides[..3].to_vec()), None);
    }
}
