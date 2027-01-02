//! Polygons: their settings, which are fields, and their copper, which is regions.

use std::collections::BTreeSet;

use altium_io::{Params, Record};
use serde::{Deserialize, Serialize};

use super::contour::Contour;
use super::{Board, Id, POLYGON, POLYGONS, Thing, build, set_link};
use crate::board::pour::{Fill, Hatch, Settings, Style};
use crate::edit::{Fault, FieldValue};
use crate::footprint::{kind, mil, region_layer_name, scientific};
use crate::library::Outcomes;
use crate::symbol::{Motion, raw};
use crate::{ItemKind, NewItem};

/// An outline and its holes, in mils.
type Area = Vec<Vec<[f64; 2]>>;

/// What the list of polygons says about one, and what of it can be changed there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PolygonEntry {
    /// Its position among the polygons.
    pub index: usize,
    pub name: String,
    pub layer: i32,
    pub net: Option<String>,
    /// Lower numbers are poured first.
    pub order: i32,
    /// Put away: without copper, and not drawn.
    pub shelved: bool,
    pub locked: bool,
    /// Whether the rule check leaves it out while editing.
    pub ignore_violations: bool,
    /// Whether its copper isn't that of its outline any more. In a change, it is poured again.
    #[serde(default)]
    pub modified: bool,
    /// The area of its outline, in square mils.
    #[serde(default)]
    pub area: f64,
}

/// What the type of a polygon says if it is a part of an internal plane.
pub(crate) const SPLIT_PLANE: &str = "Split Plane";

/// Where the number of holes is in a region.
const HOLES: usize = 14;

fn flag(on: bool) -> &'static str {
    if on { "TRUE" } else { "FALSE" }
}

/// Names of polygons are the numbers of their letters.
fn spelled(name: &str) -> String {
    let letters: Vec<_> = name.chars().map(|c| u32::from(c).to_string()).collect();
    letters.join(",")
}

/// A polygon without its copper, and the name of its net.
#[derive(Debug, Clone)]
pub(crate) struct CopiedPolygon {
    fields: Params,
    net: Option<String>,
}

impl Board<'_> {
    pub fn polygons(&mut self) -> Outcomes<Vec<Params>> {
        let list = self.list(POLYGONS)?;
        let fields = list.items.iter().map(|r| {
            let fields = r.params();
            fields.unwrap_or_else(|| Params::parse(b""))
        });
        Ok(fields.collect())
    }

    /// The polygon itself, for its copper.
    pub fn polygon_of(&mut self, id: Id) -> Outcomes<Id> {
        if !matches!(id.0, kind::REGION | kind::TRACK | kind::ARC) {
            return Ok(id);
        }
        let polygon = self.thing(id)?.polygon();
        Ok(polygon.map_or(id, |p| Id(POLYGON, p)))
    }

    /// Adds a polygon without copper.
    pub fn add_polygon(&mut self, points: &[[f64; 2]]) -> Outcomes<Id> {
        if points.len() < 3 {
            return Err(Fault::Points);
        }
        let others = self.polygons()?;
        let order = |p: &Params| p.get("POURINDEX")?.trim().parse::<i32>().ok();
        let order = others.iter().filter_map(order).max().map_or(0, |o| o + 1);
        let keepout = if self.is_newer()? {
            "KEEPOUT=FALSE|"
        } else {
            ""
        };
        let mut text = format!(
            "SELECTION=FALSE|LAYER=TOP|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|{keepout}\
             UNIONINDEX=0|PRIMITIVELOCK=TRUE|POLYGONTYPE=Polygon|POUROVER=TRUE|REMOVEDEAD=FALSE|\
             GRIDSIZE=20mil|TRACKWIDTH=8mil|HATCHSTYLE=Solid|USEOCTAGONS=FALSE|MINPRIMLENGTH=3mil"
        );
        let zero = scientific(0.0);
        for (i, [x, y]) in points.iter().chain(points.first()).enumerate() {
            text += &format!(
                "|KIND{i}=0|VX{i}={}|VY{i}={}|CX{i}=0mil|CY{i}=0mil|SA{i}={zero}|EA{i}={zero}|R{i}=0mil",
                mil(*x),
                mil(*y)
            );
        }
        let name = spelled(&format!("Polygon_{}", others.len() + 1));
        text += &format!(
            "|SHELVED=FALSE|RESTORELAYER=UNKNOWN|RESTORENET=|REMOVEISLANDSBYAREA=TRUE|\
             REMOVENECKS=TRUE|AREATHRESHOLD=250000000000.000000|ARCRESOLUTION=0.5mil|\
             NECKWIDTHTHRESHOLD=5mil|POUROVERSTYLE=1|NAME={name}|POURINDEX={order}|\
             IGNOREVIOLATIONS=FALSE|AUTONAME=FALSE\0"
        );
        let record = Record::from_params(&Params::parse(text.as_bytes()));
        self.list(POLYGONS)?.items.push(record);
        self.add_guid(POLYGON, others.len());
        Ok(Id(POLYGON, others.len()))
    }

    pub fn copy_polygon(&mut self, at: usize) -> Outcomes<CopiedPolygon> {
        let fields = self.fields(POLYGONS, at)?;
        let net = fields.get("NET").and_then(|n| n.trim().parse().ok());
        let net = match net {
            Some(net) => self.fields(super::NETS, net)?.get("NAME"),
            None => None,
        };
        Ok(CopiedPolygon { fields, net })
    }

    /// Adds a copy of a polygon. It has no copper yet.
    pub fn paste_polygon(
        &mut self,
        copied: &CopiedPolygon,
        motions: &[Motion],
        how: &super::PasteOptions,
    ) -> Outcomes<Id> {
        let corners = Contour::read(&copied.fields).points();
        let Id(_, at) = self.add_polygon(&corners)?;
        // What a new one has of its own.
        let new = self.fields(POLYGONS, at)?;
        let mut fields = copied.fields.clone();
        for key in ["NAME", "POURINDEX", "UNIONINDEX", "SHELVED"] {
            if let Some(value) = new.get(key).filter(|_| fields.has(key)) {
                fields.set(key, &value);
            }
        }
        // Like tracks, it has no net on a board without one of that name.
        let net = match copied.net.as_ref().filter(|_| how.keep_nets) {
            Some(name) => self.net_named(name)?,
            None => None,
        };
        match net {
            Some(net) => fields.set("NET", &net.to_string()),
            None => {
                fields.remove("NET");
            }
        }
        if let Some(layer @ 1..=32) = how.layer {
            fields.set("LAYER", &region_layer_name(layer as u8));
        }
        for motion in motions {
            super::place::move_polygon(&mut fields, *motion);
        }
        self.list(POLYGONS)?.items[at].set_params(&fields);
        Ok(Id(POLYGON, at))
    }

    /// Which copper belongs to polygons.
    pub fn poured(&mut self, polygons: &BTreeSet<usize>) -> Outcomes<Vec<Id>> {
        let mut found = Vec::new();
        for polygon in polygons {
            found.extend(self.members(super::IN_POLYGON, *polygon)?);
        }
        Ok(found)
    }

    pub(super) fn set_polygon_field(
        &mut self,
        at: usize,
        key: &str,
        value: &FieldValue,
    ) -> Outcomes<()> {
        let nets = self.list(super::NETS)?.items.len();
        let mut known = true;
        self.change_fields(POLYGONS, at, |fields| match (key, value) {
            ("Net", FieldValue::Choice(net)) => match usize::try_from(*net) {
                Ok(net) if net < nets => fields.set("NET", &net.to_string()),
                Ok(_) => known = false,
                Err(_) => {
                    fields.remove("NET");
                }
            },
            ("Layer", FieldValue::Choice(layer @ 1..=32)) => {
                fields.set("LAYER", &region_layer_name(*layer as u8));
            }
            ("PolygonName", FieldValue::Text(name)) => {
                fields.set("NAME", &spelled(name));
                fields.set("AUTONAME", "FALSE");
            }
            ("PourOver", FieldValue::Choice(style @ 0..=2)) => {
                fields.set("POUROVERSTYLE", &style.to_string());
                fields.set("POUROVER", flag(*style == 1));
            }
            ("RemoveDead", FieldValue::Flag(on)) => fields.set("REMOVEDEAD", flag(*on)),
            ("RemoveIslands", FieldValue::Flag(on)) => {
                fields.set("REMOVEISLANDSBYAREA", flag(*on));
            }
            ("RemoveNecks", FieldValue::Flag(on)) => fields.set("REMOVENECKS", flag(*on)),
            ("NeckWidth", FieldValue::Length(mils)) if *mils >= 0.0 => {
                fields.set("NECKWIDTHTHRESHOLD", &mil(*mils));
            }
            ("FillMode", FieldValue::Choice(mode @ 0..=2)) => {
                let old = Style::read(fields);
                let new = match mode {
                    0 => Style::Solid,
                    1 if old.is_hatched() => old,
                    1 => Style::Hatched(Hatch::Right),
                    _ => Style::None,
                };
                fields.set("HATCHSTYLE", new.name());
            }
            ("HatchMode", FieldValue::Choice(mode)) => match Hatch::ALL.get(*mode as usize) {
                Some(hatch) => fields.set("HATCHSTYLE", Style::Hatched(*hatch).name()),
                None => known = false,
            },
            ("HatchWidth", FieldValue::Length(mils)) if *mils >= 0.1 => {
                fields.set("TRACKWIDTH", &mil(*mils));
            }
            ("HatchGrid", FieldValue::Length(mils)) if *mils >= 1.0 => {
                fields.set("GRIDSIZE", &mil(*mils));
            }
            ("HatchLength", FieldValue::Length(mils)) if *mils >= 0.0 => {
                fields.set("MINPRIMLENGTH", &mil(*mils));
            }
            _ => known = false,
        })?;
        known
            .then_some(())
            .ok_or_else(|| Fault::Field(key.to_owned()))
    }

    /// Whether it is a polygon, and not the part of an internal plane.
    pub fn is_pour(fields: &Params) -> bool {
        !fields
            .get("POLYGONTYPE")
            .is_some_and(|t| t.trim() == SPLIT_PLANE)
    }

    pub fn contour(&mut self, polygon: usize) -> Outcomes<Contour> {
        Ok(Contour::read(&self.fields(POLYGONS, polygon)?))
    }

    pub fn change_contour(
        &mut self,
        polygon: usize,
        change: impl FnOnce(&mut Contour) -> Outcomes<()>,
    ) -> Outcomes<()> {
        let mut contour = self.contour(polygon)?;
        change(&mut contour)?;
        self.change_fields(POLYGONS, polygon, |fields| contour.write(fields))
    }

    /// Changes polygons to what a list says. Returns those that need to be poured again.
    pub fn set_polygons(&mut self, wanted: &[PolygonEntry]) -> Outcomes<BTreeSet<usize>> {
        let now = self.polygons()?;
        let mut stale = BTreeSet::new();
        let mut away = Vec::new();
        for entry in wanted {
            let old = now.get(entry.index).ok_or(Fault::Missing)?;
            let is_on = |key: &str| {
                let value = old.get(key);
                value.is_some_and(|v| v.trim().eq_ignore_ascii_case("TRUE"))
            };
            let order = old.get("POURINDEX").and_then(|o| o.trim().parse().ok());
            if is_on("SHELVED") != entry.shelved {
                if entry.shelved {
                    away.push(entry.index);
                } else {
                    stale.insert(entry.index);
                }
            }
            let is_moved = order != Some(entry.order);
            if (is_moved || entry.modified) && !entry.shelved {
                stale.insert(entry.index);
            }
            let name = super::polygon_name(old.get("NAME").as_deref());
            let flags = [
                ("SHELVED", entry.shelved),
                ("LOCKED", entry.locked),
                ("IGNOREVIOLATIONS", entry.ignore_violations),
            ];
            let changed: Vec<_> = flags
                .into_iter()
                .filter(|(k, on)| is_on(k) != *on)
                .collect();
            let is_renamed = name.as_deref().unwrap_or_default() != entry.name;
            if changed.is_empty() && !is_moved && !is_renamed {
                continue;
            }
            self.change_fields(POLYGONS, entry.index, |fields| {
                for (key, on) in changed {
                    fields.set(key, flag(on));
                }
                if is_moved {
                    fields.set("POURINDEX", &entry.order.to_string());
                }
                if is_renamed {
                    fields.set("NAME", &spelled(&entry.name));
                    fields.set("AUTONAME", "FALSE");
                }
            })?;
        }
        let mut copper = Vec::new();
        for polygon in away {
            copper.extend(self.members(super::IN_POLYGON, polygon)?);
        }
        self.remove(&copper)?;
        Ok(stale)
    }

    /// Replaces the copper of polygons. Returns that of the `wanted` ones, or themselves if they
    /// have none.
    pub fn replace_pours(
        &mut self,
        pours: &[(Settings, Fill)],
        wanted: &BTreeSet<usize>,
    ) -> Outcomes<Vec<Id>> {
        let nets = self.list(super::NETS)?.items.len();
        let own = |settings: &Settings| settings.polygon.ok_or(Fault::NoPolygon);
        let polygons = pours.iter().map(|(settings, _)| own(settings));
        let polygons = polygons.collect::<Result<BTreeSet<_>, _>>()?;
        let mut old = Vec::new();
        for polygon in &polygons {
            old.extend(self.members(super::IN_POLYGON, *polygon)?);
        }
        self.remove(&old)?;
        let (mut copper, mut select) = (Vec::new(), Vec::new());
        let mut owners = Vec::new();
        for (settings, fill) in pours {
            let polygon = own(settings)?;
            for (number, area) in fill.areas.iter().enumerate() {
                copper.push(poured(polygon, settings.layer, number, area)?);
            }
            for (ends, width) in &fill.lines {
                let net = settings.net.map(|n| n as usize).filter(|n| *n < nets);
                copper.push(hatched(polygon, settings.layer, net, *ends, *width)?);
            }
            owners.resize(copper.len(), polygon);
            if fill.areas.is_empty() && fill.lines.is_empty() && wanted.contains(&polygon) {
                select.push(Id(POLYGON, polygon));
            }
            self.change_fields(POLYGONS, polygon, |fields| {
                let states = [
                    ("SHELVED", "FALSE"),
                    ("POURED", "TRUE"),
                    ("COPPERINVALID", "FALSE"),
                    ("COPPERINVALIDATE", "FALSE"),
                ];
                // Older files don't have all of these.
                for (key, value) in states {
                    if fields.has(key) {
                        fields.set(key, value);
                    }
                }
            })?;
        }
        let added = self.add(copper)?.into_iter().zip(owners);
        select.extend(added.filter(|(_, o)| wanted.contains(o)).map(|(id, _)| id));
        Ok(select)
    }
}

/// A track of a hatched polygon.
fn hatched(
    polygon: usize,
    layer: i32,
    net: Option<usize>,
    ends: [[f64; 2]; 2],
    width: f64,
) -> Outcomes<Thing> {
    let item = NewItem {
        kind: ItemKind::Track,
        points: ends.to_vec(),
        motions: Vec::new(),
        fields: vec![
            ("Layer".to_owned(), FieldValue::Choice(layer)),
            ("Width".to_owned(), FieldValue::Length(width)),
        ],
    };
    let mut thing = build(&item)?;
    thing.set_links(net, Some(polygon), None);
    Ok(thing)
}

/// A region of poured copper.
fn poured(polygon: usize, layer: i32, number: usize, area: &Area) -> Outcomes<Thing> {
    let mut thing = region_of(layer, area)?;
    let shape = &mut thing.shape;
    shape.change_params(|p| p.set("SUBPOLYINDEX", &number.to_string()));
    set_link(shape, super::IN_POLYGON, Some(polygon));
    Ok(thing)
}

/// A region with holes.
pub(crate) fn region_of(layer: i32, area: &Area) -> Outcomes<Thing> {
    let outline = area.first().ok_or(Fault::Points)?;
    let item = NewItem {
        kind: ItemKind::Region,
        points: outline.clone(),
        motions: Vec::new(),
        fields: vec![("Layer".to_owned(), FieldValue::Choice(layer))],
    };
    let mut thing = build(&item)?;
    let shape = &mut thing.shape;
    let holes = &area[1..];
    let count = u16::try_from(holes.len()).map_err(|_| Fault::Points)?;
    shape.put(HOLES, &count.to_le_bytes());
    let data = shape.main_mut();
    for hole in holes {
        data.extend((hole.len() as u32).to_le_bytes());
        for value in hole.iter().flatten() {
            data.extend(f64::from(raw(*value)).to_le_bytes());
        }
    }
    Ok(thing)
}
