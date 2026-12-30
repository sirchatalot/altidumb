//! The regions of a board, each with a layer stack, and the lines along which flexible ones are bent.
//!
//! Bending lines are in the file in two ways: among the fields of `Board6`, where the whole list is there twice, and in
//! the record of their region, where they are measured from the lower left corner of its outline.
//!
//! In the advanced rigid-flex mode, `Board6` has each region once more, twice again, as compressed text.

use std::io::{Read, Write};

use altium_io::{Layout, Params, Records};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use serde::Serialize;

use super::shape::{BOARD, CORNER, REGIONS, gap, put_corners};
use super::{Board, data};
use crate::edit::Fault;
use crate::footprint::Shape;
use crate::library::Outcomes;
use crate::symbol::{Motion, raw};

type At = [f64; 2];

const COUNT: &str = "BENDINGLINECOUNT";
/// The only region of a board in the advanced mode, as text.
const PACKED: &str = "USERDEFINEDBOARDREGION0";
/// More text than any region has.
const MOST_TEXT: u64 = 16 << 20;
/// Where the ends are among the values of a line, after its angle, its radius and its place in the order.
const ENDS: usize = 3;
/// Ends this close to the edge belong on it, in mils.
const ON_EDGE: f64 = 1.0;
/// Less than this isn't a change, in mils.
const SAME: f64 = 0.01;

/// A line along which a flexible region is bent.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BendingLine {
    pub name: String,
    /// In degrees. The sign says to which side.
    pub angle: f64,
    pub radius: f64,
    /// Those with the lowest number are bent first. Altium calls it the fold index.
    pub order: i32,
    pub from: At,
    pub to: At,
    /// How wide the strip is that bends. Altium calls it the affected area.
    pub width: f64,
}

/// A part of a board that has a layer stack of its own. Most boards have only one.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BoardRegion {
    pub name: String,
    /// The name of its layer stack, if the board says.
    pub stack: Option<String>,
    pub is_flexible: bool,
    pub outline: Vec<At>,
    pub bends: Vec<BendingLine>,
}

/// A bending line as a file has it: an angle, a radius, a place in the order and two ends. In `Board6`, its name and that
/// of its region follow. What we don't know stays as it is.
#[derive(Debug, Clone, PartialEq)]
struct Line(Vec<String>);

impl Line {
    fn read(text: &str) -> Option<Self> {
        let values: Vec<_> = text.split(';').map(str::to_owned).collect();
        let is_number = |v: &String| v.trim().parse::<f64>().is_ok_and(f64::is_finite);
        let numbers = values.get(..ENDS + 4)?;
        numbers.iter().all(is_number).then_some(Self(values))
    }

    fn all(fields: &Params) -> Outcomes<Vec<Self>> {
        let texts = (0..).map_while(|i| fields.get(&format!("BENDINGLINE{i}")));
        let lines: Option<_> = texts.map(|t| Self::read(&t)).collect();
        lines.ok_or(Fault::Unreadable)
    }

    /// Replaces the lines among some fields, wherever they are. The keys keep their places.
    fn put_all(lines: &[Self], fields: &mut Params) {
        let key = |i: usize| format!("BENDINGLINE{i}");
        for (i, line) in lines.iter().enumerate() {
            fields.set_every(&key(i), &line.0.join(";"));
        }
        let mut last = lines.len();
        while fields.has(&key(last)) {
            while fields.remove(&key(last)) {}
            last += 1;
        }
        fields.set_every(COUNT, &lines.len().to_string());
    }

    fn number(&self, at: usize) -> f64 {
        self.0[at].trim().parse().unwrap_or(0.0)
    }

    /// Both ends, in mils.
    fn ends(&self) -> [At; 2] {
        [ENDS, ENDS + 2].map(|at| [at, at + 1].map(|at| self.number(at) / 10_000.0))
    }

    fn set_ends(&mut self, ends: [At; 2]) {
        for (i, new) in ends.into_iter().enumerate() {
            for axis in [0, 1] {
                self.0[ENDS + 2 * i + axis] = raw(new[axis]).to_string();
            }
        }
    }

    /// The same, but an end that is there already keeps its digits.
    fn fit_ends(&mut self, ends: [At; 2]) {
        let old = self.ends();
        self.set_ends([0, 1].map(|i| match gap(old[i], ends[i]) < SAME {
            true => old[i],
            false => ends[i],
        }));
    }

    fn as_bend(&self, name: String, from: At) -> BendingLine {
        let ends = self.ends().map(|at| [at[0] + from[0], at[1] + from[1]]);
        let (angle, radius) = (self.number(0), self.number(1) / 10_000.0);
        BendingLine {
            name,
            angle,
            radius,
            order: self.number(2) as i32,
            from: ends[0],
            to: ends[1],
            width: angle.to_radians().abs() * radius,
        }
    }
}

/// The points around a region.
fn outline_of(shape: &Shape) -> Option<Vec<At>> {
    let rest = shape.main().get(shape.after_fields()?..)?;
    let (count, rest) = rest.split_first_chunk()?;
    let size = (u32::from_le_bytes(*count) as usize).checked_mul(16)?;
    let values = rest.get(..size)?.as_chunks::<8>().0.iter();
    let values: Vec<f64> = values.map(|v| f64::from_le_bytes(*v) / 10_000.0).collect();
    Some(values.as_chunks::<2>().0.to_vec())
}

/// The lower left corner of what some points take up.
fn corner(ring: &[At]) -> At {
    let least = |axis: usize| ring.iter().map(|p| p[axis]).fold(f64::INFINITY, f64::min);
    [least(0), least(1)]
}

/// The parts of an endless line that are in an outline, as how far they are from a point on it.
fn chords(ring: &[At], from: At, along: At) -> Vec<[f64; 2]> {
    let side = |p: At| along[0] * (p[1] - from[1]) - along[1] * (p[0] - from[0]);
    let far = |p: At| along[0] * (p[0] - from[0]) + along[1] * (p[1] - from[1]);
    let next = ring.iter().cycle().skip(1);
    let crossed = ring.iter().zip(next).filter_map(|(&a, &b)| {
        let (one, other) = (side(a), side(b));
        ((one > 0.0) != (other > 0.0)).then(|| far(a) + (far(b) - far(a)) * one / (one - other))
    });
    let mut crossed: Vec<f64> = crossed.collect();
    crossed.sort_by(f64::total_cmp);
    crossed.as_chunks::<2>().0.to_vec()
}

/// Where the ends of a bending line go when the outline of its region changes. Ends on the edge stay on it. `None` if
/// the line isn't on the region any more.
fn fitted([from, to]: [At; 2], old: &[At], new: &[At]) -> Option<[At; 2]> {
    let length = gap(from, to);
    if length < SAME {
        return None;
    }
    let along = [(to[0] - from[0]) / length, (to[1] - from[1]) / length];
    let common = |c: &[f64; 2]| c[1].min(length) - c[0].max(0.0);
    let widest = |ring: &[At]| {
        let all = chords(ring, from, along).into_iter();
        all.filter(|c| common(c) > 0.0)
            .max_by(|a, b| common(a).total_cmp(&common(b)))
    };
    let now = widest(new)?;
    let before = widest(old).unwrap_or([0.0, length]);
    let start = match before[0] > -ON_EDGE {
        true => now[0],
        false => now[0].max(0.0),
    };
    let end = match before[1] < length + ON_EDGE {
        true => now[1],
        false => now[1].min(length),
    };
    let at = |far: f64| [from[0] + along[0] * far, from[1] + along[1] * far];
    Some([at(start), at(end)])
}

impl Board<'_> {
    /// The records of the board's regions. Boards of old versions have none.
    pub(super) fn region_records(&self) -> Outcomes<Records> {
        let path = data(REGIONS);
        let streams = &self.package.contents().streams;
        let bytes = self.streams.get(&path).or_else(|| streams.get(&path));
        let bytes = bytes.map_or(&[][..], Vec::as_slice);
        Records::parse(Layout::Primitives, bytes).ok_or(Fault::Unreadable)
    }

    /// The regions of the board with their layer stacks and bending lines.
    pub fn regions(&mut self) -> Outcomes<Vec<BoardRegion>> {
        let board = self.fields(BOARD, 0)?;
        let stacks = stacks(&board);
        let placed = Line::all(&board).unwrap_or_default();
        let mut found = Vec::new();
        for record in self.region_records()?.items {
            let shape = Shape(record);
            let fields = shape.fields().ok_or(Fault::Unreadable)?;
            let outline = outline_of(&shape).unwrap_or_default();
            let name = fields.get("NAME").unwrap_or_default().trim().to_owned();
            // The board says where they are, and what they are called.
            let is_here = |l: &&Line| l.0.get(ENDS + 6).is_some_and(|region| *region == name);
            let named = placed.iter().filter(is_here);
            let named = named.map(|l| l.as_bend(l.0[ENDS + 4].clone(), [0.0; 2]));
            let mut bends: Vec<_> = named.collect();
            if bends.is_empty() && !outline.is_empty() {
                let own = Line::all(&fields).unwrap_or_default();
                let own = own.into_iter().enumerate();
                let own = own.map(|(i, l)| l.as_bend(format!("{}", i + 1), corner(&outline)));
                bends = own.collect();
            }
            let id = fields.get("LAYERSTACKID").unwrap_or_default();
            let stack = stacks.iter().find(|s| s.0.eq_ignore_ascii_case(id.trim()));
            found.push(BoardRegion {
                name,
                stack: stack.map(|s| s.1.clone()),
                is_flexible: stack.is_some_and(|s| s.2),
                outline,
                bends,
            });
        }
        Ok(found)
    }

    /// Whether the board is made of several regions, whose shapes we don't change.
    pub fn has_regions(&mut self) -> Outcomes<bool> {
        let fields = self.fields(BOARD, 0)?;
        let number = |key: &str| fields.get(key).and_then(|n| n.trim().parse::<u32>().ok());
        let is_split = number("SPLITLINECOUNT").is_some_and(|n| n > 0);
        let is_many = number("USERDEFINEDBOARDREGIONCOUNT").is_some_and(|n| n > 1);
        Ok(is_split || is_many || self.region_records()?.items.len() > 1)
    }

    /// Gives the packed region the outline that the board has.
    pub(super) fn sync_packed_region(&mut self) -> Outcomes<()> {
        let board = self.fields(BOARD, 0)?;
        let Some(packed) = board.get(PACKED) else {
            return Ok(());
        };
        let text = unpacked(&packed).ok_or(Fault::Unreadable)?;
        let mut region = Params::parse(&text);
        let count = (0..).take_while(|n| board.has(&format!("VX{n}"))).count();
        // The first corner is there again at the end of the board's outline, but not here.
        let corners = (0..count.saturating_sub(1)).map(|n| {
            let value = |name| board.get(&format!("{name}{n}")).unwrap_or_default();
            CORNER.map(|name| value(name).trim().to_owned())
        });
        let corners: Vec<_> = corners.collect();
        put_corners(&mut region, &corners);
        region.set("MAINCONTOURVERTEXCOUNT", &corners.len().to_string());
        let new = region.to_bytes();
        if new != text {
            let packed = packed_text(&new).ok_or(Fault::Unreadable)?;
            self.change_fields(BOARD, 0, |fields| fields.set_every(PACKED, &packed))?;
        }
        Ok(())
    }

    /// Moves the bending lines with the whole board.
    pub(super) fn move_bends(&mut self, motions: &[Motion]) -> Outcomes<()> {
        let mut lines = Line::all(&self.fields(BOARD, 0)?)?;
        if lines.is_empty() {
            return Ok(());
        }
        for line in &mut lines {
            let to = |at: At| {
                let start = (at[0] * 10_000.0, at[1] * 10_000.0);
                let (x, y) = motions.iter().fold(start, |at, m| m.exact(at));
                [x / 10_000.0, y / 10_000.0]
            };
            line.set_ends(line.ends().map(to));
        }
        self.change_fields(BOARD, 0, |fields| Line::put_all(&lines, fields))
    }

    /// Fits the bending lines into a new outline. Returns them as the region has them.
    pub(super) fn fit_bends(&mut self, old: &[At], new: &[At]) -> Outcomes<Option<BendsOfRegion>> {
        let before = Line::all(&self.fields(BOARD, 0)?)?;
        if before.is_empty() {
            return Ok(None);
        }
        let mut lines = Vec::new();
        for (i, line) in before.iter().enumerate() {
            let mut line = line.clone();
            if let Some(ends) = fitted(line.ends(), old, new) {
                line.fit_ends(ends);
                lines.push((i, line));
            }
        }
        let corner = corner(new);
        let own = lines.iter().map(|(i, line)| {
            let ends = line.ends();
            (*i, ends.map(|at| [at[0] - corner[0], at[1] - corner[1]]))
        });
        let own = BendsOfRegion(own.collect());
        let lines: Vec<_> = lines.into_iter().map(|(_, line)| line).collect();
        if lines != before {
            self.change_fields(BOARD, 0, |fields| Line::put_all(&lines, fields))?;
        }
        Ok(Some(own))
    }
}

/// The bending lines that stay: which ones they are, and where they end, from the corner of their region.
pub(super) struct BendsOfRegion(Vec<(usize, [At; 2])>);

impl BendsOfRegion {
    pub fn write(&self, fields: &mut Params) {
        let before = Line::all(fields).unwrap_or_default();
        let lines = self.0.iter().filter_map(|(i, ends)| {
            let mut line = before.get(*i)?.clone();
            line.fit_ends(*ends);
            Some(line)
        });
        let lines: Vec<_> = lines.collect();
        if lines != before {
            Line::put_all(&lines, fields);
        }
    }
}

fn unpacked(text: &str) -> Option<Vec<u8>> {
    let packed = STANDARD.decode(text.trim()).ok()?;
    let mut text = Vec::new();
    let unpacked = ZlibDecoder::new(&packed[..]);
    unpacked.take(MOST_TEXT).read_to_end(&mut text).ok()?;
    Some(text)
}

fn packed_text(text: &[u8]) -> Option<String> {
    // As small as it gets, like Altium's.
    let mut packed = ZlibEncoder::new(Vec::new(), Compression::best());
    packed.write_all(text).ok()?;
    Some(STANDARD.encode(packed.finish().ok()?))
}

/// The layer stacks of a board: their ids and names, and whether they are flexible.
fn stacks(board: &Params) -> Vec<(String, String, bool)> {
    let read = |start: &str, end: &str| {
        (0..)
            .map_while(|i| {
                let get = |what: &str| board.get(&format!("{start}{i}{end}{what}"));
                let is_flexible = get("ISFLEX").is_some_and(|v| v.trim() == "TRUE");
                Some((get("ID")?, get("NAME").unwrap_or_default(), is_flexible))
            })
            .collect::<Vec<_>>()
    };
    // Newer files have the same list twice.
    let newer = read("V9_SUBSTACK", "_");
    match newer.is_empty() {
        true => read("LAYERSUBSTACK_V8_", ""),
        false => newer,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RING: [At; 4] = [[0.0, 0.0], [100.0, 0.0], [100.0, 40.0], [0.0, 40.0]];

    #[test]
    fn ends_on_the_edge_stay_on_it() {
        let wide = [[0.0, -10.0], [100.0, -10.0], [100.0, 60.0], [0.0, 60.0]];
        let line = [[30.0, 0.0], [30.0, 40.0]];
        assert_eq!(fitted(line, &RING, &RING), Some(line));
        assert_eq!(
            fitted(line, &RING, &wide),
            Some([[30.0, -10.0], [30.0, 60.0]])
        );
        // An end inside stays where it is, and one that would be outside is cut off.
        let half = [[30.0, 0.0], [30.0, 25.0]];
        assert_eq!(
            fitted(half, &RING, &wide),
            Some([[30.0, -10.0], [30.0, 25.0]])
        );
        let low = [[0.0, 0.0], [100.0, 0.0], [100.0, 20.0], [0.0, 20.0]];
        assert_eq!(fitted(half, &RING, &low), Some([[30.0, 0.0], [30.0, 20.0]]));
    }

    #[test]
    fn a_line_beside_the_board_is_gone() {
        let far = RING.map(|[x, y]| [x + 50.0, y]);
        assert_eq!(fitted([[30.0, 0.0], [30.0, 40.0]], &RING, &far), None);
    }

    #[test]
    fn values_that_we_do_not_know_stay() {
        let text = "BENDINGLINECOUNT=2|BENDINGLINE0=-9E1;511811;0;1;2;3;40000;A;0;R;x\
                    |BENDINGLINE1=9E1;5;1;1;2;3;4;B;0;R|NEXT=1";
        let mut fields = Params::parse(text.as_bytes());
        let mut lines = Line::all(&fields).unwrap();
        Line::put_all(&lines, &mut fields);
        assert_eq!(fields.to_bytes(), text.as_bytes());
        lines.pop();
        lines[0].set_ends([[1.0, 2.0], [3.0, 5.0]]);
        Line::put_all(&lines, &mut fields);
        assert_eq!(
            String::from_utf8(fields.to_bytes()).unwrap(),
            "BENDINGLINECOUNT=1|BENDINGLINE0=-9E1;511811;0;10000;20000;30000;50000;A;0;R;x|NEXT=1"
        );
    }
}
