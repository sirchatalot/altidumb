//! Rooms, which are design rules with an outline, and classes of objects.

use std::collections::BTreeSet;

use altium_io::{Params, Record};
use serde::{Deserialize, Serialize};

use super::contour::Contour;
use super::rule::RULES;
use super::{Board, Id};
use crate::edit::{Fault, FieldValue};
use crate::footprint::{mil, region_layer_name, scientific};
use crate::library::Outcomes;
use crate::symbol::unique_id;

fn flag(on: bool) -> &'static str {
    if on { "TRUE" } else { "FALSE" }
}

const CLASSES: &str = "Classes6";
/// What rules of this kind are called, and the number in front of them and in the list of guids.
pub(crate) const KIND: &str = "RoomDefinition";
const HEAD: u8 = 22;
const GUID: u8 = 45;

/// A class of objects: those that can be named in the scope of a rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ObjectClass {
    /// Its place in the file. `None` for a new one.
    pub position: Option<usize>,
    /// 0 nets, 1 components, 3 pads, 6 differential pairs, 7 polygons. Others can't be changed.
    pub kind: i32,
    pub name: String,
    pub members: Vec<String>,
    /// Whether Altium keeps it itself, such as the class of all nets.
    pub is_system: bool,
}

/// Classes that say where components are. Altium fills them by itself.
const PLACES: [&str; 4] = [
    "Inside Board Components",
    "Outside Board Components",
    "Top Side Components",
    "Bottom Side Components",
];

/// What scopes call the classes of a kind.
fn function_of(kind: i32) -> Option<&'static str> {
    Some(match kind {
        0 => "InNetClass",
        1 => "InComponentClass",
        3 => "InPadClass",
        6 => "InDifferentialPairClass",
        7 => "InPolygonClass",
        _ => return None,
    })
}

fn read_class(position: usize, fields: &Params) -> Option<ObjectClass> {
    let is_on = |key: &str| {
        let value = fields.get(key);
        value.is_some_and(|v| v.trim().eq_ignore_ascii_case("TRUE"))
    };
    let kind = fields.get("KIND")?.trim().parse().ok()?;
    let name = fields.get("NAME").unwrap_or_default();
    Some(ObjectClass {
        position: Some(position),
        kind,
        members: (0..).map_while(|n| fields.get(&format!("M{n}"))).collect(),
        is_system: is_on("SUPERCLASS")
            || function_of(kind).is_none()
            || kind == 1 && PLACES.contains(&name.as_str()),
        name,
    })
}

/// Replaces the name of a class in a scope: `InNetClass('Old')`.
fn renamed(scope: &str, function: &str, old: &str, new: &str) -> String {
    let mut out = String::new();
    let mut rest = scope;
    let lower = |text: &str| text.to_ascii_lowercase();
    while let Some(at) = lower(rest).find(&lower(function)) {
        let after = at + function.len();
        out.push_str(&rest[..after]);
        rest = &rest[after..];
        let inside = rest.trim_start().strip_prefix('(').map(str::trim_start);
        let Some(inside) = inside.and_then(|i| i.strip_prefix('\'')) else {
            continue;
        };
        let start = rest.len() - inside.len();
        let is_old = inside
            .get(..old.len())
            .is_some_and(|name| name.eq_ignore_ascii_case(old));
        if is_old && inside[old.len()..].starts_with('\'') {
            out.push_str(&rest[..start]);
            out.push_str(new);
            rest = &rest[start + old.len()..];
        }
    }
    out + rest
}

impl Board<'_> {
    pub fn classes(&mut self) -> Outcomes<Vec<ObjectClass>> {
        if !self.has(CLASSES) {
            return Ok(Vec::new());
        }
        let items = self.list(CLASSES)?.items.iter().enumerate();
        Ok(items
            .filter_map(|(at, r)| read_class(at, &r.params()?))
            .collect())
    }

    /// Makes the classes what they should be. Those that aren't listed are removed, except Altium's
    /// own. Rules follow a class that gets another name.
    pub fn set_classes(&mut self, wanted: &[ObjectClass]) -> Outcomes<()> {
        let now = self.classes()?;
        for (at, one) in wanted.iter().enumerate() {
            let name = one.name.trim();
            if name.is_empty() {
                return Err(Fault::NoName);
            }
            let has_bad = |t: &String| t.contains(['|', '\0', '\'']);
            if has_bad(&one.name) || one.members.iter().any(has_bad) {
                return Err(Fault::Field(one.name.clone()));
            }
            let is_same =
                |o: &&ObjectClass| o.kind == one.kind && o.name.trim().eq_ignore_ascii_case(name);
            let was = |o: &ObjectClass| now.contains(o);
            if let Some(other) = wanted[..at].iter().find(is_same)
                && !(was(one) && was(other))
            {
                return Err(Fault::ClassName(one.name.clone()));
            }
        }
        let mut gone = BTreeSet::new();
        for old in now.iter().filter(|c| !c.is_system) {
            let Some(at) = old.position else { continue };
            let Some(new) = wanted.iter().find(|c| c.position == Some(at)) else {
                gone.insert(at);
                continue;
            };
            if new.members != old.members || new.name != old.name {
                self.change_fields(CLASSES, at, |fields| {
                    fields.set("NAME", &new.name);
                    set_members(fields, &new.members);
                })?;
            }
            if new.name != old.name {
                self.rename_in_scopes(old, &new.name)?;
            }
        }
        for new in wanted.iter().filter(|c| c.position.is_none()) {
            self.add_class(new.kind, &new.name, &new.members)?;
        }
        super::retain(self.list(CLASSES)?, &gone);
        Ok(())
    }

    fn rename_in_scopes(&mut self, old: &ObjectClass, new: &str) -> Outcomes<()> {
        let Some(function) = function_of(old.kind) else {
            return Ok(());
        };
        for record in &mut self.list(RULES)?.items {
            let Some(mut fields) = record.params() else {
                continue;
            };
            let mut changed = false;
            for key in ["SCOPE1EXPRESSION", "SCOPE2EXPRESSION"] {
                let scope = fields.get(key).unwrap_or_default();
                let now = renamed(&scope, function, &old.name, new);
                if now != scope {
                    fields.set(key, &now);
                    changed = true;
                }
            }
            if changed {
                record.set_params(&fields);
            }
        }
        Ok(())
    }

    fn add_class(&mut self, kind: i32, name: &str, members: &[String]) -> Outcomes<()> {
        if function_of(kind).is_none() {
            return Err(Fault::Field("Class".to_owned()));
        }
        let keepout = if self.is_newer()? {
            "KEEPOUT=FALSE|"
        } else {
            ""
        };
        let mut fields = Params::parse(
            format!(
                "{}SELECTION=FALSE|LAYER=MULTILAYER|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|\
                 {keepout}UNIONINDEX=0|NAME={name}|KIND={kind}|SUPERCLASS=FALSE|SELECTED=FALSE|\
                 SCHAUTOGENERATEDCLUSTER=FALSE|UNIQUEID={}\0",
                self.first_bar(CLASSES)?,
                unique_id()
            )
            .as_bytes(),
        );
        set_members(&mut fields, members);
        self.list(CLASSES)?.items.push(Record::from_params(&fields));
        Ok(())
    }

    /// Some files begin records with a bar.
    fn first_bar(&mut self, storage: &str) -> Outcomes<&'static str> {
        let first = self
            .list(storage)?
            .items
            .first()
            .and_then(|r| r.blocks.first());
        let has_bar = first.is_some_and(|b| b.data.starts_with(b"|"));
        Ok(if has_bar { "|" } else { "" })
    }

    /// Adds a room with an outline. Its components are those in a scope.
    pub fn add_room(&mut self, name: &str, scope: &str, points: &[[f64; 2]]) -> Outcomes<Id> {
        if points.len() < 3 {
            return Err(Fault::Points);
        }
        let rules = self.rules()?;
        if rules.iter().any(|r| r.name.eq_ignore_ascii_case(name)) {
            return Err(Fault::RuleName(name.to_owned()));
        }
        let rooms = rules.iter().filter(|r| r.kind == KIND).count();
        let keepout = if self.is_newer()? {
            "KEEPOUT=FALSE|"
        } else {
            ""
        };
        let mut text = format!(
            "{}SELECTION=FALSE|LAYER=TOP|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|{keepout}\
             UNIONINDEX=0|RULEKIND={KIND}|NETSCOPE=AnyNet|LAYERKIND=SameLayer|SCOPE1EXPRESSION={scope}|\
             SCOPE2EXPRESSION=All|NAME={name}|ENABLED=TRUE|PRIORITY={}|COMMENT=|UNIQUEID={}|\
             DEFINEDBYLOGICALDOCUMENT=FALSE",
            self.first_bar(RULES)?,
            rooms + 1,
            unique_id()
        );
        let zero = scientific(0.0);
        for (i, [x, y]) in points.iter().chain(points.first()).enumerate() {
            text += &format!(
                "|KIND{i}=0|VX{i}={}|VY{i}={}|CX{i}=0mil|CY{i}=0mil|SA{i}={zero}|EA{i}={zero}|R{i}=0mil",
                mil(*x),
                mil(*y)
            );
        }
        text += "|CONFINEMENTSTYLE=ConfineIn|FORMATCOPY=TRUE|LOCKCOMPONENTS=FALSE\0";
        let mut record = Record::from_params(&Params::parse(text.as_bytes()));
        record.head = vec![HEAD, 0];
        let list = self.list(RULES)?;
        let at = list.items.len();
        list.items.push(record);
        self.add_guid_as(GUID, at);
        Ok(Id(super::ROOM, at))
    }

    /// Adds a class of some components, and a room for it with an outline.
    pub fn add_room_for(&mut self, components: &[usize], points: &[[f64; 2]]) -> Outcomes<Id> {
        let names = components.iter().map(|c| self.designator(*c));
        let names = names.collect::<Outcomes<Vec<_>>>()?;
        let taken: BTreeSet<String> = {
            let classes = self.classes()?.into_iter().map(|c| c.name);
            let rules = self.rules()?.into_iter().map(|r| r.name);
            classes.chain(rules).map(|n| n.to_lowercase()).collect()
        };
        let mut free = (1..).map(|n| format!("RoomDefinition_{n}"));
        let name = free.find(|n| !taken.contains(&n.to_lowercase()));
        let name = name.unwrap_or_default();
        if names.is_empty() {
            return self.add_room(&name, "False", points);
        }
        self.add_class(1, &name, &names)?;
        self.add_room(&name, &format!("InComponentClass('{name}')"), points)
    }

    pub fn room_contour(&mut self, rule: usize) -> Outcomes<Contour> {
        Ok(Contour::read(&self.fields(RULES, rule)?))
    }

    pub fn change_room_contour(
        &mut self,
        rule: usize,
        change: impl FnOnce(&mut Contour) -> Outcomes<()>,
    ) -> Outcomes<()> {
        let mut contour = self.room_contour(rule)?;
        change(&mut contour)?;
        self.change_fields(RULES, rule, |fields| contour.write(fields))
    }

    pub(super) fn set_room_field(
        &mut self,
        at: usize,
        key: &str,
        value: &FieldValue,
    ) -> Outcomes<()> {
        let unknown = || Fault::Field(key.to_owned());
        let (field, text) = match (key, value) {
            ("RoomName", FieldValue::Text(name)) => {
                let name = name.trim();
                if name.is_empty() || name.contains(['|', '\0']) {
                    return Err(Fault::NoName);
                }
                let others = self.rules()?;
                let mut others = others.iter().filter(|r| r.position != Some(at));
                if others.any(|r| r.name.eq_ignore_ascii_case(name)) {
                    return Err(Fault::RuleName(name.to_owned()));
                }
                ("NAME", name.to_owned())
            }
            ("Scope", FieldValue::Text(scope)) if !scope.contains(['|', '\0']) => {
                ("SCOPE1EXPRESSION", scope.clone())
            }
            ("Layer", FieldValue::Choice(layer @ (1 | 32))) => {
                ("LAYER", region_layer_name(*layer as u8))
            }
            ("Locked", FieldValue::Flag(on)) => ("LOCKED", flag(*on).to_owned()),
            ("ComponentsLocked", FieldValue::Flag(on)) => ("LOCKCOMPONENTS", flag(*on).to_owned()),
            ("Confinement", FieldValue::Choice(0)) => ("CONFINEMENTSTYLE", "ConfineIn".to_owned()),
            ("Confinement", FieldValue::Choice(1)) => ("CONFINEMENTSTYLE", "ConfineOut".to_owned()),
            _ => return Err(unknown()),
        };
        self.change_fields(RULES, at, |fields| fields.set(field, &text))
    }
}

fn set_members(fields: &mut Params, members: &[String]) {
    let old: Vec<_> = (0..).map_while(|n| fields.get(&format!("M{n}"))).collect();
    if old == members {
        return;
    }
    let count = old.len();
    // New members go after the old ones, and before what follows them in the record.
    let last = match count {
        0 => "SUPERCLASS".to_owned(),
        n => format!("M{}", n - 1),
    };
    let keys: Vec<String> = fields.keys().collect();
    let next = keys.iter().position(|k| *k == last);
    let next = next.and_then(|i| keys.get(i + 1)).cloned();
    for (n, name) in members.iter().enumerate() {
        let key = format!("M{n}");
        match next.as_ref().filter(|_| n >= count) {
            Some(next) => fields.insert_before(next, &key, name),
            None => fields.set(&key, name),
        }
    }
    for n in members.len()..count {
        fields.remove(&format!("M{n}"));
    }
}

#[cfg(test)]
mod tests {
    use super::renamed;

    #[test]
    fn scopes_follow_a_class() {
        let scope = "InNetClass('Power') or innetclass( 'power' ) And InNetClass('Power2')";
        assert_eq!(
            renamed(scope, "InNetClass", "Power", "Supply"),
            "InNetClass('Supply') or innetclass( 'Supply' ) And InNetClass('Power2')"
        );
        assert_eq!(
            renamed("InNet('Power')", "InNetClass", "Power", "S"),
            "InNet('Power')"
        );
    }
}
