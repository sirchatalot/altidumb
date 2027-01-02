//! Pages for schematic sheets and symbols.

use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::sync::Arc;

use altium::render::sch::{SchStyle, render_component_with_style, render_document_with_style};
use altium::render::{CoordTransform, SchItem};
use altium::sch::{Component, Document, Implementation, Library, Parameter, Pin};
use altium::{Coord, CoordPoint, CoordRect};
use altium_io::{Layout, Records};
use scene::{Painter, Scene};
use serde::{Deserialize, Serialize};

use crate::document::{PageContent, Zone};
use crate::special::{Context, Scope};
use crate::{Net, Object, Page, Section, nets};

/// The schematic renderer works in pixels with Y down. One pixel per mil makes its output fit the
/// scene, and [`Painter`] turns Y back up.
const MILS: CoordTransform = CoordTransform {
    scale: 1e-4,
    origin_x: 0,
    origin_y: 0,
    offset_x: 0.0,
    offset_y: 0.0,
    width: 0,
    height: 0,
    flip_y: true,
};

/// Calls `$then` with the primitive a symbol's item stands for, whatever its type.
macro_rules! with_primitive {
    ($component:expr, $item:expr, |$it:ident| $then:expr, $otherwise:expr) => {
        match $item {
            SchItem::Pin(_, i) => {
                let $it = &$component.pins[i];
                $then
            }
            SchItem::ComponentParameter(_, i) => {
                let $it = &$component.parameters[i];
                $then
            }
            SchItem::Rectangle(i) => {
                let $it = &$component.rectangles[i];
                $then
            }
            SchItem::RoundedRectangle(i) => {
                let $it = &$component.rounded_rectangles[i];
                $then
            }
            SchItem::Polygon(i) => {
                let $it = &$component.polygons[i];
                $then
            }
            SchItem::Ellipse(i) => {
                let $it = &$component.ellipses[i];
                $then
            }
            SchItem::Pie(i) => {
                let $it = &$component.pies[i];
                $then
            }
            SchItem::TextFrame(i) => {
                let $it = &$component.text_frames[i];
                $then
            }
            SchItem::Image(i) => {
                let $it = &$component.images[i];
                $then
            }
            SchItem::Line(i) => {
                let $it = &$component.lines[i];
                $then
            }
            SchItem::Arc(i) => {
                let $it = &$component.arcs[i];
                $then
            }
            SchItem::EllipticalArc(i) => {
                let $it = &$component.elliptical_arcs[i];
                $then
            }
            SchItem::Polyline(i) => {
                let $it = &$component.polylines[i];
                $then
            }
            SchItem::Bezier(i) => {
                let $it = &$component.beziers[i];
                $then
            }
            SchItem::Label(i) => {
                let $it = &$component.labels[i];
                $then
            }
            _ => $otherwise,
        }
    };
}

/// Gives items object numbers in the order they are first met.
#[derive(Default)]
struct Numbers {
    of: HashMap<SchItem, u32>,
    items: Vec<SchItem>,
}

impl Numbers {
    fn number(&mut self, item: SchItem) -> u32 {
        if item == SchItem::Sheet {
            return scene::NO_OBJECT;
        }
        *self.of.entry(item).or_insert_with(|| {
            self.items.push(item);
            self.items.len() as u32 - 1
        })
    }
}

/// Template graphics are part of the background, like the sheet border. OWNERINDEX
/// omits the file header, while the decoder's __SOURCEINDEX starts at one.
fn template_graphics(document: &Document, items: &[SchItem]) -> Vec<bool> {
    let template = document
        .template_record
        .as_ref()
        .and_then(|fields| fields.get("__SOURCEINDEX"))
        .and_then(|index| index.parse::<i32>().ok())
        .and_then(|index| index.checked_sub(1))
        .filter(|&index| index > 0);
    let Some(owner) = template else {
        return Vec::new();
    };
    items
        .iter()
        .map(|&item| {
            let common = match item {
                SchItem::Label(i) => &document.labels[i].common,
                SchItem::Parameter(i) => &document.parameters[i].common,
                SchItem::TextFrame(i) => &document.text_frames[i].common,
                SchItem::Image(i) => &document.images[i].common,
                SchItem::Line(i) => &document.lines[i].common,
                SchItem::Polyline(i) => &document.polylines[i].common,
                SchItem::Rectangle(i) => &document.rectangles[i].common,
                SchItem::RoundedRectangle(i) => &document.rounded_rectangles[i].common,
                SchItem::Polygon(i) => &document.polygons[i].common,
                SchItem::Ellipse(i) => &document.ellipses[i].common,
                SchItem::Pie(i) => &document.pies[i].common,
                SchItem::Arc(i) => &document.arcs[i].common,
                SchItem::EllipticalArc(i) => &document.elliptical_arcs[i].common,
                SchItem::Bezier(i) => &document.beziers[i].common,
                _ => return false,
            };
            common.owner_index == owner
        })
        .collect()
}

pub struct Sheet {
    pub(crate) document: Document,
    template: Vec<bool>,
    pub(crate) items: Vec<SchItem>,
    pub(crate) context: Context,
    connections: Vec<crate::document::Connection>,
}

impl Sheet {
    pub(crate) fn component(&self, object: u32) -> Option<&Component> {
        match *self.items.get(object as usize)? {
            SchItem::Component(i) => self.document.components.get(i),
            _ => None,
        }
    }

    /// Which objects are connected by touching alone.
    pub(crate) fn pieces(&self) -> Vec<Vec<u32>> {
        let numbers = self.items.iter().zip(0..);
        let numbers: HashMap<SchItem, u32> = numbers.map(|(item, n)| (*item, n)).collect();
        nets::pieces(&nets::contacts(&self.document, |item| numbers[&item]))
    }

    /// Its parts by object number.
    pub(crate) fn components(&self) -> impl Iterator<Item = (u32, &Component)> {
        let items = self.items.iter().enumerate();
        items.filter_map(|(number, item)| match *item {
            SchItem::Component(i) => Some((number as u32, &self.document.components[i])),
            _ => None,
        })
    }

    /// Renders a schematic document into a [`Scene`] without building netlists, contacts, or
    /// property descriptions — used for fast wire-drag previews.
    pub(crate) fn preview_scene(context: &Context, document: Document) -> scene::Scene {
        let mut numbers = Numbers::default();
        let mut painter = Painter::numbered(|item| numbers.number(item));
        let mut style = SchStyle::for_document(&document);
        context.display.apply(&mut style);
        style
            .parameters
            .insert("DOCUMENTNAME".to_owned(), context.document_name.clone());
        render_document_with_style(&mut painter, &document, &MILS, &style, false);
        let mut scene = painter.finish();
        for layer in &mut scene.layers {
            layer.shapes.retain(|s| s.object != scene::NO_OBJECT);
        }
        scene
    }

    pub(crate) fn page(context: &Context, mut document: Document) -> Page {
        attach_pictures(&mut document);
        let mut numbers = Numbers::default();
        let mut painter = Painter::numbered(|item| numbers.number(item));
        let mut style = SchStyle::for_document(&document);
        context.display.apply(&mut style);
        let base = Scope::of_sheet(context, &document);
        let resolver_scope = base.clone();
        style.resolver = Some(Arc::new(move |raw, component, own_param| {
            if !raw.starts_with('=') {
                return raw.to_owned();
            }
            if let Some(component) = component {
                let mut scoped = resolver_scope.clone();
                scoped.push_component(component);
                let skip = own_param.map(|name| (0, name));
                scoped.resolve_schematic(raw, skip)
            } else {
                resolver_scope.resolve_schematic(raw, None)
            }
        }));
        // Special strings that Altium's built-in title block fills in itself.
        style
            .parameters
            .insert("DOCUMENTNAME".to_owned(), context.document_name.clone());
        render_document_with_style(&mut painter, &document, &MILS, &style, false);
        let scene = painter.finish();

        let contacts = nets::contacts(&document, |item| numbers.number(item));
        // Components come after their pins in number only if they draw nothing themselves.
        for i in 0..document.components.len() {
            numbers.number(SchItem::Component(i));
        }
        let mut objects: Vec<_> = numbers
            .items
            .iter()
            .map(|&item| Object {
                record: record_of(&document, item),
                ..describe(&document, item, &numbers.of, &base)
            })
            .collect();
        let mils = |v: i32| f64::from(v) / 10_000.0;
        let connections = contacts.iter().map(|c| {
            let points = c.points.iter().map(|p| [mils(p.0), mils(p.1)]);
            crate::document::Connection {
                points: points.collect(),
                line: c.line,
                layers: None,
                kind: "all",
            }
        });
        let connections = connections.collect();
        let nets = nets::connect(&contacts, &mut objects);
        name_wires(&mut objects, &nets);
        let zones = component_zones(&document, &numbers.of);

        let area = document
            .sheet()
            .map_or_else(|| fallback_area(&scene), |s| rect(s.rect()));
        Page {
            name: context.document_name.clone(),
            component: String::new(),
            description: String::new(),
            scene,
            area,
            layers: Vec::new(),
            zones,
            datum: [0.0; 2],
            metric: false,
            objects,
            nets,
            content: Box::new(Self {
                template: template_graphics(&document, &numbers.items),
                document,
                items: numbers.items,
                context: context.clone(),
                connections,
            }),
            hit_index: std::sync::Arc::new(std::sync::OnceLock::new()),
            children: std::sync::Arc::new(std::sync::OnceLock::new()),
        }
    }
}

/// Many symbols are only outlines, so clicking anywhere inside one counts.
fn component_zones(document: &Document, numbers: &HashMap<SchItem, u32>) -> Vec<Zone> {
    let components = document.components.iter().enumerate();
    let zones = components.map(|(i, c)| Zone {
        object: numbers[&SchItem::Component(i)],
        bounds: rect(c.bounds()),
        layer: None,
    });
    zones.filter(|z| z.bounds[0] <= z.bounds[2]).collect()
}

/// Wires have no name of their own, so they go by their net's.
fn name_wires(objects: &mut [Object], nets: &[Net]) {
    for object in objects.iter_mut().filter(|o| o.kind == "Wire") {
        if let Some(net) = object.net {
            object.name.clone_from(&nets[net as usize].name);
        }
    }
}

fn rect(r: CoordRect) -> [f32; 4] {
    [r.min.x, r.min.y, r.max.x, r.max.y].map(|c| c.to_mils() as f32)
}

/// Everything drawn with some room around it, for pages without a sheet.
fn fallback_area(scene: &Scene) -> [f32; 4] {
    let [left, bottom, right, top] = scene.bounds().unwrap_or([-500.0, -500.0, 500.0, 500.0]);
    let margin = 0.1 * (right - left).max(top - bottom).max(100.0);
    [left - margin, bottom - margin, right + margin, top + margin]
}

/// Pictures are kept apart from the records that place them, matched by file name.
fn attach_pictures(document: &mut Document) {
    let Some(storage) = document.additional_streams.get("Storage") else {
        return;
    };
    let Some(records) = Records::parse(Layout::Blocks, storage) else {
        return;
    };
    let files: BTreeMap<_, _> = records
        .items
        .iter()
        .filter_map(|r| picture(&r.blocks.first()?.data))
        .collect();
    let on_sheet = document.images.iter_mut();
    let in_parts = document.components.iter_mut().flat_map(|c| &mut c.images);
    for image in on_sheet.chain(in_parts).filter(|i| i.image_data.is_none()) {
        if let Some(name) = &image.filename {
            image.image_data = files.get(name).cloned();
        }
    }
}

/// Splits a stored picture into its file name and contents.
fn picture(data: &[u8]) -> Option<(String, Vec<u8>)> {
    /// Far more than any real picture; stops a damaged file from filling the memory.
    const LIMIT: u64 = 256 << 20;
    let (&0xD0, rest) = data.split_first()? else {
        return None;
    };
    let (&length, rest) = rest.split_first()?;
    let (name, rest) = rest.split_at_checked(length.into())?;
    let packed = rest.get(4..)?;
    let mut contents = Vec::new();
    flate2::read::ZlibDecoder::new(packed)
        .take(LIMIT)
        .read_to_end(&mut contents)
        .ok()?;
    Some((altium::encoding::decode_utf8_or_1252(name), contents))
}

pub(crate) fn designator(component: &Component) -> &str {
    parameter(component, "Designator")
        .or(component.designator_prefix.as_deref())
        .unwrap_or_default()
}

pub(crate) fn parameter<'a>(component: &'a Component, name: &str) -> Option<&'a str> {
    let found = component
        .parameters
        .iter()
        .find(|p| p.name.eq_ignore_ascii_case(name))?;
    Some(&found.value)
}

/// Follows a value like `=Voltage` to the parameter it names.
pub(crate) fn resolve<'a>(component: &'a Component, value: &'a str) -> &'a str {
    let Some(name) = value.strip_prefix('=').map(str::trim) else {
        return value;
    };
    if let Some(own) = parameter(component, name) {
        return own;
    }
    if name.eq_ignore_ascii_case("CurrentFootprint") {
        let own = component.current_footprint();
        return own
            .and_then(|m| m.model_name.as_deref())
            .unwrap_or_default();
    }
    value
}

fn describe(
    document: &Document,
    item: SchItem,
    numbers: &HashMap<SchItem, u32>,
    scope: &Scope,
) -> Object {
    let object = |kind, name: &str| Object {
        kind,
        name: name.to_owned(),
        ..Object::default()
    };
    let part_of = |component: usize, object: Object| Object {
        owner: numbers.get(&SchItem::Component(component)).copied(),
        ..object
    };
    match item {
        SchItem::Component(i) => {
            let c = &document.components[i];
            Object {
                unique_id: c.unique_id.clone(),
                ..object("Part", designator(c))
            }
        }
        SchItem::Pin(i, j) => {
            let c = &document.components[i];
            let number = c.pins[j].designator.as_deref().unwrap_or_default();
            part_of(i, object("Pin", &format!("{}-{number}", designator(c))))
        }
        SchItem::ComponentParameter(i, j) => {
            let c = &document.components[i];
            let p = &c.parameters[j];
            let kind = if p.name.eq_ignore_ascii_case("Designator") {
                "Designator"
            } else {
                "Parameter"
            };
            let shown = if p.value.starts_with('=') {
                let mut scoped = scope.clone();
                scoped.push_component(c);
                scoped.resolve_schematic(&p.value, Some((0, &p.name)))
            } else {
                p.value.clone()
            };
            part_of(i, object(kind, &shown))
        }
        SchItem::Wire(_) => object("Wire", ""),
        SchItem::Bus(_) => object("Bus", ""),
        SchItem::BusEntry(_) => object("Bus Entry", ""),
        SchItem::Junction(_) => object("Junction", ""),
        SchItem::NetLabel(i) => object("Net Label", &document.net_labels[i].text),
        SchItem::PowerObject(i) => {
            let port = &document.power_objects[i];
            let kind = match port.is_cross_sheet_connector {
                true => "Off Sheet Connector",
                false => "Power Port",
            };
            object(kind, &port.text)
        }
        SchItem::Port(i) => object("Port", &document.ports[i].name),
        SchItem::SheetSymbol(i) => object("Sheet Symbol", &sheet_symbol_name(document, i)),
        SchItem::SheetEntry(i, j) => {
            let entry = &document.sheet_symbols[i].entries[j];
            Object {
                owner: numbers.get(&SchItem::SheetSymbol(i)).copied(),
                ..object("Sheet Entry", &entry.name)
            }
        }
        SchItem::SheetName(i) => object(
            "Sheet Symbol Designator",
            text_of(&document.sheet_name_annotations[i]),
        ),
        SchItem::SheetFileName(i) => object(
            "Sheet Symbol File Name",
            text_of(&document.sheet_filename_annotations[i]),
        ),
        SchItem::HarnessConnector(i) => {
            let kind = document.harness_connectors[i].harness_type.as_ref();
            object("Harness Connector", kind.map_or("", |t| &t.text))
        }
        SchItem::HarnessEntry(i, j) => Object {
            owner: numbers.get(&SchItem::HarnessConnector(i)).copied(),
            ..object(
                "Harness Entry",
                &document.harness_connectors[i].entries[j].name,
            )
        },
        SchItem::HarnessType(i) => {
            let kind = document.harness_connectors[i].harness_type.as_ref();
            Object {
                owner: numbers.get(&SchItem::HarnessConnector(i)).copied(),
                ..object("Harness Type", kind.map_or("", |t| &t.text))
            }
        }
        SchItem::SignalHarness(_) => object("Signal Harness", ""),
        SchItem::Label(i) => {
            let raw = &document.labels[i].text;
            let shown = if raw.starts_with('=') {
                scope.resolve_schematic(raw, None)
            } else {
                raw.clone()
            };
            object("Text String", &shown)
        }
        SchItem::Parameter(i) => {
            let raw = &document.parameters[i].value;
            let shown = if raw.starts_with('=') {
                scope.resolve_schematic(raw, None)
            } else {
                raw.clone()
            };
            object("Parameter", &shown)
        }
        SchItem::ParameterSet(i) => object(
            "Parameter Set",
            document.parameter_sets[i]
                .name
                .as_deref()
                .unwrap_or_default(),
        ),
        SchItem::NoErc(_) => object("No ERC", ""),
        SchItem::TextFrame(i) if document.text_frames[i].is_note => object("Note", ""),
        SchItem::TextFrame(_) => object("Text Frame", ""),
        SchItem::Image(i) => object(
            "Image",
            document.images[i].filename.as_deref().unwrap_or_default(),
        ),
        SchItem::Blanket(_) => object("Blanket", ""),
        SchItem::Line(_) | SchItem::Polyline(_) => object("Line", ""),
        SchItem::Rectangle(_) => object("Rectangle", ""),
        SchItem::RoundedRectangle(_) => object("Round Rectangle", ""),
        SchItem::Polygon(_) => object("Polygon", ""),
        SchItem::Ellipse(_) => object("Ellipse", ""),
        SchItem::Pie(_) => object("Pie Chart", ""),
        SchItem::Arc(_) | SchItem::EllipticalArc(_) => object("Arc", ""),
        SchItem::Bezier(_) => object("Bezier", ""),
        SchItem::Sheet => object("Sheet", ""),
    }
}

/// The position of the record an item is drawn from. Harnesses are in another stream, and marked.
fn record_of(document: &Document, item: SchItem) -> Option<u32> {
    let annotation = |a: &BTreeMap<String, String>| {
        let own = a.iter().find(|(k, _)| k.as_str() == "__SOURCEINDEX")?;
        own.1.parse::<u32>().ok()?.checked_sub(1)
    };
    let d = document;
    let common = match item {
        SchItem::Component(i) => {
            return d.components[i]
                .source_index
                .and_then(|r| u32::try_from(r).ok());
        }
        SchItem::Pin(i, _) | SchItem::ComponentParameter(i, _) => {
            return with_primitive!(d.components[i], item, |it| position(&it.common), None);
        }
        SchItem::Wire(i) => &d.wires[i].common,
        SchItem::Bus(i) => &d.buses[i].common,
        SchItem::BusEntry(i) => &d.bus_entries[i].common,
        SchItem::Junction(i) => &d.junctions[i].common,
        SchItem::NetLabel(i) => &d.net_labels[i].common,
        SchItem::PowerObject(i) => &d.power_objects[i].common,
        SchItem::Port(i) => &d.ports[i].common,
        SchItem::SheetSymbol(i) => &d.sheet_symbols[i].common,
        SchItem::SheetEntry(i, j) => &d.sheet_symbols[i].entries[j].common,
        SchItem::SheetName(i) => return annotation(&d.sheet_name_annotations[i]),
        SchItem::SheetFileName(i) => return annotation(&d.sheet_filename_annotations[i]),
        SchItem::Label(i) => &d.labels[i].common,
        SchItem::Parameter(i) => &d.parameters[i].common,
        SchItem::ParameterSet(i) => &d.parameter_sets[i].common,
        SchItem::NoErc(i) => &d.no_ercs[i].common,
        SchItem::TextFrame(i) => &d.text_frames[i].common,
        SchItem::Image(i) => &d.images[i].common,
        SchItem::Blanket(i) => &d.blankets[i].common,
        SchItem::Line(i) => &d.lines[i].common,
        SchItem::Polyline(i) => &d.polylines[i].common,
        SchItem::Rectangle(i) => &d.rectangles[i].common,
        SchItem::RoundedRectangle(i) => &d.rounded_rectangles[i].common,
        SchItem::Polygon(i) => &d.polygons[i].common,
        SchItem::Ellipse(i) => &d.ellipses[i].common,
        SchItem::Pie(i) => &d.pies[i].common,
        SchItem::Arc(i) => &d.arcs[i].common,
        SchItem::EllipticalArc(i) => &d.elliptical_arcs[i].common,
        SchItem::Bezier(i) => &d.beziers[i].common,
        SchItem::HarnessConnector(_)
        | SchItem::HarnessEntry(..)
        | SchItem::HarnessType(_)
        | SchItem::SignalHarness(_) => return harness_record(document, item),
        SchItem::Sheet => return None,
    };
    position(common)
}

fn harness_record(d: &Document, item: SchItem) -> Option<u32> {
    let common = match item {
        SchItem::HarnessConnector(i) => &d.harness_connectors[i].common,
        SchItem::HarnessEntry(i, j) => &d.harness_connectors[i].entries[j].common,
        SchItem::HarnessType(i) => &d.harness_connectors[i].harness_type.as_ref()?.common,
        SchItem::SignalHarness(i) => &d.signal_harnesses[i].common,
        _ => return None,
    };
    position(common).map(|p| p | crate::sheet::HARNESS)
}

fn text_of(annotation: &BTreeMap<String, String>) -> &str {
    let found = annotation
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case("Text"));
    found.map_or("", |(_, value)| value)
}

/// The name shown with a sheet symbol: its own, or that of the annotation it owns.
pub(crate) fn sheet_symbol_name(document: &Document, index: usize) -> String {
    let symbol = &document.sheet_symbols[index];
    let owned = owned_text(&document.sheet_name_annotations, symbol.common.source_index);
    owned
        .or(symbol.sheet_name.as_deref())
        .unwrap_or_default()
        .to_owned()
}

/// The file a sheet symbol stands for.
pub(crate) fn sheet_file(document: &Document, index: usize) -> String {
    let symbol = &document.sheet_symbols[index];
    let owned = owned_text(
        &document.sheet_filename_annotations,
        symbol.common.source_index,
    );
    let name = owned.or(symbol.file_name.as_deref());
    name.unwrap_or_default().to_owned()
}

/// The record of the annotation that a sheet symbol owns.
fn owned_record(annotations: &[BTreeMap<String, String>], owner: Option<i32>) -> Option<u32> {
    let owner = owner?.to_string();
    let field = |a: &BTreeMap<String, String>, key: &str| {
        let found = a.iter().find(|(k, _)| k.eq_ignore_ascii_case(key));
        found.map(|(_, v)| v.trim().to_owned())
    };
    let owned = |a: &&BTreeMap<String, String>| field(a, "OwnerIndex").as_ref() == Some(&owner);
    let index = field(annotations.iter().find(owned)?, "__SOURCEINDEX")?;
    index.parse::<u32>().ok()?.checked_sub(1)
}

fn owned_text(annotations: &[BTreeMap<String, String>], owner: Option<i32>) -> Option<&str> {
    let owner = owner?.to_string();
    let owned = annotations.iter().find(|a| {
        a.iter()
            .any(|(k, v)| k.eq_ignore_ascii_case("OwnerIndex") && v.trim() == owner)
    });
    owned.map(text_of)
}

impl PageContent for Sheet {
    fn is_template(&self, object: u32) -> bool {
        self.template.get(object as usize).copied().unwrap_or(false)
    }

    fn sheet(&self) -> Option<&Sheet> {
        Some(self)
    }

    fn connections(&self) -> &[crate::document::Connection] {
        &self.connections
    }

    fn properties(&self, page: &Page, object: u32) -> Vec<Section> {
        let d = &self.document;
        let net = page.net_name(object);
        let general = Section::new("Properties");
        match self.items[object as usize] {
            SchItem::Component(i) => component_sections(&d.components[i], Some((&self.context, d))),
            SchItem::Pin(i, j) => vec![pin_section(&d.components[i].pins[j]).net(net)],
            SchItem::ComponentParameter(i, j) => {
                vec![parameter_section(&d.components[i].parameters[j])]
            }
            SchItem::Parameter(i) => vec![parameter_section(&d.parameters[i])],
            SchItem::Wire(i) => {
                let wire = &d.wires[i];
                let mut section = general.net(net).color("Color", wire.color).key("Color");
                for (n, at) in wire.vertices.iter().enumerate() {
                    section = section
                        .point(&format!("Vertex {}", n + 1), *at)
                        .key(&format!("Vertex{}", n + 1));
                }
                vec![section]
            }
            SchItem::Junction(i) => {
                vec![general.net(net).point("Location", d.junctions[i].location)]
            }
            SchItem::NetLabel(i) => {
                let label = &d.net_labels[i];
                vec![
                    general
                        .text("Net Name", &label.text)
                        .key("Text")
                        .net(net)
                        .point("Location", label.location)
                        .key("Location")
                        .choice("Rotation", "Orientation", label.orientation, TURNS)
                        .color("Color", label.color)
                        .key("Color"),
                ]
            }
            SchItem::PowerObject(i) => {
                let port = &d.power_objects[i];
                vec![
                    general
                        .text("Name", &port.text)
                        .key("Text")
                        .net(net)
                        .choice(
                            "Style",
                            "Style",
                            port.style as i32,
                            match port.is_cross_sheet_connector {
                                true => &[(0, "Left"), (1, "Right")],
                                false => POWER_STYLES,
                            },
                        )
                        .flag("Show Net Name", port.show_net_name)
                        .key("ShowNetName")
                        .point("Location", port.location)
                        .key("Location")
                        .choice(
                            "Rotation",
                            "Orientation",
                            (port.rotation / 90.0).round() as i32,
                            TURNS,
                        )
                        .color("Color", port.color)
                        .key("Color"),
                ]
            }
            SchItem::Port(i) => {
                let port = &d.ports[i];
                vec![
                    general
                        .text("Name", &port.name)
                        .key("Name")
                        .net(net)
                        .choice("I/O Type", "IOType", port.io_type, IO_TYPES)
                        .text(
                            "Harness Type",
                            port.harness_type.as_deref().unwrap_or_default(),
                        )
                        .key("HarnessType")
                        .point("Location", port.location)
                        .key("Location")
                        .length("Width", port.width)
                        .key("Width")
                        .length("Height", port.height)
                        .key("Height")
                        .color("Border", port.color)
                        .key("Color")
                        .color("Fill", port.area_color)
                        .key("AreaColor"),
                ]
            }
            SchItem::SheetSymbol(i) => {
                let symbol = &d.sheet_symbols[i];
                let file = owned_text(&d.sheet_filename_annotations, symbol.common.source_index);
                let own = symbol.common.source_index;
                let parameters = d
                    .parameters
                    .iter()
                    .filter(|p| own.is_some() && Some(p.common.owner_index) == own);
                let mut sections = vec![
                    general
                        .text("Designator", sheet_symbol_name(d, i))
                        .key_of(
                            owned_record(&d.sheet_name_annotations, symbol.common.source_index),
                            "Text",
                        )
                        .text(
                            "File Name",
                            file.or(symbol.file_name.as_deref()).unwrap_or_default(),
                        )
                        .key_of(
                            owned_record(&d.sheet_filename_annotations, symbol.common.source_index),
                            "Text",
                        )
                        .point("Location", symbol.location)
                        .length("Width", symbol.x_size)
                        .key("XSize")
                        .length("Height", symbol.y_size)
                        .key("YSize"),
                    symbol
                        .entries
                        .iter()
                        .fold(Section::new("Sheet Entries"), |section, entry| {
                            section.text(&entry.name, io_type(entry.io_type))
                        }),
                    parameters.fold(Section::new("Parameters"), |section, p| {
                        let record = position(&p.common);
                        section
                            .text(&p.name, &p.value)
                            .key_of(record, "Text")
                            .removable(record)
                    }),
                ];
                sections.retain(|s| !s.rows.is_empty());
                sections
            }
            SchItem::SheetEntry(i, j) => {
                let entry = &d.sheet_symbols[i].entries[j];
                vec![
                    general
                        .text("Name", &entry.name)
                        .key("Name")
                        .net(net)
                        .choice("I/O Type", "IOType", entry.io_type, IO_TYPES)
                        .text(
                            "Harness Type",
                            entry.harness_type.as_deref().unwrap_or_default(),
                        )
                        .key("HarnessType"),
                ]
            }
            SchItem::HarnessConnector(i) => {
                let connector = &d.harness_connectors[i];
                let kind = connector.harness_type.as_ref();
                let own = kind.and_then(|_| harness_record(d, SchItem::HarnessType(i)));
                let entries = connector.entries.iter().enumerate();
                vec![
                    general
                        .text("Harness Type", kind.map_or("", |t| &t.text))
                        .key_of(own, "Text")
                        .point("Location", connector.location)
                        .key("Location")
                        .length("Width", connector.x_size)
                        .key("XSize")
                        .length("Height", connector.y_size)
                        .key("YSize")
                        .length("Primary Position", connector.primary_connection_position)
                        .key("PrimaryConnectionPosition"),
                    entries.fold(Section::new("Entries"), |section, (j, entry)| {
                        let record = harness_record(d, SchItem::HarnessEntry(i, j));
                        section
                            .text((j + 1).to_string(), &entry.name)
                            .key_of(record, "Name")
                            .removable(record)
                    }),
                ]
            }
            SchItem::HarnessEntry(i, j) => {
                let entry = &d.harness_connectors[i].entries[j];
                vec![
                    general
                        .text("Harness Name", &entry.name)
                        .key("Name")
                        .net(net),
                ]
            }
            SchItem::HarnessType(i) => {
                let kind = d.harness_connectors[i].harness_type.as_ref();
                vec![
                    general
                        .text("Harness Type", kind.map_or("", |t| &t.text))
                        .key("Text"),
                ]
            }
            SchItem::SignalHarness(i) => {
                let harness = &d.signal_harnesses[i];
                vec![general.color("Color", harness.color).key("Color")]
            }
            SchItem::Blanket(i) => {
                let blanket = &d.blankets[i];
                vec![general.color("Color", blanket.color).key("Color")]
            }
            SchItem::ParameterSet(i) => {
                let set = &d.parameter_sets[i];
                let own = set.common.source_index;
                let parameters = d.parameters.iter();
                let parameters =
                    parameters.filter(|p| own.is_some() && Some(p.common.owner_index) == own);
                vec![
                    general
                        .text("Label", set.name.as_deref().unwrap_or_default())
                        .key("Name")
                        .point("Location", set.location)
                        .key("Location")
                        .choice("Rotation", "Orientation", set.orientation, TURNS)
                        .color("Color", set.color)
                        .key("Color"),
                    parameters.fold(Section::new("Parameters"), |section, p| {
                        let record = position(&p.common);
                        section
                            .text(&p.name, &p.value)
                            .key_of(record, "Text")
                            .removable(record)
                    }),
                ]
            }
            SchItem::Label(i) => {
                let label = &d.labels[i];
                vec![
                    general
                        .text("Text", &label.text)
                        .key("Text")
                        .point("Location", label.location)
                        .key("Location")
                        .choice(
                            "Rotation",
                            "Orientation",
                            (label.rotation / 90.0).round() as i32,
                            TURNS,
                        )
                        .choice(
                            "Justification",
                            "Justification",
                            label.justification as i32,
                            ANCHORS,
                        )
                        .color("Color", label.color)
                        .key("Color"),
                ]
            }
            SchItem::TextFrame(i) => {
                let frame = &d.text_frames[i];
                vec![
                    general
                        .text("Text", frame.text.replace("~1", "\n"))
                        .key("Text"),
                ]
            }
            SchItem::NoErc(i) => vec![general.point("Location", d.no_ercs[i].location)],
            SchItem::Image(i) => {
                let image = &d.images[i];
                vec![
                    general
                        .some_text("File Name", image.filename.as_deref())
                        .flag("Embedded", image.embed_image)
                        .flag("Keep Aspect Ratio", image.keep_aspect),
                ]
            }
            _ => {
                let bounds = page.scene.bounds_of(|o| o == object);
                vec![bounds.map_or(general.clone(), |b| {
                    general.row("Location", crate::Value::Point([b[0].into(), b[1].into()]))
                })]
            }
        }
    }
}

fn component_sections(component: &Component, sheet: Option<(&Context, &Document)>) -> Vec<Section> {
    let resolved = |name: &str, value: &str| match sheet {
        Some((ctx, doc)) if value.starts_with('=') => {
            crate::special::resolve_on_sheet(ctx, doc, Some(component), value, Some(name))
        }
        _ => resolve(component, value).to_owned(),
    };
    let comment = parameter(component, "Comment").map(|c| resolved("Comment", c));
    let own = |name: &str| {
        let named = |p: &&Parameter| p.name.eq_ignore_ascii_case(name);
        position(&component.parameters.iter().find(named)?.common)
    };
    let record = component.source_index.and_then(|r| u32::try_from(r).ok());
    let mut general = Section::new("General").text("Designator", designator(component));
    if let Some(record) = own("Designator") {
        general = general.key_of(Some(record), "Text");
    }
    if let Some(comment) = comment {
        general = general.text("Comment", comment);
        // A value like `=Voltage` stands for another parameter, which is the one to change.
        let plain = parameter(component, "Comment").is_some_and(|c| !c.starts_with('='));
        if let Some(record) = own("Comment").filter(|_| plain) {
            general = general.key_of(Some(record), "Text");
        }
    }
    if component.part_count > 1 {
        let parts: Vec<_> = (1..=component.part_count)
            .map(|n| (n, format!("{n} of {}", component.part_count)))
            .collect();
        let parts: Vec<_> = parts.iter().map(|(n, text)| (*n, &**text)).collect();
        general = general.choice("Part", "CurrentPartId", component.current_part_id, &parts);
    }
    let library = component
        .source_library_name
        .as_deref()
        .or(component.library_path.as_deref());
    general = general
        .text(
            "Description",
            component.description.as_deref().unwrap_or_default(),
        )
        .key_of(record, "ComponentDescription")
        .some_text("Design Item ID", component.design_item_id.as_deref())
        .some_text("Library Reference", component.lib_reference.as_deref())
        .some_text("Source", library);
    let location = Section::new("Location")
        .point("(X/Y)", component.location)
        .choice("Rotation", "Rotation", component.orientation, TURNS)
        .flag("Mirrored", component.is_mirrored);
    let mut sections = vec![general, location];
    let parameters = component.parameters.iter().filter(|p| {
        !["Designator", "Comment"]
            .iter()
            .any(|n| p.name.eq_ignore_ascii_case(n))
    });
    let parameters = parameters.fold(Section::new("Parameters"), |section, p| {
        let record = position(&p.common);
        section
            // As it is in the file, because this is what the user changes.
            .text(&p.name, &p.value)
            .key_of(record, "Text")
            .removable(record)
    });
    sections.push(parameters);
    sections.push(footprint_section(&component.implementations));
    let pins = component
        .pins
        .iter()
        .fold(Section::new("Pins"), |section, pin| {
            let number = pin.designator.as_deref().unwrap_or_default();
            section.text(number, plain(pin.name.as_deref().unwrap_or_default()))
        });
    sections.push(pins);
    sections.retain(|s| !s.rows.is_empty());
    sections
}

fn footprint_section(models: &[Implementation]) -> Section {
    let footprints = models.iter().filter(|m| {
        m.model_type
            .as_deref()
            .is_some_and(|t| t.eq_ignore_ascii_case("PCBLIB"))
    });
    footprints.fold(Section::new("Footprints"), |section, model| {
        let label = if model.is_current {
            "Current"
        } else {
            "Alternate"
        };
        section.some_text(label, model.model_name.as_deref())
    })
}

/// Pin names mark the letters under a bar with backslashes.
fn plain(name: &str) -> String {
    name.replace('\\', "")
}

fn pin_section(pin: &Pin) -> Section {
    Section::new("Pin")
        .some_text("Designator", pin.designator.as_deref())
        .some_text("Name", pin.name.as_deref().map(plain).as_deref())
        .text("Electrical Type", electrical_type(pin))
        .some_text("Description", pin.description.as_deref())
        .point("Location", pin.location)
        .length("Pin Length", pin.length)
        .flag("Show Designator", pin.show_designator)
        .flag("Show Name", pin.show_name)
        .flag("Hidden", pin.is_hidden)
}

pub(crate) fn electrical_type(pin: &Pin) -> &'static str {
    use altium::PinElectricalType as Type;
    match pin.electrical_type {
        Type::Input => "Input",
        Type::InputOutput => "I/O",
        Type::Output => "Output",
        Type::OpenCollector => "Open Collector",
        Type::Passive => "Passive",
        Type::HiZ => "HiZ",
        Type::OpenEmitter => "Open Emitter",
        Type::Power => "Power",
    }
}

const IO_TYPES: &[(i32, &str)] = &[
    (0, "Unspecified"),
    (1, "Output"),
    (2, "Input"),
    (3, "Bidirectional"),
];

pub(crate) fn io_type(value: i32) -> &'static str {
    let known = IO_TYPES.iter().find(|(n, _)| *n == value);
    known.map_or("Unspecified", |(_, name)| name)
}

const POWER_STYLES: &[(i32, &str)] = &[
    (0, "Circle"),
    (1, "Arrow"),
    (2, "Bar"),
    (3, "Wave"),
    (4, "Power Ground"),
    (5, "Signal Ground"),
    (6, "Earth"),
];

fn parameter_section(parameter: &Parameter) -> Section {
    Section::new("Parameter")
        .text("Name", &parameter.name)
        .text("Value", &parameter.value)
        .key("Text")
        .flag("Visible", parameter.is_visible)
        .key("!IsHidden")
        .point("Location", parameter.location)
        .key("Location")
        .choice("Rotation", "Orientation", parameter.orientation, TURNS)
        .color("Color", parameter.color)
        .key("Color")
}

/// Pages of a library whose symbols are already decoded.
pub(crate) fn library_pages(library: Library) -> Vec<Page> {
    let style = library.render_style();
    library
        .components
        .into_iter()
        .flat_map(|c| symbol_pages(c, &style, Shown::default()))
        .collect()
}

/// One page for each part of a symbol.
pub(crate) fn symbol_pages(component: Component, style: &SchStyle, shown: Shown) -> Vec<Page> {
    (1..=component.part_count.max(1))
        .map(|part| symbol_page(component.clone(), part, style, shown))
        .collect()
}

/// What to show of symbols in a library beyond the usual.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shown {
    /// The designator and comment. Altium leaves them out unless the user asks for them, because
    /// their places on a sheet are often automatic.
    pub texts: bool,
    /// Pins that are hidden on sheets. Nobody sees where they are, so that can be anywhere.
    pub hidden_pins: bool,
    /// From the settings, and not from who asks for the rest.
    #[serde(skip)]
    pub display: SheetDisplay,
}

/// How sheets and symbols are drawn. These are settings of the program, and files don't have them. The defaults are
/// Altium's.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SheetDisplay {
    pub cross_overs: bool,
    pub pin_direction: bool,
    pub sheet_entry_direction: bool,
    pub port_direction: bool,
    pub unconnected_left_to_right: bool,
    pub harness_color: bool,
    pub pin_designators: bool,
    /// The margins of pins, along and across them, in mils.
    pub designator_margin: [f64; 2],
    pub name_margin: [f64; 2],
}

impl Default for SheetDisplay {
    fn default() -> Self {
        Self {
            cross_overs: false,
            pin_direction: true,
            sheet_entry_direction: true,
            port_direction: true,
            unconnected_left_to_right: true,
            harness_color: true,
            pin_designators: true,
            designator_margin: [80.0, 0.0],
            name_margin: [50.0, 0.0],
        }
    }
}

impl SheetDisplay {
    fn apply(&self, style: &mut SchStyle) {
        let usual = SchStyle::default();
        let by_default = Self::default();
        // Measured in Altium's drawings, text isn't exactly at its margin. So only what differs from the default counts.
        let units = |own: f64, usual: f64| (own - usual) / 10.0;
        let [name, number] = [
            (self.name_margin, by_default.name_margin),
            (self.designator_margin, by_default.designator_margin),
        ]
        .map(|(own, usual)| [units(own[0], usual[0]), units(own[1], usual[1])]);
        style.wire_hops = self.cross_overs;
        style.pin_direction = self.pin_direction;
        style.entry_direction = self.sheet_entry_direction;
        style.port_direction = self.port_direction;
        style.ports_left_to_right = self.unconnected_left_to_right;
        style.use_harness_color = self.harness_color;
        style.pin_numbers = self.pin_designators;
        style.pin_name_margin = usual.pin_name_margin + name[0];
        style.pin_name_lift = name[1];
        style.pin_number_margin = usual.pin_number_margin + number[0];
        style.pin_number_lift = number[1];
    }
}

/// Shows a part.
pub(crate) fn symbol_page(
    mut component: Component,
    part: i32,
    style: &SchStyle,
    shown: Shown,
) -> Page {
    component.current_part_id = part;
    let mut style = style.clone();
    shown.display.apply(&mut style);
    let mut drawn = component.clone();
    drawn.show_hidden_pins = shown.hidden_pins;
    let own = |p: &&mut Parameter| {
        let names = ["Designator", "Comment"];
        !shown.texts && names.iter().any(|n| p.name.eq_ignore_ascii_case(n))
    };
    for parameter in drawn.parameters.iter_mut().filter(own) {
        parameter.is_visible = false;
    }
    let mut numbers = Numbers::default();
    let mut painter = Painter::numbered(|item| numbers.number(item));
    render_component_with_style(&mut painter, &drawn, &MILS, &style);
    let scene = painter.finish();
    let objects = numbers
        .items
        .iter()
        .map(|&item| symbol_object(&component, item))
        .collect();
    let name = if component.part_count > 1 {
        format!("{} (Part {})", component.name, component.current_part_id)
    } else {
        component.name.clone()
    };
    Page {
        name,
        component: component.name.clone(),
        description: component.description.clone().unwrap_or_default(),
        // Not too close to small symbols, and with the origin in view.
        area: scene::join(fallback_area(&scene), [-300.0, -300.0, 300.0, 300.0]),
        scene,
        layers: Vec::new(),
        zones: Vec::new(),
        datum: [0.0; 2],
        metric: false,
        objects,
        nets: Vec::new(),
        content: Box::new(SymbolContent {
            component,
            items: numbers.items,
        }),
        hit_index: std::sync::Arc::new(std::sync::OnceLock::new()),
        children: std::sync::Arc::new(std::sync::OnceLock::new()),
    }
}

fn position(common: &altium::sch::PrimitiveCommon) -> Option<u32> {
    common.source_index.and_then(|i| u32::try_from(i).ok())
}

fn symbol_object(component: &Component, item: SchItem) -> Object {
    let (kind, name) = match item {
        SchItem::Pin(_, i) => ("Pin", component.pins[i].designator.as_deref()),
        SchItem::ComponentParameter(_, i) => {
            let parameter = &component.parameters[i];
            let designator = parameter.name.eq_ignore_ascii_case("Designator");
            (
                if designator {
                    "Designator"
                } else {
                    "Parameter"
                },
                Some(&*parameter.value),
            )
        }
        SchItem::Label(i) => ("Text String", Some(&*component.labels[i].text)),
        SchItem::Rectangle(_) => ("Rectangle", None),
        SchItem::RoundedRectangle(_) => ("Round Rectangle", None),
        SchItem::Polygon(_) => ("Polygon", None),
        SchItem::Ellipse(_) => ("Ellipse", None),
        SchItem::Pie(_) => ("Pie Chart", None),
        SchItem::TextFrame(_) => ("Text Frame", None),
        SchItem::Image(_) => ("Image", None),
        SchItem::Line(_) | SchItem::Polyline(_) => ("Line", None),
        SchItem::Arc(_) => ("Arc", None),
        SchItem::EllipticalArc(_) => ("Elliptical Arc", None),
        SchItem::Bezier(_) => ("Bezier", None),
        _ => ("Symbol", Some(&*component.name)),
    };
    Object {
        kind,
        name: name.unwrap_or_default().to_owned(),
        record: with_primitive!(component, item, |it| position(&it.common), None),
        ..Object::default()
    }
}

struct SymbolContent {
    component: Component,
    items: Vec<SchItem>,
}

const WIDTHS: &[(i32, &str)] = &[(0, "Smallest"), (1, "Small"), (2, "Medium"), (3, "Large")];
const STYLES: &[(i32, &str)] = &[
    (0, "Solid"),
    (1, "Dashed"),
    (2, "Dotted"),
    (3, "Dash Dotted"),
];
const TURNS: &[(i32, &str)] = &[
    (0, "0 Degrees"),
    (1, "90 Degrees"),
    (2, "180 Degrees"),
    (3, "270 Degrees"),
];
const ANCHORS: &[(i32, &str)] = &[
    (0, "Bottom Left"),
    (1, "Bottom Center"),
    (2, "Bottom Right"),
    (3, "Center Left"),
    (4, "Center"),
    (5, "Center Right"),
    (6, "Top Left"),
    (7, "Top Center"),
    (8, "Top Right"),
];
const ELECTRICAL: &[(i32, &str)] = &[
    (0, "Input"),
    (1, "I/O"),
    (2, "Output"),
    (3, "Open Collector"),
    (4, "Passive"),
    (5, "HiZ"),
    (6, "Open Emitter"),
    (7, "Power"),
];
const COMPONENT_KINDS: &[(i32, &str)] = &[
    (0, "Standard"),
    (1, "Mechanical"),
    (2, "Graphical"),
    (3, "Net Tie (In BOM)"),
    (4, "Net Tie"),
    (5, "Standard (No BOM)"),
    (6, "Jumper"),
];
const INNER_EDGE: &[(i32, &str)] = &[(0, "No Symbol"), (3, "Clock")];
const OUTER_EDGE: &[(i32, &str)] = &[
    (0, "No Symbol"),
    (1, "Dot"),
    (4, "Active Low Input"),
    (17, "Active Low Output"),
];
const INSIDE: &[(i32, &str)] = &[
    (0, "No Symbol"),
    (8, "Postponed Output"),
    (9, "Open Collector"),
    (10, "HiZ"),
    (11, "High Current"),
    (12, "Pulse"),
    (13, "Schmitt"),
    (22, "Open Collector Pull Up"),
    (23, "Open Emitter"),
    (24, "Open Emitter Pull Up"),
    (30, "Shift Left"),
    (32, "Open Output"),
];
const OUTSIDE: &[(i32, &str)] = &[
    (0, "No Symbol"),
    (2, "Right Left Signal Flow"),
    (5, "Analog Signal In"),
    (6, "Not Logic Connection"),
    (25, "Digital Signal In"),
    (33, "Left Right Signal Flow"),
    (34, "Bidirectional Signal Flow"),
];

impl PageContent for SymbolContent {
    fn properties(&self, _: &Page, object: u32) -> Vec<Section> {
        self.sections(self.items[object as usize])
    }

    fn page_properties(&self) -> Vec<Section> {
        let c = &self.component;
        let parameter = |name: &str| {
            c.parameters
                .iter()
                .find(|p| p.name.eq_ignore_ascii_case(name))
        };
        let mut general = Section::new("General")
            .text(
                "Design Item ID",
                c.design_item_id.as_deref().unwrap_or(&c.name),
            )
            .key_of(Some(0), "DesignItemId");
        for (label, name) in [("Designator", "Designator"), ("Comment", "Comment")] {
            if let Some(p) = parameter(name) {
                general = general
                    .text(label, &p.value)
                    .key_of(position(&p.common), "Text");
            }
        }
        general = general
            .text("Description", c.description.as_deref().unwrap_or_default())
            .key_of(Some(0), "ComponentDescription")
            .choice("Type", "ComponentKind", c.component_kind, COMPONENT_KINDS);
        if let Some(field) = general.rows.last_mut().and_then(|r| r.field.as_mut()) {
            field.record = Some(0);
        }
        if c.part_count > 1 {
            general = general.text("Part", format!("{} of {}", c.current_part_id, c.part_count));
        }
        let own = |p: &&Parameter| {
            !["Designator", "Comment"]
                .iter()
                .any(|n| p.name.eq_ignore_ascii_case(n))
        };
        let parameters = c.parameters.iter().filter(own);
        let parameters = parameters.fold(Section::new("Parameters"), |section, p| {
            let record = position(&p.common);
            section
                .text(&p.name, &p.value)
                .key_of(record, "Text")
                .removable(record)
        });
        let models = c.implementations.iter().filter(|m| {
            m.model_type
                .as_deref()
                .is_some_and(|t| t.eq_ignore_ascii_case("PCBLIB"))
        });
        let footprints = models.fold(Section::new("Footprints"), |section, model| {
            let name = if model.is_current {
                "Current"
            } else {
                "Alternate"
            };
            section
                .text(name, model.model_name.as_deref().unwrap_or_default())
                .removable(position(&model.common))
        });
        vec![general, parameters, footprints]
    }
}

impl SymbolContent {
    fn sections(&self, item: SchItem) -> Vec<Section> {
        let c = &self.component;
        let general = Section::new("Properties");
        let last = |section: Section, line: i32| section.choice("Line", "LineWidth", line, WIDTHS);
        let section = match item {
            SchItem::Pin(_, i) => return pin_fields(&c.pins[i]),
            SchItem::ComponentParameter(_, i) => {
                let p = &c.parameters[i];
                general
                    .text("Name", &p.name)
                    .text("Value", &p.value)
                    .key("Text")
                    .flag("Visible", p.is_visible)
                    .key("!IsHidden")
                    .point("Location", p.location)
                    .key("Location")
                    .choice("Rotation", "Orientation", p.orientation, TURNS)
                    .color("Color", p.color)
                    .key("Color")
            }
            SchItem::Label(i) => {
                let l = &c.labels[i];
                general
                    .text("Text", &l.text)
                    .key("Text")
                    .point("Location", l.location)
                    .key("Location")
                    .choice("Rotation", "Orientation", (l.rotation / 90.0) as i32, TURNS)
                    .choice(
                        "Justification",
                        "Justification",
                        l.justification as i32,
                        ANCHORS,
                    )
                    .color("Color", l.color)
                    .key("Color")
            }
            SchItem::TextFrame(i) => {
                let t = &c.text_frames[i];
                general
                    .text("Text", t.text.replace("~1", "\n"))
                    .key("Text")
                    .point("Bottom Left", t.corner1)
                    .key("Location")
                    .point("Top Right", t.corner2)
                    .key("Corner")
                    .flag("Border", t.show_border)
                    .key("ShowBorder")
                    .flag("Word Wrap", t.word_wrap)
                    .key("WordWrap")
                    .color("Text Color", t.text_color)
                    .key("TextColor")
                    .color("Fill Color", t.fill_color)
                    .key("AreaColor")
            }
            SchItem::Rectangle(i) => {
                let r = &c.rectangles[i];
                let width = altium::sch::binary::line_width_to_index(r.line_width);
                last(corners(general, r.corner1, r.corner2), width)
                    .choice("Line Style", "LineStyle", r.line_style, STYLES)
                    .color("Border", r.color)
                    .key("Color")
                    .flag("Fill", r.is_filled)
                    .key("IsSolid")
                    .color("Fill Color", r.fill_color)
                    .key("AreaColor")
            }
            SchItem::RoundedRectangle(i) => {
                let r = &c.rounded_rectangles[i];
                last(corners(general, r.corner1, r.corner2), r.line_width)
                    .length("Corner X Radius", r.corner_radius_x)
                    .key("CornerXRadius")
                    .length("Corner Y Radius", r.corner_radius_y)
                    .key("CornerYRadius")
                    .color("Border", r.color)
                    .key("Color")
                    .flag("Fill", r.is_filled)
                    .key("IsSolid")
                    .color("Fill Color", r.fill_color)
                    .key("AreaColor")
            }
            SchItem::Line(i) => {
                let l = &c.lines[i];
                let width = altium::sch::binary::line_width_to_index(l.width);
                last(corners(general, l.start, l.end), width)
                    .choice("Line Style", "LineStyle", l.line_style, STYLES)
                    .color("Color", l.color)
                    .key("Color")
            }
            SchItem::Polyline(i) => {
                let l = &c.polylines[i];
                last(vertices(general, &l.vertices), l.line_width)
                    .choice("Line Style", "LineStyle", l.line_style, STYLES)
                    .color("Color", l.color)
                    .key("Color")
            }
            SchItem::Bezier(i) => {
                let b = &c.beziers[i];
                last(vertices(general, &b.control_points), b.line_width)
                    .color("Color", b.color)
                    .key("Color")
            }
            SchItem::Polygon(i) => {
                let p = &c.polygons[i];
                last(vertices(general, &p.vertices), p.line_width)
                    .color("Border", p.color)
                    .key("Color")
                    .flag("Fill", p.is_filled)
                    .key("IsSolid")
                    .color("Fill Color", p.fill_color)
                    .key("AreaColor")
            }
            SchItem::Arc(i) => {
                let a = &c.arcs[i];
                last(
                    arc(general, a.center, a.radius, a.start_angle, a.end_angle),
                    a.line_width,
                )
                .color("Color", a.color)
                .key("Color")
            }
            SchItem::Pie(i) => {
                let p = &c.pies[i];
                last(
                    arc(general, p.center, p.radius, p.start_angle, p.end_angle),
                    p.line_width,
                )
                .color("Border", p.color)
                .key("Color")
                .flag("Fill", p.is_filled)
                .key("IsSolid")
                .color("Fill Color", p.fill_color)
                .key("AreaColor")
            }
            SchItem::EllipticalArc(i) => {
                let a = &c.elliptical_arcs[i];
                let width = altium::sch::binary::line_width_to_index(a.line_width);
                last(
                    arc(
                        general,
                        a.center,
                        a.primary_radius,
                        a.start_angle,
                        a.end_angle,
                    ),
                    width,
                )
                .length("Secondary Radius", a.secondary_radius)
                .key("SecondaryRadius")
                .color("Color", a.color)
                .key("Color")
            }
            SchItem::Ellipse(i) => {
                let e = &c.ellipses[i];
                let section = general
                    .point("Location", e.center)
                    .key("Location")
                    .length("X Radius", e.radius_x)
                    .key("Radius")
                    .length("Y Radius", e.radius_y)
                    .key("SecondaryRadius");
                last(section, e.line_width)
                    .color("Border", e.color)
                    .key("Color")
                    .flag("Fill", e.is_filled)
                    .key("IsSolid")
                    .color("Fill Color", e.fill_color)
                    .key("AreaColor")
            }
            SchItem::Image(i) => {
                let image = &c.images[i];
                corners(general, image.corner1, image.corner2)
                    .some_text("File Name", image.filename.as_deref())
                    .flag("Keep Aspect Ratio", image.keep_aspect)
                    .key("KeepAspect")
            }
            _ => return component_sections(c, None),
        };
        vec![section]
    }
}

fn corners(section: Section, a: CoordPoint, b: CoordPoint) -> Section {
    section
        .point("Start", a)
        .key("Location")
        .point("End", b)
        .key("Corner")
}

fn vertices(section: Section, points: &[CoordPoint]) -> Section {
    points.iter().enumerate().fold(section, |section, (i, at)| {
        section
            .point(&format!("Vertex {}", i + 1), *at)
            .key(&format!("Vertex{}", i + 1))
    })
}

fn arc(section: Section, center: CoordPoint, radius: Coord, start: f64, end: f64) -> Section {
    section
        .point("Location", center)
        .key("Location")
        .length("Radius", radius)
        .key("Radius")
        .angle("Start Angle", start)
        .key("StartAngle")
        .angle("End Angle", end)
        .key("EndAngle")
}

fn pin_fields(pin: &Pin) -> Vec<Section> {
    let text = |value: &Option<String>| value.clone().unwrap_or_default();
    let general = Section::new("Properties")
        .text("Designator", text(&pin.designator))
        .key("Designator")
        .text("Name", text(&pin.name))
        .key("Name")
        .choice(
            "Electrical Type",
            "Electrical",
            pin.electrical_type as i32,
            ELECTRICAL,
        )
        .text("Description", text(&pin.description))
        .key("Description")
        .point("Location", pin.location)
        .key("Location")
        .choice("Rotation", "Orientation", pin.orientation as i32, TURNS)
        .length("Pin Length", pin.length)
        .key("PinLength")
        .flag("Show Designator", pin.show_designator)
        .key("ShowDesignator")
        .flag("Show Name", pin.show_name)
        .key("ShowName")
        .flag("Visible", !pin.is_hidden)
        .key("!IsHidden")
        .color("Color", pin.color)
        .key("Color");
    let symbols = Section::new("Symbols")
        .choice("Inside", "Inside", pin.symbol_inside, INSIDE)
        .choice(
            "Inside Edge",
            "InnerEdge",
            pin.symbol_inner_edge,
            INNER_EDGE,
        )
        .choice(
            "Outside Edge",
            "OuterEdge",
            pin.symbol_outer_edge,
            OUTER_EDGE,
        )
        .choice("Outside", "Outside", pin.symbol_outside, OUTSIDE);
    vec![general, symbols]
}

#[test]
fn a_sheet_template_is_drawn_but_not_selected() {
    let mut stream = Vec::new();
    for record in [
        "|HEADER=Protel for Windows - Schematic Capture Binary File Version 5.0|Weight=4",
        "|RECORD=31|SheetStyle=0",
        "|RECORD=39|FileName=Title.SchDot",
        "|RECORD=13|OwnerIndex=1|Location.X=100|Location.Y=100|Corner.X=200|Corner.Y=100",
        "|RECORD=13|Location.X=100|Location.Y=200|Corner.X=200|Corner.Y=200",
    ] {
        stream.extend((record.len() as u32 + 1).to_le_bytes());
        stream.extend(record.as_bytes());
        stream.push(0);
    }
    let doc = Document::from_streams(BTreeMap::from([("FileHeader".to_owned(), stream)])).unwrap();
    let context = Context::default();
    let page = Sheet::page(&context, doc);
    let all = page.in_area([-1e9, -1e9, 1e9, 1e9], true, |_| true);
    assert_eq!(all.len(), 1);
    assert_eq!(page.objects[all[0] as usize].record, Some(3));
    assert!(page.hit([1500.0, 1000.0], 1.0, Some).is_empty());
    assert!(page.scene.layers.iter().flat_map(|l| &l.shapes).any(|s| {
        page.object(s.object).is_some_and(|o| o.record == Some(2))
            && s.distance([1500.0, 1000.0]) <= 1.0
    }));
}
