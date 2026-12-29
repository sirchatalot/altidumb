//! Smart PDF: sheets and boards as pages of a PDF, with bookmarks for their parts and nets.

use scene::{Bookmark, Color, Colors, Paper, Scene, Shape, Sheet, write_pdf};
use serde::Deserialize;

use crate::layers;
use crate::{Document, Kind, LayerGroup, Page};

/// What the user chose.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PdfOptions {
    pub sheet_colors: PdfColors,
    pub board_colors: PdfColors,
    /// A page with all layers that are on show.
    pub composite: bool,
    /// A page for each layer that has something on it.
    pub each_layer: bool,
    pub bookmarks: bool,
    /// Pages are as large as the drawings if there is none.
    #[serde(default)]
    pub paper: Option<PaperChoice>,
}

/// Paper to print on.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaperChoice {
    /// In millimeters.
    pub width: f32,
    pub height: f32,
    /// 1 is the real size. As large as fits on a page if there is none.
    pub scale: Option<f32>,
}

impl PdfOptions {
    fn paper(&self) -> Option<Paper> {
        let points = |mm: f32| mm / 25.4 * 72.0;
        // Most printers can't get closer to the edge.
        const MARGIN: f32 = 6.0;
        self.paper.map(|paper| Paper {
            size: [points(paper.width), points(paper.height)],
            margin: points(MARGIN),
            scale: paper.scale.filter(|s| s.is_finite() && *s > 0.0),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PdfColors {
    Color,
    Greyscale,
    Monochrome,
}

impl From<PdfColors> for Colors {
    fn from(colors: PdfColors) -> Self {
        match colors {
            PdfColors::Color => Self::Color,
            PdfColors::Greyscale => Self::Greyscale,
            PdfColors::Monochrome => Self::Monochrome,
        }
    }
}

const WHITE: Color = [255; 4];
/// The line around a board.
const EDGE: Color = [96, 96, 96, 255];
/// What is over parts that a variant leaves out, as on the screen.
const CROSS: Color = [220, 0, 0, 255];

/// What is drawn over the holes and never belongs on paper.
const SCREEN_ONLY: [i32; 4] = [
    layers::BOARD,
    layers::CONNECTIONS,
    layers::LABELS,
    layers::BOTTOM_LABELS,
];

/// A document to print.
pub struct Printed<'a> {
    /// What its pages are called.
    pub name: String,
    pub document: &'a Document,
    /// Parts on a sheet with a cross over them, because a variant leaves them out.
    pub crossed: Vec<u32>,
}

/// Puts documents into one PDF.
pub fn print(title: &str, documents: &[Printed], options: &PdfOptions) -> Vec<u8> {
    // Boards are printed with a line around them, and sheets with crosses, which their scenes don't have.
    let scenes = documents.iter().map(|d| match d.document.kind {
        Kind::Board => with_edges(d.document),
        _ => with_crosses(d),
    });
    let scenes: Vec<Option<Scene>> = scenes.collect();
    let mut sheets = Vec::new();
    for (Printed { name, document, .. }, scene) in documents.iter().zip(&scenes) {
        for page in &document.pages {
            let name = match document.pages.len() {
                1 => name.clone(),
                _ => format!("{name}: {}", page.name),
            };
            match scene {
                Some(scene) if document.kind == Kind::Board => {
                    sheets.extend(board(&name, page, scene, options));
                }
                _ => {
                    let scene = scene.as_ref().unwrap_or(&page.scene);
                    sheets.push(sheet(name, page, scene, options));
                }
            }
        }
    }
    write_pdf(title, &sheets)
}

fn sheet<'a>(name: String, page: &Page, scene: &'a Scene, options: &PdfOptions) -> Sheet<'a> {
    let is_flat = page.layers.is_empty();
    let shown = (0..=scene.layers.len()).filter(|i| {
        is_flat
            || page
                .layers
                .get(*i)
                .is_some_and(|l| l.shown && l.id != layers::BOARD)
    });
    Sheet {
        name,
        scene,
        area: page.area,
        layers: shown.collect(),
        recolor: Vec::new(),
        colors: options.sheet_colors.into(),
        bookmarks: bookmarks(page, options),
        paper: options.paper(),
    }
}

/// A sheet's scene, with crosses over some parts as one more layer at the end.
fn with_crosses(printed: &Printed) -> Option<Scene> {
    let page = printed.document.pages.first()?;
    let boxes = printed.crossed.iter().filter_map(|o| page.box_of(*o));
    let lines = boxes.flat_map(|[left, bottom, right, top]| {
        let line = |a, b| Shape::line(a, b, 10.0, CROSS, scene::NO_OBJECT);
        [
            line([left, bottom], [right, top]),
            line([left, top], [right, bottom]),
        ]
    });
    let shapes: Vec<_> = lines.collect();
    if shapes.is_empty() {
        return None;
    }
    let mut scene = page.scene.clone();
    scene.layers.push(scene::Layer {
        id: i32::MAX,
        shapes,
    });
    Some(scene)
}

/// A board's scene, with its edge as one more layer at the end.
fn with_edges(document: &Document) -> Option<Scene> {
    let page = document
        .pages
        .first()
        .filter(|_| document.kind == Kind::Board)?;
    let mut scene = page.scene.clone();
    let rings = page.edges().iter();
    let sides = rings.flat_map(|r| r.iter().zip(r.iter().cycle().skip(1)));
    let point = |p: &[f64; 2]| p.map(|v| v as f32);
    let line = |(a, b)| Shape::line(point(a), point(b), 5.0, EDGE, scene::NO_OBJECT);
    scene.layers.push(scene::Layer {
        id: i32::MAX,
        shapes: sides.map(line).collect(),
    });
    Some(scene)
}

fn board<'a>(name: &str, page: &Page, scene: &'a Scene, options: &PdfOptions) -> Vec<Sheet<'a>> {
    const MARGIN: f32 = 100.0;
    let bounds = scene.layers.last().and_then(|edge| {
        let bounds = edge.shapes.iter().map(Shape::bounds);
        bounds.reduce(scene::join)
    });
    let [left, bottom, right, top] = bounds.unwrap_or(page.area);
    let edge = scene.layers.len() - 1;
    let is_hole = |i: &usize| [layers::PAD_HOLES, layers::VIA_HOLES].contains(&page.layers[*i].id);
    let on = |wanted: &dyn Fn(usize) -> bool| -> Vec<usize> {
        let all = 0..page.layers.len();
        all.filter(|i| {
            wanted(*i) && page.layers[*i].used && !SCREEN_ONLY.contains(&page.layers[*i].id)
        })
        .collect()
    };
    let holes = on(&|i| is_hole(&i));
    let colors = options.board_colors.into();
    let new = |title: String, mut layers: Vec<usize>, bookmarks| {
        layers.push(edge);
        Sheet {
            name: title,
            scene,
            area: [left - MARGIN, bottom - MARGIN, right + MARGIN, top + MARGIN],
            layers,
            recolor: holes.iter().map(|i| (*i, WHITE)).collect(),
            colors,
            bookmarks,
            paper: options.paper(),
        }
    };
    let mut sheets = Vec::new();
    if options.composite || !options.each_layer {
        let mut shown = on(&|i| page.layers[i].shown && !is_hole(&i));
        shown.extend(&holes);
        sheets.push(new(name.to_owned(), shown, bookmarks(page, options)));
    }
    if options.each_layer {
        let multi = |i: usize| page.layers[i].id == layers::MULTI;
        for i in on(&|i| !is_hole(&i) && !multi(i)) {
            let layer = &page.layers[i];
            let mut own = vec![i];
            if layer.group == LayerGroup::Signal {
                own.extend(on(&multi));
            }
            if matches!(layer.group, LayerGroup::Signal | LayerGroup::Plane) {
                own.extend(&holes);
            }
            sheets.push(new(format!("{name}: {}", layer.name), own, Vec::new()));
        }
    }
    sheets
}

/// The parts and nets of a page, by name.
fn bookmarks(page: &Page, options: &PdfOptions) -> Vec<(String, Vec<Bookmark>)> {
    if !options.bookmarks {
        return Vec::new();
    }
    // Some space around, as when jumping to it.
    let wide = |[left, bottom, right, top]: [f32; 4]| {
        let more = ((right - left).max(top - bottom) / 2.0).max(200.0);
        [left - more, bottom - more, right + more, top + more]
    };
    let mut bounds: std::collections::HashMap<u32, [f32; 4]> = std::collections::HashMap::new();
    for shape in page.scene.layers.iter().flat_map(|l| &l.shapes) {
        let own = shape.bounds();
        let object = page.object(shape.object);
        for object in [Some(shape.object), object.and_then(|o| o.owner)] {
            let Some(object) = object else { continue };
            let place = bounds.entry(object).or_insert(own);
            *place = scene::join(*place, own);
        }
    }
    let parts = page.objects.iter().enumerate();
    let parts = parts.filter(|(_, o)| matches!(o.kind, "Part" | "Component") && !o.name.is_empty());
    let parts = parts.filter_map(|(i, o)| {
        let zone = page.zones.iter().find(|z| z.object == i as u32);
        let place = zone
            .map(|z| z.bounds)
            .or(bounds.get(&(i as u32)).copied())?;
        Some((o.name.clone(), wide(place)))
    });
    let nets = page.nets.iter().filter(|n| !n.name.is_empty());
    let nets = nets.filter_map(|net| {
        let own = net.objects.iter().filter_map(|o| bounds.get(o).copied());
        Some((net.name.clone(), wide(own.reduce(scene::join)?)))
    });
    let sorted = |mut list: Vec<Bookmark>| {
        list.sort_by_cached_key(|(name, _)| crate::compile::natural(name));
        list
    };
    vec![
        ("Components".to_owned(), sorted(parts.collect())),
        ("Nets".to_owned(), sorted(nets.collect())),
    ]
}
