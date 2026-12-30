//! What only boards have: rules, layers, routes, polygons, planes.

use super::*;

/// Checks a board against its design rules.
#[tauri::command(async)]
pub fn check_rules(
    workspace: State<Workspace>,
    path: PathBuf,
    which: RuleSet,
) -> Result<Vec<Violation>> {
    let document = workspace.open(&path).map_err(text)?;
    let mut found = document.pages.first().map(|p| p.check_rule_set(which));
    for violation in found.iter_mut().flatten() {
        violation.path = Some(path.clone());
    }
    Ok(found.unwrap_or_default())
}

/// Which kinds of design rule are checked, if the board says so.
#[tauri::command(async)]
pub fn rule_sets(workspace: State<Workspace>, path: PathBuf) -> Result<Option<Checks>> {
    let document = workspace.open(&path).map_err(text)?;
    Ok(document.pages.first().and_then(|p| p.checks()))
}

/// The design rules of a board, and the kinds of rule there are.
#[tauri::command(async)]
pub fn rules(
    workspace: State<Workspace>,
    path: PathBuf,
) -> Result<(Vec<DesignRule>, Vec<RuleKind>)> {
    let rules = workspace.ask(&path, Editor::rules).map_err(text)?;
    Ok((rules.ok_or(READ_ONLY)?.map_err(text)?, rule_kinds()))
}

/// How many objects a rule's scope applies to. The error is the part that isn't understood.
#[tauri::command(async)]
pub fn matching(workspace: State<Workspace>, place: Place, scope: String) -> Result<usize> {
    let document = place.open(&workspace)?;
    Ok(document.pages[place.page].matching(&scope)?.len())
}

/// The layer stack of a board, from the top.
#[tauri::command(async)]
pub fn stack(workspace: State<Workspace>, path: PathBuf) -> Result<Vec<StackLayer>> {
    let stack = workspace.ask(&path, Editor::stack).map_err(text)?;
    stack.ok_or(READ_ONLY)?.map_err(text)
}

/// What a Component Rule Check finds, with the page of each component.
#[tauri::command(async)]
pub fn component_problems(
    workspace: State<Workspace>,
    path: PathBuf,
) -> Result<Vec<(usize, String)>> {
    let found = workspace.ask(&path, Editor::problems).map_err(text)?;
    found.ok_or(READ_ONLY.to_owned())
}

/// What there is on a board.
#[tauri::command(async)]
pub fn board_information(workspace: State<Workspace>, place: Place) -> Result<Vec<Fact>> {
    Ok(place.open(&workspace)?.pages[place.page].facts())
}

/// What to look at before a board is ordered.
#[tauri::command(async)]
pub fn before_order(workspace: State<Workspace>, place: Place) -> Result<Readiness> {
    Ok(place.open(&workspace)?.pages[place.page].readiness())
}

/// How long the tracks and arcs among some objects are together, in mils, and how many there are.
#[tauri::command(async)]
pub fn length_of(
    workspace: State<Workspace>,
    place: Place,
    objects: Vec<u32>,
) -> Result<(f64, usize)> {
    Ok(place.open(&workspace)?.pages[place.page].length_of(&objects))
}

/// The nearest points of the copper of two objects.
#[tauri::command(async)]
pub fn nearest(
    workspace: State<Workspace>,
    place: Place,
    one: u32,
    other: u32,
) -> Result<([f64; 2], [f64; 2])> {
    let document = place.open(&workspace)?;
    let found = document.pages[place.page].nearest(one, other);
    found.ok_or_else(|| "Only distances between copper can be measured".to_owned())
}

/// The parts of a board that have layer stacks of their own, with the lines along which they are bent.
#[tauri::command]
pub fn board_regions(workspace: State<Workspace>, place: Place) -> Result<Vec<BoardRegion>> {
    let regions = workspace.ask(&place.path, Editor::regions).map_err(text)?;
    regions.ok_or(READ_ONLY)?.map_err(text)
}

/// The corners of a board's border, and then the middle of each side.
#[tauri::command(async)]
pub fn border(workspace: State<Workspace>, place: Place) -> Result<Vec<[f64; 2]>> {
    let border = workspace.ask(&place.path, Editor::border).map_err(text)?;
    border.ok_or(READ_ONLY)?.map_err(text)
}

/// Points around the border as it would be after a change.
#[tauri::command(async)]
pub fn border_after(
    workspace: State<Workspace>,
    place: Place,
    change: BorderChange,
) -> Result<Vec<[f64; 2]>> {
    let after = workspace.ask(&place.path, |editor| editor.border_after(&change));
    after.map_err(text)?.ok_or(READ_ONLY)?.map_err(text)
}

/// The classes of objects of a board.
#[tauri::command(async)]
pub fn classes(workspace: State<Workspace>, path: PathBuf) -> Result<Vec<ObjectClass>> {
    let classes = workspace.ask(&path, Editor::classes).map_err(text)?;
    classes.ok_or(READ_ONLY)?.map_err(text)
}

/// The sizes of teardrops that a board has in its file.
#[tauri::command(async)]
pub fn teardrop_options(workspace: State<Workspace>, path: PathBuf) -> Result<TeardropOptions> {
    let options = workspace.ask(&path, Editor::teardrop_options);
    options.map_err(text)?.ok_or(READ_ONLY)?.map_err(text)
}

/// How many teardrops there would be, and where there can't be any.
#[tauri::command(async)]
pub fn plan_teardrops(
    workspace: State<Workspace>,
    place: Place,
    options: TeardropOptions,
) -> Result<(usize, Vec<Failed>)> {
    let document = place.open(&workspace)?;
    let found = document.pages[place.page].teardrops(&options);
    Ok((found.added.len(), found.failed))
}

/// Which of some objects are locked.
#[tauri::command(async)]
pub fn locked(workspace: State<Workspace>, place: Place, objects: Vec<u32>) -> Result<Vec<u32>> {
    let document = place.open(&workspace)?;
    Ok(document.pages[place.page].locked(&objects))
}

/// Finds a way for a track.
#[tauri::command(async)]
pub fn route(workspace: State<Workspace>, place: Place, request: Request) -> Result<Route> {
    let document = place.open(&workspace)?;
    Ok(document.pages[place.page].route(&request))
}

/// The differential pairs of a board.
#[tauri::command(async)]
pub fn pairs(workspace: State<Workspace>, place: Place) -> Result<Vec<Pair>> {
    let document = place.open(&workspace)?;
    Ok(document.pages[place.page].pairs().to_vec())
}

/// Finds ways for both nets of a pair.
#[tauri::command(async)]
pub fn route_pair(
    workspace: State<Workspace>,
    place: Place,
    request: PairRequest,
) -> Result<PairRoute> {
    let document = place.open(&workspace)?;
    Ok(document.pages[place.page].route_pair(&request))
}

/// Bends that make a connection longer, or nothing if the object can't have any.
#[tauri::command(async)]
pub fn tune(
    workspace: State<Workspace>,
    place: Place,
    request: TuneRequest,
) -> Result<Option<Tuned>> {
    let document = place.open(&workspace)?;
    Ok(document.pages[place.page].tune(&request))
}

/// The polygons of a board, or only those that some objects are or belong to.
#[tauri::command(async)]
pub fn polygons(
    workspace: State<Workspace>,
    place: Place,
    objects: Option<Vec<u32>>,
) -> Result<Vec<PolygonEntry>> {
    let document = place.open(&workspace)?;
    let page = &document.pages[place.page];
    let mut polygons = page.polygons();
    if let Some(objects) = objects {
        let wanted: Vec<_> = objects.iter().filter_map(|o| page.polygon_of(*o)).collect();
        polygons.retain(|p| wanted.contains(&p.index));
    }
    Ok(polygons)
}

/// The parts of the internal planes of a board.
#[tauri::command(async)]
pub fn planes(workspace: State<Workspace>, place: Place) -> Result<Vec<PlanePart>> {
    let document = place.open(&workspace)?;
    Ok(document.pages[place.page].planes())
}

/// The part of an internal plane at a point, if the layer is one.
#[tauri::command(async)]
pub fn plane_at(
    workspace: State<Workspace>,
    place: Place,
    layer: i32,
    at: [f64; 2],
) -> Result<Option<PlanePart>> {
    let document = place.open(&workspace)?;
    Ok(document.pages[place.page].plane_at(layer, at))
}

/// How long the tracks of each net are.
#[tauri::command(async)]
pub fn net_lengths(workspace: State<Workspace>, place: Place) -> Result<Vec<NetLength>> {
    let document = place.open(&workspace)?;
    Ok(document.pages[place.page].net_lengths())
}

/// What a new track would start from.
#[derive(Serialize)]
pub struct RouteStart {
    net: Option<String>,
    /// The copper layers of what is there, or none if nothing is.
    layers: Vec<i32>,
    /// The width of the track there, which the new one goes on with. None at pads and vias.
    width: Option<f64>,
}

#[tauri::command(async)]
pub fn route_start(workspace: State<Workspace>, place: Place, at: [f64; 2]) -> Result<RouteStart> {
    let document = place.open(&workspace)?;
    let page = &*document.pages[place.page];
    let pieces = page.copper();
    let point = Outline::line(vec![at], 0.0);
    let here = pieces
        .iter()
        .filter(|p| p.outline.distance(&point, 1.0) <= 0.0);
    let here: Vec<_> = here.collect();
    // Pads and tracks count before poured copper, which has no anchors.
    let found = here.iter().find(|p| !p.anchors.is_empty()).or(here.first());
    // A track that ends on a via can go on wherever the via goes.
    let same = here
        .iter()
        .filter(|p| !p.anchors.is_empty() && Some(p.net) == found.map(|f| f.net));
    let is_track = |p: &&&Copper| matches!(page.objects[p.object as usize].kind, "Track" | "Arc");
    let tracks = same.clone().filter(is_track);
    let width = match same.clone().all(|p| is_track(&p)) {
        true => tracks.map(|p| 2.0 * p.outline.radius).reduce(f64::max),
        false => None,
    };
    let layers = same.fold(found.map_or(0, |p| p.layers), |all, p| all | p.layers);
    let on = (0..32).filter(|bit| layers >> bit & 1 == 1);
    Ok(RouteStart {
        net: found.and_then(|p| Some(page.nets.get(p.net? as usize)?.name.clone())),
        layers: on.map(|bit| bit + 1).collect(),
        width,
    })
}

/// What the rules prefer for new tracks and vias.
#[tauri::command(async)]
pub fn route_sizes(
    workspace: State<Workspace>,
    place: Place,
    net: Option<String>,
    layer: i32,
) -> Result<Option<Sizes>> {
    let document = place.open(&workspace)?;
    let net = net.unwrap_or_default();
    Ok(document.pages[place.page].sizes_for(&net, layer))
}

#[derive(Serialize)]
pub struct BoardFile {
    document: String,
    size: [f64; 2],
}

/// Looks at a board that is to go into a panel.
#[tauri::command(async)]
pub fn board_file(workspace: State<Workspace>, panel: PathBuf, path: PathBuf) -> Result<BoardFile> {
    if panel == path {
        return Err("A panel can't have itself in it".to_owned());
    }
    let folder = panel.parent().unwrap_or(Path::new(""));
    let document = relative_name(folder, &path).ok_or("The board is on another drive")?;
    let file = workspace.open(&path).map_err(text)?;
    let bounds = file.pages.first().and_then(|p| p.board_bounds());
    let [left, bottom, right, top] = bounds.ok_or("The file is no board with a shape")?;
    let size = [right - left, top - bottom];
    Ok(BoardFile { document, size })
}

/// A board in space, with its thickness in mils.
#[tauri::command(async)]
pub fn board_solid(workspace: State<Workspace>, place: Place) -> Result<(Solid, f64)> {
    let document = place.open(&workspace)?;
    let stack = workspace.ask(&place.path, Editor::stack).map_err(text)?;
    let layers = stack.and_then(engine::Result::ok).unwrap_or_default();
    Ok(document.pages[place.page].solid().stacked(&layers))
}

/// Models of parts, by their ids. For each: the length of its id and the id, how many colors it has, and for
/// each of those the color, or -1 if it has none, how many corners there are, and six numbers for each: where
/// it is and which way the surface looks. Everything takes four bytes, and the id is filled up to that.
#[tauri::command(async)]
pub fn board_models(
    workspace: State<Workspace>,
    place: Place,
    ids: Vec<String>,
) -> Result<Response> {
    let document = place.open(&workspace)?;
    let mut bytes: Vec<u8> = Vec::new();
    for (id, model) in document.pages[place.page].models(&ids) {
        bytes.extend((id.len() as u32).to_le_bytes());
        bytes.extend(id.bytes());
        bytes.resize(bytes.len().next_multiple_of(4), 0);
        bytes.extend((model.patches.len() as u32).to_le_bytes());
        for patch in &model.patches {
            // Nothing is quite invisible, so that 0 can stand for no color.
            let color = patch
                .color
                .map_or(0, |[r, g, b, a]| u32::from_be_bytes([a, r, g, b]));
            bytes.extend(color.to_le_bytes());
            bytes.extend((patch.points.len() as u32).to_le_bytes());
            let corners = patch.points.iter().zip(&patch.normals);
            for (at, normal) in corners {
                bytes.extend(at.iter().chain(normal).flat_map(|v| v.to_le_bytes()));
            }
        }
    }
    Ok(Response::new(bytes))
}
