//! Changes to drawings.

use std::collections::BTreeMap;

use altium_io::Package;
use altium_io::xml::Element;

use super::canvas::{Filling, MIL, Placement, around};
use super::draw::{Drawer, Shared, kind_of, size_of};
use super::sections::{
    ACROSS, DASHES, DOWN, PAPERS, PLACES, SCALES, SIDES, TOLERANCES, TURNS, UNITS, VIEW_SETTINGS,
    layer_of, note_items,
};
use super::styles::{self, THICKNESSES, new_fill, new_letters, new_line};
use super::values::{
    At, choose, color, flag, leaf, number, point, rectangle, set, set_color, set_point, text,
    whole, written,
};
use super::{PAGES, element, import, needed, new, put};
use crate::align::{self, Unit};
use crate::edit::{Clipboard, Edit, Fault, FieldValue, Transaction};
use crate::library::Outcomes;
use crate::special::Scope;
use crate::{Motion, Page};

/// Objects that were copied, with the styles that they name.
#[derive(Debug, Clone, Default)]
pub struct CopiedDrawing {
    items: Vec<Element<'static>>,
    styles: BTreeMap<&'static str, Element<'static>>,
}

/// The list of styles that a number with some name is from.
fn styles_for(name: &str) -> Option<&'static str> {
    if name != "FontStyle" && !name.ends_with("StyleId") {
        return None;
    }
    let lists = [
        ("Font", "FontStyles"),
        ("Arrow", "ArrowStyles"),
        ("Fill", "FillStyles"),
        ("Hatching", "FillStyles"),
    ];
    let known = lists
        .iter()
        .find(|(part, _)| name.contains(part))
        .map(|(_, list)| *list);
    Some(known.unwrap_or("LineStyles"))
}

fn page_at<'a>(pages: &'a Element<'static>, page: usize) -> Outcomes<&'a Element<'static>> {
    pages.children().nth(page).ok_or(Fault::Missing)
}

pub fn copy(
    package: &Package,
    pages: &Element<'static>,
    page: usize,
    objects: &[u32],
) -> Outcomes<CopiedDrawing> {
    let items = page_at(pages, page)?
        .at("Items")
        .ok_or(Fault::NothingCopied)?;
    let chosen = items
        .children()
        .enumerate()
        .filter(|(i, _)| objects.contains(&(*i as u32)));
    let items: Vec<_> = chosen.map(|(_, item)| item.clone()).collect();
    if items.is_empty() {
        return Err(Fault::NothingCopied);
    }
    let lists = styles::SOURCES
        .iter()
        .filter_map(|name| Some((*name, element(package, name)?)));
    Ok(CopiedDrawing {
        items,
        styles: lists.collect(),
    })
}

/// A page that is being changed, with what goes along.
struct Work<'a, 'p> {
    transaction: &'a mut Transaction<'p>,
    shared: &'a Shared,
    pages: Element<'static>,
    page: usize,
}

impl Work<'_, '_> {
    fn own(&self) -> Outcomes<&Element<'static>> {
        page_at(&self.pages, self.page)
    }

    fn items(&mut self) -> Outcomes<&mut Element<'static>> {
        let page = self
            .pages
            .children_mut()
            .nth(self.page)
            .ok_or(Fault::Missing)?;
        if page.at("Items").is_none() {
            return Err(Fault::BadDrawing);
        }
        page.at_mut("Items").ok_or(Fault::BadDrawing)
    }

    fn item(&mut self, object: u32) -> Outcomes<&mut Element<'static>> {
        self.items()?
            .children_mut()
            .nth(object as usize)
            .ok_or(Fault::Missing)
    }

    /// The number of a style, which is added if there is none like it.
    fn style(&mut self, list: &str, style: Element<'static>) -> Outcomes<i64> {
        let mut all = needed(self.transaction.package, list)?;
        let count = all.children().count();
        let number = styles::number_of(&mut all, style);
        if all.children().count() != count {
            put(self.transaction, &all);
        }
        Ok(number)
    }

    /// A number that no object has, on any page.
    fn free_number(&self) -> i64 {
        let items = self
            .pages
            .children()
            .filter_map(|p| p.at("Items"))
            .flat_map(Element::children);
        items.filter_map(|i| whole(i, "Id")).max().unwrap_or(0) + 1
    }

    fn add(&mut self, mut items: Vec<Element<'static>>) -> Outcomes<Vec<usize>> {
        let first = self.free_number();
        let mut numbers = BTreeMap::new();
        for (item, number) in items.iter_mut().zip(first..) {
            numbers.insert(text(item, "Id"), number.to_string());
            set(item, "Id", &number.to_string());
        }
        // What points at something that came along points at the copy.
        for item in &mut items {
            renumber(item, &numbers);
        }
        let own = self.items()?;
        let start = own.children().count();
        let count = items.len();
        items.into_iter().for_each(|i| own.push(i));
        Ok((start..start + count).collect())
    }
}

fn renumber(element: &mut Element<'static>, numbers: &BTreeMap<String, String>) {
    for child in element.children_mut() {
        if child.local() == "SnapTargetItemId" {
            if let Some(number) = numbers.get(&child.text()) {
                child.set_text(number);
            }
        } else {
            renumber(child, numbers);
        }
    }
}

pub fn apply(
    transaction: &mut Transaction,
    drawn: &Page,
    shared: &Shared,
    page: usize,
    edit: &Edit,
    clipboard: &Clipboard,
) -> Outcomes<(usize, Vec<usize>)> {
    let pages = needed(transaction.package, PAGES)?;
    let mut work = Work {
        transaction,
        shared,
        pages,
        page,
    };
    let mut shown = page;
    let select = match edit {
        Edit::Set {
            objects,
            key,
            value,
            ..
        } if objects.is_empty() => {
            set_page(&mut work, key, value)?;
            Vec::new()
        }
        Edit::Set {
            objects,
            key,
            value,
            ..
        } => {
            for object in objects {
                set_field(&mut work, *object, key, value)?;
            }
            all(objects)
        }
        Edit::Transform {
            objects, motions, ..
        } => {
            transform(&mut work, drawn, objects, motions)?;
            all(objects)
        }
        Edit::Arrange { objects, how } => {
            let bounds = align::drawn(drawn, drawn.objects.len(), |o| Some(o as usize));
            let unit = |o: &u32| {
                let bounds = bounds.get(*o as usize).copied().flatten();
                Unit {
                    bounds,
                    anchor: bounds.map(|[l, b, ..]| [l, b]),
                    locked: false,
                }
            };
            let units: Vec<Unit> = objects.iter().map(unit).collect();
            let reference = how
                .reference
                .and_then(|r| objects.iter().position(|o| *o == r));
            let moves = align::arrange(drawn, &units, how, reference);
            for (object, by) in objects.iter().zip(moves) {
                transform(&mut work, drawn, &[*object], &[Motion::Move { by }])?;
            }
            all(objects)
        }
        Edit::Reshape { object, handle, to } => {
            let to = to.map(|v| v / MIL);
            let page = work.own()?.clone();
            reshape(shared, &page, work.item(*object)?, *handle, to)?;
            all(&[*object])
        }
        Edit::Delete { objects } => {
            let mut i = 0;
            work.items()?.remove(|_| {
                i += 1;
                objects.contains(&(i - 1))
            });
            Vec::new()
        }
        Edit::Restack { objects, front } => restack(&mut work, objects, *front)?,
        Edit::Place { item } => {
            let points: Vec<At> = item.points.iter().map(|p| p.map(|v| v / MIL)).collect();
            let page = work.own()?.clone();
            let drawer = Drawer::new(shared, &page, Scope::default());
            let (mut made, styles) = new::item(item.kind, &points, &drawer)?;
            for (path, list, style) in styles {
                let number = work.style(list, style)?;
                set_all(&mut made, &path, &number.to_string());
            }
            let placed = work.add(vec![made])?;
            for (key, value) in &item.fields {
                set_field(&mut work, placed[0] as u32, key, value)?;
            }
            if !item.motions.is_empty() {
                transform(&mut work, drawn, &[placed[0] as u32], &item.motions)?;
            }
            placed
        }
        Edit::PlacePicture { corners } => {
            let picture = clipboard.picture.as_ref().ok_or(Fault::NothingCopied)?;
            let [a, b] = corners.map(|p| p.map(|v| v / MIL));
            let made = new::graphic([a, b], picture).ok_or(Fault::Unreadable)?;
            work.add(vec![made])?
        }
        Edit::Paste { motions, .. } => paste(&mut work, drawn, &clipboard.drawn, motions)?,
        Edit::AddSheet => {
            let page = new::sheet_like(work.own()?, &work.pages);
            insert(&mut work.pages, shown + 1, page);
            shown += 1;
            Vec::new()
        }
        Edit::RemoveSheet => {
            if work.pages.children().count() < 2 {
                return Err(Fault::LastSheet);
            }
            let mut i = 0;
            work.pages.remove(|_| {
                i += 1;
                i - 1 == shown
            });
            shown = shown.saturating_sub(1);
            Vec::new()
        }
        Edit::ImportBoard => {
            let facts = clipboard.facts.as_ref().ok_or(Fault::NothingCopied)?;
            import::update(work.transaction, facts)?;
            Vec::new()
        }
        _ => return Err(Fault::ReadOnly),
    };
    let pages = work.pages;
    put(transaction, &pages);
    Ok((shown, select))
}

fn all(objects: &[u32]) -> Vec<usize> {
    objects.iter().map(|o| *o as usize).collect()
}

fn insert(parent: &mut Element<'static>, at: usize, child: Element<'static>) {
    let mut children: Vec<_> = parent.children().cloned().collect();
    children.insert(at.min(children.len()), child);
    parent.remove(|_| true);
    children.into_iter().for_each(|c| parent.push(c));
}

fn restack(work: &mut Work, objects: &[u32], front: bool) -> Outcomes<Vec<usize>> {
    let &[object, ref beside @ ..] = objects else {
        return Err(Fault::Missing);
    };
    let object = object as usize;
    let items = work.items()?;
    let mut all: Vec<_> = items.children().cloned().collect();
    if object >= all.len() {
        return Err(Fault::Missing);
    }
    let moved = all.remove(object);
    let to = match beside.first().map(|b| *b as usize) {
        Some(other) => {
            let other = if other > object { other - 1 } else { other };
            if front { other + 1 } else { other }
        }
        None if front => all.len(),
        None => 0,
    };
    let to = to.min(all.len());
    all.insert(to, moved);
    items.remove(|_| true);
    all.into_iter().for_each(|c| items.push(c));
    Ok(vec![to])
}

fn paste(
    work: &mut Work,
    drawn: &Page,
    copied: &CopiedDrawing,
    motions: &[Motion],
) -> Outcomes<Vec<usize>> {
    if copied.items.is_empty() {
        return Err(Fault::NothingCopied);
    }
    let mut items = copied.items.clone();
    let mut known = BTreeMap::new();
    for item in &mut items {
        restyle(work, item, &copied.styles, &mut known)?;
    }
    // Callouts find the items of notes by their ids, which have to be new as well.
    let mut ids = BTreeMap::new();
    for item in items.iter_mut().filter(|i| kind_of(i) == "Note") {
        for element in item
            .at_mut("Elements")
            .into_iter()
            .flat_map(Element::children_mut)
        {
            let id = new::unique();
            ids.insert(text(element, "Id"), id.clone());
            set(element, "Id", &id);
        }
    }
    for item in items.iter_mut().filter(|i| kind_of(i) == "Callout") {
        for source in callout_sources(item) {
            let id = ids.get(&text(source, "NoteElementId"));
            if let Some(id) = id {
                set(source, "NoteElementId", id);
            }
        }
    }
    let placed = work.add(items)?;
    let objects: Vec<u32> = placed.iter().map(|p| *p as u32).collect();
    transform(work, drawn, &objects, motions)?;
    Ok(placed)
}

/// Gives an object from elsewhere the numbers that its styles have here.
fn restyle(
    work: &mut Work,
    element: &mut Element<'static>,
    from: &BTreeMap<&'static str, Element<'static>>,
    known: &mut BTreeMap<(&'static str, i64), i64>,
) -> Outcomes<()> {
    for child in element.children_mut() {
        let Some(list) = styles_for(child.local()) else {
            restyle(work, child, from, known)?;
            continue;
        };
        let Ok(own) = child.text().parse::<i64>() else {
            continue;
        };
        let style = from
            .get(list)
            .and_then(|l| l.children().find(|s| whole(s, "Id") == Some(own)));
        let Some(style) = style else { continue };
        let number = match known.get(&(list, own)) {
            Some(number) => *number,
            None => work.style(list, style.clone())?,
        };
        known.insert((list, own), number);
        if number != own {
            child.set_text(&number.to_string());
        }
    }
    Ok(())
}

/// Writes a text everywhere where an element with this name is inside.
fn set_all(element: &mut Element<'static>, name: &str, value: &str) {
    for child in element.children_mut() {
        if child.local() == name {
            child.set_text(value);
        } else {
            set_all(child, name, value);
        }
    }
}

// ---- Moving

/// Moves and turns a point of the paper.
fn moved(motions: &[Motion], at: At) -> At {
    motions.iter().fold(at, |[x, y], motion| match motion {
        Motion::Move { by } => [x + by[0] / MIL, y + by[1] / MIL],
        Motion::Turn { around, .. } | Motion::Rotate { around, .. } => {
            let [cx, cy] = around.map(|v| v / MIL);
            let turn = Placement::turned(motion.degrees());
            let [dx, dy] = turn.apply([x - cx, y - cy]);
            [cx + dx, cy + dy]
        }
        Motion::FlipX { around } => [2.0 * around[0] / MIL - x, y],
        Motion::FlipY { around } => [x, 2.0 * around[1] / MIL - y],
    })
}

fn minus(a: At, b: At) -> At {
    [a[0] - b[0], a[1] - b[1]]
}

fn plus(a: At, b: At) -> At {
    [a[0] + b[0], a[1] + b[1]]
}

fn shift(item: &mut Element<'static>, path: &str, by: At) {
    if let Some(at) = point(item, path) {
        set_point(item, path, plus(at, by));
    }
}

/// The view that an anchor is tied to.
fn view_of(item: &Element, anchor: &str) -> Option<i64> {
    whole(item, &format!("{anchor}/SnapTargetItemId")).filter(|id| *id > 0)
}

fn transform(work: &mut Work, drawn: &Page, objects: &[u32], motions: &[Motion]) -> Outcomes<()> {
    let quarters: f64 = motions.iter().map(|m| m.degrees() / 90.0).sum();
    if (quarters - quarters.round()).abs() > 1e-6 {
        return Err(Fault::Angle);
    }
    let quarters = (quarters.round() as i64).rem_euclid(4);
    let only_moves = motions.iter().all(|m| matches!(m, Motion::Move { .. }));
    let drawn = if only_moves {
        Vec::new()
    } else {
        align::drawn(drawn, drawn.objects.len(), |o| Some(o as usize))
    };
    let page = work.own()?.clone();
    let shared = work.shared;
    let drawer = Drawer::new(shared, &page, Scope::default());
    let chosen: Vec<i64> = objects
        .iter()
        .filter_map(|o| whole(page.at("Items")?.children().nth(*o as usize)?, "Id"))
        .collect();
    for &object in objects {
        let item = work.item(object)?;
        // How far its middle goes.
        let by = |middle: At| minus(moved(motions, middle), middle);
        let bounds = drawn
            .get(object as usize)
            .copied()
            .flatten()
            .map(|b| b.map(|v| v / MIL));
        let middle = bounds.map_or([0.0; 2], |[l, b, r, t]| {
            [f64::midpoint(l, r), f64::midpoint(b, t)]
        });
        match kind_of(item) {
            "Line" => {
                for end in ["StartPoint", "EndPoint"] {
                    if let Some(at) = point(item, end) {
                        set_point(item, end, moved(motions, at));
                    }
                }
            }
            "Rectangle" | "Text" | "Picture" => {
                let Some([x, y, mut w, mut h]) = rectangle(item, "Rect") else {
                    continue;
                };
                let [cx, cy] = moved(motions, [x + w / 2.0, y + h / 2.0]);
                if quarters % 2 == 1 && kind_of(item) == "Rectangle" {
                    (w, h) = (h, w);
                    set(item, "Rect/Width", &written(w));
                    set(item, "Rect/Height", &written(h));
                }
                set_point(item, "Rect", [cx - w / 2.0, cy - h / 2.0]);
            }
            "BoardAssemblyViewData" | "BoardFabricationViewData" | "DrillViewView" => {
                let Some(view) = drawer.view_place(item) else {
                    continue;
                };
                let [l, b, r, t] = view.area;
                let corners = [[l, b], [r, t]].map(|p| moved(motions, p));
                let Some([l, b, ..]) = around(corners) else {
                    continue;
                };
                set_point(item, "Location", [l, b]);
                if quarters != 0 {
                    let turn = whole(item, "RotationV2").unwrap_or(0) + quarters;
                    turn_view(item, turn.rem_euclid(4));
                }
            }
            "LinearDimension" => {
                let view = view_of(item, "StartAnchor").or_else(|| view_of(item, "EndAnchor"));
                // It moves with its view.
                if view.is_some_and(|v| chosen.contains(&v)) {
                    continue;
                }
                let by = by(middle);
                match view
                    .and_then(|v| drawer.views.get(&v))
                    .and_then(|v| v.place.back())
                {
                    Some(back) => {
                        let by = minus(back.apply(by), back.apply([0.0; 2]));
                        shift(item, "DimensionReferencePoint", by);
                    }
                    None => {
                        shift(item, "DimensionReferencePoint", by);
                        for anchor in ["StartAnchor", "EndAnchor"] {
                            shift(item, &format!("{anchor}/PointOnPage"), by);
                            shift(item, &format!("{anchor}/ContentPoint"), by);
                        }
                    }
                }
            }
            "Callout" => {
                let view = view_of(item, "TargetAnchor");
                if view.is_some_and(|v| chosen.contains(&v)) {
                    continue;
                }
                let by = by(middle);
                if view.is_some() {
                    shift(item, "Leader", by);
                } else {
                    for anchor in anchors_of(item) {
                        shift(anchor, "PointOnPage", by);
                        shift(anchor, "ContentPoint", by);
                    }
                }
            }
            "Note" => shift(item, "StartPoint", by(middle)),
            _ => shift(item, "Location", by(middle)),
        }
    }
    Ok(())
}

/// Turns a view to one of four directions, which the file has by name and by number.
fn turn_view(item: &mut Element<'static>, quarters: i64) {
    set(item, "Rotation", &format!("Ccw{}", quarters * 90));
    set(item, "RotationV2", &quarters.to_string());
}

/// All places where a callout says what it points at.
fn anchors_of<'a>(item: &'a mut Element<'static>) -> Vec<&'a mut Element<'static>> {
    let mut found = Vec::new();
    for child in item.children_mut() {
        match child.local() {
            "TargetAnchor" => found.push(child),
            "TargetAnchors" => found.extend(
                child
                    .at_mut("Anchors")
                    .into_iter()
                    .flat_map(Element::children_mut),
            ),
            _ => {}
        }
    }
    found
}

/// All places where a callout says what its text is.
fn callout_sources<'a>(item: &'a mut Element<'static>) -> Vec<&'a mut Element<'static>> {
    let mut found = Vec::new();
    for child in item.children_mut() {
        match child.local() {
            "Sources" => found.extend(child.children_mut()),
            "TargetAnchors" => found.extend(
                child
                    .at_mut("Sources")
                    .into_iter()
                    .flat_map(Element::children_mut),
            ),
            _ => {}
        }
    }
    found
}

/// The points that an object can be changed by.
pub fn handles(drawer: &Drawer, item: &Element<'static>) -> Vec<At> {
    match kind_of(item) {
        "Line" => ["StartPoint", "EndPoint"]
            .iter()
            .filter_map(|n| point(item, n))
            .collect(),
        "Rectangle" | "Text" | "Picture" => {
            let corners =
                |[x, y, w, h]: [f64; 4]| vec![[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
            rectangle(item, "Rect").map(corners).unwrap_or_default()
        }
        "Note" => {
            let wide = number(item, "Width").unwrap_or(0.0);
            point(item, "StartPoint")
                .map(|p| vec![plus(p, [wide, 0.0])])
                .unwrap_or_default()
        }
        "LinearDimension" => {
            let middle = |[a, b]: [At; 2]| [f64::midpoint(a[0], b[0]), f64::midpoint(a[1], b[1])];
            drawer
                .measured(item)
                .map(|m| vec![middle(m.line)])
                .unwrap_or_default()
        }
        "Callout" => drawer
            .callout_points(item)
            .map(Vec::from)
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn reshape(
    shared: &Shared,
    page: &Element<'static>,
    item: &mut Element<'static>,
    handle: usize,
    to: At,
) -> Outcomes<()> {
    /// Nothing gets smaller than this, so that it can still be found.
    const LEAST: f64 = 1.0;
    let drawer = Drawer::new(shared, page, Scope::default());
    match kind_of(item) {
        "Line" => {
            let end = ["StartPoint", "EndPoint"]
                .get(handle)
                .ok_or(Fault::Missing)?;
            set_point(item, end, to);
        }
        "Rectangle" | "Text" | "Picture" => {
            let [x, y, w, h] = rectangle(item, "Rect").ok_or(Fault::Missing)?;
            let fixed = match handle {
                0 => [x + w, y + h],
                1 => [x, y + h],
                2 => [x, y],
                3 => [x + w, y],
                _ => return Err(Fault::Missing),
            };
            let mut size = minus(to, fixed).map(f64::abs);
            if flag(item, "MaintainAspectRatio") && w > 0.0 && h > 0.0 {
                let scale = (size[0] / w).max(size[1] / h);
                size = [w * scale, h * scale];
            }
            let size = size.map(|v| v.max(LEAST));
            let corner = |i: usize| {
                if to[i] < fixed[i] {
                    fixed[i] - size[i]
                } else {
                    fixed[i]
                }
            };
            set_point(item, "Rect", [corner(0), corner(1)]);
            set(item, "Rect/Width", &written(size[0]));
            set(item, "Rect/Height", &written(size[1]));
        }
        "Note" => {
            let from = point(item, "StartPoint").ok_or(Fault::Missing)?;
            set(item, "Width", &written((to[0] - from[0]).max(40.0)));
        }
        "LinearDimension" => {
            let view = view_of(item, "StartAnchor").or_else(|| view_of(item, "EndAnchor"));
            let back = view
                .and_then(|v| drawer.views.get(&v))
                .and_then(|v| v.place.back());
            set_point(
                item,
                "DimensionReferencePoint",
                back.map_or(to, |b| b.apply(to)),
            );
        }
        "Callout" => {
            let [tip, elbow] = drawer.callout_points(item).ok_or(Fault::Missing)?;
            if handle == 1 {
                set_point(item, "Leader", minus(to, tip));
                turn_callout(item);
                return Ok(());
            }
            let anchor = new::anchor_at(&drawer, to);
            for old in anchors_of(item) {
                let name = old.name.clone();
                *old = anchor.clone();
                old.name = name;
            }
            set_point(
                item,
                "Leader",
                minus(elbow, new::page_point(&anchor).unwrap_or(to)),
            );
            turn_callout(item);
        }
        _ => return Err(Fault::Missing),
    }
    Ok(())
}

/// Puts the text of a callout on the side that its line comes from.
pub fn turn_callout(item: &mut Element<'static>) {
    let goes_left = point(item, "Leader").is_some_and(|[x, _]| x < 0.0);
    if goes_left != (text(item, "ElbowPosition") == "Right") {
        let (name, code) = if goes_left {
            ("Right", None)
        } else {
            ("Left", Some(1))
        };
        choose(item, "ElbowPosition", name, code);
    }
}

// ---- Properties

fn wrong(key: &str) -> Fault {
    Fault::Field(key.split(':').next().unwrap_or_default().to_owned())
}

fn words_of(value: &FieldValue) -> Option<&str> {
    match value {
        FieldValue::Text(words) => Some(words),
        _ => None,
    }
}

/// A scale as somebody writes it: `2`, `0.5`, `2:1` or `1/10`.
fn scale_from(words: &str) -> Option<f64> {
    let number = |t: &str| t.trim().parse::<f64>().ok();
    let scale = match words.split_once([':', '/']) {
        Some((a, b)) => number(a)? / number(b)?,
        None => number(words)?,
    };
    (0.001..=1000.0).contains(&scale).then_some(scale)
}

fn named(list: &[(i32, &'static str)], value: &FieldValue) -> Option<(i32, &'static str)> {
    let FieldValue::Choice(code) = value else {
        return None;
    };
    list.iter().find(|(c, _)| c == code).copied()
}

fn set_field(work: &mut Work, object: u32, key: &str, value: &FieldValue) -> Outcomes<()> {
    let bad = || wrong(key);
    let (what, path) = key.split_once(':').ok_or_else(bad)?;
    let shared = work.shared;
    let page = work.own()?.clone();
    let now = page
        .at("Items")
        .and_then(|i| i.children().nth(object as usize))
        .ok_or(Fault::Missing)?;
    match (what, value) {
        ("font", _) => return set_letters(work, now, object, path, value),
        ("line", _) => {
            let (what, path) = path.split_once(':').ok_or_else(bad)?;
            let mut stroke = shared.styles.line(now, path);
            let mut dash = shared.styles.dash_of(now, path);
            match (what, value) {
                ("dash", _) => dash = i64::from(named(&DASHES, value).ok_or_else(bad)?.0),
                ("width", FieldValue::Choice(i)) => {
                    let millimeters = THICKNESSES.get(*i as usize).ok_or_else(bad)?;
                    stroke.width = millimeters / 25.4 * 96.0;
                }
                ("color", FieldValue::Color([r, g, b])) => stroke.color = [*r, *g, *b, 255],
                _ => return Err(bad()),
            }
            let number = work.style("LineStyles", new_line(stroke.width, stroke.color, dash))?;
            set(work.item(object)?, path, &number.to_string());
            return Ok(());
        }
        ("fill", _) => {
            let old = match shared.styles.fill(now, "FillStyleId") {
                Some((Filling::Solid(color), _)) => color,
                _ => [255; 4],
            };
            let color = match value {
                FieldValue::Flag(on) => [old[0], old[1], old[2], if *on { 255 } else { 0 }],
                FieldValue::Color([r, g, b]) => [*r, *g, *b, 255],
                _ => return Err(bad()),
            };
            let number = work.style("FillStyles", new_fill(color))?;
            set(work.item(object)?, "FillStyleId", &number.to_string());
            return Ok(());
        }
        _ => {}
    }
    let art = &shared.facts.art;
    let item = work.item(object)?;
    match (what, value) {
        ("flag", FieldValue::Flag(on)) => {
            set(item, path, &on.to_string());
            sync_title(item);
        }
        ("length", FieldValue::Length(mils)) => {
            let length = (mils / MIL).max(0.0);
            set(item, path, &written(length));
            if path == "PositiveTolerance" {
                set(item, "NegativeTolerance", &written(length));
            }
        }
        ("text", FieldValue::Text(words)) => _ = set(item, path, words),
        ("point", FieldValue::Point(at)) => _ = set_point(item, path, at.map(|v| v / MIL)),
        ("color", FieldValue::Color([r, g, b])) => {
            // What one can see through stays so. What can't be seen at all would be a strange result of this.
            let old = color(item, path).map_or(255, |c| c[3]);
            set_color(item, path, [*r, *g, *b, if old == 0 { 255 } else { old }]);
            sync_title(item);
        }
        ("title", FieldValue::Text(words)) => {
            set(item, "Title", words);
            sync_title(item);
        }
        ("scale", _) => {
            let (scale, parts) = match value {
                FieldValue::Choice(i) => {
                    let (a, b) = *SCALES.get(*i as usize).ok_or_else(bad)?;
                    (f64::from(a) / f64::from(b), Some((a, b)))
                }
                _ => (words_of(value).and_then(scale_from).ok_or_else(bad)?, None),
            };
            set(
                item,
                "UseCustomScale",
                if parts.is_none() { "true" } else { "false" },
            );
            match parts {
                Some((a, b)) => {
                    set(item, "Scale/Numenator", &a.to_string());
                    set(item, "Scale/Denominator", &b.to_string());
                }
                None => _ = set(item, "CustomScale", &written(scale)),
            }
        }
        ("side", _) => {
            let (code, name) = named(&SIDES, value).ok_or_else(bad)?;
            // Views of copper number their sides differently, and only the number of the top is known.
            let code = match kind_of(item) {
                "BoardFabricationViewData" => (name == "Top").then_some(1),
                _ => Some(code),
            };
            choose(item, "ViewSide", name, code);
        }
        ("turn", _) => turn_view(item, i64::from(named(&TURNS, value).ok_or_else(bad)?.0)),
        ("across", _) => {
            _ = set(
                item,
                "HorizontalAlignment",
                named(&ACROSS, value).ok_or_else(bad)?.1,
            )
        }
        ("down", _) => {
            _ = set(
                item,
                "VerticalAlignment",
                named(&DOWN, value).ok_or_else(bad)?.1,
            )
        }
        ("place", _) => {
            let (code, name) = named(&PLACES, value).ok_or_else(bad)?;
            choose(item, "TextPosition", name, Some(code));
        }
        ("tolerance", _) => {
            let (code, name) = named(&TOLERANCES, value).ok_or_else(bad)?;
            choose(item, "ToleranceType", name, Some(code));
        }
        ("layer", FieldValue::Choice(id)) => {
            let old = layer_of(item);
            let id = i64::from(*id);
            for name in ["LayerV6Id", "LayerV7Id"] {
                set(item, name, &id.to_string());
            }
            show_layer(item, old, false, [0, 0, 0, 255]);
            let paint = art
                .iter()
                .find(|a| a.id == id)
                .map_or([0, 0, 0, 255], |a| a.color);
            show_layer(item, id, true, paint);
        }
        ("shown", FieldValue::Flag(on)) => {
            let id = path.parse().map_err(|_| bad())?;
            let paint = art
                .iter()
                .find(|a| a.id == id)
                .map_or([0, 0, 0, 255], |a| a.color);
            show_layer(item, id, *on, paint);
        }
        ("shade", FieldValue::Color([r, g, b])) => {
            let id: i64 = path.parse().map_err(|_| bad())?;
            let all = item
                .at_mut("ShowedLayers")
                .into_iter()
                .flat_map(Element::children_mut);
            for layer in all.filter(|l| whole(l, "V7LayerId") == Some(id)) {
                let old = color(layer, "Color").map_or(255, |c| c[3]);
                set_color(layer, "Color", [*r, *g, *b, old]);
            }
        }
        ("more", FieldValue::Flag(on)) => {
            let more = item.at_mut(VIEW_SETTINGS).ok_or_else(bad)?;
            set(more, path, &on.to_string());
            // The copper brings its pads along.
            if path == "ShowTopology" && *on {
                set(more, "ShowSmdPads", "true");
                set(more, "ShowThroughHolePads", "true");
            }
        }
        ("silkscreen", FieldValue::Flag(on)) => {
            set(item, "ShowSilkScreen", &on.to_string());
            set(
                item,
                "SilkScreenDisplayMode",
                if *on { "WithComponents" } else { "None" },
            );
        }
        ("designators", FieldValue::Flag(on)) => show_designators(item, *on),
        ("column", FieldValue::Flag(on)) => {
            let all = item
                .at_mut("Columns")
                .into_iter()
                .flat_map(Element::children_mut);
            for column in all.filter(|c| text(c, "Key") == path) {
                set(column, "Value/Visible", &on.to_string());
            }
        }
        ("width", FieldValue::Length(mils)) => {
            let i: usize = path.parse().map_err(|_| bad())?;
            let column = item
                .at_mut("ShowedColumns")
                .and_then(|c| c.children_mut().nth(i));
            set(
                column.ok_or(Fault::Missing)?,
                "Width",
                &written((mils / MIL).max(10.0)),
            );
        }
        ("source", FieldValue::Choice(kind)) => {
            let first = note_items(&page).into_iter().next().map(|(id, _)| id);
            for source in callout_sources(item) {
                if *kind == 1 {
                    let id = first.as_deref().ok_or(Fault::Missing)?;
                    tie_to_note(source, id);
                } else {
                    // The first of the choices is what is meant when there is none.
                    source.remove(|e| matches!(e.local(), "SourceType" | "SourceTypeV2"));
                }
            }
        }
        ("callout", FieldValue::Text(words)) => {
            callout_sources(item)
                .into_iter()
                .for_each(|s| _ = set(s, "CustomText", words));
        }
        ("note", _) if path.is_empty() => {
            let FieldValue::Choice(i) = value else {
                return Err(bad());
            };
            let (id, _) = note_items(&page)
                .into_iter()
                .nth(*i as usize)
                .ok_or(Fault::Missing)?;
            callout_sources(item)
                .into_iter()
                .for_each(|s| tie_to_note(s, &id));
        }
        ("note", _) => set_note(item, path, value).ok_or_else(bad)?,
        _ => return Err(bad()),
    }
    Ok(())
}

fn tie_to_note(source: &mut Element<'static>, id: &str) {
    source.remove(|e| matches!(e.local(), "SourceType" | "SourceTypeV2"));
    set(source, "NoteElementId", id);
    // In the order of the alphabet, as they are read.
    let at = source
        .children()
        .take_while(|c| c.local() < "SourceType")
        .count();
    insert(source, at, leaf("SourceType", "NoteItem"));
    insert(source, at + 1, leaf("SourceTypeV2", "1"));
}

fn set_note(item: &mut Element<'static>, path: &str, value: &FieldValue) -> Option<()> {
    let elements = item.at_mut("Elements")?;
    if path == "add" {
        let words = words_of(value)?;
        if !words.is_empty() {
            elements.push(new::note_element(words));
        }
        return Some(());
    }
    let (what, i) = path.split_once(':')?;
    let i: usize = i.parse().ok()?;
    match (what, value) {
        // An item without a text is taken out.
        ("text", FieldValue::Text(words)) if words.is_empty() => {
            let mut at = 0;
            elements.remove(|_| {
                at += 1;
                at - 1 == i
            });
        }
        ("text", FieldValue::Text(words)) => {
            _ = set(elements.children_mut().nth(i)?, "Text", words)
        }
        ("border", FieldValue::Flag(on)) => {
            let (name, code) = if *on { ("Square", 1) } else { ("None", 0) };
            choose(
                elements.children_mut().nth(i)?,
                "BorderStyle",
                name,
                Some(code),
            );
        }
        _ => return None,
    }
    Some(())
}

/// Views and tables have what their titles look like twice.
fn sync_title(item: &mut Element<'static>) {
    let first = |names: &[&str]| {
        names
            .iter()
            .find(|n| item.at(n).is_some())
            .map(|n| text(item, n))
    };
    let words = first(&["Title"]);
    let shown = first(&["ShowTitle", "IsShowTitle", "TitleVisible"]);
    let font = first(&["TitleFontStyleId"]);
    let document = first(&["UseDocumentFontForTitle", "UseTitleDocumentFont"]);
    let paint = ["TitleColor", "TitleTextColor"]
        .iter()
        .find_map(|n| super::values::color(item, n));
    let all = item
        .at_mut("ElementItems")
        .into_iter()
        .flat_map(Element::children_mut);
    for title in all.filter(|e| text(e, "Name") == "Title") {
        let parts = [
            ("Title", &words),
            ("IsShow", &shown),
            ("FontStyleId", &font),
            ("UseDocumentFont", &document),
        ];
        for (name, value) in parts {
            if let Some(value) = value {
                set(title, name, value);
            }
        }
        if let Some(paint) = paint {
            set_color(title, "Color", paint);
        }
    }
}

fn set_letters(
    work: &mut Work,
    now: &Element,
    object: u32,
    path: &str,
    value: &FieldValue,
) -> Outcomes<()> {
    let bad = || Fault::Field("Font".to_owned());
    let mut parts = path.split(':');
    let [what, font, document] =
        [parts.next(), parts.next(), parts.next()].map(Option::unwrap_or_default);
    // From here on it has a font of its own, which starts as what is seen.
    let mut letters = work.shared.styles.letters(now, font, document, "");
    match (what, value) {
        ("family", FieldValue::Text(name)) if !name.trim().is_empty() => {
            letters.family = name.trim().to_owned()
        }
        ("size", FieldValue::Text(size)) => {
            let size = size
                .trim()
                .replace(',', ".")
                .parse::<f64>()
                .map_err(|_| bad())?;
            letters.size = Some(size)
                .filter(|s| (1.0..=1000.0).contains(s))
                .ok_or_else(bad)?;
        }
        ("bold", FieldValue::Flag(on)) => letters.bold = *on,
        ("italic", FieldValue::Flag(on)) => letters.italic = *on,
        _ => return Err(bad()),
    }
    let number = work.style("FontStyles", new_letters(&letters))?;
    let item = work.item(object)?;
    set(item, font, &number.to_string());
    if !document.is_empty() {
        set(item, document, "false");
    }
    if font == "TitleFontStyleId" {
        sync_title(item);
    }
    Ok(())
}

fn show_layer(item: &mut Element<'static>, id: i64, on: bool, paint: scene::Color) {
    let Some(layers) = item.at_mut("ShowedLayers") else {
        return;
    };
    if let Some(layer) = layers
        .children_mut()
        .find(|l| whole(l, "V7LayerId") == Some(id))
    {
        set(layer, "Visible", &on.to_string());
    } else if on {
        layers.push(new::shown_layer(id, paint));
    }
}

fn show_designators(item: &mut Element<'static>, on: bool) {
    let on = on.to_string();
    for element in item
        .at_mut("ElementItems")
        .into_iter()
        .flat_map(Element::children_mut)
    {
        set(element, "DesignatorData/IsShow", &on);
    }
    set(item, "DefaultComponentDisplaySettings/ShowDesignator", &on);
    for settings in item
        .at_mut("ComponentDisplaySettings")
        .into_iter()
        .flat_map(Element::children_mut)
    {
        set(settings, "ShowDesignator", &on);
    }
}

/// Changes the page or the document, when nothing is selected.
fn set_page(work: &mut Work, key: &str, value: &FieldValue) -> Outcomes<()> {
    let bad = || wrong(key);
    let (what, path) = key.split_once(':').ok_or_else(bad)?;
    let change_options = |work: &mut Work, change: &dyn Fn(&mut Element<'static>)| {
        let mut options = needed(work.transaction.package, "DocumentOptions")?;
        change(&mut options);
        put(work.transaction, &options);
        Ok(())
    };
    match (what, path, value) {
        ("scale", ..) => {
            let parts = match value {
                FieldValue::Choice(i) => *SCALES.get(*i as usize).ok_or_else(bad)?,
                _ => {
                    let scale = words_of(value).and_then(scale_from).ok_or_else(bad)?;
                    let same = SCALES
                        .iter()
                        .find(|(a, b)| (f64::from(*a) / f64::from(*b) - scale).abs() < 1e-9);
                    match same {
                        Some(parts) => *parts,
                        None if scale >= 1.0 => (scale.round() as i32, 1),
                        None => (1, (1.0 / scale).round() as i32),
                    }
                }
            };
            return change_options(work, &|options| {
                set(options, "Scale/Numenator", &parts.0.to_string());
                set(options, "Scale/Denominator", &parts.1.to_string());
            });
        }
        ("parameter", ..) => {
            let words = words_of(value).ok_or_else(bad)?;
            let mut all = needed(work.transaction.package, "Parameters")?;
            let own = all
                .children_mut()
                .find(|p| text(p, "Name") == path)
                .ok_or(Fault::Missing)?;
            set(own, "Value", words);
            put(work.transaction, &all);
            return Ok(());
        }
        (_, "color", FieldValue::Color([r, g, b])) => {
            let paint = [*r, *g, *b, 255];
            return change_options(work, &|options| _ = set_color(options, "SheetColor", paint));
        }
        (_, "units", _) => {
            let (code, name) = named(&UNITS, value).ok_or_else(bad)?;
            for (element, text) in [
                ("MeasurementSystem", name),
                ("MeasurementSystemV2", &code.to_string()),
            ] {
                if let Ok(mut own) = needed(work.transaction.package, element) {
                    own.set_text(text);
                    put(work.transaction, &own);
                }
            }
            return Ok(());
        }
        _ => {}
    }
    let page = work
        .pages
        .children_mut()
        .nth(work.page)
        .ok_or(Fault::Missing)?;
    let [width, height] = size_of(page);
    let size = match (path, value) {
        ("zones", FieldValue::Flag(on)) => {
            set(page, "ShowZones", &on.to_string());
            return Ok(());
        }
        ("paper", FieldValue::Choice(i)) => {
            let (name, size) = PAPERS.get(*i as usize).ok_or_else(bad)?;
            set(page, "StandardSizeName", name);
            size.map(|mm| mm / 25.4 * 96.0)
        }
        ("width", FieldValue::Length(mils)) => [mils / MIL, height],
        ("height", FieldValue::Length(mils)) => [width, mils / MIL],
        _ => return Err(bad()),
    };
    // From 1 to 200 inches.
    let size = size.map(|v| v.clamp(96.0, 19_200.0));
    set(page, "Size/Width", &written(size[0]));
    set(page, "Size/Height", &written(size[1]));
    Ok(())
}
