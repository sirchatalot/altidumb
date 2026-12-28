//! Polygons: their settings, which are fields, and their copper, which is regions.

use std::collections::BTreeSet;

use altium_io::{Params, Record};

use super::{Board, Id, POLYGON, POLYGONS, Thing, build, set_link};
use crate::edit::{Fault, FieldValue};
use crate::footprint::{kind, mil, region_layer_name, scientific};
use crate::library::Outcomes;
use crate::symbol::raw;
use crate::{ItemKind, NewItem};

/// An outline and its holes, in mils.
type Area = Vec<Vec<[f64; 2]>>;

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
        if id.0 != kind::REGION {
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
            _ => known = false,
        })?;
        known
            .then_some(())
            .ok_or_else(|| Fault::Field(key.to_owned()))
    }

    /// Replaces the copper of polygons. Returns what to select.
    pub fn replace_pours(&mut self, pours: &[(usize, i32, Vec<Area>)]) -> Outcomes<Vec<Id>> {
        let polygons: BTreeSet<_> = pours.iter().map(|(polygon, ..)| *polygon).collect();
        let mut old = Vec::new();
        for polygon in &polygons {
            old.extend(self.members(super::IN_POLYGON, *polygon)?);
        }
        self.remove(&old)?;
        let (mut copper, mut select) = (Vec::new(), Vec::new());
        for (polygon, layer, areas) in pours {
            for (number, area) in areas.iter().enumerate() {
                copper.push(poured(*polygon, *layer, number, area)?);
            }
            if areas.is_empty() {
                select.push(Id(POLYGON, *polygon));
            }
            self.change_fields(POLYGONS, *polygon, |fields| {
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
        select.extend(self.add(copper)?);
        Ok(select)
    }
}

/// A region of poured copper.
fn poured(polygon: usize, layer: i32, number: usize, area: &Area) -> Outcomes<Thing> {
    let outline = area.first().ok_or(Fault::Points)?;
    let item = NewItem {
        kind: ItemKind::Region,
        points: outline.clone(),
        motions: Vec::new(),
        fields: vec![("Layer".to_owned(), FieldValue::Choice(layer))],
    };
    let mut thing = build(&item)?;
    let shape = &mut thing.shape;
    shape.change_params(|p| p.set("SUBPOLYINDEX", &number.to_string()));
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
    set_link(&mut thing.shape, super::IN_POLYGON, Some(polygon));
    Ok(thing)
}
