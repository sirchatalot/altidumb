//! One schematic sheet of KiCad as one of Altium's.

use std::collections::{BTreeMap, BTreeSet};

use altium_io::{Package, Params};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

use super::draw::At;
use super::names::{Aliases, Group as Bundle, barred, plain, unmarked};
use super::nodes::Node;
use super::settings::MIL;
use super::symbol::{self, Lettering, Symbol, is_hidden};
use crate::edit::{Fault, FieldValue};
use crate::library::Outcomes;
use crate::nets::Groups;
use crate::sheet::{self, Group, Picture, Sheet, font_in, kind};
use crate::symbol::{Item, ItemKind, Motion, NewItem, fields, raw};

/// Things that don't come out, or come out in another way, and how many.
pub(super) type Losses = BTreeMap<Loss, usize>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Loss {
    Picture,
    Table,
    Symbol,
}

/// What a sheet needs to know about its project.
pub(super) struct About<'a> {
    /// KiCad's path to this use of the sheet, which tells the designators that parts have in it.
    pub path: &'a str,
    pub project: &'a str,
    pub aliases: &'a Aliases,
    pub variables: &'a BTreeMap<String, String>,
    /// The new files of the sheets below, in the order of their symbols here.
    pub below: &'a [String],
    /// Which one it is, from 1.
    pub number: usize,
}

struct Sketch<'a> {
    file: &'a Node<'a>,
    about: &'a About<'a>,
    library: Node<'a>,
    sheet: Sheet,
    /// Width and height of the paper, in mils.
    size: At,
    pictures: Option<Vec<u8>>,
    /// Bundles of nets that are on this sheet as buses, by their names.
    bundles: BTreeMap<String, Bundle>,
    /// Everything that a port could touch by mistake: wires, buses, and the ends of pins.
    contacts: Vec<[Spot; 2]>,
    lost: Losses,
}

/// A place as whole numbers, for finding out what touches.
type Spot = (i32, i32);

fn spot([x, y]: At) -> Spot {
    // KiCad's own unit is much finer than what anyone can draw.
    // Further out than any sheet reaches, but so that the distance between two places still fits.
    let unit = |v: f64| (v * 100.0).round().clamp(-1e9, 1e9) as i32;
    (unit(x), unit(y))
}

/// Where a place in a symbol is on the sheet.
fn moved(by: &[Motion], at: At) -> At {
    let units = by
        .iter()
        .fold((raw(at[0]), raw(at[1])), |at, motion| motion.point(at));
    [units.0, units.1].map(|v| f64::from(v) / 10_000.0)
}

fn is_on([a, b]: [Spot; 2], at: Spot) -> bool {
    let wide = |v: i32| i64::from(v);
    let cross = wide(b.0 - a.0) * wide(at.1 - a.1) - wide(b.1 - a.1) * wide(at.0 - a.0);
    cross == 0
        && (a.0.min(b.0)..=a.0.max(b.0)).contains(&at.0)
        && (a.1.min(b.1)..=a.1.max(b.1)).contains(&at.1)
}

/// Width and height of a sheet of paper, in mils.
fn paper(node: Option<&Node>) -> At {
    let name = node.map_or("A4", |n| n.text(1));
    let size = match name {
        "A5" => [210.0, 148.0],
        "A3" => [420.0, 297.0],
        "A2" => [594.0, 420.0],
        "A1" => [841.0, 594.0],
        "A0" => [1189.0, 841.0],
        "A" | "USLetter" => [279.4, 215.9],
        "B" | "USLedger" => [431.8, 279.4],
        "C" => [558.8, 431.8],
        "D" => [863.6, 558.8],
        "E" => [1117.6, 863.6],
        "USLegal" => [355.6, 215.9],
        "User" => [2, 3].map(|at| node.and_then(|n| n.number(at)).unwrap_or(297.0)),
        _ => [297.0, 210.0],
    };
    let size = match node.is_some_and(|n| n.has("portrait")) {
        true => [size[1], size[0]],
        false => size,
    };
    // Whole steps of the grid, so that what was on KiCad's grid is on ours.
    size.map(|v| ((v * MIL / 100.0).ceil() * 100.0).clamp(1000.0, 60_000.0))
}

/// Altium's number for where a signal goes.
fn direction(shape: &str) -> i32 {
    match shape {
        "output" => 1,
        "input" => 2,
        "bidirectional" | "tri_state" => 3,
        _ => 0,
    }
}

fn quarters(node: &Node) -> i32 {
    let turn = node.get("at").and_then(|a| a.number(3)).unwrap_or(0.0);
    ((turn / 90.0).round() as i32).rem_euclid(4)
}

/// The sheet's file, and what was lost.
pub(super) fn sheet(file: &Node, about: &About) -> crate::Result<(Vec<u8>, Losses)> {
    let empty = Package::open(crate::sheet::new_sheet()?)?;
    let missing = || Node::read("(lib_symbols)").ok_or(Fault::Unreadable);
    let library = file.get("lib_symbols").cloned();
    let mut sketch = Sketch {
        file,
        about,
        library: library.map_or_else(missing, Ok)?,
        sheet: Sheet::load(&empty)?,
        size: paper(file.get("paper")),
        pictures: None,
        bundles: BTreeMap::new(),
        contacts: Vec::new(),
        lost: Losses::new(),
    };
    sketch.settings()?;
    sketch.draw()?;
    let mut package = empty;
    package.put(sheet::STREAM, Some(sketch.sheet.to_bytes()));
    if let Some(harnesses) = sketch.sheet.harnesses_to_bytes() {
        package.put(sheet::HARNESSES, Some(harnesses));
    }
    if let Some(pictures) = sketch.pictures {
        package.put(sheet::pictures::STORAGE, Some(pictures));
    }
    Ok((package.save()?, sketch.lost))
}

impl<'a> Sketch<'a> {
    fn place(&self, node: &Node) -> At {
        let of = |at| node.number(at).unwrap_or_default() * MIL;
        [of(1), self.size[1] - of(2)]
    }

    fn at(&self, node: &Node) -> At {
        node.get("at").map(|a| self.place(a)).unwrap_or_default()
    }

    fn lose(&mut self, what: Loss) {
        *self.lost.entry(what).or_default() += 1;
    }

    fn font(&mut self, letters: &Lettering) -> i32 {
        let Some(mut settings) = self.sheet.items[0].params() else {
            return 1;
        };
        let id = font_in(&mut settings, &letters.font(), 1);
        self.sheet.items[0].change(|p| *p = settings);
        id
    }

    /// Fills in what `${NAME}` stands for, if the project or the title block says so.
    fn said(&self, text: &str) -> String {
        let mut text = text.to_owned();
        // Variables may have others in them, but not without end.
        for _ in 0..3 {
            let mut out = String::new();
            let mut rest = text.as_str();
            while let Some((before, name, after)) = rest.split_once("${").and_then(|(b, r)| {
                let (name, after) = r.split_once('}')?;
                Some((b, name, after))
            }) {
                out += before;
                match self.about.variables.get(name) {
                    Some(value) => out += value,
                    None => out += &format!("${{{name}}}"),
                }
                rest = after;
            }
            out += rest;
            if out == text {
                break;
            }
            text = out;
        }
        text
    }

    fn add(&mut self, group: Group) -> usize {
        self.sheet.add(vec![group])[0]
    }

    fn settings(&mut self) -> Outcomes<()> {
        let normal = Lettering::of(&Node::read("(text)").ok_or(Fault::Unreadable)?).font();
        let [width, height] = self.size.map(|v| (v / 10.0) as i32);
        self.sheet.items[0].change(|p| {
            for key in ["Size1", "FontName1"] {
                fields::set(p, key, &normal.get(key).unwrap_or_default());
            }
            // KiCad's grid.
            fields::set_int(p, "SnapGridSize", 5);
            fields::set_flag(p, "UseCustomSheet", true);
            fields::set_int(p, "CustomX", width);
            fields::set_int(p, "CustomY", height);
        });
        let number = self.about.number.to_string();
        self.parameter("SheetNumber", &number);
        let Some(block) = self.file.get("title_block") else {
            return Ok(());
        };
        let named = [
            ("title", "Title"),
            ("date", "Date"),
            ("rev", "Revision"),
            ("company", "CompanyName"),
        ];
        let named = named.map(|(from, to)| (to.to_owned(), block.get(from).map(|n| n.text(1))));
        let comments = block.all("comment");
        let comments = comments.map(|c| (format!("Comment{}", plain(c.text(1))), Some(c.text(2))));
        for (name, text) in named.into_iter().chain(comments) {
            let text = plain(&unmarked(&self.said(text.unwrap_or_default())));
            if !text.is_empty() {
                self.parameter(&name, &text);
            }
        }
        Ok(())
    }

    /// Something that the title block shows.
    fn parameter(&mut self, name: &str, text: &str) {
        let mut p = Params::parse(
            b"|RECORD=41|IndexInSheet=1|OwnerPartId=-1|Color=8388608|FontID=1|IsHidden=T|UniqueID=AAAAAAAA\0",
        );
        fields::set(&mut p, "Text", text);
        fields::set(&mut p, "Name", name);
        self.add(vec![Item::text(&p)]);
    }

    fn draw(&mut self) -> Outcomes<()> {
        let file = self.file;
        // Altium draws in this order, and areas must not hide parts.
        for node in file.items().iter().filter(|n| n.items().len() > 1) {
            match node.name() {
                "polyline" | "rectangle" | "circle" | "arc" | "bezier" => {
                    let items = symbol::shape(node, &|n| self.place(n), -1)?;
                    for mut item in items {
                        item.change(|p| {
                            p.remove("IsNotAccesible");
                            fields::set(p, "IndexInSheet", "1");
                        });
                        self.add(vec![item]);
                    }
                }
                "image" => self.picture(node)?,
                "table" => self.lose(Loss::Table),
                _ => {}
            }
        }
        for (at, node) in file.all("sheet").enumerate() {
            self.sheet_symbol(node, at)?;
        }
        for node in file.all("symbol") {
            self.part(node)?;
        }
        self.buses()?;
        self.wires()?;
        for node in file.items() {
            match node.name() {
                "text" | "text_box" => self.text(node)?,
                "label" | "global_label" | "hierarchical_label" => self.label(node)?,
                "no_connect" => {
                    let group = made(ItemKind::NoErc, &[self.at(node)])?;
                    self.add(group);
                }
                _ => {}
            }
        }
        self.connectors()?;
        self.junctions()
    }

    // Parts.

    fn part(&mut self, node: &Node) -> Outcomes<()> {
        let id = node.get("lib_id").map_or("", |n| n.text(1));
        let name = node.get("lib_name").map_or(id, |n| n.text(1));
        let library = self.library.clone();
        let Some(symbol) = Symbol::find(&library, name).or_else(|| Symbol::find(&library, id))
        else {
            self.lose(Loss::Symbol);
            return Ok(());
        };
        let (reference, unit) = self.used(node);
        let style = ["convert", "body_style"]
            .iter()
            .find_map(|key| node.value(key));
        let style = style.map_or(1, |s| s as i32);
        let at = self.at(node);
        let zero = [0.0, 0.0];
        let mut motions = vec![Motion::Turn {
            quarters: quarters(node) as u8,
            around: zero,
        }];
        let mirror = node.get("mirror");
        if mirror.is_some_and(|m| m.has("x")) {
            motions.push(Motion::FlipY { around: zero });
        }
        if mirror.is_some_and(|m| m.has("y")) {
            motions.push(Motion::FlipX { around: zero });
        }
        motions.push(Motion::Move { by: at });
        let value = property(node, "Value").map_or("", |p| p.text(2)).to_owned();
        if symbol.is_power {
            return self.power(&symbol, (unit, style), &value, &motions);
        }
        let mut component = Params::parse(b"|RECORD=1\0");
        component.set("LibReference", &symbol.name);
        let description = property(node, "Description").map_or("", |p| p.text(2));
        let description = match description {
            "" => symbol.property("ki_description"),
            own => own,
        };
        if !plain(description).is_empty() {
            component.set("ComponentDescription", &plain(description));
        }
        let library = format!("{}.SchLib", symbol.library);
        for (key, value) in [
            ("PartCount", (symbol.units() + 1).to_string().as_str()),
            ("DisplayModeCount", "1"),
            ("IndexInSheet", "1"),
            ("OwnerPartId", "-1"),
            ("CurrentPartId", &unit.to_string()),
            ("LibraryPath", "*"),
            ("SourceLibraryName", &library),
            ("TargetFileName", "*"),
            ("UniqueID", "AAAAAAAA"),
            ("AreaColor", "11599871"),
            ("Color", "128"),
            ("PartIDLocked", "T"),
            ("DesignItemId", &symbol.name),
        ] {
            component.set(key, value);
        }
        let is_out = |key: &str| node.get(key).is_some_and(|n| n.text(1) == "no");
        // KiCad leaves these out of netlists. They are "Graphical" here, and the others "Standard (No BOM)".
        let kind = match () {
            () if is_out("on_board") || reference.starts_with('#') => Some("2"),
            () if is_out("in_bom") => Some("5"),
            () => None,
        };
        if let Some(kind) = kind {
            component.set("ComponentKind", kind);
        }
        for pin in symbol.pins(unit, style) {
            let at = spot(moved(&motions, pin.at));
            self.contacts.push([at, at]);
        }
        let mut group = vec![Item::text(&component)];
        group.extend(symbol.records(style, &mut |letters| self.font(letters))?);
        for item in &mut group {
            motions.iter().for_each(|motion| motion.apply(item));
        }
        group.push(self.label_of(node, "Reference", "Designator", &reference, &motions));
        let comment = plain(&unmarked(&self.said(&value)));
        group.push(self.label_of(node, "Value", "Comment", &comment, &motions));
        for own in node.all("property") {
            let (key, text) = (own.text(1), own.text(2));
            let is_known = ["Reference", "Value", "Footprint", "Description"].contains(&key);
            let text = plain(&unmarked(&self.said(text)));
            if is_known || key.starts_with("ki_") || text.is_empty() || text == "~" {
                continue;
            }
            group.push(self.label_of(node, key, &plain(key), &text, &motions));
        }
        if node.get("dnp").is_some_and(|n| n.text(1) == "yes") {
            let parameter = sheet::set_parameter(&component, "DNP", "Yes");
            group.push(parameter);
        }
        self.footprint(node, &mut group);
        self.add(group);
        Ok(())
    }

    /// The designator and unit that a part has in this use of the sheet.
    fn used(&self, node: &Node) -> (String, i32) {
        let projects = node.get("instances").map_or(&[][..], |i| i.items());
        let of = |project: &&Node| project.text(1) == self.about.project;
        let projects = projects.iter().filter(|p| p.name() == "project");
        let (own, others): (Vec<_>, Vec<_>) = projects.partition(of);
        let mut paths = own.iter().chain(&others).flat_map(|p| p.all("path"));
        let found = paths.find(|p| p.text(1) == self.about.path);
        // KiCad 6 has them all in the first sheet.
        let listed = self.file.get("symbol_instances");
        let id = node.get("uuid").map_or("", |n| n.text(1));
        let listed = || {
            listed?
                .all("path")
                .find(|p| p.text(1).ends_with(id) && !id.is_empty())
        };
        let found = found.or_else(listed);
        let reference = found.and_then(|f| f.get("reference")).map(|r| r.text(1));
        let reference = reference.or_else(|| Some(property(node, "Reference")?.text(2)));
        let unit = found.and_then(|f| f.value("unit")).or(node.value("unit"));
        let unit = unit.unwrap_or(1.0) as i32;
        (plain(reference.unwrap_or("?")), unit.max(1))
    }

    /// The record of a text that belongs to a part. Its place on the sheet is known, but how it lies is said as if the
    /// part weren't turned.
    fn label_of(&mut self, node: &Node, key: &str, name: &str, text: &str, by: &[Motion]) -> Item {
        let own = property(node, key);
        let (number, kind) = match name {
            "Designator" => (kind::DESIGNATOR, "|ReadOnlyState=1"),
            _ => (kind::PARAMETER, ""),
        };
        let record = format!(
            "|RECORD={number}|OwnerIndex=0|IndexInSheet=-1|OwnerPartId=-1|Color=8388608|FontID=1{kind}|UniqueID=AAAAAAAA\0"
        );
        let mut p = Params::parse(record.as_bytes());
        fields::set(&mut p, "Text", text);
        fields::set(&mut p, "Name", name);
        let letters = own.map(Lettering::of);
        if let (Some(own), Some(letters)) = (own, letters) {
            fields::set_int(&mut p, "FontID", self.font(&letters));
            fields::set_int(&mut p, "Orientation", quarters(own));
            fields::set_int(&mut p, "Justification", letters.anchor());
            let mut item = Item::text(&p);
            by.iter().for_each(|motion| motion.apply(&mut item));
            item.change(|p| {
                // KiCad always writes to the right or up, and never upside down.
                let turned = fields::int(p, "Orientation");
                if turned >= 2 {
                    fields::set_int(p, "Orientation", turned - 2);
                    let anchor = 8 - fields::int(p, "Justification");
                    fields::set_int(p, "Justification", anchor);
                }
                let [x, y] = self.at(own).map(raw);
                fields::set_length(p, "Location.X", x);
                fields::set_length(p, "Location.Y", y);
            });
            p = item.params().unwrap_or(p);
        }
        fields::set_flag(
            &mut p,
            "IsHidden",
            own.is_none_or(is_hidden) || text.is_empty(),
        );
        Item::text(&p)
    }

    fn footprint(&self, node: &Node, group: &mut Group) {
        let name = property(node, "Footprint").map_or("", |p| p.text(2));
        let name = name.split_once(':').map_or(name, |(_, name)| name);
        let list = group.len();
        let child = |kind: i32, owner: usize| {
            Params::parse(format!("|RECORD={kind}|OwnerIndex={owner}\0").as_bytes())
        };
        group.push(Item::text(&child(44, 0)));
        if plain(name).is_empty() {
            return;
        }
        let mut model = child(45, list);
        for (key, value) in [
            ("IndexInSheet", "-1"),
            ("ModelName", plain(name).as_str()),
            ("ModelType", "PCBLIB"),
            ("DatafileCount", "1"),
            ("ModelDatafileEntity0", &plain(name)),
            ("ModelDatafileKind0", "PCBLib"),
            ("IsCurrent", "T"),
            ("UniqueID", "AAAAAAAA"),
        ] {
            model.set(key, value);
        }
        group.push(Item::text(&model));
        group.extend([46, 48].map(|kind| Item::text(&child(kind, list + 1))));
    }

    /// Symbols for supplies are power ports here.
    fn power(
        &mut self,
        symbol: &Symbol,
        (unit, style): (i32, i32),
        value: &str,
        motions: &[Motion],
    ) -> Outcomes<()> {
        let name = barred(value);
        let drawing = symbol.drawing(unit, style).into_iter();
        let drawing: Vec<At> = drawing.map(|at| moved(motions, at)).collect();
        for pin in symbol.pins(unit, style) {
            // KiCad's flags say that a net has a supply. They name nothing.
            if pin.kind != symbol::SUPPLY || name.is_empty() || symbol.name == "PWR_FLAG" {
                continue;
            }
            let at = moved(motions, pin.at);
            let count = drawing.len().max(1) as f64;
            let sum = |axis: usize| drawing.iter().map(|p| p[axis] - at[axis]).sum::<f64>() / count;
            let [x, y] = [sum(0), sum(1)];
            let orientation = match (x.abs() > y.abs(), x > 0.0, y < 0.0) {
                (true, true, _) => 0,
                (true, false, _) => 2,
                (false, _, true) => 3,
                _ => 1,
            };
            // Altium's numbers for the signs of a supply and of ground.
            let is_ground = symbol.name.to_uppercase().contains("GND");
            let style = if is_ground { 4 } else { 2 };
            self.port(&name, at, orientation, style)?;
        }
        Ok(())
    }

    fn port(&mut self, name: &str, at: At, orientation: i32, style: i32) -> Outcomes<()> {
        let mut group = made(ItemKind::PowerPort, &[at])?;
        group[0].change(|p| {
            fields::set_int(p, "Style", style);
            fields::set_int(p, "Orientation", orientation);
            fields::set(p, "Text", name);
        });
        self.add(group);
        Ok(())
    }

    // Wires and names.

    fn lines(&self, name: &str) -> Vec<[At; 2]> {
        let all = self.file.all(name).filter_map(|w| w.get("pts"));
        let all = all.flat_map(|pts| {
            let points: Vec<At> = pts.all("xy").map(|p| self.place(p)).collect();
            points.windows(2).map(|w| [w[0], w[1]]).collect::<Vec<_>>()
        });
        all.filter(|[a, b]| spot(*a) != spot(*b)).collect()
    }

    /// KiCad has a wire for each straight part. Those that go on from each other become one.
    fn wires(&mut self) -> Outcomes<()> {
        let lines = self.lines("wire");
        self.contacts
            .extend(lines.iter().map(|line| line.map(spot)));
        for path in joined(lines) {
            // Altium keeps points past the fiftieth elsewhere.
            for from in (0..path.len() - 1).step_by(49) {
                let own: Vec<At> = path[from..].iter().take(50).copied().collect();
                let group = made(ItemKind::Wire, &own)?;
                self.add(group);
            }
        }
        Ok(())
    }

    /// Buses, and those bundles of nets that are harnesses in Altium.
    fn buses(&mut self) -> Outcomes<()> {
        let lines = self.lines("bus");
        let spots: Vec<[Spot; 2]> = lines.iter().map(|l| l.map(spot)).collect();
        self.contacts.extend(&spots);
        // Which lines hang together.
        let mut sets = Groups((0..lines.len()).collect());
        for (i, a) in spots.iter().enumerate() {
            for (j, b) in spots.iter().enumerate().take(i) {
                let touch = a.iter().any(|at| is_on(*b, *at)) || b.iter().any(|at| is_on(*a, *at));
                if touch {
                    sets.join(i, j);
                }
            }
        }
        let labels = ["label", "global_label", "hierarchical_label"];
        let labels = labels.iter().flat_map(|name| self.file.all(name));
        let entries = self.file.all("sheet").flat_map(|s| s.all("pin"));
        let mut bundled = BTreeSet::new();
        for node in labels.chain(entries) {
            let at = spot(self.at(node));
            let on = spots.iter().position(|line| is_on(*line, at));
            if let Some(bundle) = Bundle::read(node.text(1), self.about.aliases) {
                bundled.extend(on.map(|line| sets.root(line)));
                if node.name() != "pin" {
                    self.bundles.insert(bundle.name().to_owned(), bundle);
                }
            }
        }
        let is_bundle: Vec<bool> = (0..lines.len())
            .map(|line| bundled.contains(&sets.root(line)))
            .collect();
        for is_harness in [false, true] {
            let own = lines
                .iter()
                .zip(&is_bundle)
                .filter(|(_, b)| **b == is_harness);
            let kind = if is_harness {
                ItemKind::SignalHarness
            } else {
                ItemKind::Bus
            };
            for path in joined(own.map(|(line, _)| *line).collect()) {
                for from in (0..path.len() - 1).step_by(49) {
                    let own: Vec<At> = path[from..].iter().take(50).copied().collect();
                    let group = made(kind, &own)?;
                    self.add(group);
                }
            }
        }
        for node in self.file.all("bus_entry") {
            let [x, y] = self.at(node);
            let size = node.get("size");
            let by = |at| size.and_then(|s| s.number(at)).unwrap_or(2.54) * MIL;
            let to = [x + by(1), y - by(2)];
            let ends = [[x, y], to].map(spot);
            let line = spots
                .iter()
                .position(|line| ends.iter().any(|end| is_on(*line, *end)));
            // Nothing branches off a harness like this, so there it is only drawn.
            let group = if line.is_some_and(|line| is_bundle[line]) {
                made(ItemKind::Line, &[[x, y], to])?
            } else {
                let mut group = made(ItemKind::BusEntry, &[[x, y]])?;
                group[0].change(|p| {
                    fields::set_length(p, "Corner.X", raw(to[0]));
                    fields::set_length(p, "Corner.Y", raw(to[1]));
                });
                group
            };
            self.add(group);
        }
        Ok(())
    }

    fn label(&mut self, node: &Node) -> Outcomes<()> {
        let at = self.at(node);
        let bundle = Bundle::read(node.text(1), self.about.aliases);
        let name = match &bundle {
            Some(bundle) => bundle.name().to_owned(),
            None => barred(&self.said(node.text(1))),
        };
        if name.is_empty() {
            return Ok(());
        }
        let turned = quarters(node);
        match node.name() {
            "label" => self.net_label(&name, at, turned % 2, &Lettering::of(node)),
            "global_label" => {
                const ARROW: i32 = 1;
                self.port(&name, at, turned, ARROW)
            }
            _ => {
                let shape = node.get("shape").map_or("", |s| s.text(1));
                let harness = bundle.map(|b| b.kind);
                self.sheet_port(&name, at, turned, direction(shape), harness.as_deref())
            }
        }
    }

    fn net_label(&mut self, name: &str, at: At, turned: i32, letters: &Lettering) -> Outcomes<()> {
        let font = self.font(letters);
        let mut group = made(ItemKind::NetLabel, &[at])?;
        group[0].change(|p| {
            fields::set_int(p, "Orientation", turned);
            fields::set_int(p, "Justification", letters.anchor());
            fields::set_int(p, "FontID", font);
            fields::set(p, "Text", name);
        });
        self.add(group);
        Ok(())
    }

    /// A port that begins at a place and goes from there to the right, up, to the left or down. Altium's ports connect
    /// at both ends, so the other one must not touch anything.
    fn sheet_port(
        &mut self,
        name: &str,
        at: At,
        turned: i32,
        io: i32,
        harness: Option<&str>,
    ) -> Outcomes<()> {
        let letters = name.chars().filter(|c| *c != '\\').count() as f64;
        let least = ((letters * 50.0 + 150.0) / 100.0).ceil() * 100.0;
        let [dx, dy] = [[1.0, 0.0], [0.0, 1.0], [-1.0, 0.0], [0.0, -1.0]][turned as usize % 4];
        let mut widths = (0..40).map(|step| least + f64::from(step) * 50.0);
        let is_free = |width: &f64| {
            let end = spot([at[0] + dx * width, at[1] + dy * width]);
            !self.contacts.iter().any(|line| is_on(*line, end))
        };
        let width = widths.find(is_free).unwrap_or(least);
        let mut group = made(ItemKind::Port, &[at, [at[0] + width, at[1]]])?;
        group[0].change(|p| {
            // The end at the wire is the left one, which points inward for an output.
            let style = match io {
                1 => 2,
                2 => 1,
                3 => 3,
                _ => 0,
            };
            fields::set_int(p, "Style", style);
            fields::set_int(p, "IOType", io);
            fields::set(p, "Name", name);
            if let Some(harness) = harness {
                fields::set(p, "HarnessType", harness);
            }
        });
        let turn = Motion::Turn {
            quarters: turned as u8,
            around: at,
        };
        turn.apply(&mut group[0]);
        self.add(group);
        Ok(())
    }

    /// Dots where KiCad has them and Altium wouldn't put one itself, such as where two wires cross.
    fn junctions(&mut self) -> Outcomes<()> {
        self.sheet.update_junctions(&[]);
        let own = self
            .sheet
            .automatic_junctions()
            .into_iter()
            .collect::<BTreeSet<_>>();
        for node in self.file.all("junction") {
            let at = self.at(node);
            if !own.contains(&(raw(at[0]), raw(at[1]))) {
                let group = made(ItemKind::Junction, &[at])?;
                self.add(group);
            }
        }
        Ok(())
    }

    // Hierarchy.

    fn sheet_symbol(&mut self, node: &Node, at: usize) -> Outcomes<()> {
        let [x, y] = self.at(node);
        let size = node.get("size");
        let by = |at| size.and_then(|s| s.number(at)).unwrap_or(25.4) * MIL;
        let low = [x + by(1), y - by(2)];
        let mut group = made(ItemKind::SheetSymbol, &[[x, y], low])?;
        let name = ["Sheetname", "Sheet name"]
            .iter()
            .find_map(|key| property(node, key));
        let name = name.map_or(String::new(), |p| plain(&unmarked(&self.said(p.text(2)))));
        let file = self.about.below.get(at).cloned().unwrap_or_default();
        for item in &mut group {
            match item.kind() {
                kind::SHEET_NAME => item.change(|p| fields::set(p, "Text", &name)),
                kind::SHEET_FILE => item.change(|p| fields::set(p, "Text", &file)),
                _ => {}
            }
        }
        for pin in node.all("pin") {
            let bundle = Bundle::read(pin.text(1), self.about.aliases);
            let name = match &bundle {
                Some(bundle) => bundle.name().to_owned(),
                None => barred(&self.said(pin.text(1))),
            };
            let to = self.at(pin);
            let (side, along) = match quarters(pin) {
                0 => (1, y - to[1]),
                1 => (2, to[0] - x),
                2 => (0, y - to[1]),
                _ => (3, to[0] - x),
            };
            let mut p = Params::parse(
                b"|RECORD=16|OwnerIndex=0|IndexInSheet=1|OwnerPartId=-1|Color=128\
                  |AreaColor=8454143|TextColor=128|TextFontID=1|TextStyle=Full|Name=Entry\
                  |UniqueID=AAAAAAAA|Style=3|ArrowKind=Block & Triangle\0",
            );
            let step = raw(100.0);
            let along = raw(along).max(0);
            fields::set_int(&mut p, "Side", side);
            fields::set_int(&mut p, "DistanceFromTop", along / step);
            fields::set_int(&mut p, "DistanceFromTop_Frac1", along % step);
            fields::set_int(&mut p, "IOType", direction(pin.text(2)));
            fields::set(&mut p, "Name", &name);
            if let Some(bundle) = &bundle {
                fields::set(&mut p, "HarnessType", &bundle.kind);
            }
            group.push(Item::text(&p));
        }
        self.add(group);
        Ok(())
    }

    /// Nets join a bundle by their names in KiCad. In Altium they need a connector, so those come in a column beside
    /// the sheet, and have the same names.
    fn connectors(&mut self) -> Outcomes<()> {
        const WIRE: f64 = 300.0;
        const WIDTH: f64 = 400.0;
        let labels = self.file.all("label");
        let used: BTreeSet<String> = labels.map(|l| barred(&self.said(l.text(1)))).collect();
        let bundles = std::mem::take(&mut self.bundles);
        let [right, top] = self.size;
        let left = right + 900.0;
        let mut y = top - 300.0;
        let mut widest = 0.0_f64;
        for (name, bundle) in &bundles {
            let own = bundle.members.iter().map(|m| (m, bundle.net(m)));
            let own: Vec<_> = own.filter(|(_, net)| used.contains(net)).collect();
            if own.is_empty() {
                continue;
            }
            // An even number of rows puts the tip of the brace on the grid.
            let rows = (own.len() + 1).next_multiple_of(2) as f64;
            let low = y - rows * 100.0;
            let mut group = made(
                ItemKind::HarnessConnector,
                &[[left, y], [left + WIDTH, low]],
            )?;
            for item in &mut group {
                if item.kind() == kind::HARNESS_TYPE {
                    item.change(|p| fields::set(p, "Text", &bundle.kind));
                }
            }
            self.add(group);
            for (row, (member, net)) in own.iter().enumerate() {
                let at = [left + WIDTH, y - (row as f64 + 1.0) * 100.0];
                self.sheet.add_entry(&NewItem {
                    kind: ItemKind::HarnessEntry,
                    points: vec![at],
                    motions: Vec::new(),
                    fields: vec![("Name".to_owned(), FieldValue::Text((*member).clone()))],
                })?;
                let length = ((net.len() as f64 * 50.0 + 100.0) / 100.0).ceil() * 100.0;
                let end = [at[0] + WIRE.max(length), at[1]];
                widest = widest.max(end[0]);
                let wire = made(ItemKind::Wire, &[at, end])?;
                self.add(wire);
                self.net_label(net, at, 0, &NAMES)?;
            }
            let tip = [left, y - rows * 50.0];
            let start = [left - 500.0, tip[1]];
            let harness = made(ItemKind::SignalHarness, &[start, tip])?;
            self.add(harness);
            self.net_label(name, start, 0, &NAMES)?;
            y = low - 300.0;
        }
        if widest > 0.0 {
            // The sheet grows by the column, and at the bottom if that is longer.
            self.sheet.items[0].change(|p| {
                let width = ((widest + 300.0) / 10.0) as i32;
                fields::set_int(p, "CustomX", width);
            });
            let below = -(y.min(0.0) / 1000.0).floor() * 1000.0;
            if below > 0.0 {
                self.raise(below);
            }
        }
        Ok(())
    }

    /// Makes room at the bottom.
    fn raise(&mut self, by: f64) {
        self.size[1] += by;
        let up = Motion::Move { by: [0.0, by] };
        for item in &mut self.sheet.items[1..] {
            up.apply(item);
        }
        let height = (self.size[1] / 10.0) as i32;
        self.sheet.items[0].change(|p| fields::set_int(p, "CustomY", height));
    }

    // Texts and pictures.

    fn text(&mut self, node: &Node) -> Outcomes<()> {
        let text = unmarked(&self.said(node.text(1))).replace("\\n", "\n");
        let is_box = node.name() == "text_box";
        let lines = text.lines().count().max(1);
        if !is_box && lines == 1 {
            let place = |n: &Node| self.place(n);
            let letters = Lettering::of(node);
            let mut item = symbol::written(node, &place, -1, &mut |_| 1)?;
            let font = self.font(&letters);
            item.change(|p| {
                p.remove("IsNotAccesible");
                fields::set(p, "IndexInSheet", "1");
                fields::set_int(p, "FontID", font);
                fields::set(p, "Text", &plain(&text));
            });
            self.add(vec![item]);
            return Ok(());
        }
        let letters = Lettering::of(node);
        let font = self.font(&letters);
        let at = self.at(node);
        let corners = match node.get("size").filter(|_| is_box) {
            Some(size) => {
                let by = |at| size.number(at).unwrap_or(25.4) * MIL;
                [at, [at[0] + by(1), at[1] - by(2)]]
            }
            None => {
                let longest = text.lines().map(|l| l.chars().count()).max().unwrap_or(1);
                let width = longest as f64 * letters.height + 100.0;
                let height = lines as f64 * letters.height * 1.7 + 50.0;
                let share = |way: i32, size: f64| f64::from(way + 1) / 2.0 * size;
                let left = at[0] - share(letters.across, width);
                let low = at[1] - share(letters.up, height);
                [[left, low], [left + width, low + height]]
            }
        };
        let mut group = made(ItemKind::TextFrame, &corners)?;
        // Altium's numbers: centered, left, right.
        let alignment = [1, 0, 2][(letters.across + 1) as usize];
        group[0].change(|p| {
            fields::set_flag(p, "ShowBorder", is_box);
            fields::set_flag(p, "ClipToRect", false);
            fields::set_int(p, "Alignment", alignment);
            fields::set_int(p, "FontID", font);
            let lines: Vec<String> = text.lines().map(plain).collect();
            fields::set(p, "Text", &lines.join("~1"));
        });
        self.add(group);
        Ok(())
    }

    fn picture(&mut self, node: &Node) -> Outcomes<()> {
        // KiCad draws a picture with 300 dots to an inch unless it says otherwise.
        const DOT: f64 = 1000.0 / 300.0;
        let data = node.get("data").map_or(&[][..], |d| d.items());
        let text: String = data.iter().skip(1).filter_map(Node::word).collect();
        let picture = bitmap(&text)
            .and_then(|(bytes, size)| Some((Picture::new("Picture.png", bytes)?, size)));
        let Some((picture, size)) = picture else {
            self.lose(Loss::Picture);
            return Ok(());
        };
        let scale = node.value("scale").unwrap_or(1.0);
        let [x, y] = self.at(node);
        let [across, up] = size.map(|v| v * DOT * scale / 2.0);
        let (stream, name) = sheet::pictures::with(self.pictures.as_deref(), &picture)?;
        self.pictures = Some(stream);
        let corners = [[x - across, y - up], [x + across, y + up]];
        self.add(sheet::pictures::placed(&name, corners));
        Ok(())
    }
}

fn made(kind: ItemKind, points: &[At]) -> Outcomes<Group> {
    sheet::build(&NewItem {
        kind,
        points: points.to_vec(),
        motions: Vec::new(),
        fields: Vec::new(),
    })
}

/// How names at harness connectors are written.
const NAMES: Lettering = Lettering {
    height: 50.0,
    is_bold: false,
    is_italic: false,
    face: None,
    across: -1,
    up: -1,
};

fn property<'n>(node: &'n Node<'n>, key: &str) -> Option<&'n Node<'n>> {
    node.all("property").find(|p| p.text(1) == key)
}

/// Puts lines together that go on from each other, where nothing else ends.
fn joined(lines: Vec<[At; 2]>) -> Vec<Vec<At>> {
    let mut ends: BTreeMap<Spot, Vec<usize>> = BTreeMap::new();
    for (at, line) in lines.iter().enumerate() {
        for end in line {
            ends.entry(spot(*end)).or_default().push(at);
        }
    }
    let mut used = vec![false; lines.len()];
    let mut out = Vec::new();
    for start in 0..lines.len() {
        if used[start] {
            continue;
        }
        used[start] = true;
        let mut path = lines[start].to_vec();
        // Forward from the end, then the other way around.
        for _ in 0..2 {
            while let Some(last) = path.last().copied() {
                let here = &ends[&spot(last)];
                let next = here.iter().copied().find(|&i| !used[i]);
                let Some(next) = next.filter(|_| here.len() == 2) else {
                    break;
                };
                used[next] = true;
                let [a, b] = lines[next];
                path.push(if spot(a) == spot(last) { b } else { a });
            }
            path.reverse();
        }
        out.push(path);
    }
    out
}

/// A PNG picture, written as letters, as a Windows bitmap without transparency. Gives its size as well.
fn bitmap(text: &str) -> Option<(Vec<u8>, At)> {
    const LARGEST: usize = 1 << 28;
    let bytes = STANDARD.decode(text).ok()?;
    let mut decoder = png::Decoder::new(bytes.as_slice());
    decoder.set_limits(png::Limits { bytes: LARGEST });
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let size = reader.output_buffer_size();
    if size > LARGEST {
        return None;
    }
    let mut pixels = vec![0; size];
    let info = reader.next_frame(&mut pixels).ok()?;
    let samples = info.color_type.samples();
    let (width, height) = (info.width as usize, info.height as usize);
    // Rows are from the bottom up, and filled to whole words.
    let row = (width * 3).next_multiple_of(4);
    let mut out = b"BM".to_vec();
    let head = 54;
    let length = u32::try_from(head + row * height).ok()?;
    for value in [length, 0, head as u32, 40, info.width, info.height] {
        out.extend(value.to_le_bytes());
    }
    out.extend([1_u16, 24].map(u16::to_le_bytes).concat());
    for value in [0, length - head as u32, 11811, 11811, 0, 0] {
        out.extend(value.to_le_bytes());
    }
    for line in pixels.chunks_exact(info.line_size).take(height).rev() {
        for pixel in line.chunks_exact(samples).take(width) {
            let ([r, g, b], alpha) = match *pixel {
                [v] => ([v; 3], 255),
                [v, a] => ([v; 3], a),
                [r, g, b] => ([r, g, b], 255),
                [r, g, b, a] => ([r, g, b], a),
                _ => return None,
            };
            let over = |v: u8| {
                let (v, a) = (u32::from(v), u32::from(alpha));
                ((v * a + 255 * (255 - a)) / 255) as u8
            };
            out.extend([b, g, r].map(over));
        }
        out.resize(out.len() + row - width * 3, 0);
    }
    Some((out, [info.width, info.height].map(f64::from)))
}
