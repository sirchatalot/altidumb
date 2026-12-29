//! Colors of nets. Boards have them in their nets. Those of sheets are in the project, by the names that
//! nets have in the whole of it.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use altium::coord::CoordPoint;
use altium::render::SchItem;
use serde::Serialize;

use crate::compile::Netlist;
use crate::project::{Project, decode};
use crate::project_options::Lines;
use crate::{Error, Page, Result};

pub type Rgb = [u8; 3];

/// The color that Altium gives new nets on a board.
const USUAL: Rgb = [158, 161, 117];

/// What a net on a board looks like.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct NetColor {
    /// `None` is what nets usually have. Its connection lines have this color in any case.
    pub color: Option<Rgb>,
    /// Whether its copper has the color of the net and not that of its layer.
    pub shown: bool,
}

/// Altium writes colors as blue, green and red.
fn from_number(number: u32) -> Rgb {
    let [r, g, b, _] = number.to_le_bytes();
    [r, g, b]
}

fn to_number([r, g, b]: Rgb) -> u32 {
    u32::from_le_bytes([r, g, b, 0])
}

impl NetColor {
    pub(crate) fn of_board(fields: &[(String, String)]) -> Self {
        let get = |key: &str| {
            let own = fields.iter().find(|(k, _)| k.eq_ignore_ascii_case(key));
            own.map(|(_, value)| value.trim())
        };
        let color = get("COLOR").and_then(|v| v.parse().ok()).map(from_number);
        Self {
            color: color.filter(|c| *c != USUAL),
            shown: get("OVERRIDECOLORFORDRAW").is_some_and(|v| v.eq_ignore_ascii_case("TRUE")),
        }
    }

    pub(crate) fn number(color: Option<Rgb>) -> u32 {
        to_number(color.unwrap_or(USUAL))
    }
}

/// What is drawn in one color.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Colored {
    pub color: Rgb,
    /// On boards, copper that has this color.
    pub objects: Vec<u32>,
    /// On sheets, where there is a band of this color behind the wires: left or first, then the other end.
    pub lines: Vec<[f32; 4]>,
}

impl Page {
    /// The nets of a board that are shown in their own colors.
    pub fn colored_nets(&self) -> Vec<Colored> {
        let nets = self.nets.iter().filter(|n| n.color.shown);
        let nets = nets.filter(|n| !n.objects.is_empty());
        nets.map(|net| Colored {
            color: net.color.color.unwrap_or(USUAL),
            objects: net.objects.clone(),
            lines: Vec::new(),
        })
        .collect()
    }
}

/// The wires among some objects of a sheet, and the bus entries that end on them, from the scene's origin.
fn lines_of(page: &Page, objects: &HashSet<u32>) -> Vec<[f32; 4]> {
    let Some(sheet) = page.content.sheet() else {
        return Vec::new();
    };
    let items = sheet.items.iter().enumerate();
    let wires = items.filter_map(|(object, item)| match item {
        SchItem::Wire(i) if objects.contains(&(object as u32)) => Some(&sheet.document.wires[*i]),
        _ => None,
    });
    let wires: Vec<_> = wires.map(|w| &w.vertices[..]).collect();
    let ends: HashSet<_> = wires.iter().flat_map(|w| [w.first(), w.last()]).collect();
    let entries = sheet.document.bus_entries.iter();
    let entries = entries.map(|e| [e.location, e.corner]);
    let entries = entries.filter(|e| e.iter().any(|end| ends.contains(&Some(end))));
    let entries: Vec<_> = entries.collect();
    let [left, bottom] = page.scene.origin;
    let mils = |at: CoordPoint| {
        let [x, y] = [at.x, at.y].map(|c| c.to_mils());
        [(x - left) as f32, (y - bottom) as f32]
    };
    let lines = wires.into_iter().chain(entries.iter().map(|e| &e[..]));
    let lines = lines.flat_map(|points| points.windows(2));
    let lines = lines.map(|ends| [mils(ends[0]), mils(ends[1])]);
    lines.map(|[[a, b], [c, d]]| [a, b, c, d]).collect()
}

impl Netlist {
    /// The names that the net of an object on a sheet has. There are several if the sheet is used more
    /// than once.
    pub fn nets_at(&self, sheet: &Path, object: u32) -> Vec<String> {
        let mut names = Vec::new();
        for (index, instance) in self.sheets.iter().enumerate() {
            let (path, document) = &self.documents[instance.document];
            let own = document.pages[0].objects.get(object as usize);
            let Some(net) = own.and_then(|o| o.net).filter(|_| path == sheet) else {
                continue;
            };
            let is_it = |n: &&crate::compile::ProjectNet| n.parts.contains(&(index, net));
            let name = self.nets.iter().find(is_it).map(|n| n.name.clone());
            names.extend(name.filter(|name| !names.contains(name)));
        }
        names
    }
}

impl Project {
    /// The colored nets on a sheet, from the project that it is in. As in PDFs that Altium exported, it is
    /// their wires and bus entries that show it.
    pub fn colored_nets(&self, netlist: &Netlist, sheet: &Path) -> Vec<Colored> {
        let colors: HashMap<String, Rgb> = self
            .net_colors
            .iter()
            .map(|(name, color)| (name.to_uppercase(), *color))
            .collect();
        let mut found: BTreeMap<Rgb, HashSet<u32>> = BTreeMap::new();
        let mut page = None;
        for net in &netlist.nets {
            let Some(color) = colors.get(&net.name.to_uppercase()) else {
                continue;
            };
            for (instance, number) in &net.parts {
                let (path, document) = &netlist.documents[netlist.sheets[*instance].document];
                if path != sheet {
                    continue;
                }
                let own = &document.pages[0];
                page = Some(own);
                let objects = own.nets.get(*number as usize).map(|n| &n.objects);
                let objects = objects.into_iter().flatten().copied();
                found.entry(*color).or_default().extend(objects);
            }
        }
        let Some(page) = page else { return Vec::new() };
        let nets = found.into_iter().map(|(color, objects)| Colored {
            color,
            objects: Vec::new(),
            lines: lines_of(page, &objects),
        });
        nets.collect()
    }

    /// Gives nets a color, or takes it away, without writing it.
    pub fn color_nets(&mut self, changes: &[(String, Option<Rgb>)]) {
        let own = &mut self.net_colors;
        for (name, color) in changes {
            let is_it = |(own, _): &(String, Rgb)| own.eq_ignore_ascii_case(name);
            match (own.iter().position(is_it), color) {
                (Some(at), Some(color)) => own[at].1 = *color,
                (None, Some(color)) => own.push((name.clone(), *color)),
                (_, None) => own.retain(|own| !is_it(own)),
            }
        }
    }

    /// Gives nets a color, or takes it away. The version before goes to `History`.
    pub fn save_net_colors(path: &Path, changes: &[(String, Option<Rgb>)]) -> Result<()> {
        let bytes = std::fs::read(path)?;
        let mut project = Self::parse(path, &decode(&bytes))?;
        let old = project.net_colors.clone();
        project.color_nets(changes);
        let wanted = project.net_colors;
        if wanted == old {
            return Ok(());
        }
        let changed = with_colors(&bytes, &wanted)?;
        // It has to be what was wanted, or the file stays as it is.
        if Self::parse(path, &decode(&changed))?.net_colors != wanted {
            return Err(Error::Setting);
        }
        crate::save::replace(path, &changed)?;
        Ok(())
    }
}

/// The section of project files with what is known about nets.
const SECTION: &str = "NetInfos";

/// Reads `Net3=NetName=GND|NetColor=$001D7638`.
pub(crate) fn read(value: &str) -> Option<(String, Rgb)> {
    let fields = value.split('|').filter_map(|f| f.split_once('='));
    let fields: Vec<_> = fields.collect();
    let get = |key: &str| {
        let own = fields.iter().find(|(k, _)| k.eq_ignore_ascii_case(key));
        own.map(|(_, value)| value.trim())
    };
    let number = u32::from_str_radix(get("NetColor")?.trim_start_matches('$'), 16).ok()?;
    Some((get("NetName")?.to_owned(), from_number(number)))
}

pub(crate) fn is_section(title: &str) -> bool {
    title.eq_ignore_ascii_case(SECTION)
}

/// The file with other colors. Lines with something else in this section stay.
fn with_colors(bytes: &[u8], wanted: &[(String, Rgb)]) -> Result<Vec<u8>> {
    let mut file = Lines::of(bytes);
    let mut lines = Vec::new();
    for (i, (name, color)) in wanted.iter().enumerate() {
        if name.contains(['|', '\r', '\n']) {
            return Err(Error::Setting);
        }
        let value = format!("NetName={name}|NetColor=${:08X}", to_number(*color));
        lines.push(file.line(&format!("Net{}", i + 1), &value)?);
    }
    file.set_lines(SECTION, &lines, |line| {
        let line = decode(line);
        line.split_once('=')
            .is_some_and(|(_, value)| read(value).is_some())
    });
    Ok(file.lines.concat())
}
