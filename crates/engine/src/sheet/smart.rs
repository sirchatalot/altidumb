//! Smart Paste: pastes copied signals as other kinds of object, and in rows and columns.

use serde::{Deserialize, Serialize};

use super::{Group, Sheet, build, kind};
use crate::edit::{Fault, FieldValue};
use crate::library::Outcomes;
use crate::symbol::{Item, ItemKind, Motion, NewItem};

/// What a signal becomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PasteAs {
    /// What it was.
    Themselves,
    NetLabels,
    Ports,
    /// A port, a wire and a net label on it for each.
    PortsAndLabels,
    /// Each as a line of text.
    TextStrings,
    /// All of them in one text frame.
    TextFrame,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SortOrder {
    /// As they are on the sheet, from the top and then from the left. Lines of text stay in order.
    Location,
    AlphaNumeric,
}

/// What to do with names such as `DATA[0..7]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SignalNames {
    Keep,
    /// One for each signal of a bus.
    ExpandBuses,
    /// One bus for signals that only differ in their number, which starts with the lowest.
    GroupLowerFirst,
    GroupHigherFirst,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PortWidth {
    Default,
    /// All as wide as the longest name needs.
    Widest,
    /// Each as wide as its name needs.
    Fit,
}

/// Copies in rows and columns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PasteArray {
    pub columns: u32,
    pub rows: u32,
    /// Between columns and between rows, in mils. They can go to the left or down.
    pub spacing: [f64; 2],
    pub increment: Increment,
    /// How much numbers grow from one copy to the next.
    pub step: i64,
    pub remove_zeros: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Increment {
    None,
    HorizontalFirst,
    VerticalFirst,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartPaste {
    /// Which kinds of copied object to paste.
    pub kinds: Vec<String>,
    /// Lines of text to make signals of, instead of what was copied here.
    pub lines: Vec<String>,
    pub paste_as: PasteAs,
    pub sort: SortOrder,
    pub names: SignalNames,
    pub port_width: PortWidth,
    /// In mils.
    pub wire_length: f64,
    pub array: Option<PasteArray>,
}

/// A copied object, for choosing among them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Copied {
    pub kind: &'static str,
    pub name: String,
    /// Whether it can become something else.
    pub is_signal: bool,
}

/// From one signal to the next below it.
const STEP: f64 = 100.0;
const PORT_WIDTH: f64 = 500.0;
/// The most copies an array can have.
const MOST: u32 = 10_000;

/// The field that says what an object is called.
fn name_field(item: &Item) -> Option<&'static str> {
    match item.kind() {
        kind::PORT | kind::SHEET_ENTRY => Some("Name"),
        kind::NET_LABEL | kind::DESIGNATOR | TEXT_STRING | TEXT_FRAME | kind::POWER => Some("Text"),
        _ => None,
    }
}

const TEXT_STRING: i32 = 4;
const TEXT_FRAME: i32 = 28;

fn describe(group: &Group) -> Option<Copied> {
    let root = group.first()?;
    let (kind, is_signal) = match root.kind() {
        kind::COMPONENT => ("Part", false),
        kind::SHEET_SYMBOL => ("Sheet Symbol", false),
        kind::POWER => ("Power Port", true),
        kind::PORT => ("Port", true),
        kind::NET_LABEL => ("Net Label", true),
        TEXT_STRING => ("Text String", true),
        TEXT_FRAME => ("Text Frame", true),
        kind::WIRE => ("Wire", false),
        kind::BUS => ("Bus", false),
        kind::JUNCTION => ("Junction", false),
        kind::NO_ERC => ("No ERC", false),
        _ => ("Other", false),
    };
    let named = match root.kind() {
        kind::COMPONENT => group.iter().find(|i| i.kind() == kind::DESIGNATOR),
        _ => Some(root),
    };
    let name = named.and_then(|item| item.params()?.get(name_field(item)?));
    Some(Copied {
        kind,
        name: name.unwrap_or_default(),
        is_signal,
    })
}

/// What was copied from a sheet.
pub(crate) fn describe_all(groups: &[Group]) -> Vec<Copied> {
    groups.iter().filter_map(describe).collect()
}

/// The names of signals, in the order they are pasted in.
fn signals(groups: &[Group], how: &SmartPaste) -> Vec<String> {
    let mut found: Vec<(String, (i32, i32))> = if how.lines.is_empty() {
        let copied = groups
            .iter()
            .filter_map(|g| Some((describe(g)?, g[0].location())));
        let wanted = copied.filter(|(c, _)| c.is_signal && how.kinds.iter().any(|k| k == c.kind));
        wanted.map(|(c, at)| (c.name, at)).collect()
    } else {
        let lines = how.lines.iter().map(|l| l.trim()).filter(|l| !l.is_empty());
        lines.map(|l| (l.to_owned(), (0, 0))).collect()
    };
    // A frame can have several lines.
    if how.lines.is_empty() {
        let split = |(text, at): (String, (i32, i32))| {
            let lines: Vec<_> = text
                .split("~1")
                .map(|l| (l.trim().to_owned(), at))
                .collect();
            lines
        };
        found = found.into_iter().flat_map(split).collect();
        found.retain(|(name, _)| !name.is_empty());
        found.sort_by_key(|(_, (x, y))| (-y, *x));
    }
    let mut names: Vec<String> = found.into_iter().map(|(name, _)| name).collect();
    if how.names == SignalNames::ExpandBuses {
        names = names.iter().flat_map(|name| expand(name)).collect();
    }
    if how.sort == SortOrder::AlphaNumeric {
        names.sort_by_cached_key(|name| crate::compile::natural(name));
    }
    match how.names {
        SignalNames::GroupLowerFirst => grouped(&names, false),
        SignalNames::GroupHigherFirst => grouped(&names, true),
        _ => names,
    }
}

/// `D[0..2]` as `D0`, `D1` and `D2`. Other names stay as they are.
fn expand(name: &str) -> Vec<String> {
    let start = name.split('[').next().unwrap_or_default();
    match crate::compile::Bus::parse(name) {
        Some(bus) => bus.numbers().map(|n| format!("{start}{n}")).collect(),
        None => vec![name.to_owned()],
    }
}

/// The part of a name before its number, and that number.
fn numbered(name: &str) -> Option<(&str, u32)> {
    let start = name.trim_end_matches(|c: char| c.is_ascii_digit());
    let number = &name[start.len()..];
    // `D01` and `D1` are different names, and a bus has only one of them.
    let is_plain = number == "0" || !number.starts_with('0');
    (!start.is_empty() && is_plain).then(|| Some((start, number.parse().ok()?)))?
}

/// Puts signals that follow each other into buses, where the first of them was.
fn grouped(names: &[String], higher_first: bool) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut done: Vec<&str> = Vec::new();
    for name in names {
        let Some((start, _)) = numbered(name) else {
            out.push(name.clone());
            continue;
        };
        if done.contains(&start) {
            continue;
        }
        done.push(start);
        let same = names.iter().filter_map(|n| numbered(n));
        let same = same.filter(|(s, _)| *s == start);
        let mut numbers: Vec<u32> = same.map(|(_, n)| n).collect();
        numbers.sort_unstable();
        numbers.dedup();
        // One bus for each run without gaps.
        for run in numbers.chunk_by(|a, b| a + 1 == *b) {
            let (first, last) = (run[0], run[run.len() - 1]);
            out.push(match (run.len(), higher_first) {
                (1, _) => format!("{start}{first}"),
                (_, false) => format!("{start}[{first}..{last}]"),
                (_, true) => format!("{start}[{last}..{first}]"),
            });
        }
    }
    out
}

/// How much room a name needs in a port, with its pointed ends.
fn room(name: &str) -> f64 {
    let text = scene::text_width(scene::Font::default(), STEP, name);
    ((text + STEP) / STEP).ceil() * STEP
}

fn text(key: &str, value: &str) -> (String, FieldValue) {
    (key.to_owned(), FieldValue::Text(value.to_owned()))
}

/// The objects to paste, once.
fn made(groups: &[Group], how: &SmartPaste) -> Outcomes<Vec<Group>> {
    if how.paste_as == PasteAs::Themselves && how.lines.is_empty() {
        let is_wanted = |g: &&Group| {
            let own = describe(g);
            own.is_some_and(|c| how.kinds.iter().any(|k| k == c.kind))
        };
        return Ok(groups.iter().filter(is_wanted).cloned().collect());
    }
    let names = signals(groups, how);
    let widest = names.iter().map(|n| room(n)).fold(STEP, f64::max);
    let mut out = Vec::new();
    let mut add = |kind, points: Vec<[f64; 2]>, fields| -> Outcomes<()> {
        out.push(build(&NewItem {
            kind,
            points,
            motions: Vec::new(),
            fields,
        })?);
        Ok(())
    };
    if how.paste_as == PasteAs::TextFrame {
        let high = STEP * (names.len() + 1) as f64;
        let all = names.join("\n");
        if !names.is_empty() {
            let corners = vec![[0.0, 0.0], [widest, high]];
            add(ItemKind::TextFrame, corners, vec![text("Text", &all)])?;
        }
        return Ok(out);
    }
    for (i, name) in names.iter().enumerate() {
        let y = -STEP * i as f64;
        let width = match how.port_width {
            PortWidth::Default => PORT_WIDTH,
            PortWidth::Widest => widest,
            PortWidth::Fit => room(name),
        };
        let port = [[0.0, y], [width, y]].to_vec();
        match how.paste_as {
            PasteAs::Ports => add(ItemKind::Port, port, vec![text("Name", name)])?,
            PasteAs::PortsAndLabels => {
                add(ItemKind::Port, port, vec![text("Name", name)])?;
                let end = width + how.wire_length.max(STEP);
                let is_bus = crate::compile::Bus::parse(name).is_some();
                let wire = if is_bus {
                    ItemKind::Bus
                } else {
                    ItemKind::Wire
                };
                add(wire, vec![[width, y], [end, y]], Vec::new())?;
                add(
                    ItemKind::NetLabel,
                    vec![[width, y]],
                    vec![text("Text", name)],
                )?;
            }
            PasteAs::TextStrings => add(ItemKind::Text, vec![[0.0, y]], vec![text("Text", name)])?,
            _ => add(ItemKind::NetLabel, vec![[0.0, y]], vec![text("Text", name)])?,
        }
    }
    Ok(out)
}

/// A name whose last number is so much higher.
fn counted(name: &str, by: i64, remove_zeros: bool) -> String {
    let start = name.trim_end_matches(|c: char| c.is_ascii_digit());
    let digits = &name[start.len()..];
    let Ok(number) = digits.parse::<i64>() else {
        return name.to_owned();
    };
    let number = number.saturating_add(by).max(0);
    let width = if remove_zeros { 0 } else { digits.len() };
    format!("{start}{number:0width$}")
}

/// Pastes onto a sheet. Returns the new records.
pub(crate) fn paste(
    sheet: &mut Sheet,
    groups: &[Group],
    how: &SmartPaste,
    motions: &[Motion],
) -> Outcomes<Vec<usize>> {
    let groups = made(groups, how)?;
    if groups.is_empty() {
        return Err(Fault::NothingCopied);
    }
    let once = PasteArray {
        columns: 1,
        rows: 1,
        spacing: [0.0; 2],
        increment: Increment::None,
        step: 0,
        remove_zeros: false,
    };
    let array = how.array.as_ref().unwrap_or(&once);
    let is_size = |n: u32| (1..=MOST).contains(&n);
    if !is_size(array.columns) || !is_size(array.rows) || array.columns * array.rows > MOST {
        return Err(Fault::Field("Paste Array".to_owned()));
    }
    let mut used: std::collections::HashSet<String> = sheet
        .items
        .iter()
        .filter(|i| i.kind() == kind::DESIGNATOR)
        .filter_map(|i| i.params()?.get("Text"))
        .map(|s| s.to_uppercase())
        .collect();
    let mut added = Vec::new();
    for row in 0..array.rows {
        for column in 0..array.columns {
            let own = sheet.add(groups.clone());
            let number = match array.increment {
                Increment::None => 0,
                Increment::HorizontalFirst => row * array.columns + column,
                Increment::VerticalFirst => column * array.rows + row,
            };
            if array.increment != Increment::None {
                let by = i64::from(number) * array.step;
                let parts: Vec<usize> = own.iter().flat_map(|r| sheet.group(*r)).collect();
                for record in parts {
                    // Supplies keep their names: the number is a voltage, if anything.
                    let item = &mut sheet.items[record];
                    let Some(field) = name_field(item).filter(|_| item.kind() != kind::POWER)
                    else {
                        continue;
                    };
                    let old = item.params().and_then(|p| p.get(field)).unwrap_or_default();
                    let mut new = counted(&old, by, array.remove_zeros);
                    // Avoid duplicate component designators already present on the sheet (#54).
                    if item.kind() == kind::DESIGNATOR {
                        let step = if array.step == 0 { 1 } else { array.step };
                        let mut guard = 0;
                        while used.contains(&new.to_uppercase()) && guard < 10_000 {
                            let next = counted(&new, step, array.remove_zeros);
                            if next == new {
                                break;
                            }
                            new = next;
                            guard += 1;
                        }
                        used.insert(new.to_uppercase());
                    }
                    if new != old {
                        item.change(|p| crate::symbol::fields::set(p, field, &new));
                    }
                }
            }
            let [x, y] = array.spacing;
            let by = [x * f64::from(column), y * f64::from(row)];
            if by != [0.0; 2] {
                sheet.transform(&own, &[Motion::Move { by }], false);
            }
            added.extend(own);
        }
    }
    sheet.transform(&added, motions, false);
    Ok(added)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buses_are_taken_apart_and_put_together() {
        assert_eq!(expand("D[0..2]"), ["D0", "D1", "D2"]);
        assert_eq!(expand("D[2..0]"), ["D2", "D1", "D0"]);
        assert_eq!(expand("CLK"), ["CLK"]);
        let names = ["A1", "CLK", "A0", "A2", "A5", "B07"].map(str::to_owned);
        assert_eq!(grouped(&names, false), ["A[0..2]", "A5", "CLK", "B07"]);
        assert_eq!(grouped(&names, true), ["A[2..0]", "A5", "CLK", "B07"]);
    }

    #[test]
    fn numbers_grow() {
        assert_eq!(counted("D7", 1, false), "D8");
        assert_eq!(counted("D07", 3, false), "D10");
        assert_eq!(counted("D07", 1, false), "D08");
        assert_eq!(counted("D07", 1, true), "D8");
        assert_eq!(counted("CLK", 1, false), "CLK");
        assert_eq!(counted("U1", -5, false), "U0");
    }
}
