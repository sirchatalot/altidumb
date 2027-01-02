//! What differs between two states of a document, such as two of its revisions.
//!
//! The result is a list of differences, and a document that shows both states in one drawing: what is the same is gray,
//! what is new is green, what is gone is red, and what was changed is amber where it is now and red where it was.
//!
//! Objects have no numbers that last, so they are matched by what they are. Components go first, by their unique ids.
//! Everything else is the same if its properties and its drawing are. What is left over is paired by its place, then by
//! its name. Parts of a component count as the component's.

use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use scene::{Color, NO_OBJECT, Scene, Shape};
use serde::Serialize;

use crate::document::{PageContent, Zone};
use crate::{
    DesignRule, Document, Editor, Kind, LayerGroup, Net, Object, Page, Result, Section, StackLayer,
    Value, rule_kinds,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Change {
    Added,
    Removed,
    Moved,
    Modified,
}

/// A property that differs. One of the values is missing if only the other state has it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Detail {
    /// The kind and the short name of the part of a component that it is about.
    pub part: Option<(String, String)>,
    /// For a part that came, went, or is only at another place: `Added`, `Removed` or `Moved`, without values.
    pub name: String,
    pub before: Option<Value>,
    pub after: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Difference {
    /// What it goes under in a list.
    pub heading: &'static str,
    pub change: Change,
    /// Of the document that shows both.
    pub page: usize,
    /// In Altium's words, such as "Net Label".
    pub kind: String,
    pub name: String,
    /// Empty if only the drawing tells, as with poured copper.
    pub details: Vec<Detail>,
    /// On that page. Objects that are alike are one difference.
    pub objects: Vec<u32>,
    /// Where to look if there are no objects.
    pub area: Option<[f32; 4]>,
}

pub struct Compared {
    /// Shows both states, and can't be changed.
    pub document: Document,
    pub differences: Vec<Difference>,
    /// Whether the files differ in something that isn't listed.
    pub has_more: bool,
}

const COMPONENTS: &str = "Components";
const NETS: &str = "Nets";
const OBJECTS: &str = "Objects";
const SHAPE: &str = "Board Shape";
const STACK: &str = "Layer Stack";
const RULES: &str = "Design Rules";
const BILL: &str = "Bill of Materials";
const PAGES: &str = "Library Components";

const ADDED: [u8; 3] = [46, 190, 90];
const REMOVED: [u8; 3] = [229, 57, 53];
const CHANGED: [u8; 3] = [255, 170, 30];

/// Kinds that stand for a whole page, or for something that isn't there yet.
const SCENERY: [&str; 3] = ["Symbol", "Footprint", "Connection"];
/// Texts that a component has as properties too.
const TEXTS: [&str; 3] = ["Designator", "Comment", "Parameter"];
/// Kinds of which there are many without a name of their own. Alike ones are one difference.
const PLAIN: [&str; 11] = [
    "Track",
    "Arc",
    "Via",
    "Fill",
    "Region",
    "Wire",
    "Bus",
    "Bus Entry",
    "Junction",
    "Teardrop",
    "Line",
];

type Rows = BTreeMap<String, Value>;
type Label = (String, String);

/// Compares two states of a document. `before` is the older one.
pub fn compare(before: &Editor, after: &Editor) -> Result<Compared> {
    let (old, new) = (before.document(), after.document());
    let is_library = matches!(new.kind, Kind::SymbolLibrary | Kind::FootprintLibrary);
    let mut differences = Vec::new();
    let mut pages = Vec::new();
    // Components of a library have names. Other files have one page, or pages in an order.
    let partner = |page: &Page, at: usize, others: &[Arc<Page>]| {
        if is_library {
            others.iter().position(|p| p.name == page.name)
        } else {
            (at < others.len()).then_some(at)
        }
    };
    for (at, page) in new.pages.iter().enumerate() {
        let other = partner(page, at, &old.pages).map(|i| &old.pages[i]);
        if other.is_none() {
            differences.push(whole(page, pages.len(), Change::Added));
        }
        let pair = Pair::new(other, Some(page));
        if other.is_some() {
            differences.extend(pair.differences(pages.len(), new.kind));
        }
        pages.push(Arc::new(pair.page()));
    }
    for (at, page) in old.pages.iter().enumerate() {
        if partner(page, at, &new.pages).is_none() {
            differences.push(whole(page, pages.len(), Change::Removed));
            pages.push(Arc::new(Pair::new(Some(page), None).page()));
        }
    }
    if new.kind == Kind::Board {
        differences.extend(shapes(&old.pages[0], &new.pages[0]));
        differences.extend(stacks(&before.stack()?, &after.stack()?));
        differences.extend(rules(&before.rules()?, &after.rules()?));
    }
    Ok(Compared {
        has_more: differences.is_empty() && !before.has_same_contents(after),
        document: Document::from_pages(&new.path, new.kind, pages),
        differences,
    })
}

fn whole(page: &Page, at: usize, change: Change) -> Difference {
    Difference {
        page: at,
        area: Some(page.area),
        ..listed(PAGES, change, "Component", &page.name)
    }
}

/// A difference that is about no objects.
fn listed(heading: &'static str, change: Change, kind: &str, name: &str) -> Difference {
    Difference {
        heading,
        change,
        page: 0,
        kind: kind.to_owned(),
        name: name.to_owned(),
        details: Vec::new(),
        objects: Vec::new(),
        area: None,
    }
}

/// What can be compared of an object.
struct Known {
    rows: Rows,
    /// The same for the same drawing, wherever it is in the list of shapes.
    drawing: u64,
}

fn hash(value: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

fn is_component(object: &Object) -> bool {
    matches!(object.kind, "Component" | "Part")
}

fn net_of<'a>(page: &'a Page, object: &Object) -> &'a str {
    object.net.map_or("", |n| &page.nets[n as usize].name)
}

/// The properties by their names. Which net a pin is on is told by the nets.
fn rows_of(page: &Page, object: &Object, sections: Vec<Section>) -> Rows {
    let mut rows = Rows::new();
    for section in sections {
        if is_component(object) && matches!(&*section.title, "Pads" | "Pins") {
            continue;
        }
        for row in section.rows {
            let value = match row.value {
                // The same net can have another number.
                Value::Choice(_) if row.name == "Net" => Value::Text(net_of(page, object).into()),
                Value::Choice(number) => {
                    let choices = row.field.iter().flat_map(|f| &f.choices);
                    let text = choices.into_iter().find(|(n, _)| *n == number);
                    text.map_or(row.value, |(_, text)| Value::Text(text.clone()))
                }
                value => value,
            };
            let name = if rows.contains_key(&row.name) {
                format!("{} {}", section.title, row.name)
            } else {
                row.name
            };
            rows.insert(name, value);
        }
    }
    rows
}

fn know(page: &Page) -> Vec<Known> {
    let mut drawings = vec![0u64; page.objects.len()];
    for (at, layer) in page.scene.layers.iter().enumerate() {
        // Names of nets on copper follow from the nets.
        if page
            .layers
            .get(at)
            .is_some_and(|l| l.group == LayerGroup::Labels)
        {
            continue;
        }
        for shape in &layer.shapes {
            let Some(own) = drawings.get_mut(shape.object as usize) else {
                continue;
            };
            // The colors of a board are those of its layers.
            let color = page.layers.is_empty().then_some(shape.color);
            *own = own.wrapping_add(hash((layer.id, shape.form(), color)));
        }
    }
    let known = page.objects.iter().zip(drawings).enumerate();
    let known = known.map(|(i, (object, drawing))| {
        let rows = rows_of(page, object, page.sections(i as u32));
        let drawing = if is_filled_in(&rows) {
            hash(format!("{rows:?}"))
        } else {
            drawing
        };
        Known { rows, drawing }
    });
    known.collect()
}

/// Whether something is drawn with a special string, such as the time or the name of the file. Those are others for each
/// state that is read, and the parameters that they can show are compared themselves.
fn is_filled_in(rows: &Rows) -> bool {
    rows.values().any(|value| match value {
        Value::Text(text) => text.starts_with(['=', '.']) || text.contains("'."),
        _ => false,
    })
}

/// Rows that say where something is.
fn is_place(name: &str) -> bool {
    let name = name.strip_prefix("Location ").unwrap_or(name);
    matches!(
        name,
        "(X/Y)" | "Location" | "Center" | "Start" | "End" | "Rotation" | "Layer" | "Mirrored"
    )
}

/// Rows that follow from others, or from the component that something is part of.
fn is_implied(name: &str) -> bool {
    is_place(name)
        || name.starts_with("Vertex ")
        || matches!(
            name,
            "Component" | "Net" | "Length" | "Start Angle" | "End Angle" | "Designator"
        )
}

fn details(before: &Rows, after: &Rows) -> Vec<Detail> {
    let names: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    let differing = names
        .into_iter()
        .filter(|n| before.get(*n) != after.get(*n));
    let detail = |name: &String| Detail {
        part: None,
        name: name.clone(),
        before: before.get(name).cloned(),
        after: after.get(name).cloned(),
    };
    differing.map(detail).collect()
}

/// What changed of the parts of a component.
#[derive(Default)]
struct Parts {
    changed: Vec<Detail>,
    /// Those that are only at another place.
    moved: BTreeSet<Label>,
}

/// How an object of one state is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Look {
    Same,
    Added,
    Removed,
    Changed,
    /// Where something that is drawn elsewhere was before.
    Left,
    /// Nothing of it is shown, because the other state has it.
    Hidden,
}

/// Two states of a page, of which one can be missing.
struct Pair<'a> {
    old: Option<&'a Arc<Page>>,
    new: Option<&'a Arc<Page>>,
    known: [Vec<Known>; 2],
    /// For each object of the old state, the one that it is in the new one.
    partner: Vec<Option<u32>>,
    looks: [Vec<Look>; 2],
    /// The numbers that objects of the old state have in the page that shows both.
    numbers: Vec<u32>,
}

impl<'a> Pair<'a> {
    fn new(old: Option<&'a Arc<Page>>, new: Option<&'a Arc<Page>>) -> Self {
        let known = [old, new].map(|p| p.map(|p| know(p)).unwrap_or_default());
        let count = |p: Option<&Arc<Page>>| p.map_or(0, |p| p.objects.len());
        let mut pair = Self {
            old,
            new,
            partner: vec![None; count(old)],
            looks: [
                vec![Look::Removed; count(old)],
                vec![Look::Added; count(new)],
            ],
            numbers: Vec::new(),
            known,
        };
        if let (Some(old), Some(new)) = (old, new) {
            pair.partner = pair.matched(old, new);
            pair.look(old, new);
        }
        pair.number();
        pair
    }

    fn matched(&self, old: &Page, new: &Page) -> Vec<Option<u32>> {
        let mut partner = vec![None; old.objects.len()];
        let mut is_taken = vec![false; new.objects.len()];
        let left = |partner: &[Option<u32>], components: bool| -> Vec<u32> {
            let all = old.objects.iter().zip(partner).enumerate();
            let free = all.filter(|(_, (o, p))| p.is_none() && is_component(o) == components);
            free.map(|(i, _)| i as u32).collect()
        };
        type Key<'k> = &'k dyn Fn(&Page, &[Known], u32) -> Option<u64>;
        // What has the same key is the same. If there are several, it depends on `is_sure`: they are alike, or nobody
        // knows which is which.
        let mut join = |partner: &mut Vec<Option<u32>>,
                        components: bool,
                        is_sure: bool,
                        key_of_old: Key,
                        key: Key| {
            let mut found: HashMap<u64, Vec<u32>> = HashMap::new();
            for (i, object) in new.objects.iter().enumerate() {
                let i = i as u32;
                if !is_taken[i as usize]
                    && is_component(object) == components
                    && let Some(key) = key(new, &self.known[1], i)
                {
                    found.entry(key).or_default().push(i);
                }
            }
            let mut wanted: BTreeMap<u64, Vec<u32>> = BTreeMap::new();
            for i in left(partner, components) {
                if let Some(key) = key_of_old(old, &self.known[0], i) {
                    wanted.entry(key).or_default().push(i);
                }
            }
            for (key, own) in wanted {
                let Some(others) = found.get(&key) else {
                    continue;
                };
                if !is_sure && (own.len() > 1 || others.len() > 1) {
                    continue;
                }
                for (i, other) in own.into_iter().zip(others) {
                    partner[i as usize] = Some(*other);
                    is_taken[*other as usize] = true;
                }
            }
        };
        let id = |page: &Page, _: &[Known], i: u32| {
            let object = &page.objects[i as usize];
            object.unique_id.as_ref().map(hash)
        };
        let name = |page: &Page, _: &[Known], i: u32| Some(hash(&page.objects[i as usize].name));
        join(&mut partner, true, false, &id, &id);
        join(&mut partner, true, false, &name, &name);
        type Own<'k> = &'k dyn Fn(&Object, &Known) -> Option<u64>;
        let exact = |_: &Object, k: &Known| Some(hash((format!("{:?}", k.rows), k.drawing)));
        let drawing = |_: &Object, k: &Known| (k.drawing != 0).then_some(k.drawing);
        let place = |_: &Object, k: &Known| {
            let rows: Vec<_> = k.rows.iter().filter(|(n, _)| is_place(n)).collect();
            (!rows.is_empty()).then(|| hash(format!("{rows:?}")))
        };
        let name = |o: &Object, k: &Known| {
            let own = k.rows.get("Name").or_else(|| k.rows.get("Identifier"));
            (!o.name.trim().is_empty() || own.is_some()).then(|| {
                // A component's pads are called by it, and it can have another designator now.
                let short = o.name.rsplit_once('-').map_or(&*o.name, |(_, pin)| pin);
                let text = if o.owner.is_some() { short } else { &o.name };
                hash((text, format!("{own:?}")))
            })
        };
        // Parts of something that moved all have other places, but are alike in the rest.
        let rest = |o: &Object, k: &Known| {
            o.owner?;
            let rows = k.rows.iter().filter(|(n, _)| !is_implied(n));
            Some(hash(format!("{:?}", rows.collect::<Vec<_>>())))
        };
        let steps: [(Own, bool); 5] = [
            (&exact, true),
            (&drawing, true),
            (&place, false),
            (&name, false),
            (&rest, true),
        ];
        // What belongs to something goes with that, so that has to be known first. An entry of a harness belongs to its
        // connector, and nothing goes deeper.
        for is_part in [false, true] {
            let owners = partner.clone();
            let owner_of_old = |i: u32| match old.objects[i as usize].owner {
                Some(owner) => owners[owner as usize].map_or((2, owner), |new| (1, new)),
                None => (0, 0),
            };
            let owner_of_new = |i: u32| match new.objects[i as usize].owner {
                Some(owner) => (1, owner),
                None => (0, 0),
            };
            for (own, is_sure) in &steps {
                let key = |page: &Page, known: &[Known], i: u32, owner: (u8, u32)| {
                    let object = &page.objects[i as usize];
                    if object.owner.is_some() != is_part {
                        return None;
                    }
                    // A page has one of them, that all of a library's component belongs to.
                    if SCENERY.contains(&object.kind) {
                        return Some(hash(object.kind));
                    }
                    Some(hash((object.kind, owner, own(object, &known[i as usize])?)))
                };
                let of_old = |p: &Page, k: &[Known], i: u32| key(p, k, i, owner_of_old(i));
                let of_new = |p: &Page, k: &[Known], i: u32| key(p, k, i, owner_of_new(i));
                join(&mut partner, false, *is_sure, &of_old, &of_new);
            }
        }
        partner
    }

    fn look(&mut self, old: &Page, new: &Page) {
        for (i, partner) in self.partner.iter().enumerate() {
            let Some(other) = partner.map(|p| p as usize) else {
                continue;
            };
            let (before, after) = (&self.known[0][i], &self.known[1][other]);
            let is_drawn_same = before.drawing == after.drawing;
            let is_same = is_drawn_same && before.rows == after.rows;
            self.looks[0][i] = if is_drawn_same {
                Look::Hidden
            } else {
                Look::Left
            };
            self.looks[1][other] = if is_same { Look::Same } else { Look::Changed };
        }
        for (page, side) in [(old, 0), (new, 1)] {
            for (i, object) in page.objects.iter().enumerate() {
                if SCENERY.contains(&object.kind) {
                    self.looks[side][i] = [Look::Hidden, Look::Same][side];
                }
            }
        }
        // All of a component shows that it has other values, because they aren't drawn themselves.
        let own = self.looks[1].clone();
        for (i, object) in new.objects.iter().enumerate() {
            let owner = object.owner.map(|o| own[o as usize]);
            if owner == Some(Look::Changed) && own[i] == Look::Same {
                self.looks[1][i] = Look::Changed;
            }
        }
    }

    /// The page that shows both has the objects of the new state first, and what is only in the old one after them.
    fn number(&mut self) {
        let Some(old) = self.old else { return };
        if self.new.is_none() {
            self.numbers = (0..old.objects.len() as u32).collect();
            return;
        }
        let mut next = self.looks[1].len() as u32;
        for (look, partner) in self.looks[0].iter().zip(&self.partner) {
            let is_own = *look == Look::Removed;
            self.numbers
                .push(partner.filter(|_| !is_own).unwrap_or(next));
            next += u32::from(is_own);
        }
    }

    fn name_of_pin(&self, side: usize, page: &Page, i: u32) -> Option<String> {
        let object = &page.objects[i as usize];
        let owner = object.owner?;
        if !matches!(object.kind, "Pin" | "Pad") || object.name.is_empty() {
            return None;
        }
        // By the designator that the component has now.
        let now = match side {
            0 => self.partner[owner as usize].and_then(|o| Some(&self.new?.objects[o as usize])),
            _ => None,
        };
        let name = object.name.clone();
        Some(match (now, name.rsplit_once('-')) {
            (Some(now), Some((_, pin))) => format!("{}-{pin}", now.name),
            _ => name,
        })
    }

    fn differences(&self, at: usize, kind: Kind) -> Vec<Difference> {
        let (Some(old), Some(new)) = (self.old, self.new) else {
            return Vec::new();
        };
        let mut all = self.components(old, new);
        all.extend(self.others(old, new));
        if matches!(kind, Kind::Board | Kind::Schematic) {
            all.extend(self.nets(old, new));
            all.extend(bills(
                &bill(old, &self.known[0]),
                &bill(new, &self.known[1]),
            ));
        }
        for difference in &mut all {
            difference.page = at;
        }
        all
    }

    fn components(&self, old: &Page, new: &Page) -> Vec<Difference> {
        // What changed of the parts of each component of the new state.
        let mut parts: BTreeMap<u32, Parts> = BTreeMap::new();
        let mut note = |owner: Option<u32>, found: Vec<Detail>, moved: Option<Label>| {
            let Some(owner) = owner else { return };
            let own = parts.entry(owner).or_default();
            own.changed.extend(found);
            own.moved.extend(moved);
        };
        for (i, look) in self.looks[0].iter().enumerate() {
            let object = &old.objects[i];
            let owner = object.owner.and_then(|o| self.partner[o as usize]);
            match (look, self.partner[i]) {
                (Look::Removed, _) => note(owner, vec![part(object, "Removed")], None),
                (_, Some(other)) => {
                    let (before, after) = (&self.known[0][i], &self.known[1][other as usize]);
                    if before.rows == after.rows && before.drawing == after.drawing {
                        continue;
                    }
                    let mut found = details(&before.rows, &after.rows);
                    // The nets tell which pins they have now.
                    if found.iter().all(|d| d.name == "Net") && before.drawing == after.drawing {
                        continue;
                    }
                    found.retain(|d| !is_implied(&d.name));
                    if TEXTS.contains(&object.kind) {
                        found.clear();
                    }
                    for detail in &mut found {
                        detail.part = Some(label(object));
                    }
                    let moved = found.is_empty().then(|| label(object));
                    note(owner, found, moved);
                }
                _ => {}
            }
        }
        for (i, look) in self.looks[1].iter().enumerate() {
            let object = &new.objects[i];
            if *look == Look::Added {
                note(object.owner, vec![part(object, "Added")], None);
            }
        }
        let mut all = Vec::new();
        for (i, object) in old.objects.iter().enumerate() {
            if !is_component(object) {
                continue;
            }
            let number = self.numbers[i];
            let Some(other) = self.partner[i] else {
                all.push(Difference {
                    objects: vec![number],
                    ..listed(COMPONENTS, Change::Removed, object.kind, &object.name)
                });
                continue;
            };
            let (before, after) = (&self.known[0][i].rows, &self.known[1][other as usize].rows);
            let mut found = details(before, after);
            let inner = parts.remove(&other).unwrap_or_default();
            let is_moved = !found.is_empty() && found.iter().all(|d| is_place(&d.name));
            // What moves with the component says nothing. What moves in it does.
            if !details(before, after).iter().any(|d| is_place(&d.name)) {
                found.extend(inner.moved.into_iter().map(|part| Detail {
                    part: Some(part),
                    name: "Moved".to_owned(),
                    before: None,
                    after: None,
                }));
            }
            let change = if is_moved && inner.changed.is_empty() {
                Change::Moved
            } else {
                Change::Modified
            };
            for detail in inner.changed {
                // Many parts can have changed in the same way.
                if !found.contains(&detail) {
                    found.push(detail);
                }
            }
            if found.is_empty() {
                continue;
            }
            all.push(Difference {
                objects: vec![number],
                details: found,
                ..listed(
                    COMPONENTS,
                    change,
                    object.kind,
                    &new.objects[other as usize].name,
                )
            });
        }
        for (i, object) in new.objects.iter().enumerate() {
            if is_component(object) && self.looks[1][i] == Look::Added {
                all.push(Difference {
                    objects: vec![i as u32],
                    ..listed(COMPONENTS, Change::Added, object.kind, &object.name)
                });
            }
        }
        all
    }

    /// What belongs to no component.
    fn others(&self, old: &Page, new: &Page) -> Vec<Difference> {
        let mut all: Vec<Difference> = Vec::new();
        let mut known: HashMap<String, usize> = HashMap::new();
        let mut add = |change, page: &Page, i: usize, number: u32, mut found: Vec<Detail>| {
            let object = &page.objects[i];
            let is_plain = PLAIN.contains(&object.kind);
            if is_plain {
                found.retain(|d| d.name == "Net" || !is_implied(&d.name));
            }
            let net = net_of(page, object);
            let name = if is_plain { net } else { &object.name };
            // Those that say nothing of their own are counted.
            let key = (is_plain || name.is_empty())
                .then(|| format!("{change:?} {} {name} {found:?}", object.kind));
            if let Some(&at) = key.as_ref().and_then(|k| known.get(k)) {
                all[at].objects.push(number);
                return;
            }
            known.extend(key.map(|k| (k, all.len())));
            all.push(Difference {
                objects: vec![number],
                details: found,
                ..listed(OBJECTS, change, object.kind, name)
            });
        };
        let is_free = |page: &Page, o: &Object| {
            let is_part = o
                .owner
                .is_some_and(|i| is_component(&page.objects[i as usize]));
            !is_part && !is_component(o) && !SCENERY.contains(&o.kind)
        };
        for (i, _) in old
            .objects
            .iter()
            .enumerate()
            .filter(|(_, o)| is_free(old, o))
        {
            let Some(other) = self.partner[i].map(|o| o as usize) else {
                add(Change::Removed, old, i, self.numbers[i], Vec::new());
                continue;
            };
            let (before, after) = (&self.known[0][i], &self.known[1][other]);
            let found = details(&before.rows, &after.rows);
            if found.is_empty() && before.drawing == after.drawing {
                continue;
            }
            let is_moved = !found.is_empty() && found.iter().all(|d| is_place(&d.name));
            let change = if is_moved {
                Change::Moved
            } else {
                Change::Modified
            };
            add(change, new, other, other as u32, found);
        }
        for (i, _) in new
            .objects
            .iter()
            .enumerate()
            .filter(|(_, o)| is_free(new, o))
        {
            if self.looks[1][i] == Look::Added {
                add(Change::Added, new, i, i as u32, Vec::new());
            }
        }
        all
    }

    /// The pins of each net.
    fn pins(&self, side: usize, page: &Page) -> BTreeMap<String, BTreeSet<String>> {
        let mut pins: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (i, object) in page.objects.iter().enumerate() {
            let net = net_of(page, object);
            if let (false, Some(pin)) = (net.is_empty(), self.name_of_pin(side, page, i as u32)) {
                pins.entry(net.to_owned()).or_default().insert(pin);
            }
        }
        pins
    }

    fn nets(&self, old: &Page, new: &Page) -> Vec<Difference> {
        let (mut before, after) = (self.pins(0, old), self.pins(1, new));
        let list = |pins: Vec<&String>| {
            let pins: Vec<&str> = pins.into_iter().map(String::as_str).collect();
            (!pins.is_empty()).then(|| Value::Text(pins.join(", ")))
        };
        let pins = |name: &str, before, after| Detail {
            part: None,
            name: name.to_owned(),
            before,
            after,
        };
        let objects = |name: &str| {
            let net = new.nets.iter().find(|n| n.name == name);
            net.map(|n| n.objects.clone()).unwrap_or_default()
        };
        let mut all = Vec::new();
        for (name, now) in &after {
            let difference = match before.remove(name) {
                Some(was) if was == *now => continue,
                Some(was) => {
                    let gone = pins("Removed Pins", list(was.difference(now).collect()), None);
                    let come = pins("Added Pins", None, list(now.difference(&was).collect()));
                    let found = [gone, come].into_iter();
                    Difference {
                        details: found
                            .filter(|d| d.before.is_some() || d.after.is_some())
                            .collect(),
                        ..listed(NETS, Change::Modified, "Net", name)
                    }
                }
                None => {
                    // The same pins under another name.
                    let same = before
                        .iter()
                        .find(|(n, was)| *was == now && !after.contains_key(*n));
                    match same.map(|(n, _)| n.clone()) {
                        Some(other) => {
                            before.remove(&other);
                            let (other, own) = (Value::Text(other), Value::Text(name.clone()));
                            Difference {
                                details: vec![pins("Name", Some(other), Some(own))],
                                ..listed(NETS, Change::Modified, "Net", name)
                            }
                        }
                        None => Difference {
                            details: vec![pins("Added Pins", None, list(now.iter().collect()))],
                            ..listed(NETS, Change::Added, "Net", name)
                        },
                    }
                }
            };
            all.push(Difference {
                objects: objects(name),
                ..difference
            });
        }
        all.extend(before.iter().map(|(name, was)| Difference {
            details: vec![pins("Removed Pins", list(was.iter().collect()), None)],
            ..listed(NETS, Change::Removed, "Net", name)
        }));
        all
    }

    /// Both states in one drawing.
    fn page(&self) -> Page {
        let is_board = |p: &Page| !p.layers.is_empty();
        let base = self.new.or(self.old).expect("one of both is there");
        let side = usize::from(self.new.is_some());
        let mut scene = Scene {
            origin: base.scene.origin,
            pictures: base.scene.pictures.clone(),
            words: base.scene.words.clone(),
            layers: Vec::new(),
        };
        let mut layers = base.layers.clone();
        let mut objects = base.objects.clone();
        let mut nets: Vec<Net> = base.nets.iter().map(without_color).collect();
        let mut zones = base.zones.clone();
        let mut sources: Vec<(usize, u32)> = (0..objects.len() as u32).map(|i| (side, i)).collect();
        let paint = |page: &Page, side: usize, shape: &Shape, number: u32| {
            let object = page.objects.get(shape.object as usize);
            let look = object.map(|_| self.looks[side][shape.object as usize]);
            let is_area = object.is_some_and(|o| matches!(o.kind, "Region" | "Fill" | "Polygon"));
            let color = color_of(look, shape.color, is_board(page), is_area)?;
            let mut shape = *shape;
            shape.color = color;
            shape.object = number;
            // Areas first, or they would cover what changed with them.
            let rank = match look {
                None => 0,
                Some(Look::Same) => 1,
                _ if is_area => 2,
                Some(Look::Left | Look::Removed) => 3,
                _ => 4,
            };
            Some((rank, shape))
        };
        for layer in &base.scene.layers {
            let shapes = layer.shapes.iter();
            let shapes = shapes.filter_map(|s| paint(base, side, s, s.object));
            scene.layers.push(scene::Layer {
                id: layer.id,
                shapes: in_order(shapes.collect()),
            });
        }
        if let (Some(old), Some(new)) = (self.old, self.new) {
            let shift = [0, 1].map(|i| (old.scene.origin[i] - new.scene.origin[i]) as f32);
            for (i, object) in old.objects.iter().enumerate() {
                if self.looks[0][i] != Look::Removed {
                    continue;
                }
                let mut object = object.clone();
                object.owner = object.owner.map(|o| self.numbers[o as usize]);
                let name = net_of(old, &old.objects[i]);
                object.net = (!name.is_empty()).then(|| {
                    let known = nets.iter().position(|n| n.name == name);
                    let at = known.unwrap_or_else(|| {
                        nets.push(Net {
                            name: name.to_owned(),
                            ..Net::default()
                        });
                        nets.len() - 1
                    });
                    nets[at].objects.push(self.numbers[i]);
                    at as u32
                });
                objects.push(object);
                sources.push((0, i as u32));
            }
            let mut places = Vec::new();
            for (at, layer) in old.scene.layers.iter().enumerate() {
                let shapes = layer.shapes.iter().filter(|s| s.object != NO_OBJECT);
                let shapes = shapes.filter_map(|s| {
                    let (rank, mut shape) = paint(old, 0, s, self.numbers[s.object as usize])?;
                    shape.shift(shift);
                    Some((rank, shape))
                });
                let shapes: Vec<_> = shapes.collect();
                let place = scene.layers.iter().position(|l| l.id == layer.id);
                let place = place.unwrap_or_else(|| {
                    scene.layers.push(scene::Layer {
                        id: layer.id,
                        shapes: Vec::new(),
                    });
                    layers.extend(old.layers.get(at).cloned());
                    scene.layers.len() - 1
                });
                places.push(place);
                if !shapes.is_empty() {
                    let base = new.scene.layers.iter().find(|l| l.id == layer.id);
                    let own = base.iter().flat_map(|l| &l.shapes);
                    let own = own.filter_map(|s| paint(new, 1, s, s.object));
                    let all = own.chain(shapes).collect();
                    scene.layers[place].shapes = in_order(all);
                }
            }
            for zone in &old.zones {
                let number = self.numbers[zone.object as usize];
                if self.looks[0][zone.object as usize] == Look::Removed {
                    let [left, bottom, right, top] = zone.bounds;
                    let [x, y] = shift;
                    zones.push(Zone {
                        object: number,
                        bounds: [left + x, bottom + y, right + x, top + y],
                        layer: zone.layer.map(|l| places[l]),
                    });
                }
            }
        }
        // What changed shall be seen, also on layers that are usually hidden.
        for (layer, info) in scene.layers.iter().zip(&mut layers) {
            let is_change = |s: &Shape| [ADDED, REMOVED, CHANGED].contains(&rgb(s.color));
            if info.group != LayerGroup::Labels && layer.shapes.iter().any(is_change) {
                info.shown = true;
                info.used = true;
            }
        }
        let area = match (self.old, self.new) {
            (Some(old), Some(new)) => scene::join(old.area, new.area),
            _ => base.area,
        };
        Page {
            name: base.name.clone(),
            component: base.component.clone(),
            description: base.description.clone(),
            scene,
            area,
            layers,
            zones,
            datum: base.datum,
            metric: base.metric,
            objects,
            nets,
            content: Box::new(Both {
                pages: [self.old.unwrap_or(base), base].map(Arc::clone),
                sources,
            }),
            hit_index: Arc::default(),
            children: Arc::default(),
        }
    }
}

fn without_color(net: &Net) -> Net {
    Net {
        name: net.name.clone(),
        objects: net.objects.clone(),
        ..Net::default()
    }
}

/// A part of a component that came or went.
fn part(object: &Object, what: &str) -> Detail {
    Detail {
        part: Some(label(object)),
        name: what.to_owned(),
        before: None,
        after: None,
    }
}

fn label(object: &Object) -> Label {
    let short = object.name.rsplit_once('-').map_or(&*object.name, |n| n.1);
    (object.kind.to_owned(), short.to_owned())
}

fn in_order(mut shapes: Vec<(u8, Shape)>) -> Vec<Shape> {
    shapes.sort_by_key(|(rank, _)| *rank);
    shapes.into_iter().map(|(_, shape)| shape).collect()
}

const fn rgb([r, g, b, _]: Color) -> [u8; 3] {
    [r, g, b]
}

/// `None` if nothing is drawn.
fn color_of(look: Option<Look>, own: Color, is_board: bool, is_area: bool) -> Option<Color> {
    let [r, g, b, opacity] = own;
    let changed = |[r, g, b]: [u8; 3]| {
        let most = if is_area { 110 } else { 255 };
        Some([r, g, b, opacity.min(most)])
    };
    match look {
        // The paper.
        None => Some(own),
        Some(Look::Hidden) => None,
        Some(Look::Added) => changed(ADDED),
        Some(Look::Changed) => changed(CHANGED),
        Some(Look::Removed | Look::Left) => changed(REMOVED),
        Some(Look::Same) => {
            let light = (u32::from(r) * 3 + u32::from(g) * 6 + u32::from(b)) / 10;
            // Close to the background, which is dark on boards and light on sheets.
            let gray = if is_board {
                40 + light / 5
            } else {
                170 + light / 3
            };
            let gray = gray.min(255) as u8;
            Some([gray, gray, gray, opacity])
        }
    }
}

/// Asks the state that an object is from.
struct Both {
    pages: [Arc<Page>; 2],
    /// Which state each object is from, and its number there.
    sources: Vec<(usize, u32)>,
}

impl PageContent for Both {
    fn properties(&self, _: &Page, object: u32) -> Vec<Section> {
        let Some(&(side, own)) = self.sources.get(object as usize) else {
            return Vec::new();
        };
        let mut sections = self.pages[side].properties(own);
        for row in sections.iter_mut().flat_map(|s| &mut s.rows) {
            // Nets have other numbers here.
            if let (Value::Choice(_), "Net") = (&row.value, &*row.name) {
                let page = &self.pages[side];
                let net = net_of(page, &page.objects[own as usize]);
                row.value = Value::Text(net.to_owned());
                row.field = None;
            }
        }
        sections
    }

    fn page_properties(&self) -> Vec<Section> {
        self.pages[1].own_properties()
    }

    fn is_group(&self, object: u32) -> bool {
        let source = self.sources.get(object as usize);
        source.is_some_and(|&(side, own)| self.pages[side].content.is_group(own))
    }

    fn solid(&self) -> crate::Solid {
        self.pages[1].solid()
    }

    fn models(&self, ids: &[String]) -> Vec<(String, crate::step::Model)> {
        self.pages[1].models(ids)
    }

    fn edges(&self) -> &[Vec<[f64; 2]>] {
        self.pages[1].content.edges()
    }
}

/// How many of each part there are, by comment and footprint.
fn bill(page: &Page, known: &[Known]) -> BTreeMap<(String, String), BTreeSet<String>> {
    // On a board the comment is a text of its own.
    let comments: HashMap<u32, &str> = page
        .objects
        .iter()
        .filter(|o| o.kind == "Comment")
        .filter_map(|o| Some((o.owner?, &*o.name)))
        .collect();
    let mut bill: BTreeMap<_, BTreeSet<_>> = BTreeMap::new();
    for (i, object) in page.objects.iter().enumerate() {
        if !is_component(object) {
            continue;
        }
        let text = |name: &str| match known[i].rows.get(name) {
            Some(Value::Text(text)) => text.clone(),
            _ => String::new(),
        };
        let on_board = comments.get(&(i as u32)).map(|c| (*c).to_owned());
        let comment = on_board.unwrap_or_else(|| text("Comment"));
        let footprint = match object.kind {
            "Part" => text("Current"),
            _ => text("Name"),
        };
        // Parts of one component count once.
        bill.entry((comment, footprint))
            .or_default()
            .insert(text("Designator"));
    }
    bill
}

fn bills(
    before: &BTreeMap<(String, String), BTreeSet<String>>,
    after: &BTreeMap<(String, String), BTreeSet<String>>,
) -> Vec<Difference> {
    let keys: BTreeSet<_> = before.keys().chain(after.keys()).collect();
    let line = |key: &(String, String)| {
        let count = |bill: &BTreeMap<_, BTreeSet<String>>| bill.get(key).map_or(0, BTreeSet::len);
        let (was, now) = (count(before), count(after));
        let change = match (was, now) {
            _ if was == now => return None,
            (0, _) => Change::Added,
            (_, 0) => Change::Removed,
            _ => Change::Modified,
        };
        let (comment, footprint) = key;
        let value = |n: usize| (n > 0).then(|| Value::Text(n.to_string()));
        let name = [comment, footprint].map(String::as_str);
        let name: Vec<_> = name.into_iter().filter(|n| !n.is_empty()).collect();
        Some(Difference {
            details: vec![Detail {
                part: None,
                name: "Quantity".to_owned(),
                before: value(was),
                after: value(now),
            }],
            ..listed(BILL, change, "Part", &name.join(", "))
        })
    };
    keys.into_iter().filter_map(line).collect()
}

fn shapes(old: &Page, new: &Page) -> Option<Difference> {
    let (before, after) = (old.content.edges(), new.content.edges());
    if before == after {
        return None;
    }
    let size = |edges: &[Vec<[f64; 2]>]| {
        let mut rows = Rows::new();
        if let Some(outline) = edges.first() {
            for (at, name) in ["Width", "Height"].into_iter().enumerate() {
                let along = outline.iter().map(|p| p[at]);
                let (low, high) =
                    along.fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(v), b.max(v)));
                rows.insert(name.to_owned(), Value::Length(high - low));
            }
        }
        let cutouts = edges.len().saturating_sub(1);
        rows.insert("Board Cutouts".to_owned(), Value::Text(cutouts.to_string()));
        rows
    };
    Some(Difference {
        details: details(&size(before), &size(after)),
        area: Some(scene::join(old.area, new.area)),
        ..listed(SHAPE, Change::Modified, "Board Shape", "")
    })
}

fn flag(on: bool) -> Value {
    Value::Flag(on)
}

fn stacks(before: &[StackLayer], after: &[StackLayer]) -> Vec<Difference> {
    let rows = |(at, layer): (usize, &StackLayer)| {
        let mut rows = Rows::new();
        let mut add = |name: &str, value: Option<Value>| {
            rows.extend(value.map(|v| (name.to_owned(), v)));
        };
        add("Position", Some(Value::Text((at + 1).to_string())));
        add("Type", Some(Value::Text(format!("{:?}", layer.kind))));
        add("Thickness", layer.thickness.map(Value::Length));
        add("Material", layer.material.clone().map(Value::Text));
        add("Dk", layer.constant.map(|v| Value::Text(v.to_string())));
        add("Df", layer.loss.map(|v| Value::Text(v.to_string())));
        add("Net", layer.net.clone().map(Value::Text));
        add("Pullback", layer.pullback.map(Value::Length));
        (layer.name.clone(), rows)
    };
    let list = |layers: &[StackLayer]| -> Vec<_> { layers.iter().enumerate().map(rows).collect() };
    let (before, after) = (list(before), list(after));
    // If a layer came or went, all others below it have another position. That says nothing.
    let has_same_names = before.iter().map(|l| &l.0).collect::<BTreeSet<_>>()
        == after.iter().map(|l| &l.0).collect();
    let mut all = by_key(STACK, "Layer", before, after);
    if !has_same_names {
        for difference in &mut all {
            difference.details.retain(|d| d.name != "Position");
        }
        all.retain(|d| d.change != Change::Modified || !d.details.is_empty());
    }
    all
}

/// What has the same name is the same. If several have it, they go by their order.
fn by_key(
    heading: &'static str,
    kind: &str,
    before: Vec<(String, Rows)>,
    after: Vec<(String, Rows)>,
) -> Vec<Difference> {
    let numbered = |list: Vec<(String, Rows)>| {
        let mut counts: HashMap<String, u32> = HashMap::new();
        let list = list.into_iter().map(|(name, rows)| {
            let count = counts.entry(name.clone()).or_default();
            *count += 1;
            ((name, *count), rows)
        });
        list.collect::<Vec<_>>()
    };
    let (before, after) = (numbered(before), numbered(after));
    let old: HashMap<_, _> = before.iter().map(|(k, r)| (k, r)).collect();
    let new: HashSet<_> = after.iter().map(|(k, _)| k).collect();
    let gone = before.iter().filter(|(k, _)| !new.contains(k));
    let gone = gone.map(|(k, _)| listed(heading, Change::Removed, kind, &k.0));
    let rest = after.iter().filter_map(|(key, rows)| {
        let Some(was) = old.get(key) else {
            return Some(listed(heading, Change::Added, kind, &key.0));
        };
        let details = details(was, rows);
        (!details.is_empty()).then(|| Difference {
            details,
            ..listed(heading, Change::Modified, kind, &key.0)
        })
    });
    gone.chain(rest).collect()
}

fn rules(before: &[DesignRule], after: &[DesignRule]) -> Vec<Difference> {
    let kinds = rule_kinds();
    let rows = |rule: &DesignRule| {
        let kind = kinds.iter().find(|k| k.name == rule.kind);
        let mut rows = Rows::new();
        rows.insert("Enabled".to_owned(), flag(rule.enabled));
        rows.insert(
            "Priority".to_owned(),
            Value::Text(rule.priority.to_string()),
        );
        rows.insert("Comment".to_owned(), Value::Text(rule.comment.clone()));
        for (at, scope) in rule.scopes.iter().enumerate() {
            let name = format!("Scope {}", at + 1);
            rows.insert(name, Value::Text(scope.clone()));
        }
        for (key, value) in &rule.fields {
            let field = kind.and_then(|k| k.fields.iter().find(|f| f.key == key));
            let name = field.map_or(&**key, |f| f.label);
            let value = match value {
                Value::Text(text) => {
                    let mut choices = field.iter().flat_map(|f| &f.choices);
                    let shown = choices.find(|c| c.0 == text);
                    Value::Text(shown.map_or(text.clone(), |c| c.1.to_owned()))
                }
                value => value.clone(),
            };
            rows.insert(name.to_owned(), value);
        }
        let label = kind.map_or(&*rule.kind, |k| k.label);
        (format!("{label}: {}", rule.name), rows)
    };
    let list = |rules: &[DesignRule]| rules.iter().map(rows).collect();
    by_key(RULES, "Rule", list(before), list(after))
}
