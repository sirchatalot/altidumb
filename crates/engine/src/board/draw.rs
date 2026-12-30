//! Draws boards and footprints, and numbers their objects on the way.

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

/// How far masks reach past their pads, unless a pad says otherwise.
#[derive(Debug, Clone, Copy)]
pub(super) struct Expansions {
    pub solder: f64,
    pub via_solder: f64,
    pub paste: f64,
}

pub(super) struct Builder {
    pub name: String,
    pub parts: Parts,
    pub expansions: Expansions,
    /// Drawings by layer, in two steps so that areas end up below lines.
    pub areas: BTreeMap<i32, Painter>,
    pub lines: BTreeMap<i32, Painter>,
    pub items: Vec<Item>,
    pub objects: Vec<Object>,
    pub outline: Vec<Point>,
    /// What the texts say, for printing.
    pub words: Vec<scene::Word>,
    /// Object numbers of components.
    pub owners: Vec<u32>,
    /// In a library, the footprint without its objects.
    pub footprint: Option<Component>,
    /// On a board, how many objects of each kind are its own.
    pub own: HashMap<u8, usize>,
    pub own_nets: usize,
    /// Of each net.
    pub colors: Vec<NetColor>,
    /// Whether it is all of a board, and not some objects of one.
    pub whole: bool,
    pub design: Design,
    pub rooms: Vec<Room>,
    pub placed_rooms: Vec<Room>,
    pub dimensions: Vec<Dimension>,
    pub arrays: Vec<Array>,
    pub stack: length::Stack,
}

impl Builder {
    pub fn new(name: &str, parts: Parts, expansions: Expansions, outline: &[Point]) -> Self {
        Self {
            name: name.to_owned(),
            parts,
            expansions,
            areas: BTreeMap::new(),
            lines: BTreeMap::new(),
            items: Vec::new(),
            objects: Vec::new(),
            outline: outline.to_vec(),
            words: Vec::new(),
            owners: Vec::new(),
            footprint: None,
            own: HashMap::new(),
            own_nets: 0,
            colors: Vec::new(),
            whole: true,
            design: Design::default(),
            rooms: Vec::new(),
            placed_rooms: Vec::new(),
            dimensions: Vec::new(),
            arrays: Vec::new(),
            stack: length::Stack::default(),
        }
    }

    pub fn add(&mut self, item: Item, object: Object) -> u32 {
        self.items.push(item);
        self.objects.push(object);
        self.items.len() as u32 - 1
    }

    fn area(&mut self, layer: i32, object: u32) -> &mut Painter {
        let painter = self.areas.entry(layer).or_default();
        painter.set_object(object);
        painter
    }

    pub fn line(&mut self, layer: i32, object: u32) -> &mut Painter {
        let painter = self.lines.entry(layer).or_default();
        painter.set_object(object);
        painter
    }

    fn owner(&self, component: i32) -> Option<u32> {
        self.owners.get(usize::try_from(component).ok()?).copied()
    }

    pub fn page(
        mut self,
        info: BoardLayers,
        nets: &[String],
        datum: CoordPoint,
        metric: bool,
    ) -> Page {
        self.draw_board_area();
        self.number_components();
        let parts = std::mem::take(&mut self.parts);
        let net = |index: u16| (usize::from(index) < nets.len()).then_some(u32::from(index));
        let named = |index: u16| net(index).map_or("", |i| nets[i as usize].as_str());
        // Only names decide in the file's text records, so prefer them where they exist.
        let by_name: HashMap<_, _> = nets
            .iter()
            .enumerate()
            .map(|(i, n)| (n.as_str(), i))
            .collect();
        let find = |name: &Option<String>| {
            name.as_deref()
                .and_then(|n| by_name.get(n))
                .map(|&i| i as u32)
        };

        // Altium leaves the copper of a shelved polygon in the file, but it isn't there until the polygon
        // is restored, which pours it again.
        let shelved = |item: Item| {
            let polygon = parts.polygon_of(&item);
            polygon.is_some_and(|p| parts.polygons.get(p).is_some_and(|p| p.is_hidden))
        };
        for (i, region) in parts.regions.iter().enumerate() {
            if shelved(Item::Region(i)) {
                continue;
            }
            let link = Link::of(region);
            let polygon = link.polygon.and_then(|p| parts.polygons.get(p));
            // A polygon gives its net by number.
            let net = link
                .net
                .or_else(|| polygon?.net.as_deref()?.trim().parse().ok());
            let net = net.filter(|n| *n < nets.len());
            let object = Object {
                kind: region_kind(region),
                name: net.map(|n| nets[n].clone()).unwrap_or_default(),
                owner: self.owner(region.component_index),
                net: net.map(|n| n as u32),
                ..Object::default()
            };
            let object = self.add(Item::Region(i), object);
            self.draw_region(region, object);
        }
        let regions = (0..parts.regions.len()).map(Item::Region);
        let tracks = (0..parts.tracks.len()).map(Item::Track);
        let copper = regions.chain(tracks);
        let poured: std::collections::HashSet<_> =
            copper.filter_map(|item| parts.polygon_of(&item)).collect();
        for (i, polygon) in parts.polygons.iter().enumerate() {
            if poured.contains(&i) || polygon.is_hidden || polygon.polygon_type == SPLIT_PLANE {
                continue;
            }
            let net = polygon.net.as_deref().and_then(|n| n.trim().parse().ok());
            let net = net.filter(|n: &usize| *n < nets.len());
            let object = Object {
                kind: "Polygon",
                name: net.map(|n| nets[n].clone()).unwrap_or_default(),
                net: net.map(|n| n as u32),
                ..Object::default()
            };
            let object = self.add(Item::Polygon(i), object);
            let outline = trace(
                &polygon
                    .vertices
                    .iter()
                    .map(Corner::from)
                    .collect::<Vec<_>>(),
            );
            // Lighter, because it may be on top of other copper of its layer.
            let color = opaque(layers::color(polygon.layer).map(|c| c / 2 + 127));
            self.draw_outline(polygon.layer, object, &outline, 4.0, color);
        }
        for (i, fill) in parts.fills.iter().enumerate() {
            let object = Object {
                kind: "Fill",
                name: fill.net.clone().unwrap_or_default(),
                owner: self.owner(fill.component_index),
                net: find(&fill.net),
                ..Object::default()
            };
            let object = self.add(Item::Fill(i), object);
            self.draw_fill(fill, object);
        }
        for (i, body) in parts.bodies.iter().enumerate() {
            let object = Object {
                kind: "3D Body",
                name: body.name.clone().unwrap_or_default(),
                owner: self.owner(body.component_index),
                ..Object::default()
            };
            let object = self.add(Item::Body(i), object);
            self.draw_body(body, object);
        }
        for (i, track) in parts.tracks.iter().enumerate() {
            if shelved(Item::Track(i)) {
                continue;
            }
            let object = Object {
                kind: "Track",
                name: track.net.clone().unwrap_or_default(),
                owner: self.owner(track.component_index),
                net: find(&track.net),
                ..Object::default()
            };
            let object = self.add(Item::Track(i), object);
            if is_plane_edge(track.raw_record.as_deref()) {
                continue;
            }
            let layer = layers::of_object(track.layer, track.layer_v7);
            let color = opaque(layers::color(layer));
            let width = track.width.to_mils() as f32;
            self.line(layer, object)
                .draw_line(mils(track.start), mils(track.end), width, color);
        }
        for (i, arc) in parts.arcs.iter().enumerate() {
            if shelved(Item::Arc(i)) {
                continue;
            }
            let object = Object {
                kind: "Arc",
                name: arc.net.clone().unwrap_or_default(),
                owner: self.owner(arc.component_index),
                net: find(&arc.net),
                ..Object::default()
            };
            let object = self.add(Item::Arc(i), object);
            if is_plane_edge(arc.raw_record.as_deref()) {
                continue;
            }
            let layer = layers::of_object(arc.layer, arc.layer_v7);
            let color = opaque(layers::color(layer));
            let points = arc_points(
                mils(arc.center),
                arc.radius.to_mils(),
                arc.start_angle,
                arc.end_angle,
            );
            self.line(layer, object)
                .draw_lines(&points, arc.width.to_mils() as f32, color);
        }
        for (i, via) in parts.vias.iter().enumerate() {
            let object = Object {
                kind: "Via",
                name: via
                    .net
                    .clone()
                    .unwrap_or_else(|| named(via.net_index).to_owned()),
                owner: self.owner(via.component_index),
                net: find(&via.net),
                ..Object::default()
            };
            let object = self.add(Item::Via(i), object);
            self.draw_via(via, object);
        }
        for (i, pad) in parts.pads.iter().enumerate() {
            let number = pad.designator.as_deref().unwrap_or_default();
            let owner = self.owner(pad.component_index);
            let name = match owner {
                Some(owner) => format!("{}-{number}", self.objects[owner as usize].name),
                None => number.to_owned(),
            };
            let object = Object {
                kind: "Pad",
                name,
                owner,
                net: find(&pad.net),
                ..Object::default()
            };
            let object = self.add(Item::Pad(i), object);
            let shape = parts.regions.iter().any(|r| r.pad_ref == Some(i));
            self.draw_pad(pad, object, shape);
        }
        for (i, text) in parts.texts.iter().enumerate() {
            let component = usize::try_from(text.component_index).ok();
            let component = component.and_then(|c| parts.components.get(c));
            let content = content(text, component, &info);
            let kind = if text.is_designator {
                "Designator"
            } else if text.is_comment {
                "Comment"
            } else {
                "Text"
            };
            let owner = self.owner(text.component_index);
            let object = Object {
                kind,
                name: content.clone(),
                owner,
                ..Object::default()
            };
            let object = self.add(Item::Text(i), object);
            let hidden = component.is_some_and(|c| {
                text.is_designator && !c.name_on || text.is_comment && !c.comment_on
            });
            if !hidden && !text.is_hidden {
                self.draw_text(text, &content, object);
            }
        }
        self.draw_rooms();
        self.draw_arrays();
        self.draw_dimensions();
        self.number_records();
        self.mark_keepouts(&parts);
        let has_planes = self.whole && info.planes().next().is_some();
        if !has_planes {
            self.draw_connections(&parts);
        }
        self.finish(parts, info, nets, datum, metric, has_planes)
    }

    /// Rooms are outlines. They come last, so that they don't change the numbers of what is there.
    fn draw_rooms(&mut self) {
        for room in std::mem::take(&mut self.rooms) {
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
            self.placed_rooms.push(room);
        }
    }

    /// An array has a thin border, and is selected by clicking anything in it.
    fn draw_arrays(&mut self) {
        for at in 0..self.arrays.len() {
            let array = &self.arrays[at];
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

    /// Draws keepouts on signal layers with a rim in the color of the Keep-Out Layer. They look like
    /// copper otherwise.
    fn mark_keepouts(&mut self, parts: &Parts) {
        const RIM: f32 = 1.0;
        let color = opaque(layers::color(KEEP_OUT));
        for (object, item) in self.items.clone().iter().enumerate() {
            let (layer, is_keepout, ring) = match *item {
                Item::Track(i) => {
                    let track = &parts.tracks[i];
                    let ([ax, ay], [bx, by]) = (mils(track.start), mils(track.end));
                    let way = f64::from((by - ay).atan2(bx - ax)).to_degrees();
                    let radius = (track.width.to_mils() - f64::from(RIM)) / 2.0;
                    let end = |at, from| arc_points(at, radius.max(0.0), from, from + 180.0);
                    let ring = [end([bx, by], way - 90.0), end([ax, ay], way + 90.0)].concat();
                    (track.layer, track.is_keepout, ring)
                }
                Item::Arc(i) => {
                    let arc = &parts.arcs[i];
                    let half = (arc.width.to_mils() - f64::from(RIM)) / 2.0;
                    let side = |by: f64| {
                        let radius = (arc.radius.to_mils() + by).max(0.0);
                        arc_points(mils(arc.center), radius, arc.start_angle, arc.end_angle)
                    };
                    let mut ring = side(half);
                    ring.extend(side(-half).into_iter().rev());
                    (arc.layer, arc.is_keepout, ring)
                }
                Item::Fill(i) => {
                    let fill = &parts.fills[i];
                    let ring = area_of(fill).points.into_iter();
                    let ring = ring.map(|p| p.map(|v| v as f32)).collect();
                    (fill.layer, fill.is_keepout, ring)
                }
                Item::Region(i) => {
                    let region = &parts.regions[i];
                    let ring = region.outline.iter().map(|p| mils(*p)).collect();
                    (region.layer, region.is_keepout, ring)
                }
                _ => continue,
            };
            if is_keepout && (layers::TOP..=layers::BOTTOM).contains(&layer) {
                self.draw_outline(layer, object as u32, &ring, RIM, color);
            }
        }
    }

    /// Draws lines for the connections that aren't routed yet.
    fn draw_connections(&mut self, parts: &Parts) {
        if self.footprint.is_some() {
            return;
        }
        let pieces = copper_of(parts, &self.items, &self.objects);
        let colors = std::mem::take(&mut self.colors);
        let painter = self.line(layers::CONNECTIONS, NO_OBJECT);
        connection_lines(painter, &pieces, &[], |net| color_of(colors.get(net)));
        self.colors = colors;
    }

    fn draw_board_area(&mut self) {
        let outline = std::mem::take(&mut self.outline);
        if outline.len() < 3 {
            return;
        }
        self.area(layers::BOARD, NO_OBJECT)
            .draw_area(&outline, &[], [0, 0, 0, 255]);
        self.outline = outline;
    }

    /// Components come first, so that their numbers are known when drawing their parts.
    fn number_components(&mut self) {
        let mut names = HashMap::new();
        for text in self.parts.texts.iter().filter(|t| t.is_designator) {
            names.insert(text.component_index, text.text.clone());
        }
        for i in 0..self.parts.components.len() {
            let component = &self.parts.components[i];
            let name = names.remove(&(i as i32)).filter(|n| !n.starts_with('.'));
            let name = name.or_else(|| component.source_designator.clone());
            let object = Object {
                kind: "Component",
                name: name.unwrap_or_default(),
                unique_id: component.source_unique_id.clone(),
                ..Object::default()
            };
            let object = self.add(Item::Component(i), object);
            self.owners.push(object);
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
            self.expansions.via_solder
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
        self.draw_pad_label(pad, object);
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
            self.expansions.solder,
        );
        let paste = expand(
            pad.paste_mask_expansion_mode,
            pad.paste_mask_expansion,
            self.expansions.paste,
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
        let family = text
            .font_name
            .as_deref()
            .unwrap_or("Arial")
            .trim_matches('"');
        let font = Font {
            family,
            bold: text.font_bold,
            italic: text.font_italic,
        };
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

    /// Ties objects to their records.
    fn number_records(&mut self) {
        // In a library, where the objects of each kind are. The first record is the footprint's
        // name.
        let mut records: HashMap<u8, Vec<u32>> = HashMap::new();
        if let Some(footprint) = &self.footprint {
            let order = footprint.primitive_order.iter();
            for (kind, record) in order.zip(&footprint.primitive_records) {
                let list = records.entry(*kind).or_default();
                list.push(*record as u32 + 1);
            }
        }
        for (object, item) in self.objects.iter_mut().zip(&self.items) {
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
            object.record = match self.footprint {
                Some(_) => records.get(&kind).and_then(|r| r.get(index)).copied(),
                None => {
                    let is_own = self.own.get(&kind).is_some_and(|count| index < *count);
                    is_own.then(|| pcb::Id(kind, index).number())
                }
            };
        }
    }

    fn finish(
        mut self,
        parts: Parts,
        info: BoardLayers,
        nets: &[String],
        datum: CoordPoint,
        metric: bool,
        has_planes: bool,
    ) -> Page {
        let mut drawn: BTreeMap<i32, Vec<Shape>> = BTreeMap::new();
        for (layer, painter) in self.areas.into_iter().chain(self.lines) {
            drawn
                .entry(layer)
                .or_default()
                .extend(painter.into_shapes());
        }
        drawn.retain(|_, shapes| !shapes.is_empty());
        let described = info.describe(drawn.keys().copied());

        let layers = described.iter().map(|layer| {
            let shapes = drawn.remove(&layer.id).unwrap_or_default();
            scene::Layer {
                id: layer.id,
                shapes,
            }
        });
        let scene = Scene {
            // Positions stay the same while the board changes.
            origin: [0.0; 2],
            layers: layers.collect(),
            pictures: Vec::new(),
            words: std::mem::take(&mut self.words),
        };

        let area = if self.outline.len() >= 3 {
            let points = self.outline.iter().map(|p| [p[0], p[1], p[0], p[1]]);
            points.reduce(scene::join)
        } else {
            scene.bounds()
        };
        let mut members: Vec<Net> = nets
            .iter()
            .enumerate()
            .map(|(i, name)| Net {
                name: name.clone(),
                objects: Vec::new(),
                color: self.colors.get(i).copied().unwrap_or_default(),
            })
            .collect();
        for (i, object) in self.objects.iter().enumerate() {
            if let Some(net) = object.net {
                members[net as usize].objects.push(i as u32);
            }
        }
        let in_arrays = objects_in(&self.arrays, &self.items, &self.objects, &scene);
        let zones = component_zones(&scene, &self.objects, &parts.components, &described);
        let area = match self.footprint {
            Some(_) => scene::join(area.unwrap_or_default(), [-100.0, -100.0, 100.0, 100.0]),
            None => area.unwrap_or([-500.0, -500.0, 500.0, 500.0]),
        };
        let footprint = |get: fn(&Component) -> Option<String>| {
            self.footprint.as_ref().and_then(get).unwrap_or_default()
        };
        let mut page = Page {
            name: self.name,
            component: footprint(|f| Some(f.name.clone())),
            description: footprint(|f| f.description.clone()),
            area: with_margin(area),
            scene,
            layers: described,
            zones,
            datum: [datum.x.to_mils(), datum.y.to_mils()],
            metric,
            objects: self.objects,
            nets: members,
            content: Box::new(Blank),
        };
        let mut board = Board {
            layout: OnceLock::new(),
            design: self.design,
            rooms: self.placed_rooms,
            arrays: self.arrays,
            dimensions: self.dimensions,
            in_arrays,
            stack: self.stack,
            own_nets: self.own_nets,
            own_polygons: self.own.get(&pcb::POLYGON).copied().unwrap_or(0),
            edges: edges(&self.outline, &parts),
            connections: connections(&parts),
            parts,
            items: self.items,
            info,
            footprint: self.footprint.clone(),
            planes: Vec::new(),
        };
        if has_planes {
            // Which parts there are depends on the rules, which need the rest.
            board.planes = planes::parts(&board, &page);
            draw_planes(&board, &mut page);
        }
        page.content = Box::new(board);
        page
    }
}

/// Stands in for a board while it is put together.
struct Blank;

impl PageContent for Blank {
    fn properties(&self, _: &Page, _: u32) -> Vec<Section> {
        Vec::new()
    }
}

/// Draws lines for the connections that nothing makes.
/// The color of a net's connection lines.
fn color_of(net: Option<&NetColor>) -> [u8; 4] {
    let own = net.and_then(|n| n.color);
    opaque(own.unwrap_or_else(|| layers::color(layers::CONNECTIONS)))
}

fn connection_lines(
    painter: &mut Painter,
    pieces: &[Copper],
    planes: &[planes::Part],
    color: impl Fn(usize) -> [u8; 4],
) {
    let mut groups = copper::groups(pieces, &copper::Index::new(pieces));
    planes::join(pieces, &mut groups, planes);
    let point = |at: copper::At| at.map(|v| v as f32);
    for line in copper::missing(pieces, &groups) {
        let color = color(line.net as usize);
        painter.draw_line(point(line.from), point(line.to), 0.5, color);
    }
}

/// Draws the copper of internal planes, and then the connections that are still missing. What is
/// drawn on a plane is a gap, so it isn't shown as copper.
fn draw_planes(board: &Board, page: &mut Page) {
    let mut lines = Painter::default();
    let pieces = copper_of(&board.parts, &board.items, &page.objects);
    let color = |net: usize| color_of(page.nets.get(net).map(|n| &n.color));
    connection_lines(&mut lines, &pieces, &board.planes, color);
    let mut lines = lines.into_shapes();
    for (layer, info) in page.scene.layers.iter_mut().zip(&mut page.layers) {
        if layer.id == layers::CONNECTIONS {
            layer.shapes.append(&mut lines);
        }
        let own: Vec<_> = board
            .planes
            .iter()
            .filter(|p| p.layer == layer.id)
            .collect();
        if own.is_empty() {
            continue;
        }
        let [r, g, b] = layers::color(layer.id);
        let mut painter = Painter::default();
        painter.set_object(NO_OBJECT);
        for area in own.iter().flat_map(|p| &p.copper) {
            let ring = |r: &pour::Ring| r.iter().map(|p| p.map(|v| v as f32)).collect::<Vec<_>>();
            let holes: Vec<_> = area[1..].iter().map(ring).collect();
            painter.draw_area(&ring(&area[0]), &holes, [r, g, b, 255]);
        }
        // Gaps stay visible as thin lines of their own, so that they can be found and selected.
        let mut shapes = painter.into_shapes();
        for shape in &mut layer.shapes {
            shape.color = [r / 3, g / 3, b / 3, 255];
        }
        shapes.append(&mut layer.shapes);
        layer.shapes = shapes;
        info.used = true;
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

fn with_margin([left, bottom, right, top]: [f32; 4]) -> [f32; 4] {
    let margin = 0.03 * (right - left).max(top - bottom).max(50.0);
    [left - margin, bottom - margin, right + margin, top + margin]
}

/// The space each component's pads and drawing take up. Texts don't count.
fn component_zones(
    scene: &Scene,
    objects: &[Object],
    components: &[Component],
    layers: &[LayerInfo],
) -> Vec<Zone> {
    let mut bounds: Vec<Option<[f32; 4]>> = vec![None; components.len()];
    for shape in scene
        .layers
        .iter()
        .flat_map(|l| &l.shapes)
        .filter(|s| s.object != NO_OBJECT)
    {
        let object = &objects[shape.object as usize];
        // Component objects are numbered first, in the same order as `components`.
        let owner = object.owner.and_then(|o| bounds.get_mut(o as usize));
        if let (Some(owner), false) = (
            owner,
            matches!(object.kind, "Designator" | "Comment" | "Text"),
        ) {
            *owner = Some(owner.map_or(shape.bounds(), |b| scene::join(b, shape.bounds())));
        }
    }
    let zones = bounds
        .into_iter()
        .zip(components)
        .enumerate()
        .filter_map(|(i, (bounds, c))| {
            let layer = layers.iter().position(|l| l.id == c.layer);
            Some(Zone {
                object: i as u32,
                bounds: bounds?,
                layer,
            })
        });
    zones.collect()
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

/// What a text says, with the common special strings filled in.
fn content(text: &Text, component: Option<&Component>, info: &BoardLayers) -> String {
    let raw = text
        .converted_string
        .as_deref()
        .filter(|t| !t.is_empty())
        .unwrap_or(&text.text);
    let special = raw.to_ascii_uppercase();
    let filled = match (special.as_str(), component) {
        (".DESIGNATOR", Some(c)) => c.source_designator.clone(),
        (".COMMENT", Some(c)) => c.comment.clone(),
        (".LAYER_NAME", _) => Some(info.name(layers::of_object(text.layer, text.layer_v7))),
        _ => None,
    };
    filled.unwrap_or_else(|| raw.to_owned())
}

/// Which array each object from another file is in. Those have no record here.
fn objects_in(
    arrays: &[Array],
    items: &[Item],
    objects: &[Object],
    scene: &Scene,
) -> HashMap<u32, u32> {
    let mut found = HashMap::new();
    if arrays.is_empty() {
        return found;
    }
    for shape in scene.layers.iter().flat_map(|l| &l.shapes) {
        let object = objects.get(shape.object as usize);
        if object.is_none_or(|o| o.record.is_some()) || found.contains_key(&shape.object) {
            continue;
        }
        let [left, bottom, right, top] = shape.bounds().map(f64::from);
        let middle = [(left + right) / 2.0, (bottom + top) / 2.0];
        let array = arrays.iter().position(|a| a.has(middle));
        let own = |at: usize| {
            items
                .iter()
                .position(|i| matches!(i, Item::Array(a) if *a == at))
        };
        if let Some(array) = array.and_then(own) {
            found.insert(shape.object, array as u32);
            // Components draw nothing themselves.
            if let Some(owner) = object.and_then(|o| o.owner) {
                found.insert(owner, array as u32);
            }
        }
    }
    found
}
