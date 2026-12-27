//! What the interface can ask for. Positions are in mils, relative to the page's origin.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use engine::{Document, Kind, LayerInfo, Page, Project, Section, counterpart};
use serde::{Deserialize, Serialize};
use tauri::ipc::Response;
use tauri::{AppHandle, Runtime, State};

use crate::workspace::Workspace;

type Result<T> = std::result::Result<T, String>;

/// A page of an open file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Place {
    path: PathBuf,
    page: usize,
}

impl Place {
    fn open(&self, workspace: &Workspace) -> Result<Arc<Document>> {
        let document = open(workspace, &self.path)?;
        if self.page < document.pages.len() {
            Ok(document)
        } else {
            Err(format!("{} has no page {}", self.path.display(), self.page))
        }
    }
}

fn open(workspace: &Workspace, path: &Path) -> Result<Arc<Document>> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    workspace
        .open(path)
        .map_err(|e| format!("Can't open {name}: {e}"))
}

#[derive(Serialize)]
pub struct ProjectReply {
    path: PathBuf,
    documents: Vec<ProjectFile>,
    parameters: Vec<(String, String)>,
}

#[derive(Serialize)]
pub struct ProjectFile {
    name: String,
    path: PathBuf,
    exists: bool,
    kind: Option<Kind>,
}

#[tauri::command(async)]
pub fn open_project(path: PathBuf) -> Result<ProjectReply> {
    let project = Project::open(&path).map_err(|e| format!("Can't open the project: {e}"))?;
    let documents = project.documents.into_iter().map(|d| ProjectFile {
        // Windows paths, so the last part is not what `Path` would say it is here.
        name: d.name.rsplit('\\').next().unwrap_or(&d.name).to_owned(),
        path: d.path,
        exists: d.exists,
        kind: d.kind,
    });
    Ok(ProjectReply {
        path,
        documents: documents.collect(),
        parameters: project.parameters,
    })
}

#[derive(Serialize)]
pub struct Sheet {
    path: PathBuf,
    /// File names of the sheets its sheet symbols stand for.
    children: Vec<String>,
}

/// Reads schematic sheets and says which sheets they contain. Files that can't be read have none.
#[tauri::command(async)]
pub fn hierarchy(workspace: State<Workspace>, paths: Vec<PathBuf>) -> Vec<Sheet> {
    let children = |path: &Path| {
        let Ok(document) = workspace.open(path) else { return Vec::new() };
        let objects = document.pages.iter().flat_map(|p| &p.objects);
        let files = objects.filter(|o| o.kind == "Sheet Symbol File Name");
        files.map(|o| o.name.rsplit('\\').next().unwrap_or(&o.name).to_owned()).collect()
    };
    paths.into_iter().map(|path| Sheet { children: children(&path), path }).collect()
}

#[derive(Serialize)]
pub struct DocumentReply {
    kind: Kind,
    warnings: Vec<String>,
    pages: Vec<PageTitle>,
}

#[derive(Serialize)]
pub struct PageTitle {
    name: String,
    description: String,
    /// Whether it is a footprint, which matters for integrated libraries.
    board: bool,
}

#[tauri::command(async)]
pub fn open_document(workspace: State<Workspace>, path: PathBuf) -> Result<DocumentReply> {
    let document = open(&workspace, &path)?;
    let pages = document.pages.iter().map(|p| PageTitle {
        name: p.name.clone(),
        description: p.description.clone(),
        board: !p.layers.is_empty(),
    });
    let warnings = document.warnings.clone();
    Ok(DocumentReply {
        kind: document.kind,
        warnings,
        pages: pages.collect(),
    })
}

#[tauri::command]
pub fn close_document(workspace: State<Workspace>, path: PathBuf) {
    workspace.close(&path);
}

#[derive(Serialize)]
pub struct PageReply {
    origin: [f64; 2],
    datum: [f64; 2],
    area: [f32; 4],
    metric: bool,
    layers: Vec<LayerInfo>,
    components: Vec<Entry>,
    nets: Vec<NetEntry>,
}

#[derive(Serialize)]
pub struct Entry {
    object: u32,
    name: String,
}

#[derive(Serialize)]
pub struct NetEntry {
    name: String,
    /// Pins or pads on the net.
    nodes: usize,
}

#[tauri::command(async)]
pub fn page_info(workspace: State<Workspace>, place: Place) -> Result<PageReply> {
    let document = place.open(&workspace)?;
    let page = &document.pages[place.page];
    let objects = page.objects.iter().enumerate();
    let components = objects.filter(|(_, o)| matches!(o.kind, "Part" | "Component"));
    let nodes = |net: &engine::Net| {
        let objects = net.objects.iter().filter_map(|&o| page.object(o));
        objects.filter(|o| matches!(o.kind, "Pin" | "Pad")).count()
    };
    Ok(PageReply {
        origin: page.scene.origin,
        datum: page.datum,
        area: page.area,
        metric: page.metric,
        layers: page.layers.clone(),
        components: components
            .map(|(i, o)| Entry {
                object: i as u32,
                name: o.name.clone(),
            })
            .collect(),
        nets: page
            .nets
            .iter()
            .map(|n| NetEntry {
                name: n.name.clone(),
                nodes: nodes(n),
            })
            .collect(),
    })
}

/// The drawing, packed by [`scene::Scene::encode`].
#[tauri::command(async)]
pub fn page_scene(workspace: State<Workspace>, place: Place) -> Result<Response> {
    let document = place.open(&workspace)?;
    Ok(Response::new(document.pages[place.page].scene.encode()))
}

/// Whether a layer of the scene counts, given the ids of the layers on show. Schematics have no
/// layers to hide.
fn visible<'a>(page: &'a Page, shown: &'a [i32]) -> impl Fn(usize) -> bool + 'a {
    move |i| page.layers.get(i).is_none_or(|l| shown.contains(&l.id))
}

#[tauri::command]
pub fn hit(
    workspace: State<Workspace>,
    place: Place,
    at: [f32; 2],
    reach: f32,
    shown: Vec<i32>,
) -> Result<Vec<Summary>> {
    let document = place.open(&workspace)?;
    let page = &document.pages[place.page];
    let found = page.hit(at, reach, visible(page, &shown));
    Ok(found.into_iter().filter_map(|o| summary(page, o)).collect())
}

#[tauri::command]
pub fn select_area(
    workspace: State<Workspace>,
    place: Place,
    area: [f32; 4],
    touching: bool,
    shown: Vec<i32>,
) -> Result<Vec<u32>> {
    let document = place.open(&workspace)?;
    let page = &document.pages[place.page];
    let found = page.scene.in_rect(area, touching, visible(page, &shown));
    // Selecting part of a component selects the component.
    let mut objects: Vec<_> = found
        .into_iter()
        .map(|o| page.object(o).and_then(|object| object.owner).unwrap_or(o))
        .collect();
    objects.sort_unstable();
    objects.dedup();
    Ok(objects)
}

#[derive(Serialize)]
pub struct Summary {
    object: u32,
    kind: &'static str,
    name: String,
    net: Option<String>,
    owner: Option<String>,
}

fn summary(page: &Page, object: u32) -> Option<Summary> {
    let found = page.object(object)?;
    let owner = found
        .owner
        .and_then(|o| page.object(o))
        .map(|o| o.name.clone());
    let net = page.net_name(object).map(str::to_owned);
    Some(Summary {
        object,
        kind: found.kind,
        name: found.name.clone(),
        net,
        owner,
    })
}

#[derive(Serialize)]
pub struct Description {
    /// The first few objects.
    objects: Vec<Summary>,
    /// Shown when there is just one object.
    sections: Vec<Section>,
    /// The objects with everything they are made of, which is what to highlight.
    members: Vec<u32>,
    bounds: Option<[f32; 4]>,
    /// The bounds of each object, for drawing boxes around them. Only for the first few.
    boxes: Vec<[f32; 4]>,
}

#[tauri::command(async)]
pub fn describe(
    workspace: State<Workspace>,
    place: Place,
    objects: Vec<u32>,
) -> Result<Description> {
    const MANY: usize = 200;
    let document = place.open(&workspace)?;
    let page = &document.pages[place.page];
    let mut members: Vec<_> = objects.clone();
    if objects.len() <= MANY {
        members = objects.iter().flat_map(|&o| page.members(o)).collect();
    }
    members.sort_unstable();
    members.dedup();
    let boxes = objects.iter().take(MANY).filter_map(|&object| {
        // Without its texts, which would make the box needlessly large.
        let parts = page.members(object);
        let drawn = |o: u32| {
            o == object
                || parts.contains(&o)
                    && !page.object(o).is_some_and(|o| {
                        matches!(o.kind, "Parameter" | "Designator" | "Comment" | "Text")
                    })
        };
        page.scene.bounds_of(drawn)
    });
    Ok(Description {
        sections: match objects[..] {
            [object] => page.properties(object),
            _ => Vec::new(),
        },
        bounds: page.scene.bounds_of(|o| members.binary_search(&o).is_ok()),
        boxes: boxes.collect(),
        objects: objects
            .iter()
            .take(MANY)
            .filter_map(|&o| summary(page, o))
            .collect(),
        members,
    })
}

#[tauri::command(async)]
pub fn net_objects(workspace: State<Workspace>, place: Place, net: String) -> Result<Vec<u32>> {
    let document = place.open(&workspace)?;
    let nets = &document.pages[place.page].nets;
    let found = nets.iter().find(|n| n.name.eq_ignore_ascii_case(&net));
    Ok(found.map(|n| n.objects.clone()).unwrap_or_default())
}

#[derive(Serialize)]
pub struct Found {
    place: Place,
    object: u32,
    kind: &'static str,
    name: String,
}

/// Looks for text in the names of objects. `*` and `?` stand for any letters, as in Altium.
#[tauri::command(async)]
pub fn find_text(
    workspace: State<Workspace>,
    text: String,
    paths: Vec<PathBuf>,
) -> Result<Vec<Found>> {
    const LIMIT: usize = 1000;
    let pattern: Vec<_> = text.to_lowercase().chars().collect();
    let mut found = Vec::new();
    for path in paths {
        let document = open(&workspace, &path)?;
        for (index, page) in document.pages.iter().enumerate() {
            for (object, o) in page.objects.iter().enumerate() {
                // These only repeat the name of a net or component.
                let repeats =
                    matches!(o.kind, "Wire" | "Track" | "Arc" | "Via" | "Fill" | "Region");
                if repeats || !matches(&pattern, &o.name.to_lowercase()) {
                    continue;
                }
                let place = Place {
                    path: path.clone(),
                    page: index,
                };
                found.push(Found {
                    place,
                    object: object as u32,
                    kind: o.kind,
                    name: o.name.clone(),
                });
                if found.len() == LIMIT {
                    return Ok(found);
                }
            }
        }
    }
    Ok(found)
}

/// Whether `text` contains `pattern`, or all of it matches a pattern with wildcards.
fn matches(pattern: &[char], text: &str) -> bool {
    if pattern.is_empty() {
        return false;
    }
    if !pattern.iter().any(|c| matches!(c, '*' | '?')) {
        return text.contains(&pattern.iter().collect::<String>());
    }
    // The usual way: on a mismatch, let the last star take one more letter.
    let text: Vec<_> = text.chars().collect();
    let (mut p, mut t, mut star) = (0, 0, None);
    while t < text.len() {
        if p < pattern.len() && pattern[p] == '*' {
            star = Some((p, t));
            p += 1;
        } else if p < pattern.len() && (pattern[p] == '?' || pattern[p] == text[t]) {
            p += 1;
            t += 1;
        } else if let Some((at, from)) = star {
            star = Some((at, from + 1));
            p = at + 1;
            t = from + 1;
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

#[derive(Serialize)]
pub struct Probe {
    place: Place,
    objects: Vec<u32>,
}

/// Finds an object on the other side of the design: from a sheet on a board, and back.
#[tauri::command(async)]
pub fn cross_probe(
    workspace: State<Workspace>,
    place: Place,
    object: u32,
    paths: Vec<PathBuf>,
) -> Result<Option<Probe>> {
    let document = place.open(&workspace)?;
    let from = &document.pages[place.page];
    let other = match document.kind {
        Kind::Schematic => Kind::Board,
        Kind::Board => Kind::Schematic,
        _ => return Ok(None),
    };
    for path in paths.into_iter().filter(|p| Kind::of(p) == Some(other)) {
        let target = open(&workspace, &path)?;
        for (index, page) in target.pages.iter().enumerate() {
            let objects = counterpart(from, object, page);
            if !objects.is_empty() {
                return Ok(Some(Probe {
                    place: Place { path, page: index },
                    objects,
                }));
            }
        }
    }
    Ok(None)
}

#[derive(Serialize)]
pub struct Startup {
    /// Files given on the command line.
    paths: Vec<PathBuf>,
    /// Measure drawing speed and quit, instead of waiting for the user.
    benchmark: bool,
}

#[tauri::command]
pub fn startup() -> Startup {
    let paths = std::env::args_os().skip(1).map(PathBuf::from);
    Startup {
        paths: paths
            .filter(|p| p.is_file())
            .filter_map(|p| p.canonicalize().ok())
            .collect(),
        benchmark: std::env::var_os("ALTIDUMB_BENCH").is_some(),
    }
}

#[tauri::command]
pub fn finish_benchmark<R: Runtime>(app: AppHandle<R>, report: serde_json::Value) {
    if startup().benchmark {
        println!("{report:#}");
        app.exit(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcards() {
        let matches = |pattern: &str, text| matches(&pattern.chars().collect::<Vec<_>>(), text);
        assert!(matches("can", "netcan0"));
        assert!(matches("can*tx", "can0_tx"));
        assert!(matches("r?", "r1"));
        assert!(matches("*", "x"));
        assert!(!matches("r?", "r12"));
        assert!(!matches("can*tx", "can0_rx"));
        assert!(!matches("", "x"));
    }
}
