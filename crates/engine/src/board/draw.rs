//! Draws the objects of boards and footprints, one kind at a time.

use std::collections::HashSet;

use super::*;

/// The gray around the board, which also shows through its cutouts.
const OUTSIDE: [u8; 3] = [51; 3];

const LABEL_FONT: Font = Font {
    family: "Arial",
    bold: false,
    italic: false,
};

/// In mils, so that labels on big pads don't hide the board.
const LARGEST_LABEL: f32 = 40.0;

/// How wide the rim of a keepout is.
const RIM: f32 = 1.0;

/// How far masks reach past their pads, unless a pad says otherwise.
#[derive(Debug, Clone, Copy)]
pub(super) struct Expansions {
    pub solder: f64,
    pub via_solder: f64,
    pub paste: f64,
}

/// What all objects of a board or footprint are drawn with.
pub(super) struct Common<'a> {
    pub parts: &'a Parts,
    pub nets: &'a [altium::pcb::Net],
    /// The numbers of nets by their names.
    pub numbers: HashMap<&'a str, u32>,
    /// What components are called, in the order of their records.
    pub names: &'a [String],
    /// Pads whose shape is a region.
    pub custom: &'a HashSet<usize>,
    pub expansions: Expansions,
    pub info: &'a BoardLayers,
    pub context: &'a crate::special::Context,
    pub layer_count: usize,
    pub records: Numbering,
}

/// Which records objects are.
pub(super) enum Numbering {
    /// On a board, by their place in their list.
    Board,
    /// On a panel, where the boards in it add objects that have no record here. This is how many of each kind do.
    Panel(HashMap<u8, usize>),
    /// In a library, where the objects of each kind are. The first record is the footprint's name.
    Footprint(HashMap<u8, Vec<u32>>),
}

impl Numbering {
    pub fn of_footprint(footprint: &Component) -> Self {
        let mut records: HashMap<u8, Vec<u32>> = HashMap::new();
        let order = footprint.primitive_order.iter();
        for (kind, record) in order.zip(&footprint.primitive_records) {
            let list = records.entry(*kind).or_default();
            list.push(*record as u32 + 1);
        }
        Self::Footprint(records)
    }

    fn record(&self, item: &Item) -> Option<u32> {
        let (kind, index) = match *item {
            Item::Arc(i) => (kind::ARC, i),
            Item::Pad(i) => (kind::PAD, i),
            Item::Via(i) => (kind::VIA, i),
            Item::Track(i) => (kind::TRACK, i),
            Item::Text(i) => (kind::TEXT, i),
            Item::Fill(i) => (kind::FILL, i),
            Item::Region(i) => (kind::REGION, i),
            Item::Body(i) => (kind::BODY, i),
            Item::Component(i) => (pcb::COMPONENT, i),
            Item::Polygon(i) => (pcb::POLYGON, i),
            Item::Room(i) => (pcb::ROOM, i),
            Item::Array(i) => (pcb::ARRAY, i),
            Item::Dimension(i) => (pcb::DIMENSION, i),
        };
        let own = || pcb::Id(kind, index).number();
        match self {
            Self::Board => Some(own()),
            Self::Panel(counts) => {
                let is_own = counts.get(&kind).is_some_and(|count| index < *count);
                is_own.then(own)
            }
            Self::Footprint(records) => records.get(&kind)?.get(index).copied(),
        }
    }
}

impl Common<'_> {
    /// Components come first, so their object numbers are those of their records.
    fn owner(&self, component: i32) -> Option<u32> {
        let number = u32::try_from(component).ok()?;
        ((number as usize) < self.names.len()).then_some(number)
    }

    /// Only names decide in the file's text records, so these are preferred.
    fn net(&self, name: &Option<String>) -> Option<u32> {
        self.numbers.get(name.as_deref()?).copied()
    }

    /// The name of a net that only its number is known of.
    fn net_name(&self, net: Option<u32>) -> String {
        let net = net.and_then(|n| self.nets.get(n as usize));
        net.map(|n| n.name.clone()).unwrap_or_default()
    }

    /// Whether something is copper of a polygon that is shelved. Altium leaves it in the file, but it isn't there
    /// until the polygon is restored, which pours it again.
    fn is_shelved(&self, item: Item) -> bool {
        let polygon = self.parts.polygon_of(&item);
        let polygon = polygon.and_then(|p| self.parts.polygons.get(p));
        polygon.is_some_and(|p| p.is_hidden)
    }
}

/// Draws objects of one kind, and numbers them from 0.
pub(super) struct Pen<'a> {
    pub common: &'a Common<'a>,
    /// Drawings by layer, in three steps so that areas end up below lines, and rims of keepouts above all.
    pub areas: BTreeMap<i32, Painter>,
    pub lines: BTreeMap<i32, Painter>,
    pub rims: BTreeMap<i32, Painter>,
    pub items: Vec<Item>,
    pub objects: Vec<Object>,
    /// What the texts say, for printing.
    pub words: Vec<scene::Word>,
}

fn on_layer(painters: &mut BTreeMap<i32, Painter>, layer: i32, object: u32) -> &mut Painter {
    let painter = painters.entry(layer).or_default();
    painter.set_object(object);
    painter
}

impl<'a> Pen<'a> {
    pub fn new(common: &'a Common<'a>) -> Self {
        Self {
            common,
            areas: BTreeMap::new(),
            lines: BTreeMap::new(),
            rims: BTreeMap::new(),
            items: Vec::new(),
            objects: Vec::new(),
            words: Vec::new(),
        }
    }

    pub fn add(&mut self, item: Item, object: Object) -> u32 {
        let record = self.common.records.record(&item);
        self.items.push(item);
        self.objects.push(Object { record, ..object });
        self.items.len() as u32 - 1
    }

    fn area(&mut self, layer: i32, object: u32) -> &mut Painter {
        on_layer(&mut self.areas, layer, object)
    }

    pub fn line(&mut self, layer: i32, object: u32) -> &mut Painter {
        on_layer(&mut self.lines, layer, object)
    }

    /// Components draw nothing themselves.
    pub fn components(&mut self) {
        let common = self.common;
        for (i, component) in common.parts.components.iter().enumerate() {
            let object = Object {
                kind: "Component",
                name: common.names[i].clone(),
                unique_id: component.source_unique_id.clone(),
                ..Object::default()
            };
            self.add(Item::Component(i), object);
        }
    }

    pub fn regions(&mut self) {
        let common = self.common;
        for (i, region) in common.parts.regions.iter().enumerate() {
            if common.is_shelved(Item::Region(i)) {
                continue;
            }
            let link = Link::of(region);
            let polygon = link.polygon.and_then(|p| common.parts.polygons.get(p));
            // A polygon gives its net by number; a custom-shape pad inherits its pad's net.
            let net = link
                .net
                .or_else(|| polygon?.net.as_deref()?.trim().parse().ok())
                .or_else(|| {
                    let pad = common.parts.pads.get(region.pad_ref?)?;
                    common.net(&pad.net).map(|n| n as usize)
                });
            let net = net.filter(|n| *n < common.nets.len()).map(|n| n as u32);
            let object = Object {
                kind: region_kind(region),
                name: common.net_name(net),
                owner: common.owner(region.component_index),
                net,
                ..Object::default()
            };
            let object = self.add(Item::Region(i), object);
            self.draw_region(region, object);
            if region.is_keepout {
                let ring: Vec<_> = region.outline.iter().map(|p| mils(*p)).collect();
                self.mark_keepout(region.layer, object, &ring);
            }
        }
    }

    /// Polygons without any copper are outlines. Others are shown by their copper.
    pub fn polygons(&mut self) {
        let common = self.common;
        let parts = common.parts;
        let regions = (0..parts.regions.len()).map(Item::Region);
        let tracks = (0..parts.tracks.len()).map(Item::Track);
        let copper = regions.chain(tracks);
        let poured: HashSet<_> = copper.filter_map(|item| parts.polygon_of(&item)).collect();
        for (i, polygon) in parts.polygons.iter().enumerate() {
            if poured.contains(&i) || polygon.is_hidden || polygon.polygon_type == SPLIT_PLANE {
                continue;
            }
            let net = polygon.net.as_deref().and_then(|n| n.trim().parse().ok());
            let net = net.filter(|n: &u32| (*n as usize) < common.nets.len());
            let object = Object {
                kind: "Polygon",
                name: common.net_name(net),
                net,
                ..Object::default()
            };
            let object = self.add(Item::Polygon(i), object);
            let corners: Vec<_> = polygon.vertices.iter().map(Corner::from).collect();
            // Lighter, because it may be on top of other copper of its layer.
            let color = opaque(layers::color(polygon.layer).map(|c| c / 2 + 127));
            self.draw_outline(polygon.layer, object, &trace(&corners), 4.0, color);
        }
    }

    pub fn fills(&mut self) {
        let common = self.common;
        for (i, fill) in common.parts.fills.iter().enumerate() {
            let object = Object {
                kind: "Fill",
                name: fill.net.clone().unwrap_or_default(),
                owner: common.owner(fill.component_index),
                net: common.net(&fill.net),
                ..Object::default()
            };
            let object = self.add(Item::Fill(i), object);
            self.draw_fill(fill, object);
            if fill.is_keepout {
                let ring = area_of(fill).points.into_iter();
                let ring: Vec<_> = ring.map(|p| p.map(|v| v as f32)).collect();
                self.mark_keepout(fill.layer, object, &ring);
            }
        }
    }

    pub fn bodies(&mut self) {
        let common = self.common;
        for (i, body) in common.parts.bodies.iter().enumerate() {
            let object = Object {
                kind: "3D Body",
                name: body.name.clone().unwrap_or_default(),
                owner: common.owner(body.component_index),
                ..Object::default()
            };
            let object = self.add(Item::Body(i), object);
            self.draw_body(body, object);
        }
    }

    pub fn tracks(&mut self) {
        let common = self.common;
        for (i, track) in common.parts.tracks.iter().enumerate() {
            if common.is_shelved(Item::Track(i)) {
                continue;
            }
            let object = Object {
                kind: "Track",
                name: track.net.clone().unwrap_or_default(),
                owner: common.owner(track.component_index),
                net: common.net(&track.net),
                ..Object::default()
            };
            let object = self.add(Item::Track(i), object);
            let (start, end) = (mils(track.start), mils(track.end));
            if !is_plane_edge(track.raw_record.as_deref()) {
                let layer = layers::of_object(track.layer, track.layer_v7);
                let color = opaque(layers::color(layer));
                let width = track.width.to_mils() as f32;
                self.line(layer, object).draw_line(start, end, width, color);
            }
            if track.is_keepout {
                let way = f64::from((end[1] - start[1]).atan2(end[0] - start[0])).to_degrees();
                let radius = (track.width.to_mils() - f64::from(RIM)) / 2.0;
                let half = |at, from| arc_points(at, radius.max(0.0), from, from + 180.0);
                let ring = [half(end, way - 90.0), half(start, way + 90.0)].concat();
                self.mark_keepout(track.layer, object, &ring);
            }
        }
    }

    pub fn arcs(&mut self) {
        let common = self.common;
        for (i, arc) in common.parts.arcs.iter().enumerate() {
            if common.is_shelved(Item::Arc(i)) {
                continue;
            }
            let object = Object {
                kind: "Arc",
                name: arc.net.clone().unwrap_or_default(),
                owner: common.owner(arc.component_index),
                net: common.net(&arc.net),
                ..Object::default()
            };
            let object = self.add(Item::Arc(i), object);
            let points =
                |radius: f64| arc_points(mils(arc.center), radius, arc.start_angle, arc.end_angle);
            let radius = arc.radius.to_mils();
            if !is_plane_edge(arc.raw_record.as_deref()) {
                let layer = layers::of_object(arc.layer, arc.layer_v7);
                let color = opaque(layers::color(layer));
                let width = arc.width.to_mils() as f32;
                self.line(layer, object)
                    .draw_lines(&points(radius), width, color);
            }
            if arc.is_keepout {
                let half = (arc.width.to_mils() - f64::from(RIM)) / 2.0;
                let mut ring = points((radius + half).max(0.0));
                ring.extend(points((radius - half).max(0.0)).into_iter().rev());
                self.mark_keepout(arc.layer, object, &ring);
            }
        }
    }

    pub fn vias(&mut self) {
        let common = self.common;
        for (i, via) in common.parts.vias.iter().enumerate() {
            let name = via.net.clone();
            let object = Object {
                kind: "Via",
                name: name.unwrap_or_else(|| common.net_name(Some(via.net_index.into()))),
                owner: common.owner(via.component_index),
                net: common.net(&via.net),
                ..Object::default()
            };
            let object = self.add(Item::Via(i), object);
            self.draw_via(via, object);
        }
    }

    pub fn pads(&mut self) {
        let common = self.common;
        let covered = covered(&common.parts.pads);
        for (i, pad) in common.parts.pads.iter().enumerate() {
            let number = pad.designator.as_deref().unwrap_or_default();
            let owner = common.owner(pad.component_index);
            let name = match owner {
                Some(owner) => format!("{}-{number}", common.names[owner as usize]),
                None => number.to_owned(),
            };
            let object = Object {
                kind: "Pad",
                name,
                owner,
                net: common.net(&pad.net),
                ..Object::default()
            };
            let object = self.add(Item::Pad(i), object);
            self.draw_pad(pad, object, common.custom.contains(&i));
            if !covered.contains(&i) {
                self.draw_pad_label(pad, object);
            }
        }
    }

    pub fn texts(&mut self) {
        let common = self.common;
        // Those of components that Update PCB has added are nowhere else.
        let comments = common.parts.texts.iter();
        let comments = comments.filter(|t| t.is_comment && !t.text.starts_with('.'));
        let comments: HashMap<_, _> = comments.map(|t| (t.component_index, &*t.text)).collect();
        for (i, text) in common.parts.texts.iter().enumerate() {
            let component = usize::try_from(text.component_index).ok();
            let component = component.and_then(|c| common.parts.components.get(c));
            let comment = comments.get(&text.component_index).copied();
            let content = content(text, component, comment, common);
            let kind = if text.is_designator {
                "Designator"
            } else if text.is_comment {
                "Comment"
            } else {
                "Text"
            };
            let object = Object {
                kind,
                name: content.clone(),
                owner: common.owner(text.component_index),
                ..Object::default()
            };
            let object = self.add(Item::Text(i), object);
            let is_hidden = component.is_some_and(|c| {
                text.is_designator && !c.name_on || text.is_comment && !c.comment_on
            });
            if !is_hidden && !text.is_hidden {
                self.draw_text(text, &content, object);
            }
        }
    }

    /// Rooms are outlines. They come last, so that they don't change the numbers of what is there.
    pub fn rooms(&mut self, rooms: &[Room]) {
        for room in rooms {
            let object = Object {
                kind: "Room",
                name: room.name.clone(),
                ..Object::default()
            };
            let object = self.add(Item::Room(room.rule), object);
            let points = pcb::Contour::read(&room.fields).points();
            let points: Vec<Point> = points.iter().map(|p| p.map(|v| v as f32)).collect();
            let color = opaque(layers::color(room.layer).map(|c| c / 2 + 64));
            self.draw_outline(room.layer, object, &points, 2.0, color);
        }
    }

    /// An array has a thin border, and is selected by clicking anything in it.
    pub fn arrays(&mut self, arrays: &[Array]) {
        for (at, array) in arrays.iter().enumerate() {
            let points = array.corners.map(|p| p.map(|v| v as f32));
            let object = Object {
                kind: "Embedded Board Array",
                name: array.fields.get("DOCUMENTPATH").unwrap_or_default(),
                ..Object::default()
            };
            let object = self.add(Item::Array(at), object);
            let color = opaque(layers::color(KEEP_OUT).map(|c| c / 2 + 64));
            self.draw_outline(KEEP_OUT, object, &points, 2.0, color);
        }
    }

    /// Draws a keepout on a signal layer with a rim in the color of the Keep-Out Layer. It looks like copper
    /// otherwise.
    fn mark_keepout(&mut self, layer: i32, object: u32, ring: &[Point]) {
        if (layers::TOP..=layers::BOTTOM).contains(&layer) {
            let mut closed = ring.to_vec();
            closed.extend(ring.first());
            let color = opaque(layers::color(KEEP_OUT));
            on_layer(&mut self.rims, layer, object).draw_lines(&closed, RIM, color);
        }
    }

    fn draw_region(&mut self, region: &Region, object: u32) {
        let outline: Vec<_> = match &region.shape_outline {
            Some(shape) => trace(&shape.iter().map(Corner::from).collect::<Vec<_>>()),
            None => region.outline.iter().map(|p| mils(*p)).collect(),
        };
        let v7 = region
            .additional_parameters
            .as_ref()
            .and_then(|p| p.get("V7_LAYER"));
        let layer = v7.map_or(region.layer, |name| layers::by_name(name, region.layer));
        let color = opaque(layers::color(layer));
        if region.is_board_cutout {
            self.area(layers::BOARD, object)
                .draw_area(&outline, &[], opaque(OUTSIDE));
            // Copper stays over it until polygons are poured again.
            let rim = opaque(layers::color(layers::KEEP_OUT));
            self.draw_outline(layers::KEEP_OUT, object, &outline, 4.0, rim);
        } else if region.kind == RegionKind::Copper {
            let holes: Vec<Vec<_>> = region
                .holes
                .iter()
                .map(|h| h.iter().map(|p| mils(*p)).collect())
                .collect();
            self.area(layer, object).draw_area(&outline, &holes, color);
        } else {
            // Lighter, because a cutout has copper of its layer below it until that is poured again.
            let color = opaque(layers::color(layer).map(|c| c / 2 + 127));
            self.draw_outline(layer, object, &outline, 4.0, color);
        }
    }

    fn draw_outline(
        &mut self,
        layer: i32,
        object: u32,
        points: &[Point],
        width: f32,
        color: Color,
    ) {
        let mut closed = points.to_vec();
        closed.extend(points.first());
        self.line(layer, object).draw_lines(&closed, width, color);
    }

    fn draw_fill(&mut self, fill: &Fill, object: u32) {
        let ([ax, ay], [bx, by]) = (mils(fill.corner1), mils(fill.corner2));
        let color = opaque(layers::color(fill.layer));
        let size = [(bx - ax).abs(), (by - ay).abs()];
        let angle = fill.rotation.to_radians() as f32;
        let center = [(ax + bx) / 2.0, (ay + by) / 2.0];
        let shape = Shape::rounded_box(center, size, angle, 0.0, color, object);
        self.area(fill.layer, object).push(shape);
    }

    fn draw_body(&mut self, body: &ComponentBody, object: u32) {
        let outline: Vec<_> = body.outline.iter().map(|p| mils(*p)).collect();
        let layer = layers::by_name(&body.layer_name, body.layer);
        let [r, g, b] = layers::color(layer);
        self.area(layer, object)
            .draw_area(&outline, &[], [r, g, b, 40]);
        self.draw_outline(layer, object, &outline, 1.0, [r, g, b, 160]);
    }

    fn draw_via(&mut self, via: &Via, object: u32) {
        let at = mils(via.location);
        let (diameter, hole) = (
            via.diameter.to_mils() as f32,
            via.hole_size.to_mils() as f32,
        );
        let through = via.start_layer == layers::TOP && via.end_layer == layers::BOTTOM;
        if through {
            let color = opaque(layers::color(layers::MULTI));
            self.line(layers::MULTI, object)
                .push(Shape::disc(at, diameter, color, object));
        } else {
            // Blind and buried vias show the layers they join, half and half.
            for (layer, start) in [(via.start_layer, 90.0), (via.end_layer, 270.0)] {
                let color = opaque(layers::color(layer));
                let half = arc_points(at, f64::from(diameter) / 2.0, start, start + 180.0);
                self.line(layers::MULTI, object)
                    .draw_area(&half, &[], color);
            }
        }
        let color = opaque(layers::color(layers::VIA_HOLES));
        self.line(layers::VIA_HOLES, object)
            .push(Shape::disc(at, hole, color, object));

        let expansion = if via.solder_mask_expansion_manual {
            via.solder_mask_expansion.to_mils()
        } else {
            self.common.expansions.via_solder
        };
        let opening = diameter + 2.0 * expansion as f32;
        for (layer, covered, side) in [
            (
                layers::TOP_SOLDER,
                via.is_tenting_top,
                via.start_layer == layers::TOP,
            ),
            (
                layers::BOTTOM_SOLDER,
                via.is_tenting_bottom,
                via.end_layer == layers::BOTTOM,
            ),
        ] {
            if side && !covered && !via.is_tented && opening > 0.0 {
                let color = opaque(layers::color(layer));
                self.area(layer, object)
                    .push(Shape::disc(at, opening, color, object));
            }
        }
    }

    fn draw_pad(&mut self, pad: &Pad, object: u32, custom: bool) {
        let through = pad.layer == layers::MULTI;
        let side = |size, shape, index| Side { size, shape, index };
        let sides = &[
            side(pad.size_top, pad.shape_top, 0),
            side(pad.size_middle, pad.shape_middle, 1),
            side(pad.size_bottom, pad.shape_bottom, 31),
        ];
        // A pad on one layer has one shape. One through all layers may have three.
        let sides = match (through, pad.mode) {
            (false, _) => &sides[..1],
            (true, 0) => &sides[..1],
            (true, _) => sides,
        };
        let color = opaque(layers::color(pad.layer));
        if !custom {
            for &side in sides {
                let painter = self.line(pad.layer, object);
                draw_pad_shape(painter, pad, side, 0.0, color, object);
            }
        }
        self.draw_pad_masks(pad, object, through, custom);
        self.draw_hole(pad, object);
    }

    fn draw_pad_masks(&mut self, pad: &Pad, object: u32, through: bool, custom: bool) {
        if custom {
            return;
        }
        let expand = |mode: MaskExpansionMode, own: Coord, rule: f64| match mode {
            MaskExpansionMode::Manual => own.to_mils(),
            _ => rule,
        };
        let solder = expand(
            pad.solder_mask_expansion_mode,
            pad.solder_mask_expansion,
            self.common.expansions.solder,
        );
        let paste = expand(
            pad.paste_mask_expansion_mode,
            pad.paste_mask_expansion,
            self.common.expansions.paste,
        );
        let (top, bottom) = (
            through || pad.layer == layers::TOP,
            through || pad.layer == layers::BOTTOM,
        );
        let size = [pad.size_top, pad.size_bottom];
        let shape = [pad.shape_top, pad.shape_bottom];
        for (layer, wanted, side, grow) in [
            (layers::TOP_SOLDER, top && !pad.is_tenting_top, 0, solder),
            (
                layers::BOTTOM_SOLDER,
                bottom && !pad.is_tenting_bottom,
                1,
                solder,
            ),
            // Paste is only for pads that parts sit on.
            (layers::TOP_PASTE, top && !through, 0, paste),
            (layers::BOTTOM_PASTE, bottom && !through, 1, paste),
        ] {
            if wanted {
                // A pad on one layer keeps its shape in the top fields, whichever side it is on.
                let side = if through { side } else { 0 };
                let side = Side {
                    size: size[side],
                    shape: shape[side],
                    index: 0,
                };
                let color = opaque(layers::color(layer));
                let painter = self.area(layer, object);
                draw_pad_shape(painter, pad, side, grow, color, object);
            }
        }
    }

    fn draw_hole(&mut self, pad: &Pad, object: u32) {
        let Some((size, angle, corner)) = hole_of(pad) else {
            return;
        };
        let color = opaque(layers::color(layers::PAD_HOLES));
        let shape = Shape::rounded_box(mils(pad.location), size, angle, corner, color, object);
        self.line(layers::PAD_HOLES, object).push(shape);
    }

    /// Writes the pad's number and net, as large as fits.
    fn draw_pad_label(&mut self, pad: &Pad, object: u32) {
        let (width, height) = (
            pad.size_top.x.to_mils() as f32,
            pad.size_top.y.to_mils() as f32,
        );
        let number = pad.designator.as_deref().unwrap_or_default();
        let net = pad.net.as_deref().unwrap_or_default();
        // Read upright or from the right, whichever way the pad is longer.
        let quarter = (pad.rotation / 90.0).round() as i32 % 2 != 0;
        let (across, up) = if quarter {
            (height, width)
        } else {
            (width, height)
        };
        let tall = up > across * 1.2;
        let (long, short) = if tall { (up, across) } else { (across, up) };
        let angle = if tall {
            std::f32::consts::FRAC_PI_2
        } else {
            0.0
        };
        let rows: Vec<_> = [number, net]
            .into_iter()
            .filter(|t| !t.is_empty())
            .collect();
        let row = short * 0.85 / rows.len().max(1) as f32;
        for (i, text) in rows.iter().enumerate() {
            // Letters average a little over half as wide as they are high.
            let fits = (row * 0.8).min(long * 0.85 / (text.chars().count() as f32 * 0.6));
            let size = fits.min(LARGEST_LABEL);
            let y = ((rows.len() as f32 - 1.0) / 2.0 - i as f32) * row;
            let triangles = scene::text_triangles(LABEL_FONT, size.into(), text);
            let [left, bottom, right, top] = ink(&triangles);
            let shift = [-(left + right) / 2.0, y - (bottom + top) / 2.0];
            let at = mils(pad.location);
            let layer = if pad.layer == layers::BOTTOM {
                layers::BOTTOM_LABELS
            } else {
                layers::LABELS
            };
            let painter = self.line(layer, object);
            for triangle in triangles {
                let points = triangle.map(|p| turn(at, [p[0] + shift[0], p[1] + shift[1]], angle));
                painter.push(Shape::triangle(points, [255; 4], object));
            }
        }
    }

    fn draw_text(&mut self, text: &Text, content: &str, object: u32) {
        let layer = layers::of_object(text.layer, text.layer_v7);
        let color = opaque(layers::color(layer));
        let height = text.height.to_mils() as f32;
        let at = mils(text.location);
        let angle = text.rotation.to_radians() as f32;
        let flip = if text.is_mirrored { -1.0 } else { 1.0 };
        let place = |p: Point| turn(at, [p[0] * flip, p[1]], angle);

        if text.text_kind == PcbTextKind::BarCode {
            self.draw_barcode(text, object, layer, color, place);
            return;
        }
        let width = text.stroke_width.to_mils() as f32;
        if text.text_kind == PcbTextKind::Stroke
            && self.draw_strokes(content, height, width, (layer, object, color), place)
        {
            return;
        }
        // TrueType, and letters the stroke font lacks.
        let common = self.common;
        let family = fonts::family_of(text);
        let font = common
            .parts
            .fonts
            .face(family, text.font_bold, text.font_italic);
        // The height covers a line from its highest to its lowest point.
        let metrics = scene::face_metrics(font);
        let em = metrics.em_for_cell(height.into());
        let rows: Vec<_> = content
            .split('\n')
            .map(|r| r.trim_end_matches('\r'))
            .collect();
        let mut triangles = Vec::new();
        for (i, row) in rows.iter().enumerate() {
            let y = (rows.len() - 1 - i) as f32 * height;
            let letters = scene::text_triangles(font, em, row);
            triangles.extend(letters.into_iter().map(|t| t.map(|p| [p[0], p[1] + y])));
        }
        // The text sits with the edges of its ink on its location, or of its box if inverted.
        let mut bounds = ink(&triangles);
        let mut ink_color = color;
        if text.is_inverted {
            let border = text.inverted_border.to_mils() as f32;
            let (mut width, mut depth) = (
                bounds[2] - bounds[0] + 2.0 * border,
                bounds[3] - bounds[1] + 2.0 * border,
            );
            if text.use_inverted_rectangle {
                width = text.inverted_rect_width.to_mils() as f32;
                depth = text.inverted_rect_height.to_mils() as f32;
            }
            let corners = [[0.0, 0.0], [width, 0.0], [width, depth], [0.0, depth]].map(place);
            self.line(layer, object).draw_area(&corners, &[], color);
            bounds[0] -= (width - (bounds[2] - bounds[0])) / 2.0;
            bounds[1] -= (depth - (bounds[3] - bounds[1])) / 2.0;
            ink_color = [0, 0, 0, 255];
        }
        let painter = self.line(layer, object);
        for triangle in triangles {
            let points = triangle.map(|p| place([p[0] - bounds[0], p[1] - bounds[1]]));
            painter.push(Shape::triangle(points, ink_color, object));
        }
        for (i, row) in rows.iter().enumerate().filter(|(_, row)| !row.is_empty()) {
            let y = (rows.len() - 1 - i) as f32 * height - bounds[1];
            let long = scene::text_width(font, em, row) as f32;
            let ends = [0.0, long].map(|x| place([x - bounds[0], y]));
            self.words
                .push(word(layer, row, ends[0], ends[1], em as f32));
        }
    }

    /// Draws text with lines. Returns whether the font for that has all of its letters.
    pub fn draw_strokes(
        &mut self,
        content: &str,
        height: f32,
        width: f32,
        (layer, object, color): (i32, u32, Color),
        place: impl Fn(Point) -> Point,
    ) -> bool {
        let Some(strokes) = stroke_font::layout(content, height) else {
            return false;
        };
        let painter = self.line(layer, object);
        let mut long = 0.0f32;
        for line in strokes.lines {
            long = line.iter().fold(long, |long, p| long.max(p[0]));
            let points: Vec<_> = line.into_iter().map(&place).collect();
            painter.draw_lines(&points, width, color);
        }
        let ends = [place([0.0, 0.0]), place([long, 0.0])];
        self.words
            .push(word(layer, content, ends[0], ends[1], height));
        true
    }

    /// Draws the bars Altium stored with the text.
    fn draw_barcode(
        &mut self,
        text: &Text,
        object: u32,
        layer: i32,
        color: Color,
        place: impl Fn(Point) -> Point,
    ) {
        let width = text.bar_code_full_width.to_mils() as f32;
        let height = text.bar_code_full_height.to_mils() as f32;
        let bars: Vec<_> = text
            .bar_code_bit_pattern
            .as_deref()
            .unwrap_or_default()
            .bytes()
            .collect();
        let margin = text.bar_code_x_margin.to_mils() as f32;
        let bar = (width - 2.0 * margin) / bars.len().max(1) as f32;
        let painter = self.line(layer, object);
        for (i, _) in bars
            .iter()
            .enumerate()
            .filter(|(_, b)| (**b == b'1') != text.bar_code_inverted)
        {
            let left = margin + i as f32 * bar;
            let corners = [
                [left, 0.0],
                [left + bar, 0.0],
                [left + bar, height],
                [left, height],
            ];
            painter.draw_area(&corners.map(&place), &[], color);
        }
        if bars.is_empty() {
            let corners = [[0.0, 0.0], [width, 0.0], [width, height], [0.0, height]].map(place);
            self.draw_outline(layer, object, &corners, 1.0, color);
        }
    }
}

fn word(layer: i32, text: &str, at: Point, end: Point, height: f32) -> scene::Word {
    scene::Word {
        layer,
        text: text.to_owned(),
        at,
        along: [end[0] - at[0], end[1] - at[1]],
        height,
    }
}

/// The bounds of some triangles, or zeros if there are none.
pub(super) fn ink(triangles: &[[Point; 3]]) -> [f32; 4] {
    let points = triangles.iter().flatten().map(|p| [p[0], p[1], p[0], p[1]]);
    points.reduce(scene::join).unwrap_or_default()
}

/// A pad as it is on one side of the board.
#[derive(Clone, Copy)]
struct Side {
    size: CoordPoint,
    shape: PadShape,
    /// Position in the pad's lists of offsets.
    index: usize,
}

/// Draws a pad's outline, `grow` mils larger on every side.
fn draw_pad_shape(
    painter: &mut Painter,
    pad: &Pad,
    side: Side,
    grow: f64,
    color: Color,
    object: u32,
) {
    let Side { size, shape, index } = side;
    let width = (size.x.to_mils() + 2.0 * grow) as f32;
    let height = (size.y.to_mils() + 2.0 * grow) as f32;
    if width <= 0.0 || height <= 0.0 {
        return;
    }
    let angle = pad.rotation.to_radians() as f32;
    let offset = [
        pad.offset_x_from_hole_center[index],
        pad.offset_y_from_hole_center[index],
    ];
    let offset = offset.map(|v| Coord::from_raw(v).to_mils() as f32);
    let at = turn(mils(pad.location), offset, angle);
    let short = width.min(height);
    let percent = pad.corner_radius_percentage.clamp(0, 100) as f32 / 100.0;
    // Growing a rounded corner also grows its radius.
    let corner = (short - 2.0 * grow as f32) / 2.0 * percent + grow as f32;
    let radius = match shape {
        PadShape::Round => short / 2.0,
        PadShape::RoundedRectangle => corner.max(0.0),
        PadShape::Octagonal | PadShape::ChamferedRectangle => {
            let cut = if shape == PadShape::Octagonal {
                short / 4.0
            } else {
                corner.max(0.0)
            };
            let (x, y) = (width / 2.0, height / 2.0);
            let corners = [
                [x - cut, y],
                [cut - x, y],
                [-x, y - cut],
                [-x, cut - y],
                [cut - x, -y],
                [x - cut, -y],
                [x, cut - y],
                [x, y - cut],
            ];
            painter.draw_area(&corners.map(|p| turn(at, p, angle)), &[], color);
            return;
        }
        _ => 0.0,
    };
    painter.push(Shape::rounded_box(
        at,
        [width, height],
        angle,
        radius,
        color,
        object,
    ));
}

pub(super) fn region_kind(region: &Region) -> &'static str {
    match region.kind {
        _ if region.is_board_cutout => "Board Cutout",
        RegionKind::PolygonCutout => "Polygon Pour Cutout",
        RegionKind::Cavity => "Cavity",
        _ if region.is_teardrop => "Teardrop",
        _ => "Region",
    }
}

/// What a text says, with PCB special strings and custom project parameters filled in. Its component is called as it
/// is on the board, which can differ from the schematic.
fn content(
    text: &Text,
    component: Option<&Component>,
    comment: Option<&str>,
    common: &Common<'_>,
) -> String {
    let raw = if !text.text.is_empty() {
        text.text.as_str()
    } else {
        text.converted_string.as_deref().unwrap_or_default()
    };
    let layer_name = common
        .info
        .name(layers::of_object(text.layer, text.layer_v7));
    let name = common.owner(text.component_index);
    let name = name.map(|owner| &*common.names[owner as usize]);
    let info = crate::special::BoardInfo {
        layer_name: &layer_name,
        designator: name.filter(|n| !n.is_empty()),
        comment: comment.or(component.and_then(|c| c.comment.as_deref())),
        pattern: component.and_then(|c| c.pattern.as_deref()),
        layer_count: common.layer_count,
        component_count: common.parts.components.len(),
        net_count: common.nets.len(),
        track_count: common.parts.tracks.len(),
        arc_count: common.parts.arcs.len(),
        pad_count: common.parts.pads.len(),
        via_count: common.parts.vias.len(),
        fill_count: common.parts.fills.len(),
        region_count: common.parts.regions.len(),
    };
    crate::special::resolve_pcb(common.context, &info, raw)
}

/// Pads with another one over their middle. Labels are drawn over everything, so two would be in one place, and neither could
/// be read (#66). Those through all layers are over others, and later ones over earlier ones.
fn covered(pads: &[Pad]) -> HashSet<usize> {
    let mut tops: HashMap<_, usize> = HashMap::new();
    let mut covered = HashSet::new();
    let cell = |v: Coord| v.to_mils().round() as i64;
    for (i, pad) in pads.iter().enumerate() {
        let is_through = pad.layer == layers::MULTI;
        let side = pad.layer == layers::BOTTOM;
        let (x, y) = (cell(pad.location.x), cell(pad.location.y));
        for side in [side, !side].into_iter().take(1 + usize::from(is_through)) {
            let top = tops.entry((x, y, side)).or_insert(i);
            let lower = match *top {
                top if top == i => continue,
                top if !is_through && pads[top].layer == layers::MULTI => i,
                _ => std::mem::replace(top, i),
            };
            covered.insert(lower);
        }
    }
    covered
}
