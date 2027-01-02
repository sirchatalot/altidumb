//! Puts the pages of boards and footprints together.
//!
//! What an edit didn't change is taken over from the page before: records in [`Lists`], and drawings in [`Sheaf`]s.

use std::collections::{BTreeSet, HashSet};

use super::draw::{Common, Expansions, Numbering, Pen};
use super::fonts::{self, Fonts};
use super::lists::{Lists, Source, list};
use super::planes::Planes;
use super::*;
use crate::Result;

/// The objects of one kind, with their drawings and their copper. They are numbered from 0 here, and from where
/// the kind before them ended on the page.
#[derive(Default)]
struct Sheaf {
    items: Vec<Item>,
    objects: Vec<Object>,
    /// Three drawings by layer, which go above each other: areas, lines, and the rims of keepouts.
    drawn: [Vec<(i32, Vec<Shape>)>; 3],
    words: Vec<scene::Word>,
    copper: Vec<Copper>,
    /// The space that the parts of components take up, by their components. Texts don't count.
    zones: Vec<(u32, [f32; 4])>,
}

impl Sheaf {
    fn draw(common: &Common, work: impl FnOnce(&mut Pen)) -> Self {
        let mut pen = Pen::new(common);
        work(&mut pen);
        let drawn = [pen.areas, pen.lines, pen.rims].map(|painters| {
            let layers = painters.into_iter();
            let layers = layers.map(|(layer, painter)| (layer, painter.into_shapes()));
            layers.filter(|(_, shapes)| !shapes.is_empty()).collect()
        });
        let mut zones: BTreeMap<u32, [f32; 4]> = BTreeMap::new();
        let shapes = drawn.iter().flat_map(|d: &Vec<(i32, Vec<Shape>)>| d);
        for shape in shapes.flat_map(|(_, shapes)| shapes) {
            let object = &pen.objects[shape.object as usize];
            let is_text = matches!(object.kind, "Designator" | "Comment" | "Text");
            if let (Some(owner), false) = (object.owner, is_text) {
                let zone = zones.entry(owner).or_insert_with(|| shape.bounds());
                *zone = scene::join(*zone, shape.bounds());
            }
        }
        let mut copper = copper_of(common.parts, &pen.items, &pen.objects, common.info);
        if pen.items.iter().any(|item| matches!(item, Item::Text(_))) {
            for (layer, shapes) in drawn.iter().flatten() {
                if !(layers::TOP..=layers::BOTTOM).contains(layer) {
                    continue;
                }
                let bit = 1 << (layer - layers::TOP);
                for (object, outline) in outlines::lettering(shapes, &pen.items, &pen.objects) {
                    copper.push(Copper::new(object, None, bit, outline, Vec::new()));
                }
            }
            copper.sort_by_key(|piece| piece.object);
        }
        copper.iter().for_each(Copper::sort_sides);
        Self {
            copper,
            items: pen.items,
            objects: pen.objects,
            drawn,
            words: pen.words,
            zones: zones.into_iter().collect(),
        }
    }
}

/// How one kind of object is drawn, and which lists it depends on.
type Kind = (u16, fn(&mut Pen));

/// All kinds in the order of their numbers. Rooms, arrays and dimensions come after them.
const KINDS: [Kind; 10] = {
    use list::*;
    [
        (COMPONENTS | TEXTS, |p| p.components()),
        (REGIONS | NETS | COMPONENTS | POLYGONS, |p| p.regions()),
        (POLYGONS | REGIONS | TRACKS | NETS, |p| p.polygons()),
        (FILLS | NETS | COMPONENTS, |p| p.fills()),
        (BODIES | COMPONENTS, |p| p.bodies()),
        (TRACKS | NETS | COMPONENTS | POLYGONS, |p| p.tracks()),
        (ARCS | NETS | COMPONENTS | POLYGONS, |p| p.arcs()),
        (VIAS | NETS | COMPONENTS | REST, |p| p.vias()),
        (PADS | NETS | COMPONENTS | REST, |p| p.pads()),
        (TEXTS | COMPONENTS | REST, |p| p.texts()),
    ]
};

/// The place of pads among these. Their names have those of their components, which are in texts.
const OF_PADS: usize = 8;
const OF_VIAS: usize = 7;
const OF_TEXTS: usize = 9;

/// Lists that decide what planes connect, and how.
const OF_PLANES: u16 =
    list::VIAS | list::PADS | list::NETS | list::COMPONENTS | list::POLYGONS | list::REST;

/// What a board has besides its objects.
struct Frame {
    info: Arc<BoardLayers>,
    design: Arc<Design>,
    rooms: Arc<Vec<Room>>,
    stack: Arc<length::Stack>,
    outline: Vec<Point>,
    expansions: Expansions,
    datum: CoordPoint,
    metric: bool,
}

impl Frame {
    fn read(document: &Document) -> Self {
        let mut info = BoardLayers::read(document);
        let fields = document.board_parameters.as_deref();
        let (layers, delays) = pcb::read_all(fields.unwrap_or_default());
        let copper = layers.iter().filter(|l| l.kind.is_copper());
        info.add(copper.filter_map(|l| Some((pcb::old_number(l.id?)?, l.name.clone()))));
        let outline = document.board_outline().ok().flatten().unwrap_or_default();
        Self {
            info: Arc::new(info),
            design: Arc::new(Design::read(document)),
            rooms: Arc::new(Room::read(document)),
            stack: Arc::new(length::Stack { layers, delays }),
            outline: trace(&outline.iter().map(Corner::from).collect::<Vec<_>>()),
            expansions: Expansions {
                solder: solder_rule(document),
                via_solder: rule(document, "SolderMaskExpansion", "IsVia").unwrap_or(4.0),
                paste: rule(document, "PasteMaskExpansion", "IsPad").unwrap_or(0.0),
            },
            datum: document.board_origin(),
            metric: document.display_unit() == Some(0),
        }
    }

    fn of_footprint() -> Self {
        Self {
            info: Arc::new(BoardLayers::for_footprint()),
            design: Arc::default(),
            rooms: Arc::default(),
            stack: Arc::default(),
            outline: Vec::new(),
            expansions: Expansions {
                solder: 4.0,
                via_solder: 4.0,
                paste: 0.0,
            },
            datum: CoordPoint::ZERO,
            metric: false,
        }
    }
}

/// What the page after the next edit can take over.
pub(crate) struct Kept {
    lists: Lists,
    frame: Arc<Frame>,
    drawn: Drawn,
}

/// What was drawn, with what that depended on besides the lists.
struct Drawn {
    names: Vec<String>,
    /// Pads whose shape is a region.
    custom: HashSet<usize>,
    /// Project and file context used to resolve special strings.
    context: crate::special::Context,
    sheaves: Vec<Arc<Sheaf>>,
    planes: Option<Planes>,
}

/// The page of a board, what to keep for the next one, and what was wrong with the file.
pub(crate) struct Read {
    pub page: Page,
    pub kept: Option<Kept>,
    pub diagnostics: Vec<Diagnostic>,
}

/// Reads a board. With `before`, only the streams that are listed there have changed since then.
/// `whole` says that it is all of a board. Only then internal planes are worked out.
pub(crate) fn read(
    context: &crate::special::Context,
    folder: &Path,
    source: Source,
    before: Option<(&Kept, &BTreeSet<&str>)>,
    whole: bool,
) -> Result<Read> {
    let mut diagnostics = Vec::new();
    let known = before.map(|(kept, changed)| (&kept.lists, changed));
    let (lists, stale) = Lists::read(source, known, &mut diagnostics)?;
    if !lists.rest.embedded_boards.is_empty() {
        return panel(context, folder, source, whole);
    }
    let before = before.map(|(kept, _)| kept);
    let frame = match before {
        Some(kept) if stale & list::REST == 0 => Arc::clone(&kept.frame),
        _ => Arc::new(Frame::read(&lists.rest)),
    };
    let known = before.map(|kept| (&kept.drawn, stale));
    let work = Work {
        context,
        whole,
        frame: &frame,
        lists: &lists,
        arrays: Vec::new(),
        dimensions: Dimension::read(&lists.rest, &lists.parts, frame.expansions.solder),
        records: Numbering::Board,
        own_nets: lists.nets.len(),
        own_polygons: lists.parts.polygons.len(),
        footprint: None,
    };
    let (page, drawn) = work.page(known);
    let kept = Kept {
        lists,
        frame,
        drawn,
    };
    Ok(Read {
        page,
        kept: Some(kept),
        diagnostics,
    })
}

/// Panels refer to other files, whose contents are drawn in place. They are always read again.
fn panel(
    context: &crate::special::Context,
    folder: &Path,
    source: Source,
    whole: bool,
) -> Result<Read> {
    let document = source.whole()?;
    let mut diagnostics = document.diagnostics.clone();
    // Before anything from other files joins them.
    let own_nets = document.nets.len();
    let own_polygons = document.polygons.len();
    let arrays: Vec<_> = document.embedded_boards.iter().map(Array::read).collect();
    let own = Lists::of(document.clone()).parts;
    let dimensions = Dimension::read(&document, &own, solder_rule(&document));
    let counts = [
        (kind::ARC, document.arcs.len()),
        (kind::PAD, document.pads.len()),
        (kind::VIA, document.vias.len()),
        (kind::TRACK, document.tracks.len()),
        (kind::TEXT, document.texts.len()),
        (kind::FILL, document.fills.len()),
        (kind::REGION, document.regions.len()),
        (kind::BODY, document.component_bodies.len()),
        (pcb::COMPONENT, document.components.len()),
        (pcb::POLYGON, own_polygons),
        (pcb::ROOM, document.rules.len()),
        (pcb::ARRAY, arrays.len()),
        (pcb::DIMENSION, dimensions.len()),
    ];
    let loader = altium::pcb::FileBoardLoader::new(folder);
    let known = document.diagnostics.len();
    let document = document.flatten_embedded_boards_with(&loader);
    diagnostics.extend(document.diagnostics.iter().skip(known).cloned());
    let frame = Frame::read(&document);
    let mut lists = Lists::of(document);
    let data = source.get(fonts::STREAM);
    lists.parts.fonts = Arc::new(Fonts::read(data));
    lists.prepare_fonts(data);
    let work = Work {
        context,
        whole,
        frame: &frame,
        lists: &lists,
        arrays,
        dimensions,
        records: Numbering::Panel(counts.into()),
        own_nets,
        own_polygons,
        footprint: None,
    };
    Ok(Read {
        page: work.page(None).0,
        kept: None,
        diagnostics,
    })
}

pub(crate) fn footprint_pages(library: Library) -> Vec<Page> {
    let models = Models::from_library(&library.models);
    let fonts = library.additional_library_streams.get("EmbeddedFonts");
    let fonts = fonts.map_or(&[][..], |data| data);
    let footprints = library.components.into_iter();
    footprints
        .map(|f| footprint_page(f, models.clone(), fonts))
        .collect()
}

/// `fonts` is the stream with those of the library.
pub(crate) fn footprint_page(mut footprint: Component, models: Models, fonts: &[u8]) -> Page {
    use std::mem::take;
    let mut own = Fonts::of_library(fonts);
    own.prepare(fonts, &footprint.texts, std::iter::empty());
    let parts = Parts {
        tracks: Arc::new(take(&mut footprint.tracks)),
        arcs: Arc::new(take(&mut footprint.arcs)),
        pads: Arc::new(take(&mut footprint.pads)),
        vias: Arc::new(take(&mut footprint.vias)),
        texts: Arc::new(take(&mut footprint.texts)),
        fills: Arc::new(take(&mut footprint.fills)),
        regions: Arc::new(take(&mut footprint.regions)),
        bodies: Arc::new(take(&mut footprint.component_bodies)),
        models,
        fonts: Arc::new(own),
        ..Parts::default()
    };
    let lists = Lists {
        parts,
        nets: Arc::default(),
        rest: Arc::default(),
    };
    let context = crate::special::Context {
        document_name: footprint.name.clone(),
        ..crate::special::Context::default()
    };
    let work = Work {
        context: &context,
        whole: true,
        frame: &Frame::of_footprint(),
        lists: &lists,
        arrays: Vec::new(),
        dimensions: Vec::new(),
        records: Numbering::of_footprint(&footprint),
        own_nets: 0,
        own_polygons: 0,
        footprint: Some(footprint),
    };
    work.page(None).0
}

/// Everything that a page is made from.
struct Work<'a> {
    context: &'a crate::special::Context,
    whole: bool,
    frame: &'a Frame,
    lists: &'a Lists,
    arrays: Vec<Array>,
    dimensions: Vec<Dimension>,
    records: Numbering,
    /// How many of these are the board's own. The others are of boards inside it.
    own_nets: usize,
    own_polygons: usize,
    /// In a library, the footprint without its objects.
    footprint: Option<Component>,
}

impl Work<'_> {
    /// Makes the page. Lists that aren't among those that `before` comes with are the same as they were there.
    fn page(self, before: Option<(&Drawn, u16)>) -> (Page, Drawn) {
        let Self {
            context,
            frame,
            lists,
            ..
        } = self;
        let (parts, nets) = (&lists.parts, &lists.nets);
        let names = component_names(parts);
        let regions = parts.regions.iter();
        let custom: HashSet<usize> = regions.filter_map(|r| r.pad_ref).collect();
        let numbers = nets.iter().enumerate();
        let layer_count = frame
            .stack
            .layers
            .iter()
            .filter(|l| l.kind.is_copper())
            .count();
        let common = Common {
            parts,
            nets,
            numbers: numbers.map(|(i, n)| (&*n.name, i as u32)).collect(),
            names: &names,
            custom: &custom,
            expansions: frame.expansions,
            info: &frame.info,
            context,
            layer_count,
            records: self.records,
        };
        let count_texts = crate::special::uses_board_counts(&parts.texts);
        let old = |at: usize| {
            let (drawn, stale) = before?;
            let is_same = KINDS[at].0 & stale == 0
                && (at != OF_PADS || drawn.names == names && drawn.custom == custom)
                && (at != OF_TEXTS || (drawn.context == *context && (!count_texts || stale == 0)));
            is_same.then(|| Arc::clone(&drawn.sheaves[at]))
        };
        let sheaves = sheaves(&common, old);
        let others = Sheaf::draw(&common, |pen| {
            // In a library, rules and rooms are empty.
            pen.rooms(&frame.rooms);
            pen.arrays(&self.arrays);
            pen.dimensions(&self.dimensions);
        });

        let all = || sheaves.iter().map(|s| &**s).chain([&others]);
        let count = all().map(|s| s.objects.len()).sum();
        let (mut items, mut objects) = (Vec::with_capacity(count), Vec::with_capacity(count));
        let mut firsts = Vec::new();
        for sheaf in all() {
            firsts.push(objects.len() as u32);
            items.extend_from_slice(&sheaf.items);
            objects.extend_from_slice(&sheaf.objects);
        }
        let with_firsts = || all().zip(firsts.iter().copied());
        let mut copper = Vec::with_capacity(all().map(|s| s.copper.len()).sum());
        for (sheaf, first) in with_firsts() {
            copper.extend(sheaf.copper.iter().cloned().map(|mut piece| {
                piece.object += first;
                piece
            }));
        }

        let mut drawn: BTreeMap<i32, Vec<Shape>> = BTreeMap::new();
        if frame.outline.len() > 2 {
            let mut board = Painter::default();
            board.set_object(NO_OBJECT);
            board.draw_area(&frame.outline, &[], [0, 0, 0, 255]);
            drawn.insert(layers::BOARD, board.into_shapes());
        }
        for step in 0..3 {
            for (sheaf, first) in with_firsts() {
                for (layer, shapes) in &sheaf.drawn[step] {
                    let moved = shapes.iter().map(|shape| {
                        let mut shape = *shape;
                        shape.object += first;
                        shape
                    });
                    drawn.entry(*layer).or_default().extend(moved);
                }
            }
        }
        let has_planes = self.whole && frame.info.planes().next().is_some();
        if !has_planes && self.footprint.is_none() {
            let color = |net: usize| color_of(nets.get(net));
            let name = |net: usize| nets.get(net).map(|n| n.name.clone()).unwrap_or_default();
            let lines = connection_lines(&copper, &[], &mut objects, color, name);
            drawn.entry(layers::CONNECTIONS).or_default().extend(lines);
        }
        drawn.retain(|_, shapes| !shapes.is_empty());
        let described = frame.info.describe(drawn.keys().copied());
        let layers = described.iter().map(|layer| scene::Layer {
            id: layer.id,
            shapes: drawn.remove(&layer.id).unwrap_or_default(),
        });
        let scene = Scene {
            // Positions stay the same while the board changes.
            origin: [0.0; 2],
            layers: layers.collect(),
            pictures: Vec::new(),
            words: all().flat_map(|s| s.words.iter().cloned()).collect(),
        };

        let points = frame.outline.iter().map(|p| [p[0], p[1], p[0], p[1]]);
        let area = match frame.outline.len() {
            0..=2 => scene.bounds(),
            _ => points.reduce(scene::join),
        };
        let area = match self.footprint {
            Some(_) => scene::join(area.unwrap_or_default(), [-100.0, -100.0, 100.0, 100.0]),
            None => area.unwrap_or([-500.0, -500.0, 500.0, 500.0]),
        };
        let mut members: Vec<Net> = nets
            .iter()
            .map(|net| Net {
                name: net.name.clone(),
                objects: Vec::new(),
                color: NetColor::of_board(&net.parameters),
            })
            .collect();
        for (i, object) in objects.iter().enumerate() {
            if let Some(net) = object.net {
                members[net as usize].objects.push(i as u32);
            }
        }
        let footprint = |get: fn(&Component) -> Option<String>| {
            self.footprint.as_ref().and_then(get).unwrap_or_default()
        };
        let in_arrays = objects_in(&self.arrays, &items, &objects, &scene);
        let mut page = Page {
            name: context.document_name.clone(),
            component: footprint(|f| Some(f.name.clone())),
            description: footprint(|f| f.description.clone()),
            area: with_margin(area),
            zones: zones(all(), &parts.components, &described),
            scene,
            layers: described,
            datum: [frame.datum.x.to_mils(), frame.datum.y.to_mils()],
            metric: frame.metric,
            objects,
            nets: members,
            content: Box::new(Blank),
            hit_index: Arc::new(OnceLock::new()),
            children: Arc::new(OnceLock::new()),
        };
        let mut board = Board {
            layout: OnceLock::new(),
            connections: OnceLock::new(),
            design: Arc::clone(&frame.design),
            rooms: Arc::clone(&frame.rooms),
            arrays: self.arrays,
            dimensions: self.dimensions,
            in_arrays,
            stack: Arc::clone(&frame.stack),
            own_nets: self.own_nets,
            own_polygons: self.own_polygons,
            edges: edges(&frame.outline, parts),
            parts: parts.clone(),
            items,
            copper,
            info: Arc::clone(&frame.info),
            footprint: self.footprint,
            planes: Vec::new(),
        };
        let planes = has_planes.then(|| {
            // Which parts there are depends on the rules, which need the rest.
            let old =
                before.filter(|(drawn, stale)| stale & OF_PLANES == 0 && drawn.names == names);
            let old = old.and_then(|(drawn, _)| drawn.planes.as_ref());
            let planes = Planes::new(&board, &page, [firsts[OF_VIAS], firsts[OF_PADS]], old);
            board.planes = planes.parts();
            draw_planes(&board, &mut page);
            planes
        });
        page.content = Box::new(board);
        let drawn = Drawn {
            names,
            custom,
            context: context.clone(),
            sheaves,
            planes,
        };
        (page, drawn)
    }
}

/// Draws all kinds of objects, except those that are the same as before. Large boards take several threads.
fn sheaves(common: &Common, old: impl Fn(usize) -> Option<Arc<Sheaf>>) -> Vec<Arc<Sheaf>> {
    const LARGE: usize = 2000;
    let parts = common.parts;
    let count = parts.tracks.len() + parts.pads.len() + parts.regions.len() + parts.texts.len();
    let is_large = !cfg!(target_family = "wasm") && count > LARGE;
    let draw = |at: usize| Arc::new(Sheaf::draw(common, KINDS[at].1));
    std::thread::scope(|threads| {
        let draw = &draw;
        let started = (0..KINDS.len()).map(|at| match old(at) {
            Some(sheaf) => Ok(sheaf),
            None if is_large => Err(threads.spawn(move || draw(at))),
            None => Ok(draw(at)),
        });
        let started: Vec<_> = started.collect();
        let done = started.into_iter().map(|sheaf| match sheaf {
            Ok(sheaf) => sheaf,
            Err(thread) => thread
                .join()
                .unwrap_or_else(|p| std::panic::resume_unwind(p)),
        });
        done.collect()
    })
}

/// What components are called: by their designators on the board, or else as in the schematic.
fn component_names(parts: &Parts) -> Vec<String> {
    let mut names = HashMap::new();
    for text in parts.texts.iter().filter(|t| t.is_designator) {
        names.insert(text.component_index, &text.text);
    }
    let components = parts.components.iter().zip(0i32..);
    let name = |(component, i): (&Component, i32)| {
        let name = names.get(&i).filter(|n| !n.starts_with('.'));
        let name = name.copied().or(component.source_designator.as_ref());
        name.cloned().unwrap_or_default()
    };
    components.map(name).collect()
}

/// The space each component's pads and drawing take up.
fn zones<'a>(
    sheaves: impl Iterator<Item = &'a Sheaf>,
    components: &[Component],
    layers: &[LayerInfo],
) -> Vec<Zone> {
    let mut bounds: BTreeMap<u32, [f32; 4]> = BTreeMap::new();
    for (owner, zone) in sheaves.flat_map(|s| &s.zones) {
        let all = bounds.entry(*owner).or_insert(*zone);
        *all = scene::join(*all, *zone);
    }
    let zone = |(object, bounds): (u32, [f32; 4])| {
        let side = components.get(object as usize)?.layer;
        Some(Zone {
            object,
            bounds,
            layer: layers.iter().position(|l| l.id == side),
        })
    };
    bounds.into_iter().filter_map(zone).collect()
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
    let numbers = (0u32..).zip(items);
    let numbers: Vec<_> = numbers
        .filter(|(_, item)| matches!(item, Item::Array(_)))
        .map(|(number, _)| number)
        .collect();
    for shape in scene.layers.iter().flat_map(|l| &l.shapes) {
        let object = objects.get(shape.object as usize);
        if object.is_none_or(|o| o.record.is_some()) || found.contains_key(&shape.object) {
            continue;
        }
        let [left, bottom, right, top] = shape.bounds().map(f64::from);
        let middle = [(left + right) / 2.0, (bottom + top) / 2.0];
        let array = arrays.iter().zip(&numbers).find(|(a, _)| a.has(middle));
        if let Some((_, array)) = array {
            found.insert(shape.object, *array);
            // Components draw nothing themselves.
            if let Some(owner) = object.and_then(|o| o.owner) {
                found.insert(owner, *array);
            }
        }
    }
    found
}

fn with_margin([left, bottom, right, top]: [f32; 4]) -> [f32; 4] {
    let margin = 0.03 * (right - left).max(top - bottom).max(50.0);
    [left - margin, bottom - margin, right + margin, top + margin]
}

/// Stands in for a board while it is put together.
struct Blank;

impl PageContent for Blank {
    fn properties(&self, _: &Page, _: u32) -> Vec<Section> {
        Vec::new()
    }
}

/// The color of a net's connection lines.
fn color_of(net: Option<&altium::pcb::Net>) -> Color {
    let own = net.and_then(|n| NetColor::of_board(&n.parameters).color);
    opaque(own.unwrap_or_else(|| layers::color(layers::CONNECTIONS)))
}

/// Draws lines for the connections that nothing makes yet, giving each unrouted net a hoverable
/// `"Connection"` object so passing over a ratsnest line highlights its net (and hovering the net
/// lights up its ratsnest lines).
fn connection_lines(
    pieces: &[Copper],
    planes: &[planes::Part],
    objects: &mut Vec<Object>,
    color: impl Fn(usize) -> Color,
    name: impl Fn(usize) -> String,
) -> Vec<Shape> {
    let mut groups = copper::groups(pieces, &copper::Index::new(pieces));
    planes::join(pieces, &mut groups, planes);
    let mut painter = Painter::default();
    let mut by_net: HashMap<u32, u32> = HashMap::new();
    let point = |at: copper::At| at.map(|v| v as f32);
    for line in copper::missing(pieces, &groups) {
        let net = line.net as usize;
        let object = *by_net.entry(line.net).or_insert_with(|| {
            let id = objects.len() as u32;
            objects.push(Object {
                kind: "Connection",
                name: name(net),
                net: Some(line.net),
                ..Object::default()
            });
            id
        });
        painter.set_object(object);
        let color = color(net);
        painter.draw_line(point(line.from), point(line.to), 0.5, color);
    }
    painter.into_shapes()
}

/// Draws the copper of internal planes, and then the connections that are still missing. What is
/// drawn on a plane is a gap, so it isn't shown as copper.
fn draw_planes(board: &Board, page: &mut Page) {
    let first_connection = page.objects.len();
    let colors: Vec<Color> = page
        .nets
        .iter()
        .map(|n| {
            opaque(
                n.color
                    .color
                    .unwrap_or_else(|| layers::color(layers::CONNECTIONS)),
            )
        })
        .collect();
    let names: Vec<String> = page.nets.iter().map(|n| n.name.clone()).collect();
    let color = |net: usize| {
        colors
            .get(net)
            .copied()
            .unwrap_or_else(|| opaque(layers::color(layers::CONNECTIONS)))
    };
    let name = |net: usize| names.get(net).cloned().unwrap_or_default();
    let mut lines = connection_lines(&board.copper, &board.planes, &mut page.objects, color, name);
    for (i, object) in page.objects.iter().enumerate().skip(first_connection) {
        if let Some(net) = object.net
            && let Some(member) = page.nets.get_mut(net as usize)
        {
            member.objects.push(i as u32);
        }
    }
    let has_lines = !lines.is_empty();
    for (layer, info) in page.scene.layers.iter_mut().zip(&mut page.layers) {
        if layer.id == layers::CONNECTIONS {
            layer.shapes.append(&mut lines);
            if has_lines {
                info.used = true;
            }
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
