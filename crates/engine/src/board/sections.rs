//! What the Properties panel says about the objects of a board or footprint.

use super::draw::region_kind;
use super::*;

/// Choices for a region's Kind row in Properties. `3` marks `ISBOARDCUTOUT=TRUE` with `KIND=0`.
const REGION_KINDS: &[(i32, &str)] = &[
    (0, "Copper"),
    (1, "Polygon Pour Cutout"),
    (3, "Board Cutout"),
    (4, "Cavity"),
];

/// What a keepout keeps out, to be chosen. Records of older files have no place for that.
pub(super) fn restriction_section(parts: &Parts, item: &Item) -> Option<Section> {
    let keeps = |layer: i32, is_keepout: bool| is_keepout || layer == KEEP_OUT;
    let (is_keepout, is_newer) = match *item {
        Item::Track(i) => (
            keeps(parts.tracks[i].layer, parts.tracks[i].is_keepout),
            false,
        ),
        Item::Arc(i) => (keeps(parts.arcs[i].layer, parts.arcs[i].is_keepout), false),
        Item::Fill(i) => (
            keeps(parts.fills[i].layer, parts.fills[i].is_keepout),
            false,
        ),
        // These have fields with names, which can be added.
        Item::Region(i) => {
            let region = &parts.regions[i];
            let is_keepout = keeps(region.layer, region.is_keepout);
            (is_keepout && !region.is_board_cutout, true)
        }
        _ => return None,
    };
    let bits = restrictions(parts, item);
    if !is_keepout || bits.is_none() && !is_newer {
        return None;
    }
    let bits = bits.unwrap_or(keeps_out::EVERYTHING);
    let section = Section::new("Keepout Restrictions");
    Some(
        keeps_out::NAMES
            .iter()
            .fold(section, |section, (bit, name, key)| {
                section.flag(name, bits & bit != 0).key(key)
            }),
    )
}

/// The net of an object, which can be any of the board's.
#[derive(Clone, Copy)]
struct Nets<'a> {
    page: &'a Page,
    object: u32,
    /// How many of the nets are the board's own. The others are of boards inside it.
    own: usize,
}

impl Nets<'_> {
    fn row(self, section: Section) -> Section {
        let object = self.page.object(self.object);
        // Footprints in a library have no nets.
        if self.own == 0 || object.is_none_or(|o| o.record.is_none()) {
            return section.net(self.page.net_name(self.object));
        }
        let net = object.and_then(|o| o.net).map_or(-1, |n| n as i32);
        // Page supplies the menu once for the whole column.
        section.choice("Net", "Net", net, &[])
    }
}

impl Board {
    /// What the Properties panel says about an object.
    pub(super) fn sections_of(&self, page: &Page, object: u32) -> Vec<Section> {
        let parts = &self.parts;
        let own = self.own_nets;
        let net = Nets { page, object, own };
        let owner = page
            .object(object)
            .and_then(|o| page.object(o.owner?))
            .map(|o| &*o.name);
        let general = Section::new("Properties").some_text("Component", owner);
        let Some(item) = self.items.get(object as usize) else {
            return Vec::new();
        };
        match *item {
            Item::Component(i) => self.component_sections(page, object, &parts.components[i]),
            ref item @ (Item::Track(_) | Item::Arc(_)) if parts.polygon_of(item).is_some() => {
                let polygon = parts.polygon_of(item).map(|p| &parts.polygons[p]);
                polygon.map_or_else(Vec::new, |p| self.polygon_sections(&net, p))
            }
            Item::Track(i) => {
                let track = &parts.tracks[i];
                let (dx, dy) = (
                    (track.end.x - track.start.x).to_mils(),
                    (track.end.y - track.start.y).to_mils(),
                );
                vec![
                    general
                        .with(|s| net.row(s))
                        .with(|s| self.layer(s, layers::of_object(track.layer, track.layer_v7)))
                        .point("Start", track.start)
                        .key("Start")
                        .point("End", track.end)
                        .key("End")
                        .length("Width", track.width)
                        .key("Width")
                        .row("Length", crate::Value::Length(dx.hypot(dy)))
                        .flag("Locked", track.is_locked)
                        .key("Locked")
                        .flag("Keepout", track.is_keepout)
                        .key("Keepout"),
                ]
            }
            Item::Arc(i) => {
                let arc = &parts.arcs[i];
                vec![
                    general
                        .with(|s| net.row(s))
                        .with(|s| self.layer(s, layers::of_object(arc.layer, arc.layer_v7)))
                        .point("Center", arc.center)
                        .key("Location")
                        .length("Radius", arc.radius)
                        .key("Radius")
                        .length("Width", arc.width)
                        .key("Width")
                        .angle("Start Angle", arc.start_angle)
                        .key("StartAngle")
                        .angle("End Angle", arc.end_angle)
                        .key("EndAngle")
                        .flag("Locked", arc.is_locked)
                        .key("Locked")
                        .flag("Keepout", arc.is_keepout)
                        .key("Keepout"),
                ]
            }
            Item::Pad(i) => self.pad_sections(general, net, &parts.pads[i]),
            Item::Via(i) => {
                let via = &parts.vias[i];
                vec![
                    general
                        .with(|s| net.row(s))
                        .text("From", self.info.name(via.start_layer))
                        .text("To", self.info.name(via.end_layer))
                        .point("Location", via.location)
                        .key("Location")
                        .length("Diameter", via.diameter)
                        .key("Diameter")
                        .length("Hole Size", via.hole_size)
                        .key("HoleSize")
                        .flag("Tented Top", via.is_tenting_top)
                        .key("TentedTop")
                        .flag("Tented Bottom", via.is_tenting_bottom)
                        .key("TentedBottom")
                        .flag("Locked", via.is_locked)
                        .key("Locked"),
                ]
            }
            Item::Text(i) => {
                let text = &parts.texts[i];
                let font = match text.text_kind {
                    PcbTextKind::Stroke => format!("Stroke, {:?}", text.stroke_font),
                    PcbTextKind::TrueType => {
                        let name = text.font_name.as_deref().unwrap_or("Arial");
                        format!("TrueType, {}", name.trim_matches('"'))
                    }
                    PcbTextKind::BarCode => "Barcode".to_owned(),
                };
                vec![
                    general
                        .text("Text", self.shown_text(text))
                        .key("Text")
                        .with(|s| self.layer(s, layers::of_object(text.layer, text.layer_v7)))
                        .point("Location", text.location)
                        .key("Location")
                        .angle("Rotation", text.rotation)
                        .key("Rotation")
                        .length("Text Height", text.height)
                        .key("Height")
                        .length("Stroke Width", text.stroke_width)
                        .key("StrokeWidth")
                        .text("Font", font)
                        .flag("Mirrored", text.is_mirrored)
                        .key("Mirrored")
                        .flag("Locked", text.is_locked)
                        .key("Locked"),
                ]
            }
            Item::Fill(i) => {
                let fill = &parts.fills[i];
                vec![
                    general
                        .with(|s| net.row(s))
                        .with(|s| self.layer(s, fill.layer))
                        .point("Corner 1", fill.corner1)
                        .key("Corner1")
                        .point("Corner 2", fill.corner2)
                        .key("Corner2")
                        .angle("Rotation", fill.rotation)
                        .key("Rotation")
                        .flag("Locked", fill.is_locked)
                        .key("Locked")
                        .flag("Keepout", fill.is_keepout)
                        .key("Keepout"),
                ]
            }
            Item::Region(i) => {
                let region = &parts.regions[i];
                let corners = region.outline.len().to_string();
                let polygon = Link::of(region).polygon.and_then(|p| parts.polygons.get(p));
                if let Some(polygon) = polygon {
                    return self.polygon_sections(&net, polygon);
                }
                let kind = if region.is_teardrop {
                    None
                } else if region.is_board_cutout {
                    Some(3)
                } else {
                    match region.kind {
                        RegionKind::Copper => Some(0),
                        RegionKind::PolygonCutout => Some(1),
                        RegionKind::Cavity => Some(4),
                        RegionKind::DashedOutline | RegionKind::Unknown(_) => None,
                    }
                };
                vec![
                    general
                        .with(|s| net.row(s))
                        .with(|s| match kind {
                            Some(value) => s.choice("Kind", "Kind", value, REGION_KINDS),
                            None => s.text("Kind", region_kind(region)),
                        })
                        .with(|s| self.layer(s, region.layer))
                        .some_text("Name", region.name.as_deref())
                        .text("Vertices", corners)
                        .text("Holes", region.holes.len().to_string())
                        .flag("Locked", region.is_locked)
                        .key("Locked")
                        .flag("Keepout", region.is_keepout)
                        .key("Keepout"),
                ]
            }
            Item::Polygon(i) => self.polygon_sections(&net, &parts.polygons[i]),
            Item::Room(rule) => self.room_sections(page, object, rule),
            Item::Array(at) => self.array_sections(at),
            Item::Dimension(at) => self.dimension_sections(at),
            Item::Body(i) => {
                let body = &parts.bodies[i];
                let has_model = body.model_type == solid::WITH_MODEL;
                let general = general
                    .some_text("Identifier", body.name.as_deref())
                    .some_text("Model", body.model_name.as_deref())
                    .with(|s| match has_model {
                        true => s
                            .angle("Rotation X", body.model_3d_rot_x)
                            .key("MODEL.3D.ROTX")
                            .angle("Rotation Y", body.model_3d_rot_y)
                            .key("MODEL.3D.ROTY")
                            .angle("Rotation Z", body.model_3d_rot_z)
                            .key("MODEL.3D.ROTZ"),
                        false => s,
                    })
                    .length("Standoff Height", body.standoff_height)
                    .key("STANDOFFHEIGHT")
                    .length("Overall Height", body.overall_height)
                    .with(|s| match has_model {
                        // It is as high as its model is.
                        true => s,
                        false => s.key("OVERALLHEIGHT"),
                    })
                    .flag("Locked", body.is_locked)
                    .key("Locked");
                vec![general]
            }
        }
    }

    fn array_sections(&self, at: usize) -> Vec<Section> {
        let fields = &self.arrays[at].fields;
        let get = |key: &str| fields.get(key).unwrap_or_default();
        let mils = |key: &str| pcb::mils_of(fields, key);
        let [across, up] = pcb::margins(fields);
        vec![
            Section::new("Embedded Board Array")
                .row(
                    "Location",
                    crate::properties::Value::Point([mils("X"), mils("Y")]),
                )
                .key("Location")
                .angle("Rotation", get("ROTATION").trim().parse().unwrap_or(0.0))
                .key("Rotation")
                .text("PCB Document", get("DOCUMENTPATH"))
                .text("Column Count", get("COLCOUNT"))
                .key("Columns")
                .text("Row Count", get("ROWCOUNT"))
                .key("Rows")
                .row(
                    "Column Spacing",
                    crate::properties::Value::Length(mils("COLSPACING")),
                )
                .key("ColumnSpacing")
                .row(
                    "Row Spacing",
                    crate::properties::Value::Length(mils("ROWSPACING")),
                )
                .key("RowSpacing")
                .row("Column Margin", crate::properties::Value::Length(across))
                .key("ColumnMargin")
                .row("Row Margin", crate::properties::Value::Length(up))
                .key("RowMargin")
                .flag("Locked", get("LOCKED").eq_ignore_ascii_case("TRUE"))
                .key("Locked")
                .flag("Mirrored", get("MIRROR").eq_ignore_ascii_case("TRUE")),
        ]
    }

    fn room_sections(&self, page: &Page, object: u32, rule: usize) -> Vec<Section> {
        let Some(room) = self.room(rule) else {
            return Vec::new();
        };
        let get = |key: &str| room.fields.get(key).unwrap_or_default();
        let is_outside = get("CONFINEMENTSTYLE").trim() == "ConfineOut";
        let count = self.components_of_room(page, object).len();
        vec![
            Section::new("Room")
                .text("Name", &room.name)
                .key("RoomName")
                .text("Object Match", get("SCOPE1EXPRESSION"))
                .key("Scope")
                .choice(
                    "Layer",
                    "Layer",
                    room.layer,
                    &[(1, "Top Layer"), (32, "Bottom Layer")],
                )
                .choice(
                    "Keep Objects",
                    "Confinement",
                    i32::from(is_outside),
                    &[(0, "Inside"), (1, "Outside")],
                )
                .flag("Room Locked", room.is_on("LOCKED"))
                .key("Locked")
                .flag("Components Locked", room.is_on("LOCKCOMPONENTS"))
                .key("ComponentsLocked")
                .text("Components", count.to_string()),
        ]
    }

    fn polygon_sections(&self, net: &Nets, polygon: &Polygon) -> Vec<Section> {
        let settings = pour::Settings::of(polygon);
        let copper = self.items.iter().filter_map(|i| self.parts.polygon_of(i));
        let pieces = copper.filter(|p| std::ptr::eq(&self.parts.polygons[*p], polygon));
        let styles = [
            (0, "Don't Pour Over Same Net Objects"),
            (1, "Pour Over All Same Net Objects"),
            (2, "Pour Over Same Net Polygons Only"),
        ];
        let general = Section::new("Polygon Pour")
            .with(|s| net.row(s))
            .with(|s| self.layer(s, polygon.layer))
            .text("Name", polygon_name(polygon).unwrap_or_default())
            .key("PolygonName");
        let modes = [
            (0, "Solid (Copper Regions)"),
            (1, "Hatched (Tracks/Arcs)"),
            (2, "None (Outlines Only)"),
        ];
        let mode = match settings.style {
            pour::Style::Solid => 0,
            pour::Style::Hatched(_) => 1,
            pour::Style::None => 2,
        };
        let hatches = [
            (0, "90 Degree"),
            (1, "45 Degree"),
            (2, "Horizontal"),
            (3, "Vertical"),
        ];
        let fill = Section::new("Fill Mode")
            .choice("Fill", "FillMode", mode, &modes)
            .with(|s| match settings.style {
                pour::Style::Solid => s,
                _ => s
                    .length("Track Width", Coord::from_mils(settings.width))
                    .key("HatchWidth")
                    .length("Min Prim Length", Coord::from_mils(settings.shortest))
                    .key("HatchLength"),
            })
            .with(|s| match settings.style {
                pour::Style::Hatched(hatch) => {
                    let at = pour::Hatch::ALL.iter().position(|h| *h == hatch);
                    s.length("Grid Size", Coord::from_mils(settings.grid))
                        .key("HatchGrid")
                        .choice("Hatch Mode", "HatchMode", at.unwrap_or(0) as i32, &hatches)
                }
                _ => s,
            })
            .choice("Pour Over", "PourOver", settings.over as i32, &styles)
            .flag("Remove Dead Copper", settings.remove_dead)
            .key("RemoveDead")
            .flag("Remove Islands", settings.island > 0.0)
            .key("RemoveIslands")
            .flag("Remove Necks", settings.neck > 0.0)
            .key("RemoveNecks")
            .with(|s| match settings.neck > 0.0 {
                true => s
                    .length("Less Than", Coord::from_mils(settings.neck))
                    .key("NeckWidth"),
                false => s,
            })
            .text("Pieces", pieces.count().to_string());
        vec![general, fill]
    }

    fn component_sections(&self, page: &Page, object: u32, c: &Component) -> Vec<Section> {
        let name = page
            .object(object)
            .map(|o| o.name.clone())
            .unwrap_or_default();
        let general = Section::new("General")
            .text("Designator", name)
            .some_text("Comment", c.comment.as_deref())
            .some_text("Description", c.source_description.as_deref())
            .some_text("Design Item ID", c.source_comp_design_item_id.as_deref());
        let location = Section::new("Location")
            .point("(X/Y)", CoordPoint::new(c.x, c.y))
            .key("Location")
            .angle("Rotation", c.rotation)
            .key("Rotation")
            .text("Layer", self.info.name(c.layer))
            .flag("Designator Visible", c.name_on)
            .key("NameOn")
            .flag("Comment Visible", c.comment_on)
            .key("CommentOn")
            .flag("Primitives Locked", c.primitive_lock)
            .key("PrimitivesLocked")
            .flag("Locked", self.is_locked(object))
            .key("Locked");
        let footprint = Section::new("Footprint")
            .some_text("Name", c.pattern.as_deref())
            .some_text("Library", c.source_footprint_library.as_deref())
            .some_text("Description", c.footprint_description.as_deref())
            .length("Height", c.height);
        let pads = page
            .objects
            .iter()
            .filter(|o| o.owner == Some(object) && o.kind == "Pad");
        let pads = pads.fold(Section::new("Pads"), |section, pad| {
            let number = pad.name.rsplit_once('-').map_or(&*pad.name, |(_, n)| n);
            match pad.net.and_then(|n| page.nets.get(n as usize)) {
                Some(net) => section.row(number, crate::Value::Net(net.name.clone())),
                None => section.text(number, "No Net"),
            }
        });
        vec![general, location, footprint, pads]
    }

    fn pad_sections(&self, general: Section, net: Nets, pad: &Pad) -> Vec<Section> {
        let general = general
            .text("Designator", pad.designator.as_deref().unwrap_or_default())
            .key("Designator")
            .with(|s| net.row(s))
            .with(|s| self.layer(s, pad.layer))
            .point("Location", pad.location)
            .key("Location")
            .angle("Rotation", pad.rotation)
            .key("Rotation")
            .flag("Locked", pad.is_locked)
            .key("Locked");
        let shape = Section::new("Pad Stack")
            .choice("Shape", "Shape", pad.shape_top.into(), SHAPES)
            .length("Size X", pad.size_top.x)
            .key("SizeX")
            .length("Size Y", pad.size_top.y)
            .key("SizeY");
        let shape = match pad.shape_top {
            PadShape::RoundedRectangle => {
                let corner = pad.corner_radius_percentage;
                let mut choices: Vec<_> = (0..=20).map(|n| n * 5).collect();
                choices.push(corner);
                choices.sort_unstable();
                choices.dedup();
                let names: Vec<_> = choices.iter().map(|n| (*n, format!("{n}%"))).collect();
                let choices: Vec<_> = names.iter().map(|(n, text)| (*n, &**text)).collect();
                shape.choice("Corner Radius", "Corner", corner, &choices)
            }
            _ => shape,
        };
        let mut sections = vec![general, shape];
        if pad.hole_size.to_raw() > 0 || pad.layer == layers::MULTI {
            let mut hole = Section::new("Hole")
                .choice("Shape", "HoleShape", pad.hole_type.into(), HOLES)
                .length("Hole Size", pad.hole_size)
                .key("HoleSize");
            if pad.hole_type == PadHoleType::Slot {
                hole = hole
                    .length("Length", Coord::from_raw(pad.hole_slot_length))
                    .key("HoleLength");
            }
            sections.push(hole.flag("Plated", pad.is_plated).key("Plated"));
        }
        {
            let masks = Section::new("Mask Expansion");
            let mask = |section: Section, name, key, mode, value| match mode {
                MaskExpansionMode::Manual => section.length(name, value).key(key),
                // The rules' value, which becomes the pad's own once it is changed.
                _ => section.length(name, Coord::from_mils(4.0)).key(key),
            };
            let paste = match pad.paste_mask_expansion_mode {
                MaskExpansionMode::Manual => pad.paste_mask_expansion,
                _ => Coord::ZERO,
            };
            let masks = masks.length("Paste Mask", paste).key("PasteMask");
            let (mode, value) = (pad.solder_mask_expansion_mode, pad.solder_mask_expansion);
            sections.push(mask(masks, "Solder Mask", "SolderMask", mode, value));
        }
        sections
    }

    /// The layer an object is on, which can be changed in a library.
    pub(super) fn layer(&self, section: Section, layer: i32) -> Section {
        let mut choices = vec![(layers::MULTI, self.info.name(layers::MULTI))];
        let others = (layers::TOP..=layers::TOP).chain(layers::BOTTOM..=layers::BOTTOM_SOLDER);
        let others = others.chain([56]).chain(57..=72);
        // A board has only some of them.
        let used = |id: &i32| self.footprint.is_some() || *id == layer || self.info.has(*id);
        let inner = (2..layers::BOTTOM).filter(|_| self.footprint.is_none());
        let others = others.chain(inner).filter(used);
        choices.extend(others.map(|id| (id, self.info.name(id))));
        let choices: Vec<_> = choices.iter().map(|(id, name)| (*id, &**name)).collect();
        section.choice("Layer", "Layer", layer, &choices)
    }

    /// Special strings stay as their original expressions in Properties so they can be edited
    /// and preserved on save.
    fn shown_text(&self, text: &Text) -> String {
        if !text.text.is_empty() {
            text.text.clone()
        } else {
            text.converted_string.clone().unwrap_or_default()
        }
    }
}

const SHAPES: &[(i32, &str)] = &[
    (1, "Round"),
    (2, "Rectangular"),
    (3, "Octagonal"),
    (9, "Rounded Rectangle"),
];

const HOLES: &[(i32, &str)] = &[(0, "Round"), (1, "Square"), (2, "Slot")];
