//! What is on a page: its drawing, what is where, and what the panels say about it.

use super::*;

/// Objects of the same kind as one, that have some properties in common with it.
#[tauri::command(async)]
pub fn similar(
    workspace: State<Workspace>,
    place: Place,
    object: u32,
    conditions: Vec<Condition>,
) -> Result<Vec<u32>> {
    let document = place.open(&workspace)?;
    Ok(document.pages[place.page].similar(object, &conditions))
}

/// The pins of a symbol in a library, and how many parts it has.
#[tauri::command(async)]
pub fn pins(workspace: State<Workspace>, place: Place) -> Result<(Vec<PinEntry>, usize)> {
    let pins = workspace.ask(&place.path, |editor| {
        let pins = editor.pins(place.page)?;
        engine::Result::Ok((pins, editor.parts(place.page)))
    });
    pins.map_err(text)?.ok_or(READ_ONLY)?.map_err(text)
}

/// Lists objects with their properties: all of a page, or some.
#[tauri::command(async)]
pub fn list_objects(
    workspace: State<Workspace>,
    place: Place,
    objects: Option<Vec<u32>>,
) -> Result<ObjectTable> {
    let document = place.open(&workspace)?;
    Ok(document.pages[place.page].table(objects.as_deref()))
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
    /// Designators of the pins or pads, in a library.
    pins: Vec<String>,
    /// The pads of a footprint.
    pads: Vec<Entry>,
    /// How many objects there are.
    objects: usize,
    /// The component's name, in a library.
    component: String,
    /// What the Properties panel shows when nothing is selected.
    sections: Vec<Section>,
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
    /// Its color on boards, if it isn't the usual one, and whether its copper has it.
    #[serde(flatten)]
    color: NetColor,
}

#[tauri::command(async)]
pub fn page_info(workspace: State<Workspace>, place: Place) -> Result<PageReply> {
    let document = place.open(&workspace)?;
    let page = &*document.pages[place.page];
    let objects = page.objects.iter().enumerate();
    let components = objects.filter(|(_, o)| matches!(o.kind, "Part" | "Component"));
    let nodes = |net: &engine::Net| {
        let objects = net.objects.iter().filter_map(|&o| page.object(o));
        objects.filter(|o| matches!(o.kind, "Pin" | "Pad")).count()
    };
    let named = |kind: &str| -> Vec<Entry> {
        let objects = page.objects.iter().enumerate();
        let found = objects.filter(|(_, o)| o.kind == kind);
        found
            .map(|(i, o)| Entry {
                object: i as u32,
                name: o.name.clone(),
            })
            .collect()
    };
    Ok(PageReply {
        origin: page.scene.origin,
        datum: page.datum,
        area: page.area,
        metric: page.metric,
        pins: match document.kind {
            Kind::SymbolLibrary => named("Pin").into_iter().map(|e| e.name).collect(),
            Kind::FootprintLibrary => named("Pad").into_iter().map(|e| e.name).collect(),
            _ => Vec::new(),
        },
        pads: match document.kind {
            Kind::FootprintLibrary => named("Pad"),
            _ => Vec::new(),
        },
        objects: page.objects.len(),
        component: page.component.clone(),
        sections: page.own_properties(),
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
                color: n.color,
            })
            .collect(),
    })
}

/// The drawing: a number for it, whether it is only what changed since the one with the number `known`, and then what
/// [`scene::Scene::encode_since`] or [`scene::Scene::encode`] writes.
#[tauri::command(async)]
pub fn page_scene(workspace: State<Workspace>, place: Place, known: u32) -> Result<Response> {
    let document = place.open(&workspace)?;
    let page = &document.pages[place.page];
    let (number, older) = workspace.send(&place.path, place.page, page, known);
    let drawing = match &older {
        Some(older) => page.scene.encode_since(&older.scene),
        None => page.scene.encode(),
    };
    let start = [number, u32::from(older.is_some())].map(u32::to_le_bytes);
    // Large pages take a while to free.
    engine::let_go(older);
    Ok(Response::new([start.as_flattened(), &drawing].concat()))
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
    let page = &*document.pages[place.page];
    // Layers come in the order they are drawn in, and pages without any are in the right order.
    let order = |i: usize| match page.layers.get(i) {
        Some(layer) => shown.iter().position(|id| *id == layer.id),
        None => Some(i),
    };
    let found = page.hit(at, reach, order);
    Ok(found.into_iter().filter_map(|o| summary(page, o)).collect())
}

#[tauri::command]
pub fn select_area(
    workspace: State<Workspace>,
    place: Place,
    area: [f32; 4],
    touching: bool,
    shown: Vec<i32>,
    categories: Option<Vec<String>>,
) -> Result<Vec<u32>> {
    let document = place.open(&workspace)?;
    let page = &*document.pages[place.page];
    let found = page.in_area(area, touching, visible(page, &shown));
    Ok(page.filter_by_categories(found, categories.as_deref()))
}

/// Objects that a line of two points touches, or that a line of more goes around, maybe only among some.
#[tauri::command(async)]
pub fn select_by_line(
    workspace: State<Workspace>,
    place: Place,
    line: Vec<[f32; 2]>,
    among: Option<Vec<u32>>,
    shown: Vec<i32>,
    categories: Option<Vec<String>>,
) -> Result<Vec<u32>> {
    let document = place.open(&workspace)?;
    let page = &*document.pages[place.page];
    let found = page.by_line(&line, among.as_deref(), visible(page, &shown));
    Ok(page.filter_by_categories(found, categories.as_deref()))
}

/// Which of some objects are in an area.
#[tauri::command]
pub fn select_among(
    workspace: State<Workspace>,
    place: Place,
    objects: Vec<u32>,
    area: [f32; 4],
    touching: bool,
    shown: Vec<i32>,
) -> Result<Vec<u32>> {
    let document = place.open(&workspace)?;
    let page = &*document.pages[place.page];
    Ok(page.among(&objects, area, touching, visible(page, &shown)))
}

/// Objects of some kinds, with their names.
#[tauri::command(async)]
pub fn named(
    workspace: State<Workspace>,
    place: Place,
    kinds: Vec<String>,
) -> Result<Vec<(u32, String)>> {
    let document = place.open(&workspace)?;
    Ok(document.pages[place.page].named(&kinds))
}

/// Finds what one of the commands of the Select menu selects.
#[tauri::command(async)]
pub fn select_group(
    workspace: State<Workspace>,
    place: Place,
    group: Group,
    shown: Vec<i32>,
    categories: Option<Vec<String>>,
) -> Result<Vec<u32>> {
    let document = place.open(&workspace)?;
    let page = &*document.pages[place.page];
    let found = page.group(&group, visible(page, &shown));
    Ok(page.filter_by_categories(found, categories.as_deref()))
}

#[derive(Serialize)]
pub struct Summary {
    object: u32,
    kind: &'static str,
    name: String,
    net: Option<String>,
    owner: Option<String>,
    polygon: bool,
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
        polygon: page.polygon_of(object).is_some(),
    })
}

#[derive(Serialize)]
pub struct Description {
    /// The first few objects.
    objects: Vec<Summary>,
    /// How many there are of each kind, in all.
    kinds: BTreeMap<&'static str, usize>,
    /// Of the object, or what several of one kind have in common.
    sections: Vec<Section>,
    /// The objects with everything they are made of, which is what to highlight.
    members: Vec<u32>,
    bounds: Option<[f32; 4]>,
    /// The bounds of each object, for drawing boxes around them. Only for the first few.
    boxes: Vec<[f32; 4]>,
    /// The points a single object can be reshaped by, relative to the scene's origin.
    handles: Vec<[f64; 2]>,
    /// How many of the handles, at the end, are the middles of sides, as polygons have them.
    sides: usize,
}

#[tauri::command(async)]
pub fn describe(
    workspace: State<Workspace>,
    place: Place,
    objects: Vec<u32>,
) -> Result<Description> {
    const MANY: usize = 200;
    let document = place.open(&workspace)?;
    let page = &*document.pages[place.page];
    let mut members: Vec<_> = objects.clone();
    if objects.len() <= MANY {
        members = page.members_of(&objects);
    }
    members.sort_unstable();
    members.dedup();
    let boxes = page.selection_boxes(&objects[..objects.len().min(MANY)]);
    // Several pieces of copper can be one polygon.
    let polygon = objects.first().and_then(|o| page.polygon_of(*o));
    let is_one = |o: &u32| page.polygon_of(*o) == polygon;
    let single = match objects[..] {
        [object] => Some(object),
        [object, ..] if polygon.is_some() && objects.iter().all(is_one) => Some(object),
        _ => None,
    };
    let handles: Vec<[f64; 2]> = match single {
        Some(object) => {
            let [x, y] = page.scene.origin;
            let find = |editor: &Editor| editor.handles(place.page, object);
            let handles = workspace.ask(&place.path, find).map_err(text)?;
            let handles = handles.unwrap_or_default().into_iter();
            handles.map(|h| [h[0] - x, h[1] - y]).collect()
        }
        None => Vec::new(),
    };
    let sides = if polygon.is_some() {
        handles.len() / 2
    } else {
        0
    };
    Ok(Description {
        // They can be changed for all at once, so all of them have to agree.
        sections: page.properties_of(&objects),
        kinds: page.kinds_of(&objects),
        bounds: page.scene.bounds_of(|o| members.binary_search(&o).is_ok()),
        boxes: boxes.into_iter().flatten().collect(),
        handles,
        sides,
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
    let nets = &*document.pages[place.page].nets;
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

/// The texts of sheets that Replace Text would change, with the sheet of each.
#[tauri::command(async)]
pub fn replaceable(
    workspace: State<Workspace>,
    how: Replacement,
    paths: Vec<PathBuf>,
) -> Result<Vec<(PathBuf, Replaced)>> {
    let mut found = Vec::new();
    for path in paths {
        if Kind::of(&path) != Some(Kind::Schematic) {
            continue;
        }
        let own = workspace.ask(&path, |sheet| sheet.replaceable(&how));
        let own = own.map_err(text)?.ok_or(READ_ONLY)?.map_err(text)?;
        found.extend(own.into_iter().map(|one| (path.clone(), one)));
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
    let from = &*document.pages[place.page];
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

/// What stands for some objects on another page.
#[tauri::command(async)]
pub fn counterparts(
    workspace: State<Workspace>,
    place: Place,
    objects: Vec<u32>,
    to: Place,
) -> Result<Vec<u32>> {
    let (from, other) = (place.open(&workspace)?, to.open(&workspace)?);
    let (from, other) = (&*from.pages[place.page], &*other.pages[to.page]);
    let found = objects.iter().flat_map(|o| counterpart(from, *o, other));
    let found: std::collections::BTreeSet<u32> = found.collect();
    Ok(found.into_iter().collect())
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
