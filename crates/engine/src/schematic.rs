//! Pages for schematic sheets and symbols.

use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::sync::Arc;

use altium::CoordRect;
use altium::render::sch::{SchStyle, render_component_with_style, render_document_with_style};
use altium::render::{CoordTransform, SchItem};
use altium::sch::{Component, Document, Implementation, Library, Parameter, Pin};
use altium_io::{Layout, Records};
use scene::{Painter, Scene};

use crate::document::{PageContent, Zone};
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

pub(crate) struct Sheet {
    document: Document,
    items: Vec<SchItem>,
}

impl Sheet {
    pub fn page(name: &str, mut document: Document) -> Page {
        attach_pictures(&mut document);
        let mut numbers = Numbers::default();
        let mut painter = Painter::numbered(|item| numbers.number(item));
        let mut style = SchStyle::for_document(&document);
        // Special strings that Altium fills in itself.
        style
            .parameters
            .insert("DOCUMENTNAME".to_owned(), name.to_owned());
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
            .map(|&item| describe(&document, item, &numbers.of))
            .collect();
        let nets = nets::connect(&contacts, &mut objects);
        name_wires(&mut objects, &nets);
        let zones = component_zones(&document, &numbers.of);

        let area = document
            .sheet()
            .map_or_else(|| fallback_area(&scene), |s| rect(s.rect()));
        Page {
            name: name.to_owned(),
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
                document,
                items: numbers.items,
            }),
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
    Some((altium::encoding::decode(name), contents))
}

pub(crate) fn designator(component: &Component) -> &str {
    parameter(component, "Designator")
        .or(component.designator_prefix.as_deref())
        .unwrap_or_default()
}

fn parameter<'a>(component: &'a Component, name: &str) -> Option<&'a str> {
    let found = component
        .parameters
        .iter()
        .find(|p| p.name.eq_ignore_ascii_case(name))?;
    Some(&found.value)
}

/// Follows a value like `=Voltage` to the parameter it names.
fn resolve<'a>(component: &'a Component, value: &'a str) -> &'a str {
    let target = value
        .strip_prefix('=')
        .and_then(|name| parameter(component, name.trim()));
    target.unwrap_or(value)
}

fn describe(document: &Document, item: SchItem, numbers: &HashMap<SchItem, u32>) -> Object {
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
            let p = &document.components[i].parameters[j];
            let kind = if p.name.eq_ignore_ascii_case("Designator") {
                "Designator"
            } else {
                "Parameter"
            };
            part_of(i, object(kind, resolve(&document.components[i], &p.value)))
        }
        SchItem::Wire(_) => object("Wire", ""),
        SchItem::Bus(_) => object("Bus", ""),
        SchItem::BusEntry(_) => object("Bus Entry", ""),
        SchItem::Junction(_) => object("Junction", ""),
        SchItem::NetLabel(i) => object("Net Label", &document.net_labels[i].text),
        SchItem::PowerObject(i) => object("Power Port", &document.power_objects[i].text),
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
        SchItem::SignalHarness(_) => object("Signal Harness", ""),
        SchItem::Label(i) => object("Text String", &document.labels[i].text),
        SchItem::Parameter(i) => object("Parameter", &document.parameters[i].value),
        SchItem::ParameterSet(i) => object(
            "Parameter Set",
            document.parameter_sets[i]
                .name
                .as_deref()
                .unwrap_or_default(),
        ),
        SchItem::NoErc(_) => object("No ERC", ""),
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

fn text_of(annotation: &BTreeMap<String, String>) -> &str {
    let found = annotation
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case("Text"));
    found.map_or("", |(_, value)| value)
}

/// The name shown with a sheet symbol: its own, or that of the annotation it owns.
fn sheet_symbol_name(document: &Document, index: usize) -> String {
    let symbol = &document.sheet_symbols[index];
    let owned = owned_text(&document.sheet_name_annotations, symbol.common.source_index);
    owned
        .or(symbol.sheet_name.as_deref())
        .unwrap_or_default()
        .to_owned()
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
    fn properties(&self, page: &Page, object: u32) -> Vec<Section> {
        let d = &self.document;
        let net = page.net_name(object);
        let general = Section::new("Properties");
        match self.items[object as usize] {
            SchItem::Component(i) => component_sections(&d.components[i]),
            SchItem::Pin(i, j) => vec![pin_section(&d.components[i].pins[j]).net(net)],
            SchItem::ComponentParameter(i, j) => {
                vec![parameter_section(&d.components[i].parameters[j])]
            }
            SchItem::Parameter(i) => vec![parameter_section(&d.parameters[i])],
            SchItem::Wire(i) => {
                let wire = &d.wires[i];
                let mut section = general.net(net).color("Color", wire.color);
                for (n, at) in wire.vertices.iter().enumerate() {
                    section = section.point(&format!("Vertex {}", n + 1), *at);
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
                        .net(net)
                        .point("Location", label.location)
                        .angle("Rotation", f64::from(label.orientation) * 90.0)
                        .color("Color", label.color),
                ]
            }
            SchItem::PowerObject(i) => {
                let port = &d.power_objects[i];
                vec![
                    general
                        .text("Name", &port.text)
                        .net(net)
                        .text("Style", format!("{:?}", port.style))
                        .flag("Show Net Name", port.show_net_name)
                        .point("Location", port.location)
                        .angle("Rotation", port.rotation)
                        .color("Color", port.color),
                ]
            }
            SchItem::Port(i) => {
                let port = &d.ports[i];
                vec![
                    general
                        .text("Name", &port.name)
                        .net(net)
                        .text("I/O Type", io_type(port.io_type))
                        .some_text("Harness Type", port.harness_type.as_deref())
                        .point("Location", port.location)
                        .length("Width", port.width)
                        .length("Height", port.height)
                        .color("Border", port.color)
                        .color("Fill", port.area_color),
                ]
            }
            SchItem::SheetSymbol(i) => {
                let symbol = &d.sheet_symbols[i];
                let file = owned_text(&d.sheet_filename_annotations, symbol.common.source_index);
                vec![
                    general
                        .text("Designator", sheet_symbol_name(d, i))
                        .some_text("File Name", file.or(symbol.file_name.as_deref()))
                        .point("Location", symbol.location)
                        .length("Width", symbol.x_size)
                        .length("Height", symbol.y_size),
                    symbol
                        .entries
                        .iter()
                        .fold(Section::new("Sheet Entries"), |section, entry| {
                            section.text(&entry.name, io_type(entry.io_type))
                        }),
                ]
            }
            SchItem::SheetEntry(i, j) => {
                let entry = &d.sheet_symbols[i].entries[j];
                vec![
                    general
                        .text("Name", &entry.name)
                        .net(net)
                        .text("I/O Type", io_type(entry.io_type))
                        .some_text("Harness Type", entry.harness_type.as_deref()),
                ]
            }
            SchItem::Label(i) => {
                let label = &d.labels[i];
                vec![
                    general
                        .text("Text", &label.text)
                        .point("Location", label.location)
                        .angle("Rotation", label.rotation)
                        .color("Color", label.color),
                ]
            }
            SchItem::TextFrame(i) => {
                let frame = &d.text_frames[i];
                vec![general.text("Text", frame.text.replace("~1", "\n"))]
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

fn component_sections(component: &Component) -> Vec<Section> {
    let comment = parameter(component, "Comment").map(|c| resolve(component, c));
    let mut general = Section::new("General")
        .text("Designator", designator(component))
        .some_text("Comment", comment);
    if component.part_count > 1 {
        let part = format!("{} of {}", component.current_part_id, component.part_count);
        general = general.text("Part", part);
    }
    let library = component
        .source_library_name
        .as_deref()
        .or(component.library_path.as_deref());
    general = general
        .some_text("Description", component.description.as_deref())
        .some_text("Design Item ID", component.design_item_id.as_deref())
        .some_text("Library Reference", component.lib_reference.as_deref())
        .some_text("Source", library);
    let location = Section::new("Location")
        .point("(X/Y)", component.location)
        .angle("Rotation", f64::from(component.orientation) * 90.0)
        .flag("Mirrored", component.is_mirrored);
    let mut sections = vec![general, location];
    let parameters = component.parameters.iter().filter(|p| {
        !["Designator", "Comment"]
            .iter()
            .any(|n| p.name.eq_ignore_ascii_case(n))
    });
    let parameters = parameters.fold(Section::new("Parameters"), |section, p| {
        section.text(&p.name, resolve(component, &p.value))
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
        .flag("Hidden", pin.is_hidden)
}

fn electrical_type(pin: &Pin) -> &'static str {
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

fn io_type(value: i32) -> &'static str {
    match value {
        1 => "Output",
        2 => "Input",
        3 => "Bidirectional",
        _ => "Unspecified",
    }
}

fn parameter_section(parameter: &Parameter) -> Section {
    Section::new("Parameter")
        .text("Name", &parameter.name)
        .text("Value", &parameter.value)
        .flag("Visible", parameter.is_visible)
        .point("Location", parameter.location)
        .angle("Rotation", f64::from(parameter.orientation) * 90.0)
        .color("Color", parameter.color)
}

pub(crate) struct Symbol {
    component: Arc<Component>,
    items: Vec<SchItem>,
}

impl Symbol {
    /// One page for each part of each symbol.
    pub fn pages(library: Library) -> Vec<Page> {
        let style = library.render_style();
        let mut pages = Vec::new();
        for component in library.components {
            for part in 1..=component.part_count.max(1) {
                pages.push(Self::page(
                    Component {
                        current_part_id: part,
                        ..component.clone()
                    },
                    &style,
                ));
            }
        }
        pages
    }

    fn page(component: Component, style: &SchStyle) -> Page {
        let mut numbers = Numbers::default();
        let mut painter = Painter::numbered(|item| numbers.number(item));
        render_component_with_style(&mut painter, &component, &MILS, style);
        let scene = painter.finish();
        let objects = numbers.items.iter().map(|&item| match item {
            SchItem::Pin(_, i) => {
                let name = component.pins[i].designator.clone().unwrap_or_default();
                Object {
                    kind: "Pin",
                    name,
                    ..Object::default()
                }
            }
            SchItem::ComponentParameter(_, i) => {
                let name = component.parameters[i].value.clone();
                Object {
                    kind: "Parameter",
                    name,
                    ..Object::default()
                }
            }
            _ => Object {
                kind: "Symbol",
                name: component.name.clone(),
                ..Object::default()
            },
        });
        let name = if component.part_count > 1 {
            format!("{} (Part {})", component.name, component.current_part_id)
        } else {
            component.name.clone()
        };
        Page {
            name,
            description: component.description.clone().unwrap_or_default(),
            area: fallback_area(&scene),
            scene,
            layers: Vec::new(),
            zones: Vec::new(),
            datum: [0.0; 2],
            metric: false,
            objects: objects.collect(),
            nets: Vec::new(),
            content: Box::new(Self {
                component: Arc::new(component),
                items: numbers.items,
            }),
        }
    }
}

impl PageContent for Symbol {
    fn properties(&self, _: &Page, object: u32) -> Vec<Section> {
        match self.items[object as usize] {
            SchItem::Pin(_, i) => vec![pin_section(&self.component.pins[i])],
            SchItem::ComponentParameter(_, i) => {
                vec![parameter_section(&self.component.parameters[i])]
            }
            _ => component_sections(&self.component),
        }
    }
}
