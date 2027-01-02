//! Draftsman documents: drawings of a board for those who make it and those who put the parts on.
//!
//! The file is one XML text, whose elements are streams here: see [`altium_io::Package`]. What isn't understood stays
//! as it is. `facts.rs` reads the copy that a document has of its board, and `import.rs` makes a new one. `draw.rs`
//! draws the pages with `views.rs`, `assembly.rs`, `tables.rs` and `notes.rs`. `change.rs` makes changes, and `new.rs` what is new.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use altium_io::Package;
use altium_io::xml::Element;

use crate::document::PageContent;
use crate::edit::{Clipboard, Edit, Fault, Outcome, Preview, Transaction};
use crate::library::{Editable, Outcomes, Place};
use crate::special::{Context, Scope};
use crate::{Kind, Object, Page, Result, Section, Shown};

mod assembly;
mod blank;
mod canvas;
mod change;
mod draw;
mod facts;
mod import;
mod measures;
mod new;
mod notes;
#[cfg(test)]
mod pdf_tests;
mod place;
mod plan;
mod projected;
mod sections;
mod start;
mod styles;
mod tables;
#[cfg(test)]
mod tests;
mod units;
mod values;
#[cfg(test)]
mod view_tests;
mod views;

pub(crate) use canvas::{MIL, Placement, around};
pub use change::CopiedDrawing;
pub use facts::Facts;
use facts::SOURCES;
pub(crate) use facts::{
    Art, Contour, Drawn, Hole, Look, Pad, Part, PartKind, Projection, Shape, StackRow, arc, ring_of,
};
pub use import::{facts_of, sides_of};
pub use new::Start;
pub(crate) use start::fill;
pub(crate) use views::placing;

/// The bytes of an empty drawing.
pub fn new_document() -> Vec<u8> {
    altium_io::packed(&blank::document())
}

use draw::Shared;
use values::text;

const PAGES: &str = "Pages";

/// Reads an element of the document.
fn element(package: &Package, name: &str) -> Option<Element<'static>> {
    let stream = package.contents().streams.get(&format!("/{name}"))?;
    let text = std::str::from_utf8(stream).ok()?;
    Some(Element::parse(text)?.into_owned())
}

/// Like [`element`], for what a document can't do without.
fn needed(package: &Package, name: &str) -> Outcomes<Element<'static>> {
    element(package, name).ok_or(Fault::BadDrawing)
}

fn put(transaction: &mut Transaction, element: &Element) {
    let path = format!("/{}", element.name);
    transaction.put(&path, Some(element.to_string().into_bytes()));
}

/// What a page needs to answer questions about its objects.
struct Content {
    shared: Arc<Shared>,
    page: Element<'static>,
    own: Vec<Section>,
    scope: Scope,
}

impl PageContent for Content {
    fn is_template(&self, object: u32) -> bool {
        let item = self.item(object);
        item.is_some_and(|i| text(i, "OriginatedFromTemplate") == "true")
    }

    fn properties(&self, _: &Page, object: u32) -> Vec<Section> {
        let item = self.item(object);
        item.map(|i| sections::of(i, &self.shared, &self.page, &self.scope))
            .unwrap_or_default()
    }

    fn page_properties(&self) -> Vec<Section> {
        self.own.clone()
    }
}

impl Content {
    fn item(&self, object: u32) -> Option<&Element<'static>> {
        self.page.at("Items")?.children().nth(object as usize)
    }
}

/// An open `.PCBDwf` file.
pub(crate) struct DrawingFile {
    context: Context,
    shared: Arc<Shared>,
    pages: Vec<Arc<Page>>,
    /// The pages as they are in the file, for previews.
    source: OnceLock<Element<'static>>,
}

fn shared(package: &Package, facts: Option<Facts>) -> Shared {
    let part = |name: &str| element(package, name);
    let options = part("DocumentOptions").unwrap_or_else(|| Element::new("DocumentOptions"));
    let system = part("MeasurementSystem")
        .map(|e| e.text())
        .unwrap_or_default();
    Shared {
        facts: facts.unwrap_or_else(|| Facts::read(part)),
        styles: styles::Styles::read(part),
        units: units::Units::read(&system, &options),
        options,
        drills: part("DrillTableLogic"),
        stack: part("LayerStackLogic"),
    }
}

/// The parameters of the document that have a value.
fn parameters(package: &Package) -> Vec<(String, String)> {
    let all = element(package, "Parameters");
    let all = all.iter().flat_map(Element::children);
    all.map(|p| (text(p, "Name"), text(p, "Value"))).collect()
}

/// What texts on a page can use. The document's own parameters come first, then those of the project as it is now, and
/// then those that the document has copied.
fn scope(
    context: &Context,
    shared: &Shared,
    own: &[(String, String)],
    number: usize,
    total: usize,
) -> Scope {
    let mut copied = Scope::default();
    // Those without a value are empty, and not shown by their names.
    let empty: Vec<_> = own
        .iter()
        .map(|(name, _)| (name.clone(), String::new()))
        .collect();
    copied.push_pairs(&empty);
    copied.push_pairs(&shared.facts.parameters);
    let set = |(_, value): &&(String, String)| !matches!(value.trim(), "" | "*");
    let own: Vec<_> = own.iter().filter(set).cloned().collect();
    let scale = draw::scale_of(&shared.options, "Scale");
    let now = chrono::Local::now();
    let built_in = [
        ("DocumentName", context.document_name.clone()),
        ("DocumentScale", draw::named_scale(scale)),
        ("DocumentUnits", shared.units.main.name().to_owned()),
        ("SheetNumber", number.to_string()),
        (
            "SheetNumber_OneSheet",
            if total > 1 {
                number.to_string()
            } else {
                String::new()
            },
        ),
        ("SheetTotal", total.to_string()),
        ("CurrentDate", now.format("%Y-%m-%d").to_string()),
        ("CurrentTime", now.format("%H:%M:%S").to_string()),
    ];
    let built_in = built_in.map(|(name, value)| (name.to_owned(), value));
    copied.push_pairs(&built_in);
    copied.push_pairs(&context.parameters);
    if let Some(name) = context.project_name() {
        copied.push_pairs(&[("ProjectName".to_owned(), name)]);
    }
    copied.push_pairs(&own);
    copied
}

fn page_of(
    context: &Context,
    shared: &Arc<Shared>,
    package: &Package,
    pages: &Element<'static>,
    index: usize,
) -> Option<Page> {
    let total = pages.children().count();
    let page = pages.children().nth(index)?;
    let own = parameters(package);
    let scope = scope(context, shared, &own, index + 1, total);
    let objects = page
        .at("Items")
        .into_iter()
        .flat_map(Element::children)
        .enumerate();
    let objects = objects.map(|(i, item)| {
        let (kind, name) = sections::name_of(item, &scope);
        Object {
            kind,
            name,
            record: Some(i as u32),
            ..Object::default()
        }
    });
    Some(Page {
        name: format!("Sheet {}", index + 1),
        component: String::new(),
        description: String::new(),
        scene: draw::page(shared, page, scope.clone()),
        area: draw::area_of(page),
        layers: Vec::new(),
        zones: Vec::new(),
        datum: [0.0; 2],
        metric: shared.units.main == units::Unit::Millimeters,
        objects: objects.collect(),
        nets: Vec::new(),
        content: Box::new(Content {
            shared: Arc::clone(shared),
            page: page.clone(),
            own: sections::document(shared, page, &own),
            scope,
        }),
        hit_index: Arc::default(),
        children: Arc::default(),
    })
}

impl DrawingFile {
    pub fn read(path: &Path, package: &Package) -> Result<Self> {
        let mut file = Self {
            context: Context::for_path(path),
            shared: Arc::new(shared(package, None)),
            pages: Vec::new(),
            source: OnceLock::new(),
        };
        file.draw(package)?;
        Ok(file)
    }

    fn draw(&mut self, package: &Package) -> Result<()> {
        let pages = needed(package, PAGES)?;
        let count = pages.children().count();
        let drawn =
            (0..count).filter_map(|i| page_of(&self.context, &self.shared, package, &pages, i));
        self.pages = drawn.map(Arc::new).collect();
        self.source = OnceLock::from(pages);
        if self.pages.is_empty() {
            return Err(Fault::BadDrawing.into());
        }
        Ok(())
    }

    /// Kinds of objects that are kept but can't be drawn yet.
    pub fn unknown(&self) -> Vec<String> {
        let pages = self.source.get().into_iter().flat_map(Element::children);
        let items = pages
            .filter_map(|p| p.at("Items"))
            .flat_map(Element::children);
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for item in items {
            let kind = draw::kind_of(item);
            if !sections::is_known(kind) {
                *counts.entry(kind.to_owned()).or_default() += 1;
            }
        }
        counts
            .into_iter()
            .map(|(kind, count)| format!("{count} x {kind}"))
            .collect()
    }
}

impl Editable for DrawingFile {
    fn kind(&self) -> Kind {
        Kind::Drawing
    }

    fn shown(&self) -> Shown {
        Shown::default()
    }

    fn show(&mut self, _: &Package, _: Shown) -> Result<()> {
        Ok(())
    }

    fn refresh(&mut self, package: &Package, touched: &[String]) -> Result<()> {
        if touched.iter().any(|t| t != "/Pages") || touched.is_empty() {
            // Reading what is known about the board takes the longest.
            let is_fact = |t: &String| {
                facts::SOURCES
                    .iter()
                    .any(|s| t.strip_prefix('/') == Some(s))
            };
            let facts = (!touched.iter().any(is_fact)).then(|| self.shared.facts.clone());
            self.shared = Arc::new(shared(package, facts));
        }
        self.draw(package)
    }

    fn set_context(&mut self, package: &Package, context: Context) -> Result<()> {
        if self.context != context {
            self.context = context;
            self.draw(package)?;
        }
        Ok(())
    }

    fn pages(&self) -> Vec<Arc<Page>> {
        self.pages.clone()
    }

    fn place(&self, page: usize) -> Option<Place> {
        (page < self.pages.len()).then(|| (String::new(), page as i32))
    }

    fn outcome(&self, place: &Place, records: &[usize]) -> Outcome {
        Outcome {
            page: (place.1.max(0) as usize).min(self.pages.len().saturating_sub(1)),
            objects: records.iter().map(|r| *r as u32).collect(),
        }
    }

    fn copy(&self, package: &Package, page: usize, objects: &[u32]) -> Outcomes<Clipboard> {
        let pages = needed(package, PAGES)?;
        Ok(Clipboard {
            drawn: change::copy(package, &pages, page, objects)?,
            ..Clipboard::default()
        })
    }

    fn copy_component(&self, _: &Package, _: usize) -> Outcomes<Clipboard> {
        Err(Fault::NothingCopied)
    }

    fn handles(&self, _: &Package, page: usize, object: u32) -> Vec<[f64; 2]> {
        let Some(page) = self.source.get().and_then(|p| p.children().nth(page)) else {
            return Vec::new();
        };
        let drawer = draw::Drawer::new(&self.shared, page, Scope::default());
        let item = drawer.items.get(object as usize);
        let handles = item
            .map(|i| change::handles(&drawer, i))
            .unwrap_or_default();
        handles
            .into_iter()
            .map(|p| p.map(|v| v * canvas::MIL))
            .collect()
    }

    fn apply(
        &self,
        transaction: &mut Transaction,
        page: usize,
        edit: &Edit,
        clipboard: &Clipboard,
    ) -> Outcomes<(Place, Vec<usize>)> {
        let drawn = self.pages.get(page).ok_or(Fault::Missing)?;
        let (page, select) =
            change::apply(transaction, drawn, &self.shared, page, edit, clipboard)?;
        Ok(((String::new(), page as i32), select))
    }

    fn preview(
        &self,
        package: &Package,
        page: usize,
        edit: &Edit,
        clipboard: &Clipboard,
    ) -> Result<Preview> {
        let drawn = self.pages.get(page).ok_or(Fault::Missing)?;
        // Changes go into a copy without the large parts about the board, which no preview changes.
        let mut small = package.clone();
        let mut transaction = Transaction::new(&mut small);
        let (page, select) =
            change::apply(&mut transaction, drawn, &self.shared, page, edit, clipboard)?;
        let pages = needed(&small, PAGES)?;
        let known = self.shared.facts.clone();
        let shared = Arc::new(shared(&small, Some(known)));
        let page = page_of(&self.context, &shared, &small, &pages, page).ok_or(Fault::Missing)?;
        Ok(crate::library::only(page, &select))
    }
}
