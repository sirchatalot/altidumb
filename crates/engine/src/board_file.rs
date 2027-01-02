//! `.PcbDoc` files.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use altium_io::Package;

use crate::align::{self, Arrangement, Unit};
use crate::board::Source;
use crate::board::page::Kept;
use crate::board::pour::Settings;
use crate::edit::{BorderChange, Clipboard, Edit, Fault, Outcome, Preview, Transaction};
use crate::footprint::{Shape, kind};
use crate::handles::in_mils;
use crate::library::{Editable, Outcomes, Place, numbers_of, objects_of};
use crate::pcb::{
    ARRAY, Board, COMPONENT, Contour, DIMENSION, Id, POLYGON, POLYGONS, PasteOptions, ROOM, Thing,
    build,
};
use crate::symbol::{ItemKind, Motion, NewItem, raw};
use crate::{Kind, Page, Pushed, Result, Shown, Value, board};

/// An empty board with two layers. See `templates/LICENSE.txt`.
const TEMPLATE: &[u8] = include_bytes!("../templates/Blank.PcbDoc");

pub(crate) fn new_board() -> Vec<u8> {
    TEMPLATE.to_vec()
}

pub(crate) struct BoardFile {
    /// File and project context for resolving special strings.
    context: crate::special::Context,
    /// Where files that the board refers to are.
    folder: PathBuf,
    page: Arc<Page>,
    /// What that was made from, for the next one.
    kept: Option<Arc<Kept>>,
    /// The board as it was last drawn during a change. Mostly that is also how it is afterwards, and then it isn't
    /// read and drawn a second time.
    drawn: Arc<Mutex<Option<Drawn>>>,
}

struct Drawn {
    /// The streams that were different from those of the file at that time.
    changed: BTreeMap<String, Vec<u8>>,
    page: Arc<Page>,
    kept: Option<Arc<Kept>>,
}

fn change_border(border: &mut Contour, change: &BorderChange) -> Outcomes<()> {
    match change {
        BorderChange::Reshape { handle, to } => border.reshape(*handle, *to),
        BorderChange::Split { handle, to } => border.split(*handle, *to),
        BorderChange::Remove { handle } => border.remove(*handle),
        BorderChange::Cut {
            handle,
            to,
            size,
            round,
        } => border.cut(*handle, *to, *size, *round),
        BorderChange::Bow { handle, to } => border.bow(*handle, *to),
        BorderChange::Replace { points } => border.replace(points),
        BorderChange::Transform { motions } => {
            border.transform(motions);
            Ok(())
        }
    }
}

impl BoardFile {
    pub fn read(path: &Path, package: &Package) -> Result<Self> {
        let context = crate::special::Context::for_path(path);
        let folder = path.parent().unwrap_or(Path::new(".")).to_owned();
        let source = Source::of(&package.contents().streams);
        let read = board::page::read(&context, &folder, source, None, true)?;
        Ok(Self {
            context,
            folder,
            page: Arc::new(read.page),
            kept: read.kept.map(Arc::new),
            drawn: Arc::default(),
        })
    }

    /// Reads the board after a change, given what was kept before it, and which streams are different since then.
    fn read_from(
        &self,
        source: Source,
        kept: Option<&Kept>,
        stale: &BTreeSet<&str>,
    ) -> Result<(Arc<Page>, Option<Arc<Kept>>)> {
        let before = kept.map(|kept| (kept, stale));
        let read = board::page::read(&self.context, &self.folder, source, before, true)?;
        Ok((Arc::new(read.page), read.kept.map(Arc::new)))
    }

    fn ids(&self, objects: &[u32]) -> Vec<Id> {
        let records = objects.iter().filter_map(|&o| self.page.object(o)?.record);
        let mut ids: Vec<_> = records.map(|r| Id::of(r as usize)).collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    /// The parts of old routes that may really go.
    fn needless(&self, board: &mut Board, net: Option<&str>, loops: &[u32]) -> Outcomes<Vec<u32>> {
        // Nets can be left out of this, in the settings of the net.
        let net = match net {
            Some(name) => board.net_named(name)?,
            None => None,
        };
        let keeps = match net {
            Some(net) => board.keeps_loops(net)?,
            None => true,
        };
        let mut gone = Vec::new();
        for &object in loops.iter().filter(|_| !keeps) {
            // Hatched copper is made of tracks too. Only their records say so.
            let ids = self.ids(&[object]);
            let id = *ids.first().ok_or(Fault::Missing)?;
            if board.thing(id)?.polygon().is_none() {
                gone.push(object);
            }
        }
        Ok(gone)
    }

    /// The objects of some records.
    fn objects(&self, ids: &[Id]) -> Vec<u32> {
        let records: Vec<_> = ids.iter().map(|i| i.number() as usize).collect();
        numbers_of(&self.page, &records)
    }

    /// Makes a change and returns the records to select.
    /// With `trial`, it is only shown: polygons are not filled, because that takes a while, and the
    /// objects that are replaced are listed there.
    fn change(
        &self,
        board: &mut Board,
        edit: &Edit,
        clipboard: &Clipboard,
        trial: Option<&mut Vec<u32>>,
    ) -> Outcomes<Vec<Id>> {
        let is_trial = trial.is_some();
        let ids = self.ids(objects_of(edit));
        Ok(match edit {
            Edit::Set {
                record, key, value, ..
            } => {
                let changed = match record {
                    Some(record) => vec![Id::of(*record as usize)],
                    None => ids.clone(),
                };
                let mut polygons = BTreeSet::new();
                let mut others = Vec::new();
                for own in changed {
                    let id = board.polygon_of(own)?;
                    if id.0 != POLYGON {
                        others.push(own);
                    }
                    // Several pieces can belong to one polygon.
                    if id.0 != POLYGON || polygons.insert(id.1) {
                        board.set_field(id, key, value)?;
                    }
                }
                if polygons.is_empty() || is_trial {
                    return Ok(ids);
                }
                let mut select = self.pour(board, &polygons, &polygons)?;
                select.extend(others);
                select
            }
            Edit::Transform {
                motions,
                keep,
                side,
                ..
            } => {
                let ids = self.with_components_of_rooms(board.grouped(&ids)?);
                let moved = self.objects(&board.spread(&ids)?);
                // Polygons that move alone are among other copper then.
                let polygons = ids.iter().map(|id| (id.0 == POLYGON).then_some(id.1));
                let polygons: Option<BTreeSet<usize>> = polygons.collect();
                let polygons = polygons.filter(|p| !p.is_empty() && !is_trial);
                let mut stale = BTreeSet::new();
                if let Some(polygons) = &polygons {
                    stale = self.dependents(board, polygons)?;
                }
                board.transform(&ids, motions, *side)?;
                if let Some(polygons) = &polygons {
                    stale.extend(self.dependents(board, polygons)?);
                    return self.pour(board, &stale, polygons);
                }
                // On the other side, tracks would be on the wrong layer.
                if !keep || *side {
                    return Ok(ids);
                }
                let to = |at: [f64; 2]| {
                    let start = (at[0] * 10_000.0, at[1] * 10_000.0);
                    let (x, y) = motions.iter().fold(start, |at, m| m.exact(at));
                    [x / 10_000.0, y / 10_000.0]
                };
                let lines = self.page.follow(&moved, &to);
                let gone: Vec<u32> = lines.iter().flat_map(|l| &l.objects).copied().collect();
                let gone = self.ids(&gone);
                let things = self.moved(board, &lines, trial)?;
                // Tracks that moved themselves have other places now.
                let place = |id: Id| {
                    let before = gone.iter().filter(|g| g.0 == id.0 && g.1 < id.1);
                    Id(id.0, id.1 - before.count())
                };
                let mut select: Vec<Id> = ids.into_iter().map(place).collect();
                let added = board.add(things)?;
                if is_trial {
                    select.extend(added);
                }
                select
            }
            Edit::Arrange { how, .. } => {
                let ids = board.grouped(&ids)?;
                for (id, by) in self.arrange(board, &ids, how)? {
                    board.transform(&[id], &[Motion::Move { by }], false)?;
                }
                ids
            }
            Edit::Reshape { handle, to, .. } if matches!(ids[..], [Id(ROOM, _)]) => {
                board.change_room_contour(ids[0].1, |c| c.reshape(*handle, *to))?;
                ids
            }
            Edit::Reshape { handle, to, .. } if matches!(ids[..], [Id(DIMENSION, _)]) => {
                board.reshape_dimension(ids[0].1, *handle, *to)?;
                ids
            }
            Edit::Reshape { handle, to, .. } => {
                if let Some(polygon) = self.polygon_among(board, &ids)? {
                    let change = |c: &mut Contour| c.reshape(*handle, *to);
                    return self.reshape_polygon(board, polygon, trial, change);
                }
                for &id in &ids {
                    board.reshape(id, *handle, (raw(to[0]), raw(to[1])))?;
                }
                ids
            }
            Edit::SplitSide { handle, to, .. } => {
                let polygon = self.polygon_among(board, &ids)?.ok_or(Fault::NoPolygon)?;
                self.reshape_polygon(board, polygon, trial, |c| c.split(*handle, *to))?
            }
            Edit::RemoveCorner { handle, .. } => {
                let polygon = self.polygon_among(board, &ids)?.ok_or(Fault::NoPolygon)?;
                self.reshape_polygon(board, polygon, trial, |c| c.remove(*handle))?
            }
            Edit::Outline { change, .. } => {
                let polygon = self.polygon_among(board, &ids)?.ok_or(Fault::NoPolygon)?;
                self.reshape_polygon(board, polygon, trial, |c| change_border(c, change))?
            }
            Edit::PlaneNet { layer, at, net } => {
                let part = self.page.plane_at(*layer, *at).ok_or(Fault::NoPlane)?;
                board.set_plane_net(&part, net.as_deref())?;
                Vec::new()
            }
            Edit::Polygons { polygons } => {
                let stale = board.set_polygons(polygons)?;
                let stale = self.dependents(board, &stale)?;
                self.pour(board, &stale, &BTreeSet::new())?;
                Vec::new()
            }
            Edit::Delete { .. } => {
                let ids = board.grouped(&ids)?;
                board.remove(&ids)?;
                Vec::new()
            }
            Edit::Place { item } if item.kind == ItemKind::PolygonPour => {
                let polygon = board.add_polygon(&item.points)?;
                for (key, value) in &item.fields {
                    board.set_field(polygon, key, value)?;
                }
                if is_trial {
                    return Ok(vec![polygon]);
                }
                let polygon = BTreeSet::from([polygon.1]);
                self.pour(board, &polygon, &polygon)?
            }
            Edit::Repour { objects } => {
                let polygons = match objects {
                    // What is shelved stays away until it is restored.
                    None => {
                        let all = board.polygons()?.into_iter().enumerate();
                        let is_shelved = |p: &altium_io::Params| {
                            let value = p.get("SHELVED");
                            value.is_some_and(|v| v.trim().eq_ignore_ascii_case("TRUE"))
                        };
                        let is_split_plane = |p: &altium_io::Params| {
                            p.get("POLYGONTYPE")
                                .is_some_and(|v| v.trim() == crate::pcb::SPLIT_PLANE)
                        };
                        all.filter(|(_, p)| !is_shelved(p) && !is_split_plane(p))
                            .map(|(i, _)| i)
                            .collect()
                    }
                    Some(_) => {
                        let mut polygons = BTreeSet::new();
                        for id in ids {
                            let id = board.polygon_of(id)?;
                            polygons.extend((id.0 == POLYGON).then_some(id.1));
                        }
                        polygons
                    }
                };
                if polygons.is_empty() {
                    if objects.is_none() {
                        return Ok(Vec::new());
                    }
                    return Err(Fault::NoPolygon);
                }
                self.pour(board, &polygons, &polygons)?
            }
            Edit::Classes { classes } => {
                board.set_classes(classes)?;
                Vec::new()
            }
            Edit::BoardArray { array } => vec![board.add_array(array)?],
            Edit::Room { points, objects } => {
                let ids = self.ids(objects);
                let ids = board.grouped(&ids)?.into_iter();
                let components: Vec<_> = ids.filter(|i| i.0 == COMPONENT).map(|i| i.1).collect();
                vec![board.add_room_for(&components, points)?]
            }
            Edit::Teardrops { options } => {
                let old = self.page.teardrops_on(options.objects.as_deref());
                let old = self.ids(&old);
                board.remove(&old)?;
                if options.remove {
                    return Ok(Vec::new());
                }
                board.keep_teardrop_options(options)?;
                for drop in self.page.teardrops(options).added {
                    let net = drop.net.and_then(|n| self.page.nets.get(n as usize));
                    let net = net.map(|n| n.name.clone()).unwrap_or_default();
                    let fields = vec![
                        ("Layer".to_owned(), Value::Choice(drop.layer)),
                        ("Net".to_owned(), Value::Text(net)),
                    ];
                    let item = NewItem {
                        kind: ItemKind::Region,
                        points: drop.points,
                        motions: Vec::new(),
                        fields,
                    };
                    let mut things = place(board, &item)?;
                    things.iter_mut().for_each(|t| t.shape.mark_teardrop());
                    board.add(things)?;
                }
                Vec::new()
            }
            Edit::Place { item } => {
                let things = place(board, item)?;
                board.add(things)?
            }
            Edit::Paste { motions, .. } => {
                let how = PasteOptions::default();
                let added = self.paste(board, clipboard, motions, &how)?;
                self.fill(board, added, is_trial)?
            }
            Edit::PasteSpecial { motions, how } => {
                let added = self.paste(board, clipboard, motions, how)?;
                self.fill(board, added, is_trial)?
            }
            Edit::PasteArray { each, how, .. } => {
                let mut added = Vec::new();
                for motions in each {
                    added.extend(self.paste(board, clipboard, motions, how)?);
                }
                self.fill(board, added, is_trial)?
            }
            Edit::PlaceDimension { dimension } => vec![board.add_dimension(dimension)?],
            Edit::BreakTrack { to, .. } => board.break_track(ids[0], *to)?,
            Edit::Slice { from, to, layer } => board.slice(*from, *to, *layer)?,
            Edit::PlaceComponent {
                designator,
                comment,
                motions,
                side,
            } => {
                let footprint = clipboard.footprint.as_ref().ok_or(Fault::NothingCopied)?;
                vec![board.place_component(footprint, designator, comment, motions, *side)?]
            }
            Edit::PlaceModel { stance, motions } => {
                let model = clipboard.model.as_ref().ok_or(Fault::NothingCopied)?;
                vec![board.place_model(model, stance, motions)?]
            }
            Edit::Route { request } => {
                let route = self.page.route(request);
                let mut things = Vec::new();
                for line in &route.pushed {
                    things.extend(self.replaced(board, line)?);
                }
                things.extend(routed(board, &route, request)?);
                let pushed = route.pushed.iter().flat_map(|l| &l.objects);
                let mut gone: Vec<u32> = pushed.copied().collect();
                gone.extend(self.needless(board, request.net.as_deref(), &route.loops)?);
                board.remove(&self.ids(&gone))?;
                if let Some(hidden) = trial {
                    *hidden = gone;
                }
                board.add(things)?
            }
            Edit::Tune { request } => {
                let tuned = self.page.tune(request).filter(|t| !t.lines.is_empty());
                let things = self.moved(board, &tuned.ok_or(Fault::Tune)?.lines, trial)?;
                board.add(things)?
            }
            Edit::Drag { dragged } => {
                let lines = self.page.drag(dragged).ok_or(Fault::Held)?;
                if lines.is_empty() && !is_trial {
                    return Err(Fault::Held);
                }
                let things = self.moved(board, &lines, trial)?;
                board.add(things)?
            }
            Edit::BoardShape { points, .. } => {
                match &ids[..] {
                    [] => board.set_shape(points)?,
                    ids => board.set_shape_from(ids)?,
                }
                ids
            }
            Edit::BoardCutout { .. } => {
                let points = board.points_of(&ids)?;
                let item = NewItem {
                    kind: ItemKind::BoardCutout,
                    points,
                    fields: Vec::new(),
                    motions: Vec::new(),
                };
                let things = place(board, &item)?;
                board.add(things)?
            }
            Edit::Origin { at } => {
                board.set_datum(at.unwrap_or_default())?;
                Vec::new()
            }
            Edit::Border { change } => {
                match change {
                    BorderChange::Transform { motions } => board.move_border(motions)?,
                    _ => board.change_border(|border| change_border(border, change))?,
                }
                Vec::new()
            }
            Edit::TraceShape { how } => board.trace_shape(how)?,
            Edit::MoveBoard { motions } => {
                let ids = self.all_on_board(board)?;
                let is_flip = |m: &Motion| matches!(m, Motion::FlipX { .. } | Motion::FlipY { .. });
                let is_solid = ids.iter().any(|id| matches!(id.0, COMPONENT | ARRAY));
                if is_solid && motions.iter().any(is_flip) {
                    return Err(Fault::Mirrored);
                }
                if let Some(hidden) = trial {
                    *hidden = self.objects(&ids);
                    hidden.extend(self.objects(&board.spread(&ids)?));
                }
                board.move_border(motions)?;
                board.transform(&ids, motions, false)?;
                if is_trial { ids } else { Vec::new() }
            }
            Edit::NetColors {
                nets,
                color,
                recolor,
                shown,
            } => {
                for net in nets {
                    board.set_net_color(net, recolor.then_some(*color), *shown)?;
                }
                Vec::new()
            }
            Edit::Pairs { pairs } => {
                board.set_pairs(pairs)?;
                Vec::new()
            }
            Edit::RoutePair { request } => {
                let route = self.page.route_pair(request);
                if let Some(problem) = route.problem {
                    return Err(Fault::PairRoute(problem));
                }
                let mut things = Vec::new();
                for (net, line) in route.nets.iter().zip(&route.lines) {
                    let one = crate::Route {
                        points: line.clone(),
                        via: route.via.is_some(),
                        ..crate::Route::default()
                    };
                    let request = crate::Request {
                        from: request.from,
                        to: request.to,
                        layer: request.layer,
                        net: Some(net.clone()),
                        width: route.width,
                        conflicts: request.conflicts,
                        slanted_first: request.slanted_first,
                        corners: Default::default(),
                        via: route.via,
                        replaces: None,
                        boundaries: false,
                    };
                    things.extend(routed(board, &one, &request)?);
                }
                let gone = self.needless(board, Some(&route.nets[0]), &route.loops)?;
                board.remove(&self.ids(&gone))?;
                if let Some(hidden) = trial {
                    *hidden = gone;
                }
                board.add(things)?
            }
            Edit::LayerStack { layers } => {
                let kept = |id| layers.iter().any(|l| l.id == id);
                for gone in board.stack()?.iter().filter(|l| !kept(l.id)) {
                    let number = gone.id.and_then(crate::pcb::old_number);
                    if number.is_some_and(|n| self.page.uses_layer(n)) {
                        return Err(Fault::LayerInUse(gone.name.clone()));
                    }
                }
                board.set_stack(layers)?;
                Vec::new()
            }
            Edit::Checks { checks } => {
                board.set_checks(checks)?;
                Vec::new()
            }
            Edit::Rules { rules } => {
                board.set_rules(rules)?;
                Vec::new()
            }
            Edit::Synchronize { changes } => board.synchronize(changes, &clipboard.footprints)?,
            _ => return Err(Fault::ReadOnly),
        })
    }
}

impl BoardFile {
    fn paste(
        &self,
        board: &mut Board,
        from: &Clipboard,
        motions: &[Motion],
        how: &PasteOptions,
    ) -> Outcomes<Vec<Id>> {
        let copied = [
            from.things.is_empty(),
            from.components.is_empty(),
            from.polygons.is_empty(),
        ];
        if copied == [true; 3] {
            return Err(Fault::NothingCopied);
        }
        let mut added = board.paste(&from.things, &from.components, motions, how)?;
        for polygon in &from.polygons {
            added.push(board.paste_polygon(polygon, motions, how)?);
        }
        Ok(added)
    }

    /// The board as it is after some changes.
    fn after(&self, board: &Board) -> Outcomes<Self> {
        let changed = board.changed();
        let mut drawn = self.drawn.lock().unwrap_or_else(PoisonError::into_inner);
        let last = match drawn.take() {
            Some(last) if last.changed == changed => last,
            last => {
                let (kept, stale): (_, BTreeSet<_>) = match &last {
                    Some(last) => {
                        let is_other =
                            |path: &&String| last.changed.get(*path) != changed.get(*path);
                        let paths = last.changed.keys().chain(changed.keys());
                        (
                            &last.kept,
                            paths.filter(is_other).map(String::as_str).collect(),
                        )
                    }
                    None => (&self.kept, changed.keys().map(String::as_str).collect()),
                };
                let read = self.read_from(board.source(&changed), kept.as_deref(), &stale);
                let (page, kept) = read.map_err(|_| Fault::Unreadable)?;
                crate::let_go(last);
                Drawn {
                    changed,
                    page,
                    kept,
                }
            }
        };
        let now = Self {
            page: Arc::clone(&last.page),
            kept: last.kept.clone(),
            context: self.context.clone(),
            folder: self.folder.clone(),
            drawn: Arc::clone(&self.drawn),
        };
        *drawn = Some(last);
        Ok(now)
    }

    /// Pours the polygons among what was just added, around everything that is there now.
    fn fill(&self, board: &mut Board, added: Vec<Id>, is_trial: bool) -> Outcomes<Vec<Id>> {
        let (polygons, mut others): (Vec<Id>, Vec<Id>) =
            added.into_iter().partition(|id| id.0 == POLYGON);
        if polygons.is_empty() || is_trial {
            others.extend(polygons);
            return Ok(others);
        }
        let new = polygons.iter().map(|id| id.1).collect();
        others.extend(self.after(board)?.pour(board, &new, &new)?);
        Ok(others)
    }

    /// Pours polygons again that are near something that a change has added, moved or taken away: copper, a keepout,
    /// a cutout or an edge of the board.
    fn repour_near(&self, board: &mut Board, select: &mut Vec<Id>) -> Outcomes<()> {
        let has_rule = |r: &crate::DesignRule| r.enabled && r.kind == "Clearance";
        if board.polygons()?.is_empty() || !board.rules()?.iter().any(has_rule) {
            return Ok(());
        }
        let now = self.after(board)?;
        let touched = crate::board::changed_copper(&self.page, &now.page);
        if touched.is_empty() {
            return Ok(());
        }
        let reach = now.page.pour_reach();
        let mut stale = BTreeSet::new();
        for settings in now.settings(board)? {
            let Some(polygon) = settings.polygon else {
                continue;
            };
            // What isn't poured, or is shelved, is so because the user wants that.
            let is_near = touched
                .iter()
                .any(|(area, layers)| settings.is_near(*area, *layers, reach));
            if is_near && !board.poured(&BTreeSet::from([polygon]))?.is_empty() {
                stale.insert(polygon);
            }
        }
        let stale = now.dependents(board, &stale)?;
        let gone = board.poured(&stale)?;
        now.pour(board, &stale, &BTreeSet::new())?;
        // The copper that went was in the same lists.
        select.retain(|id| !gone.contains(id));
        for id in select {
            id.1 -= gone.iter().filter(|g| g.0 == id.0 && g.1 < id.1).count();
        }
        Ok(())
    }

    /// Which components and other objects go where to line up.
    fn arrange(
        &self,
        board: &mut Board,
        ids: &[Id],
        how: &Arrangement,
    ) -> Outcomes<Vec<(Id, [f64; 2])>> {
        let reference = match how.reference {
            Some(object) => {
                let whole = board.grouped(&self.ids(&[object]))?;
                let unit = ids.iter().position(|id| whole.contains(id));
                Some(unit.ok_or(Fault::Missing)?)
            }
            None => None,
        };
        let mut unit_of = HashMap::new();
        for (unit, &id) in ids.iter().enumerate() {
            unit_of.insert(id, unit);
            // The texts of a component hang loosely around it.
            let mut parts = board.spread(&[id])?;
            parts.retain(|p| p.0 != kind::TEXT);
            unit_of.extend(parts.into_iter().map(|part| (part, unit)));
        }
        let drawn = align::drawn(&self.page, ids.len(), |object| {
            let record = self.page.object(object)?.record?;
            unit_of.get(&Id::of(record as usize)).copied()
        });
        let mut units = Vec::new();
        for (&id, drawn) in ids.iter().zip(drawn) {
            let unit = board.unit(id)?;
            units.push(Unit {
                bounds: unit.bounds.or(drawn),
                ..unit
            });
        }
        let moves = align::arrange(&self.page, &units, how, reference);
        let moves = ids.iter().copied().zip(moves);
        Ok(moves.filter(|(_, by)| *by != [0.0; 2]).collect())
    }

    /// The tracks that replace those of a line, and are like the first of them.
    fn replaced(&self, board: &mut Board, line: &Pushed) -> Outcomes<Vec<Thing>> {
        let old = self.ids(&line.objects);
        let like = board.thing(*old.first().ok_or(Fault::Missing)?)?;
        let mut things = Vec::new();
        for side in line.points.windows(2) {
            let mut thing = like.clone();
            thing.shape.set_field("Start", &Value::Point(side[0]))?;
            thing.shape.set_field("End", &Value::Point(side[1]))?;
            things.push(thing);
        }
        Ok(things)
    }

    /// Takes away tracks that move, and makes those that replace them.
    fn moved(
        &self,
        board: &mut Board,
        lines: &[Pushed],
        trial: Option<&mut Vec<u32>>,
    ) -> Outcomes<Vec<Thing>> {
        let mut things = Vec::new();
        for line in lines {
            things.extend(self.replaced(board, line)?);
        }
        let gone: Vec<u32> = lines.iter().flat_map(|l| &l.objects).copied().collect();
        board.remove(&self.ids(&gone))?;
        if let Some(hidden) = trial {
            *hidden = gone;
        }
        Ok(things)
    }

    /// Rooms take their components along, except those that are locked.
    fn with_components_of_rooms(&self, mut ids: Vec<Id>) -> Vec<Id> {
        let rooms: Vec<_> = ids.iter().copied().filter(|i| i.0 == ROOM).collect();
        for room in rooms {
            let own = self.objects(&[room]).first().copied();
            let own = own.map(|o| self.page.components_of_room(o));
            for id in self.ids(&own.unwrap_or_default()) {
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
        }
        ids
    }

    /// Everything that is on the board, also what isn't drawn: polygons without copper, and what belongs to planes.
    fn all_on_board(&self, board: &mut Board) -> Outcomes<Vec<Id>> {
        let ids = self.ids(&self.page.on_board());
        let mut ids: BTreeSet<Id> = board.grouped(&ids)?.into_iter().collect();
        for (at, fields) in board.polygons()?.iter().enumerate() {
            if self.page.has_on_board(&Contour::read(fields).points()) {
                ids.insert(Id(POLYGON, at));
            }
        }
        Ok(ids.into_iter().collect())
    }

    /// The polygon that some objects are, or are the copper of.
    fn polygon_among(&self, board: &mut Board, ids: &[Id]) -> Outcomes<Option<usize>> {
        for &id in ids {
            let id = board.polygon_of(id)?;
            if id.0 == POLYGON {
                return Ok(Some(id.1));
            }
        }
        Ok(None)
    }

    /// Changes the outline of a polygon, and pours it and those that depend on it again.
    fn reshape_polygon(
        &self,
        board: &mut Board,
        polygon: usize,
        trial: Option<&mut Vec<u32>>,
        change: impl FnOnce(&mut Contour) -> Outcomes<()>,
    ) -> Outcomes<Vec<Id>> {
        let only = BTreeSet::from([polygon]);
        let before = self.dependents(board, &only)?;
        board.change_contour(polygon, change)?;
        if trial.is_some() {
            // Its copper is still that of the old outline. Without any, the new outline is drawn.
            let copper = board.poured(&only)?;
            board.remove(&copper)?;
            return Ok(vec![Id(POLYGON, polygon)]);
        }
        let mut stale = self.dependents(board, &only)?;
        stale.extend(before);
        self.pour(board, &stale, &only)
    }

    /// Polygons, and the poured ones on their layers that are poured later and may lie on them.
    fn dependents(
        &self,
        board: &mut Board,
        polygons: &BTreeSet<usize>,
    ) -> Outcomes<BTreeSet<usize>> {
        let all = self.settings(board)?;
        let mut stale = polygons.clone();
        let mut waiting: Vec<usize> = polygons.iter().copied().collect();
        while let Some(polygon) = waiting.pop() {
            let Some(own) = all.iter().find(|s| s.polygon == Some(polygon)) else {
                continue;
            };
            for other in all
                .iter()
                .filter(|o| o.layer == own.layer && o.order > own.order)
            {
                let Some(number) = other.polygon else {
                    continue;
                };
                if other.may_touch(own) && stale.insert(number) {
                    waiting.push(number);
                }
            }
        }
        let shelved = board.polygons()?;
        stale.retain(|p| {
            let value = shelved.get(*p).and_then(|f| f.get("SHELVED"));
            polygons.contains(p) || !value.is_some_and(|v| v.trim() == "TRUE")
        });
        Ok(stale)
    }

    /// How each polygon is poured.
    fn settings(&self, board: &mut Board) -> Outcomes<Vec<Settings>> {
        let fields = board.polygons()?;
        let settings = fields.iter().enumerate().filter_map(|(polygon, fields)| {
            let layer = altium::pcb::binary::layer_name_to_byte(&fields.get("LAYER")?);
            let is_pour = Board::is_pour(fields);
            is_pour.then(|| Settings::read(Some(polygon), i32::from(layer), fields))
        });
        Ok(settings.collect())
    }

    /// Fills polygons with copper. Returns that of some, to select it.
    fn pour(
        &self,
        board: &mut Board,
        polygons: &BTreeSet<usize>,
        select: &BTreeSet<usize>,
    ) -> Outcomes<Vec<Id>> {
        if polygons.is_empty() {
            return Ok(Vec::new());
        }
        let rules = board.rules()?;
        if !rules.iter().any(|r| r.enabled && r.kind == "Clearance") {
            return Err(Fault::NoClearance);
        }
        let mut settings = self.settings(board)?;
        settings.retain(|s| s.polygon.is_some_and(|p| polygons.contains(&p)));
        let pours = self.page.pour(&settings);
        let pours: Vec<_> = settings.into_iter().zip(pours).collect();
        board.replace_pours(&pours, select)
    }
}

/// Makes the tracks and the via of a route.
fn routed(
    board: &mut Board,
    route: &crate::Route,
    request: &crate::Request,
) -> Outcomes<Vec<Thing>> {
    let net = match &request.net {
        Some(name) => board.net_named(name)?,
        None => None,
    };
    let item = |kind, points: Vec<[f64; 2]>, fields: &[(&str, Value)]| NewItem {
        kind,
        points,
        motions: Vec::new(),
        fields: fields
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect(),
    };
    let mut things = Vec::new();
    for side in route.points.windows(2) {
        let fields = [
            ("Layer", Value::Choice(request.layer)),
            ("Width", Value::Length(request.width)),
        ];
        things.push(build(&item(ItemKind::Track, side.to_vec(), &fields))?);
    }
    if let (Some(size), true, Some(end)) = (request.via, route.via, route.points.last()) {
        let fields = [
            ("Diameter", Value::Length(size.diameter)),
            ("HoleSize", Value::Length(size.hole)),
        ];
        things.push(build(&item(ItemKind::Via, vec![*end], &fields))?);
    }
    for thing in &mut things {
        thing.set_links(net, None, None);
    }
    Ok(things)
}

/// Makes the objects of a new item, on the net that one of its fields names.
fn place(board: &mut Board, item: &NewItem) -> Outcomes<Vec<Thing>> {
    let (nets, fields) = item
        .fields
        .iter()
        .cloned()
        .partition(|(key, _)| key == "Net");
    let nets: Vec<(String, crate::Value)> = nets;
    let item = NewItem {
        fields,
        ..item.clone()
    };
    let mut thing = build(&item)?;
    let net = match nets.first() {
        Some((_, crate::Value::Choice(net))) => usize::try_from(*net).ok(),
        Some((_, crate::Value::Text(name))) => board.net_named(name)?,
        _ => None,
    };
    if item.kind != ItemKind::PcbText {
        thing.set_links(net, None, None);
    }
    Ok(vec![thing])
}

impl Editable for BoardFile {
    fn kind(&self) -> Kind {
        Kind::Board
    }

    fn shown(&self) -> Shown {
        Shown {
            texts: true,
            hidden_pins: false,
            ..Shown::default()
        }
    }

    fn show(&mut self, _: &Package, _: Shown) -> Result<()> {
        Ok(())
    }

    fn refresh(&mut self, package: &Package, touched: &[String]) -> Result<()> {
        let drawn = self.drawn.lock().unwrap_or_else(PoisonError::into_inner);
        let drawn = { drawn }.take();
        if touched.is_empty() {
            return Ok(());
        }
        let streams = &package.contents().streams;
        // What was drawn during the change is mostly how the board is now, or close to it.
        let (kept, stale) = match &drawn {
            Some(drawn) => {
                let is_other = |path: &&String| {
                    let then = drawn.changed.get(*path);
                    then.is_none() || streams.get(*path) != then
                };
                let paths = drawn.changed.keys().chain(touched);
                let stale: BTreeSet<_> = paths.filter(is_other).map(String::as_str).collect();
                (&drawn.kept, stale)
            }
            None => (&self.kept, touched.iter().map(String::as_str).collect()),
        };
        let (page, kept) = match drawn.as_ref().filter(|_| stale.is_empty()) {
            Some(drawn) => (Arc::clone(&drawn.page), drawn.kept.clone()),
            None => self.read_from(Source::of(streams), kept.as_deref(), &stale)?,
        };
        crate::let_go((
            drawn,
            std::mem::replace(&mut self.page, page),
            std::mem::replace(&mut self.kept, kept),
        ));
        Ok(())
    }

    fn varied(&self, package: &Package, variant: Option<&str>) -> Result<Option<Vec<Arc<Page>>>> {
        if self.context.variant.as_deref() == variant {
            return Ok(None);
        }
        let context = self.context.with_variant(variant);
        let source = Source::of(&package.contents().streams);
        let read = board::page::read(&context, &self.folder, source, None, true)?;
        Ok(Some(vec![Arc::new(read.page)]))
    }

    fn set_context(&mut self, package: &Package, context: crate::special::Context) -> Result<()> {
        if self.context == context {
            return Ok(());
        }
        self.context = context;
        if let Some(folder) = self
            .context
            .document_path
            .as_deref()
            .and_then(Path::parent)
            .filter(|p| !p.as_os_str().is_empty())
        {
            self.folder = folder.to_owned();
        }
        let drawn = self.drawn.lock().unwrap_or_else(PoisonError::into_inner);
        let dropped = { drawn }.take();
        let streams = &package.contents().streams;
        let stale = BTreeSet::new();
        let (page, kept) = self.read_from(Source::of(streams), self.kept.as_deref(), &stale)?;
        crate::let_go((
            dropped,
            std::mem::replace(&mut self.page, page),
            std::mem::replace(&mut self.kept, kept),
        ));
        Ok(())
    }

    fn pages(&self) -> Vec<Arc<Page>> {
        vec![Arc::clone(&self.page)]
    }

    fn place(&self, page: usize) -> Option<Place> {
        (page == 0).then(|| (String::new(), 1))
    }

    fn outcome(&self, _: &Place, records: &[usize]) -> Outcome {
        Outcome {
            page: 0,
            objects: numbers_of(&self.page, records),
        }
    }

    /// Copies components, and objects that belong to none.
    fn copy(&self, package: &Package, _: usize, objects: &[u32]) -> Outcomes<Clipboard> {
        let mut board = Board::new(package);
        let (mut things, mut components) = (Vec::new(), Vec::new());
        let mut polygons = Vec::new();
        for id in board.grouped(&self.ids(objects))? {
            match id {
                Id(COMPONENT, at) => components.push(board.copy_component(at)?),
                Id(POLYGON, at) if Board::is_pour(&board.fields(POLYGONS, at)?) => {
                    polygons.push(board.copy_polygon(at)?);
                }
                Id(kind, _) if kind > COMPONENT => {}
                _ if board.thing(id)?.component().is_none() => things.push(board.copy_thing(id)?),
                _ => {}
            }
        }
        if things.is_empty() && components.is_empty() && polygons.is_empty() {
            return Err(Fault::NothingCopied);
        }
        Ok(Clipboard {
            things,
            components,
            polygons,
            ..Clipboard::default()
        })
    }

    fn copy_component(&self, _: &Package, _: usize) -> Outcomes<Clipboard> {
        Err(Fault::NothingCopied)
    }

    fn library_parts(&self, package: &Package) -> Outcomes<Vec<Clipboard>> {
        Board::new(package).footprints()
    }

    fn handles(&self, package: &Package, _: usize, object: u32) -> Vec<[f64; 2]> {
        let mut board = Board::new(package);
        let own = self.ids(&[object]);
        if let Ok(Some(polygon)) = self.polygon_among(&mut board, &own) {
            let contour = board.contour(polygon).ok();
            return contour.map(|c| c.handles()).unwrap_or_default();
        }
        if let [Id(ROOM, rule)] = own[..] {
            let contour = board.room_contour(rule).ok();
            return contour.map(|c| c.handles()).unwrap_or_default();
        }
        if let [Id(DIMENSION, at)] = own[..] {
            return board.dimension_handles(at).unwrap_or_default();
        }
        let id = own.into_iter().find(|i| i.0 < COMPONENT);
        let free = |thing: &Thing| thing.component().is_none() && thing.polygon().is_none();
        let thing = id.and_then(|id| board.thing(id).ok()).filter(free);
        let handles = thing.map(|t| Shape::handles(&t.shape));
        in_mils(handles.unwrap_or_default())
    }

    fn rules(&self, package: &Package) -> Outcomes<Vec<crate::DesignRule>> {
        Board::new(package).rules()
    }

    fn classes(&self, package: &Package) -> Outcomes<Vec<crate::ObjectClass>> {
        Board::new(package).classes()
    }

    fn teardrop_options(&self, package: &Package) -> Outcomes<crate::TeardropOptions> {
        Board::new(package).teardrop_options()
    }

    fn stack(&self, package: &Package) -> Outcomes<Vec<crate::StackLayer>> {
        Board::new(package).stack()
    }

    fn border(&self, package: &Package, change: Option<&BorderChange>) -> Outcomes<Contour> {
        let mut border = Board::new(package).border()?;
        if let Some(change) = change {
            change_border(&mut border, change)?;
        }
        Ok(border)
    }

    fn regions(&self, package: &Package) -> Outcomes<Vec<crate::BoardRegion>> {
        Board::new(package).regions()
    }

    fn apply(
        &self,
        transaction: &mut Transaction,
        _: usize,
        edit: &Edit,
        clipboard: &Clipboard,
    ) -> Outcomes<(Place, Vec<usize>)> {
        let mut board = Board::new(transaction.package);
        let before = board.plane_state()?;
        let edges = board.edge_state()?;
        let mut select = self.change(&mut board, edit, clipboard, None)?;
        // What belongs to something on the board moved with it, and is as right as before.
        let is_whole = matches!(edit, Edit::MoveBoard { .. });
        let has_planes_to_change = !is_whole && before != board.plane_state()?;
        let had_drops = !self.page.teardrops_on(None).is_empty();
        let crowded = match edit {
            Edit::Teardrops { options } if !options.remove => self.page.teardrops(options).polygons,
            _ => BTreeSet::new(),
        };
        let is_drops = is_whole || matches!(edit, Edit::Teardrops { .. });
        if has_planes_to_change || had_drops && !is_drops || !crowded.is_empty() {
            // What belongs to planes and teardrops is worked out from the board after the change.
            let now = self.after(&board)?;
            let page = Arc::clone(&now.page);
            let mut drop = |gone: &[Id]| {
                let place = |id: Id| {
                    let before = gone.iter().filter(|g| g.0 == id.0 && g.1 < id.1);
                    Id(id.0, id.1 - before.count())
                };
                select.retain(|id| !gone.contains(id));
                select.iter_mut().for_each(|id| *id = place(*id));
            };
            // Regions first: their numbers are those of the page, and planes have none.
            if had_drops && !is_drops {
                let stale = now.ids(&page.stale_teardrops(&self.page));
                board.remove(&stale)?;
                drop(&stale);
            }
            if has_planes_to_change {
                let now = board.edge_state()?;
                let has_other_edges = !edges.has_edges_of(&now);
                drop(&board.sync_planes(&page.planes(), has_other_edges)?);
            }
            now.pour(&mut board, &crowded, &BTreeSet::new())?;
        }
        // These pour what they are about themselves.
        let is_pouring = matches!(edit, Edit::Repour { .. } | Edit::Polygons { .. });
        if clipboard.repours && !is_pouring && !is_whole {
            self.repour_near(&mut board, &mut select)?;
        }
        for (path, bytes) in board.changed() {
            transaction.put(&path, Some(bytes));
        }
        let select = select.iter().map(|i| i.number() as usize).collect();
        Ok(((String::new(), 1), select))
    }

    fn preview(
        &self,
        package: &Package,
        _: usize,
        edit: &Edit,
        clipboard: &Clipboard,
    ) -> Result<Preview> {
        let mut board = Board::new(package);
        let mut hidden = Vec::new();
        let select = self.change(&mut board, edit, clipboard, Some(&mut hidden))?;
        // Only what changed is read again, which is quick on any board.
        let excerpt = board.excerpt(&select)?;
        let source = Source::of(&excerpt);
        let page = board::page::read(&self.context, &self.folder, source, None, false)?.page;
        let is_drawn = |o: &crate::Object| {
            let id = o.record.map(|r| Id::of(r as usize));
            id.is_some_and(|id| id.0 < COMPONENT || select.contains(&id))
        };
        let drawn = page.objects.iter().enumerate().filter(|(_, o)| is_drawn(o));
        let drawn: Vec<_> = drawn.map(|(i, _)| i as u32).collect();
        let sections = match select[..] {
            [Id(kind, _)] if kind != COMPONENT => page.properties_of(&drawn),
            _ => Vec::new(),
        };
        let mut scene = page.scene;
        for layer in &mut scene.layers {
            layer.shapes.retain(|s| {
                let object = page.objects.get(s.object as usize);
                let id = object.and_then(|o| o.record).map(|r| Id::of(r as usize));
                // All polygons are there, because copper refers to them by position.
                let is_group = |id: Id| matches!(id.0, POLYGON | ROOM | ARRAY | DIMENSION);
                object.is_some() && id.is_none_or(|id| !is_group(id) || select.contains(&id))
            });
        }
        let boundary = match edit {
            Edit::Route { request } if request.boundaries => {
                Some((request.net.as_deref().unwrap_or(""), request.layer))
            }
            Edit::RoutePair { request } if request.boundaries => {
                Some((request.net.as_str(), request.layer))
            }
            _ => None,
        };
        if let Some((net, layer)) = boundary {
            let clearance = self.page.route_clearance(net, layer) as f32;
            if clearance > 0.0 {
                let color: scene::Color = [255, 220, 60, 72];
                let mut halos = Vec::new();
                for drawn_layer in &scene.layers {
                    for shape in &drawn_layer.shapes {
                        if let Some((from, to, width)) = shape.as_line() {
                            halos.push(scene::Shape::line(
                                from,
                                to,
                                width + 2.0 * clearance,
                                color,
                                scene::NO_OBJECT,
                            ));
                        } else if shape.hole_radius() > 0.0 {
                            let [left, bottom, right, top] = shape.bounds();
                            let center = [(left + right) / 2.0, (bottom + top) / 2.0];
                            let diameter = (right - left).max(top - bottom);
                            halos.push(scene::Shape::disc(
                                center,
                                diameter + 2.0 * clearance,
                                color,
                                scene::NO_OBJECT,
                            ));
                        }
                    }
                }
                if !halos.is_empty() {
                    scene.layers.insert(
                        0,
                        scene::Layer {
                            id: layer,
                            shapes: halos,
                        },
                    );
                }
            }
        }
        Ok(Preview {
            scene,
            sections,
            hidden,
        })
    }

    /// The parts of a component, or the pour of a polygon, that go along when one is dragged.
    fn followers(&self, package: &Package, objects: &[u32]) -> Vec<u32> {
        let mut board = Board::new(package);
        let ids = board.grouped(&self.ids(objects));
        let all = ids.and_then(|ids| board.spread(&ids)).unwrap_or_default();
        self.objects(&all)
    }
}
