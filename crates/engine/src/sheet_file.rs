//! `.SchDoc` files.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use altium_io::Package;

use crate::align::{self, Arrangement, Unit};
use crate::edit::{Clipboard, Edit, Fault, Outcome, Preview, Transaction};
use crate::library::{Editable, Outcomes, Place, numbers_of, objects_of, only};
use crate::sheet::{self, Sheet, Ties};
use crate::special::Context;
use crate::symbol::{Item, ItemKind, Motion, raw};
use crate::{Kind, Page, Result, SheetDisplay, Shown, schematic};

struct DragCache {
    objects: Vec<u32>,
    records: Vec<usize>,
    ties: Ties,
    tied_wires: Vec<usize>,
    /// Pre-filtered scene of the dragged object(s) at offset (0, 0), translated in-place on pure moves.
    moving_scene: scene::Scene,
    /// Tiny sheet with only the header and the tied wires, so wire-only rendering takes <1 ms.
    wire_excerpt: Sheet,
    wire_slots: HashMap<usize, usize>,
}

fn filter_scene(page: &Page, objects: &[u32]) -> scene::Scene {
    let mut members = page.members_of(objects);
    members.sort_unstable();
    let wanted = |object: u32| members.binary_search(&object).is_ok();
    let mut scene = page.scene.clone();
    for layer in &mut scene.layers {
        layer.shapes.retain(|s| wanted(s.object));
    }
    scene.pictures.retain(|p| wanted(p.object));
    scene.words.clear();
    scene
}

fn pure_move(motions: &[Motion]) -> Option<[f64; 2]> {
    let mut total = [0.0, 0.0];
    for motion in motions {
        let Motion::Move { by } = *motion else {
            return None;
        };
        total[0] += by[0];
        total[1] += by[1];
    }
    Some(total)
}

pub(crate) struct SheetFile {
    /// File and project context for resolving special strings.
    context: Context,
    page: Arc<Page>,
    /// Cached parsed sheet for fast live drag previews without re-parsing the OLE stream.
    cached: OnceLock<Sheet>,
    /// Cached wire attachments for the currently dragged records.
    drag: Mutex<Option<DragCache>>,
}

impl SheetFile {
    pub fn read(path: &Path, package: &Package) -> Result<Self> {
        let context = Context::for_path(path);
        Ok(Self {
            page: Arc::new(page(&context, package)?),
            context,
            cached: OnceLock::new(),
            drag: Mutex::new(None),
        })
    }

    fn records(&self, sheet: &Sheet, objects: &[u32]) -> Vec<usize> {
        let records = objects.iter().filter_map(|&o| self.page.object(o)?.record);
        let records = records.map(|r| sheet.place_of(r));
        let mut records: Vec<_> = records.filter(|&r| r > 0).collect();
        records.sort_unstable();
        records.dedup();
        records
    }

    /// Makes a change. Gives the records to select as the page numbers them.
    fn changed(
        &self,
        package: &Package,
        edit: &Edit,
        clipboard: &Clipboard,
    ) -> Outcomes<(Sheet, Vec<usize>)> {
        let mut sheet = Sheet::load(package)?;
        let dots = sheet.automatic_junctions();
        let records = match edit {
            // Which one comes first matters here.
            Edit::Restack { objects, .. } => {
                let one = |o: &u32| self.records(&sheet, &[*o]);
                objects.iter().flat_map(one).collect()
            }
            _ => self.records(&sheet, objects_of(edit)),
        };
        let select = match edit {
            Edit::Arrange { how, .. } => {
                self.arrange(&mut sheet, &records, how)?;
                records
            }
            Edit::Transform { keep: true, .. } => {
                let before = sheet::Before::of(&sheet, &records, &dots);
                let select = change(&mut sheet, edit, records, clipboard)?;
                if before.is_some_and(|before| !before.is_kept(&sheet)) {
                    return Err(Fault::OtherNet);
                }
                select
            }
            _ => change(&mut sheet, edit, records, clipboard)?,
        };
        // Before the dots, because harnesses come after them.
        let select = select.into_iter().map(|r| sheet.on_page(r)).collect();
        sheet.update_junctions(&dots);
        Ok((sheet, select))
    }

    /// Lines up parts and other objects. As in Altium, wires don't follow.
    fn arrange(&self, sheet: &mut Sheet, records: &[usize], how: &Arrangement) -> Outcomes<()> {
        let roots = |records: &[usize]| -> Vec<usize> {
            let roots = sheet.roots(records).into_iter();
            roots.filter(|&r| !sheet.follows_wires(r)).collect()
        };
        let units = roots(records);
        let reference = match how.reference {
            Some(object) => {
                let whole = roots(&self.records(sheet, &[object]));
                let unit = units.iter().position(|r| whole.contains(r));
                Some(unit.ok_or(Fault::Missing)?)
            }
            None => None,
        };
        let mut unit_of = HashMap::new();
        for (unit, &root) in units.iter().enumerate() {
            let parts = sheet
                .group(root)
                .filter(|&r| r == root || !sheet.is_text(r));
            unit_of.extend(parts.map(|part| (part, unit)));
        }
        let drawn = align::drawn(&self.page, units.len(), |object| {
            let record = self.page.object(object)?.record?;
            unit_of.get(&sheet.place_of(record)).copied()
        });
        // What parts are made of, without the width of their lines, which would take them off the
        // grid.
        let mut zones = vec![None; units.len()];
        for zone in &self.page.zones {
            let record = self.page.object(zone.object).and_then(|o| o.record);
            if let Some(&unit) = record.and_then(|r| unit_of.get(&sheet.place_of(r))) {
                zones[unit] = Some(self.page.in_mils(zone.bounds));
            }
        }
        let things = units.iter().zip(zones.into_iter().zip(drawn));
        let things = things.map(|(&root, (zone, drawn))| {
            let unit = sheet.items[root].unit();
            Unit {
                bounds: unit.bounds.or(zone).or(drawn),
                ..unit
            }
        });
        let things: Vec<_> = things.collect();
        let moves = align::arrange(&self.page, &things, how, reference);
        for (&root, by) in units.iter().zip(moves) {
            if by != [0.0; 2] {
                sheet.transform(&[root], &[Motion::Move { by }], false);
            }
        }
        Ok(())
    }
}

fn page(context: &Context, package: &Package) -> Result<Page> {
    let streams = package.contents().streams.iter();
    let streams = streams.map(|(k, v)| (k.trim_start_matches('/').to_owned(), v.clone()));
    let document = altium::sch::Document::from_streams(streams.collect())?;
    Ok(schematic::Sheet::page(context, document))
}

/// Makes a change and returns the records to select.
fn change(
    sheet: &mut Sheet,
    edit: &Edit,
    records: Vec<usize>,
    clipboard: &Clipboard,
) -> Outcomes<Vec<usize>> {
    let place = |sheet: &mut Sheet, groups: Vec<sheet::Group>, motions: &[Motion]| {
        let added = sheet.add(groups);
        sheet.transform(&added, motions, false);
        added
    };
    Ok(match edit {
        Edit::Set {
            record, key, value, ..
        } => {
            let changed = record.map_or_else(|| records.clone(), |r| vec![sheet.place_of(r)]);
            for record in changed {
                sheet.set_field(record, key, value)?;
            }
            records
        }
        Edit::ReplaceText { how, records } => {
            sheet.replace(how, records)?;
            Vec::new()
        }
        Edit::PlaceSheetSymbol {
            file,
            name,
            ports,
            motions,
        } => {
            let group = sheet::hierarchy::symbol(file, name, ports)?;
            place(sheet, vec![group], motions)
        }
        Edit::PartValues { values } => {
            sheet.set_part_values(values)?;
            Vec::new()
        }
        Edit::BreakWire { at, .. } => {
            let record = *records.first().ok_or(Fault::NoWire)?;
            sheet.break_wire(record, (raw(at[0]), raw(at[1])))?
        }
        // The picture itself is in another stream: see `apply`.
        Edit::PlacePicture { .. } => Vec::new(),
        Edit::AddPorts { ports } => sheet.add(sheet::hierarchy::ports(ports)?),
        Edit::Annotate { designators } => {
            for (record, text) in designators {
                let value = crate::Value::Text(text.clone());
                sheet.set_field(*record as usize, "Text", &value)?;
            }
            Vec::new()
        }
        Edit::Transform { motions, keep, .. } => {
            sheet.transform(&records, motions, *keep);
            records
        }
        Edit::Reshape { handle, to, .. } => {
            for &record in &records {
                sheet.items[record].reshape(*handle, (raw(to[0]), raw(to[1])))?;
            }
            records
        }
        Edit::Restack { front, .. } => {
            let record = *records.first().ok_or(Fault::Missing)?;
            vec![sheet.restack(record, *front, records.get(1).copied())?]
        }
        Edit::Delete { .. } => {
            sheet.remove(&records)?;
            Vec::new()
        }
        Edit::Place { item }
            if matches!(item.kind, ItemKind::SheetEntry | ItemKind::HarnessEntry) =>
        {
            vec![sheet.add_entry(item)?]
        }
        Edit::Place { item } if item.kind == ItemKind::Wire => {
            let points: Vec<_> = item
                .points
                .iter()
                .map(|[x, y]| (raw(*x), raw(*y)))
                .collect();
            let pieces = sheet::useful_wires(sheet, &points);
            if pieces.is_empty() {
                Vec::new()
            } else {
                let mils = |v: i32| f64::from(v) / 10_000.0;
                let mut groups = Vec::with_capacity(pieces.len());
                for piece in pieces {
                    let trimmed = crate::symbol::NewItem {
                        kind: ItemKind::Wire,
                        points: piece.iter().map(|p| [mils(p.0), mils(p.1)]).collect(),
                        motions: item.motions.clone(),
                        fields: item.fields.clone(),
                    };
                    groups.push(sheet::build(&trimmed)?);
                }
                sheet.add(groups)
            }
        }
        Edit::Place { item } | Edit::PlaceAsDrawn { item } => sheet.add(vec![sheet::build(item)?]),
        Edit::PlacePart {
            part,
            motions,
            fields,
        } => {
            let from = clipboard.part.as_ref().ok_or(Fault::NothingCopied)?;
            let part = fields
                .iter()
                .rev()
                .find_map(|(k, v)| match (k.as_str(), v) {
                    ("CurrentPartId", crate::edit::FieldValue::Choice(n)) => Some(*n),
                    _ => None,
                })
                .unwrap_or(*part);
            let mut group = sheet::from_library(sheet, from, part)?;
            sheet::apply_part_fields(&mut group, fields)?;
            place(sheet, vec![group], motions)
        }
        Edit::Paste {
            motions,
            reset_designators,
        } => {
            if clipboard.groups.is_empty() {
                return Err(Fault::NothingCopied);
            }
            let mut groups = clipboard.groups.clone();
            if *reset_designators {
                for item in groups.iter_mut().flatten() {
                    if item.kind() == sheet::kind::DESIGNATOR
                        && let Some(old) = item.params().and_then(|p| p.get("Text"))
                    {
                        let prefix = old.trim_end_matches(|c: char| c.is_ascii_digit());
                        if !prefix.is_empty() && prefix.len() < old.len() {
                            let reset = format!("{prefix}?");
                            item.change(|p| crate::symbol::fields::set(p, "Text", &reset));
                        }
                    }
                }
            }
            place(sheet, groups, motions)
        }
        Edit::UpdateParts { parts } => {
            parts.iter().try_for_each(|part| sheet.update_part(part))?;
            Vec::new()
        }
        Edit::SmartPaste { how, motions } => {
            sheet::smart::paste(sheet, &clipboard.groups, how, motions)?
        }
        Edit::AddParameter { name, value, .. } => {
            for &record in records.iter().rev() {
                let item = &sheet.items[record];
                if item.kind() == sheet::kind::PARAMETER_SET {
                    let set = item.params().ok_or(Fault::Unreadable)?;
                    sheet.add_child(record, sheet::set_parameter(&set, name, value));
                    continue;
                }
                if item.kind() == sheet::kind::SHEET_SYMBOL {
                    sheet.add_child(record, crate::symbol::parameter(name, value));
                    continue;
                }
                let owner = sheet.component(record).ok_or(Fault::Missing)?;
                sheet.add_child(owner, crate::symbol::parameter(name, value));
            }
            records
        }
        Edit::RemoveRecord { record } => {
            sheet.remove(&[sheet.place_of(*record)])?;
            Vec::new()
        }
        _ => return Err(Fault::ReadOnly),
    })
}

impl Editable for SheetFile {
    fn kind(&self) -> Kind {
        Kind::Schematic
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
        if !touched.is_empty() {
            self.page = Arc::new(page(&self.context, package)?);
            self.cached = OnceLock::new();
            *self.drag.lock().unwrap_or_else(PoisonError::into_inner) = None;
        }
        Ok(())
    }

    fn set_context(&mut self, package: &Package, mut context: Context) -> Result<()> {
        context.display = self.context.display;
        if self.context != context {
            self.context = context;
            self.page = Arc::new(page(&self.context, package)?);
            *self.drag.lock().unwrap_or_else(PoisonError::into_inner) = None;
        }
        Ok(())
    }

    fn varied(&self, package: &Package, variant: Option<&str>) -> Result<Option<Vec<Arc<Page>>>> {
        if self.context.variant.as_deref() == variant {
            return Ok(None);
        }
        let context = self.context.with_variant(variant);
        Ok(Some(vec![Arc::new(page(&context, package)?)]))
    }

    fn set_display(&mut self, package: &Package, display: SheetDisplay) -> Result<()> {
        if self.context.display != display {
            self.context.display = display;
            self.page = Arc::new(page(&self.context, package)?);
            *self.drag.lock().unwrap_or_else(PoisonError::into_inner) = None;
        }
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

    fn copy(&self, package: &Package, _: usize, objects: &[u32]) -> Outcomes<Clipboard> {
        let sheet = Sheet::load(package)?;
        Ok(Clipboard {
            groups: sheet.copy(&self.records(&sheet, objects)),
            ..Clipboard::default()
        })
    }

    fn copy_component(&self, _: &Package, _: usize) -> Outcomes<Clipboard> {
        Err(Fault::NothingCopied)
    }

    fn part_rows(&self, package: &Package) -> Outcomes<Vec<crate::PartRow>> {
        Ok(Sheet::load(package)?.part_rows())
    }

    fn sheet_ports(&self, package: &Package) -> Outcomes<Vec<crate::SheetPort>> {
        Ok(Sheet::load(package)?.ports())
    }

    fn sheet_symbol(&self, package: &Package, object: u32) -> Outcomes<crate::SheetSymbol> {
        let sheet = Sheet::load(package)?;
        let record = self.page.object(object).and_then(|o| o.record);
        let record = record.ok_or(Fault::NoSymbol)?;
        sheet
            .sheet_symbol(sheet.place_of(record))
            .ok_or(Fault::NoSymbol)
    }

    fn replaceable(
        &self,
        package: &Package,
        how: &crate::Replacement,
    ) -> Outcomes<Vec<crate::Replaced>> {
        Ok(Sheet::load(package)?.replaceable(how))
    }

    fn library_parts(&self, package: &Package) -> Outcomes<Vec<Clipboard>> {
        Sheet::load(package)?.symbols()
    }

    fn handles(&self, package: &Package, _: usize, object: u32) -> Vec<[f64; 2]> {
        let Ok(sheet) = Sheet::load(package) else {
            return Vec::new();
        };
        let Some(&record) = self.records(&sheet, &[object]).first() else {
            return Vec::new();
        };
        // The drawings of a part can't be reshaped on a sheet.
        if sheet.component(record).is_some() {
            return Vec::new();
        }
        let handles = sheet.items.get(record).map(Item::handles);
        crate::handles::in_mils(handles.unwrap_or_default())
    }

    fn followers(&self, package: &Package, objects: &[u32]) -> Vec<u32> {
        let wires = Sheet::load(package).map(|s| s.tied_wires(&self.records(&s, objects)));
        numbers_of(&self.page, &wires.unwrap_or_default())
    }

    fn apply(
        &self,
        transaction: &mut Transaction,
        _: usize,
        edit: &Edit,
        clipboard: &Clipboard,
    ) -> Outcomes<(Place, Vec<usize>)> {
        let before = match edit {
            Edit::Delete { .. } => Sheet::load(transaction.package)?.picture_names(),
            _ => BTreeSet::new(),
        };
        let (mut sheet, mut select) = self.changed(transaction.package, edit, clipboard)?;
        let crossings = sheet::Crossings::of(&sheet);
        if !crossings.is_empty() {
            // Files may have such labels. Only new ones are refused.
            let before = sheet::Crossings::of(&Sheet::load(transaction.package)?);
            if let Some(name) = crossings.new_since(&before) {
                return Err(Fault::LabelOnCrossing(name.to_owned()));
            }
        }
        let storage = sheet::pictures::STORAGE;
        if let Edit::PlacePicture { corners } = edit {
            let picture = clipboard.picture.as_ref().ok_or(Fault::NothingCopied)?;
            let (stream, name) = sheet::pictures::with(transaction.stream(storage), picture)?;
            transaction.put(storage, Some(stream));
            select = sheet.add(vec![sheet::pictures::placed(&name, *corners)]);
        }
        // A picture that nothing shows any more isn't kept in the file.
        let after = sheet.picture_names();
        let gone: BTreeSet<_> = before.difference(&after).cloned().collect();
        let stream = transaction.stream(storage);
        if let Some(left) = stream.and_then(|s| sheet::pictures::without(s, &gone)) {
            transaction.put(storage, Some(left));
        }
        transaction.put(sheet::STREAM, Some(sheet.to_bytes()));
        if let Some(harnesses) = sheet.harnesses_to_bytes() {
            transaction.put(sheet::HARNESSES, Some(harnesses));
        }
        Ok(((String::new(), 1), select))
    }

    fn preview(
        &self,
        package: &Package,
        _: usize,
        edit: &Edit,
        clipboard: &Clipboard,
    ) -> Result<Preview> {
        let (sheet, select) = if let Edit::Transform {
            objects,
            motions,
            keep: true,
            ..
        } = edit
        {
            let base = if let Some(sheet) = self.cached.get() {
                sheet
            } else {
                let loaded = Sheet::load(package)?;
                let _ = self.cached.set(loaded);
                self.cached.get().unwrap()
            };
            let records = self.records(base, objects);
            let mut slot = self.drag.lock().unwrap_or_else(PoisonError::into_inner);
            let same = slot
                .as_ref()
                .is_some_and(|c| c.objects == *objects && c.records == records);
            if !same {
                let ties = base.ties_for(&records);
                let tied_wires = ties.records();
                let (wire_excerpt, wire_slots) = base.wire_excerpt(&tied_wires);
                // Wires that change their shape are drawn with the others.
                let changing = numbers_of(&self.page, &tied_wires);
                let mut rigid = objects.clone();
                rigid.retain(|o| !changing.contains(o));
                let moving_scene = filter_scene(&self.page, &rigid);
                *slot = Some(DragCache {
                    objects: objects.clone(),
                    records: records.clone(),
                    ties,
                    tied_wires,
                    moving_scene,
                    wire_excerpt,
                    wire_slots,
                });
            }
            let cache = slot.as_ref().unwrap();
            // Fast path for pure translations: translate the cached symbol shapes in memory and
            // render only the tiny excerpt of attached wires.
            let followed =
                pure_move(motions).map(|by| (by, Sheet::follow_paths(cache.ties.clone(), motions)));
            // Labels that are moved themselves but go elsewhere aren't translated with the rest. Those that come along
            // are among the wires.
            if let Some(([dx, dy], followed)) = followed.filter(|(_, followed)| {
                cache
                    .wire_excerpt
                    .has_marks(&cache.wire_slots, &followed.marks)
            }) {
                let mut wire_sheet = cache.wire_excerpt.clone();
                wire_sheet.apply_wire_paths(
                    &cache.wire_slots,
                    &followed.wires,
                    &followed.new_wires,
                );
                wire_sheet.move_marks(&cache.wire_slots, &followed.marks);
                let mut streams = BTreeMap::new();
                streams.insert(
                    sheet::STREAM.trim_start_matches('/').to_owned(),
                    wire_sheet.to_bytes(),
                );
                let wire_doc = altium::sch::Document::from_streams(streams)?;
                let wire_scene = schematic::Sheet::preview_scene(&self.context, wire_doc);
                let mut scene = cache.moving_scene.clone();
                scene.translate(dx as f32, dy as f32);
                scene.extend_from(wire_scene);
                return Ok(Preview {
                    scene,
                    sections: Vec::new(),
                    hidden: Vec::new(),
                });
            }
            let ties = cache.ties.clone();
            let tied_wires = cache.tied_wires.clone();
            drop(slot);
            let mut sheet = base.clone();
            let (before, at) = (sheet.own_count(), sheet.next_place());
            sheet.transform_with_ties(&records, motions, ties);
            let mut select: Vec<usize> = records.iter().map(|&r| sheet.on_page(r)).collect();
            select.extend(tied_wires.iter().map(|&r| sheet.on_page(r)));
            select.sort_unstable();
            select.dedup();
            let new = sheet.own_count() - before;
            select.extend((at..at + new).map(|r| sheet.on_page(r)));
            (sheet, select)
        } else {
            self.changed(package, edit, clipboard)?
        };
        let (excerpt, remapped) = sheet.excerpt(&select);
        let mut streams = BTreeMap::new();
        streams.insert(
            sheet::STREAM.trim_start_matches('/').to_owned(),
            excerpt.to_bytes(),
        );
        if let Some(harnesses) = excerpt.harnesses_to_bytes() {
            streams.insert(
                sheet::HARNESSES.trim_start_matches('/').to_owned(),
                harnesses,
            );
        }
        if excerpt.has_pictures()
            && let Some(storage) = package.contents().streams.get(sheet::pictures::STORAGE)
        {
            streams.insert(
                sheet::pictures::STORAGE.trim_start_matches('/').to_owned(),
                storage.clone(),
            );
        }
        let document = altium::sch::Document::from_streams(streams)?;
        let page = schematic::Sheet::page(&self.context, document);
        Ok(only(page, &remapped))
    }
}
