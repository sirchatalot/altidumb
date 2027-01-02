//! `.kicad_pcb` files as boards.
//!
//! Copper, holes, masks, texts and the board's shape come out where they were. What Altium has no counterpart for
//! is counted and told, instead of left out in silence.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use altium_io::Package;
use i_overlay::core::overlay_rule::OverlayRule;

use super::draw::{self, At, Drawn, Frame, Lettering, Side, choice, drawn, length, point, thing};
use super::names::{barred, plain};
use super::nodes::Node;
use super::settings::{MIL, NetClass, Settings};
use super::symbol::is_hidden;
use crate::board::pour;
use crate::edit::{Fault, FieldValue};
use crate::footprint::ROUNDED_RECTANGLE;
use crate::layers;
use crate::library::Outcomes;
use crate::pcb::{
    Contour, Corner, DesignRule, Imported, ImportedPart, ImportedPolygon, LayerKind, ObjectClass,
    StackLayer, Wanted, Wired, filled, region_of,
};
use crate::symbol::ItemKind;

/// KiCad 6 was the first with the format that is described.
pub(super) const OLDEST: u32 = 20_211_014;

/// How far the ends of an outline may be from each other, in mils.
const TOGETHER: f64 = 1.0;

/// Where the lower left corner of the board goes, in mils.
const CORNER: f64 = 1000.0;

const RECTANGLE: i32 = 2;
const SLOT: i32 = 2;

/// KiCad's drawing layers, and the mechanical layer that each becomes. Bodies, outlines of parts and courtyards are
/// on 13 to 16 in the sample libraries.
const MECHANICAL: [(&str, i32); 13] = [
    ("Edge.Cuts", 1),
    ("Dwgs.User", 2),
    ("Cmts.User", 3),
    ("Eco1.User", 4),
    ("Eco2.User", 5),
    ("Margin", 6),
    ("F.Adhes", 7),
    ("B.Adhes", 8),
    ("F.Fab", 13),
    ("B.Fab", 14),
    ("F.CrtYd", 15),
    ("B.CrtYd", 16),
    ("User.1", 9),
];

/// A board from KiCad, as the contents of a `.PcbDoc` file.
pub struct ImportedBoard {
    pub bytes: Vec<u8>,
    /// What is different from the original, for the user.
    pub notes: Vec<String>,
}

/// KiCad's names are only for one sheet, unless it says otherwise.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Naming {
    #[default]
    Plain,
    /// The number of the sheet goes with names of labels.
    Numbered,
    /// Sheet entries name no nets, either.
    WithoutEntries,
}

/// What the imported sheets call the parts and nets that are on the board as well.
#[derive(Debug, Default)]
pub(super) struct Links {
    /// The ids of parts, by their designators.
    pub ids: HashMap<String, String>,
    /// The nets of pins, by designator and number.
    pub nets: HashMap<(String, String), String>,
    /// How nets have to be named so that no two have the same name.
    pub naming: Naming,
}

/// Makes a board of a `.kicad_pcb` file. `project` is the `.kicad_pro` file that belongs to it, if there is one.
pub fn board(text: &str, project: Option<&str>) -> crate::Result<ImportedBoard> {
    linked(text, project, &Links::default())
}

/// The same, with the names that the sheets have now.
pub(super) fn linked(
    text: &str,
    project: Option<&str>,
    links: &Links,
) -> crate::Result<ImportedBoard> {
    let file = Node::read(text).filter(|n| n.name() == "kicad_pcb");
    let file = file.ok_or(Fault::Unreadable)?;
    let version = file
        .get("version")
        .and_then(|v| v.text(1).parse::<u32>().ok());
    if version.is_none_or(|v| v < OLDEST) {
        return Err(Fault::OldKicad.into());
    }
    let mut reader = Reader::new(&file, project.map(Settings::read).unwrap_or_default());
    reader.read()?;
    let notes = reader.notes();
    reader.link(links);
    let empty = Package::open(crate::board_file::new_board())?;
    let bytes = filled(empty, reader.out)?.save()?;
    Ok(ImportedBoard { bytes, notes })
}

/// Things that come out in another way, or not at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Loss {
    Image,
    Model,
    Layer,
    Zone,
    Shape,
    Font,
}

struct Reader<'a> {
    file: &'a Node<'a>,
    settings: Settings,
    /// The number of each layer, by KiCad's name.
    layers: BTreeMap<String, i32>,
    copper: Vec<i32>,
    nets: BTreeMap<String, String>,
    /// The board's own margins around pads, in mils, and the part of a pad.
    mask: f64,
    paste: f64,
    paste_part: f64,
    covers_vias: [bool; 2],
    edges: Vec<Side>,
    /// Designator, number and net of each pad that has one.
    pads: Vec<(String, String, String)>,
    lost: BTreeMap<Loss, usize>,
    out: Imported,
}

impl<'a> Reader<'a> {
    fn new(file: &'a Node<'a>, settings: Settings) -> Self {
        let setup = file.get("setup");
        let size = |key: &str| setup.and_then(|s| s.value(key)).unwrap_or(0.0);
        let plot = setup.and_then(|s| s.get("pcbplotparams"));
        let open = plot.is_some_and(|p| p.has("viasonmask"));
        let covers = setup.and_then(|s| s.get("tenting"));
        let covers_vias = match covers {
            Some(sides) => ["front", "back"].map(|side| sides.has(side)),
            None => [!open; 2],
        };
        Self {
            file,
            settings,
            layers: BTreeMap::new(),
            copper: Vec::new(),
            nets: BTreeMap::new(),
            mask: size("pad_to_mask_clearance") * MIL,
            paste: size("pad_to_paste_clearance") * MIL,
            paste_part: size("pad_to_paste_clearance_ratio"),
            covers_vias,
            edges: Vec::new(),
            pads: Vec::new(),
            lost: BTreeMap::new(),
            out: Imported::default(),
        }
    }

    fn read(&mut self) -> Outcomes<()> {
        self.read_layers()?;
        for net in self.file.all("net") {
            let (number, name) = (net.text(1), net.text(2));
            if !name.is_empty() {
                self.nets.insert(number.to_owned(), name.to_owned());
                self.out.nets.insert(name.to_owned());
            }
        }
        self.read_settings();
        for node in self.file.items() {
            match node.name() {
                "footprint" => self.footprint(node)?,
                "segment" | "arc" => self.track(node)?,
                "via" => self.via(node)?,
                "gr_text" | "gr_text_box" => {
                    let things = self.text(node, Frame::default(), None)?;
                    self.out.free.extend(things);
                }
                "dimension" => self.dimension(node)?,
                "image" => self.lose(Loss::Image),
                name if name.starts_with("gr_") || name == "bezier" => {
                    let things = self.shape(node, Frame::default())?;
                    self.out.free.extend(things);
                }
                _ => {}
            }
        }
        self.zones()?;
        self.outline()?;
        self.move_to_corner();
        Ok(())
    }

    fn lose(&mut self, what: Loss) {
        *self.lost.entry(what).or_default() += 1;
    }

    fn notes(&self) -> Vec<String> {
        let about = |(what, count): (&Loss, &usize)| {
            let text = match what {
                Loss::Image => "Pictures left out",
                Loss::Model => "3D models left out, because KiCad keeps them in other files",
                Loss::Layer => "Objects left out, because there is no layer for them",
                Loss::Zone => "Rule areas left out, because there is no keepout like them",
                Loss::Shape => "Pads with a custom shape that are pads with regions now",
                Loss::Font => "Texts that have another font now",
            };
            format!("{text}: {count}")
        };
        self.lost.iter().map(about).collect()
    }

    /// Calls nets and parts what the sheets call them, so that nothing has to change when the two are compared. Nets
    /// that the sheets don't know keep their names.
    fn link(&mut self, links: &Links) {
        for part in &mut self.out.parts {
            if let Some(id) = links.ids.get(&part.wanted.designator) {
                part.wanted.id = id.clone();
            }
        }
        let mut wanted: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for (part, number, net) in &self.pads {
            let name = links.nets.get(&(part.clone(), number.clone()));
            let own = wanted.entry(net).or_default();
            own.extend(name.map(String::as_str));
        }
        let mut taken = BTreeSet::new();
        let mut names: HashMap<String, String> = HashMap::new();
        for (net, own) in &wanted {
            // If board and sheets don't agree about a net, it stays what it was.
            if let (Some(name), 1) = (own.first(), own.len())
                && taken.insert((*name).to_owned())
            {
                names.insert((*net).to_owned(), (*name).to_owned());
            }
        }
        for net in &self.out.nets {
            if !names.contains_key(net) {
                let plain = Some(barred(net)).filter(|name| !name.is_empty());
                let mut name = plain.unwrap_or_else(|| "Net".to_owned());
                while !taken.insert(name.clone()) {
                    name.push('_');
                }
                names.insert(net.clone(), name);
            }
        }
        let change = |net: &mut String| {
            if let Some(name) = names.get(net) {
                net.clone_from(name);
            }
        };
        let out = &mut self.out;
        out.nets = std::mem::take(&mut out.nets)
            .into_iter()
            .map(|n| names.get(&n).cloned().unwrap_or(n))
            .collect();
        for class in &mut out.classes {
            class.members.iter_mut().for_each(change);
        }
        let own = out.parts.iter_mut().flat_map(|p| &mut p.things);
        let wired = own.chain(&mut out.free).filter_map(|(_, net)| net.as_mut());
        wired.for_each(change);
        let poured = out.polygons.iter_mut().filter_map(|p| p.net.as_mut());
        poured.for_each(change);
    }

    // Layers.

    fn read_layers(&mut self) -> Outcomes<()> {
        let listed = self.file.get("layers").ok_or(Fault::Unreadable)?;
        let mut names: BTreeMap<&str, &str> = BTreeMap::new();
        let mut inner = Vec::new();
        for layer in listed.items().iter().skip(1) {
            let (name, own) = (layer.text(1), layer.text(3));
            names.insert(name, if own.is_empty() { name } else { own });
            let number = name.strip_prefix("In").and_then(|n| n.strip_suffix(".Cu"));
            if let Some(number) = number.and_then(|n| n.parse::<i32>().ok()) {
                inner.push((number, name));
            }
        }
        inner.sort_unstable();
        if inner.len() > 30 {
            return Err(Fault::Unreadable);
        }
        let top = ("F.Cu", layers::TOP);
        let bottom = ("B.Cu", layers::BOTTOM);
        let inner = inner.iter().zip(layers::TOP + 1..);
        let copper: Vec<(&str, i32)> = std::iter::once(top)
            .chain(inner.map(|((_, name), number)| (*name, number)))
            .chain([bottom])
            .collect();
        let others = [
            ("F.SilkS", layers::TOP_OVERLAY),
            ("B.SilkS", layers::BOTTOM_OVERLAY),
            ("F.Paste", layers::TOP_PASTE),
            ("B.Paste", layers::BOTTOM_PASTE),
            ("F.Mask", layers::TOP_SOLDER),
            ("B.Mask", layers::BOTTOM_SOLDER),
        ];
        self.copper = copper.iter().map(|(_, number)| *number).collect();
        let all = copper.iter().chain(&others);
        self.layers = all.map(|(name, n)| ((*name).to_owned(), *n)).collect();
        for name in names.keys() {
            let fixed = MECHANICAL.iter().find(|(own, _)| own == name);
            let user = name
                .strip_prefix("User.")
                .and_then(|n| n.parse::<i32>().ok());
            let number = match (fixed, user) {
                (Some((_, number)), _) => *number,
                (None, Some(n @ 2..=4)) => 8 + n,
                (None, Some(n @ 5..=20)) => 12 + n,
                _ => continue,
            };
            let layer = match number {
                1..=16 => 56 + number,
                _ => layers::HIGH_MECHANICAL + number,
            };
            self.layers.insert((*name).to_owned(), layer);
            let shown = names.get(name).copied().unwrap_or(name);
            self.out.mechanical.insert(layer, plain(shown));
        }
        let sides = [
            ("F.Adhes", "B.Adhes"),
            ("F.Fab", "B.Fab"),
            ("F.CrtYd", "B.CrtYd"),
        ];
        for (front, back) in sides {
            if let (Some(front), Some(back)) = (self.layers.get(front), self.layers.get(back)) {
                self.out.pairs.push([*front, *back]);
            }
        }
        self.out.stack = self.stack(&copper, &names);
        Ok(())
    }

    fn stack(&self, copper: &[(&str, i32)], names: &BTreeMap<&str, &str>) -> Vec<StackLayer> {
        let layer = |kind, name: &str, thickness: Option<f64>| StackLayer {
            id: None,
            kind,
            name: plain(name),
            thickness,
            material: None,
            constant: None,
            loss: None,
            net: None,
            pullback: None,
        };
        let stackup = self.file.get("setup").and_then(|s| s.get("stackup"));
        let entries: Vec<&Node> = stackup.into_iter().flat_map(|s| s.all("layer")).collect();
        let of = |name: &str| entries.iter().position(|e| e.text(1) == name);
        let size = |at: Option<usize>| entries[at?].value("thickness").map(|t| t * MIL);
        let whole = self.file.get("general").and_then(|g| g.value("thickness"));
        let between = (whole.unwrap_or(1.6) - 0.035 * copper.len() as f64).max(0.1);
        let between = between / (copper.len() - 1) as f64 * MIL;
        let mut out = vec![
            layer(LayerKind::Paste, "Top Paste", None),
            layer(LayerKind::Overlay, "Top Overlay", None),
            layer(
                LayerKind::SolderMask,
                "Top Solder",
                size(of("F.Mask")).or(Some(0.4)),
            ),
        ];
        let mut count = 0;
        for (at, (name, _)) in copper.iter().enumerate() {
            let shown = names.get(name).copied().unwrap_or(name);
            let thickness = size(of(name)).unwrap_or(1.4);
            out.push(layer(LayerKind::Signal, shown, Some(thickness)));
            let Some((next, _)) = copper.get(at + 1) else {
                break;
            };
            let span = of(name).zip(of(next)).filter(|(from, to)| from < to);
            let inside = span.map_or(&[][..], |(from, to)| &entries[from + 1..to]);
            let before = count;
            for entry in inside {
                let Some(thickness) = entry.value("thickness") else {
                    continue;
                };
                count += 1;
                let kind = match entry.get("type").map_or("", |t| t.text(1)) {
                    "core" => LayerKind::Core,
                    "prepreg" => LayerKind::Prepreg,
                    _ => LayerKind::Dielectric,
                };
                let name = format!("Dielectric {count}");
                let material = entry.get("material").map(|m| plain(m.text(1)));
                out.push(StackLayer {
                    material: material.filter(|m| !m.is_empty()),
                    constant: entry.value("epsilon_r"),
                    loss: entry.value("loss_tangent").filter(|l| *l > 0.0),
                    ..layer(kind, &name, Some(thickness * MIL))
                });
            }
            if count == before {
                count += 1;
                let name = format!("Dielectric {count}");
                out.push(layer(LayerKind::Dielectric, &name, Some(between)));
            }
        }
        out.extend([
            layer(
                LayerKind::SolderMask,
                "Bottom Solder",
                size(of("B.Mask")).or(Some(0.4)),
            ),
            layer(LayerKind::Overlay, "Bottom Overlay", None),
            layer(LayerKind::Paste, "Bottom Paste", None),
        ]);
        out
    }

    /// The numbers of the layers that an object is on.
    fn layers_of(&mut self, node: &Node) -> Vec<i32> {
        let mut names = node.words("layers");
        if names.is_empty() {
            names = node.words("layer");
            names.truncate(1);
        }
        let mut out = Vec::new();
        for name in names {
            let same = |own: &&String| match name.split_once('.') {
                Some(("*", kind)) => own.ends_with(&format!(".{kind}")),
                Some(("F&B", kind)) => **own == format!("F.{kind}") || **own == format!("B.{kind}"),
                _ => **own == name,
            };
            out.extend(self.layers.keys().filter(same).map(|own| self.layers[own]));
        }
        out.sort_unstable();
        out.dedup();
        if out.is_empty() {
            self.lose(Loss::Layer);
        }
        out
    }

    fn net_of(&self, node: &Node) -> Option<String> {
        let net = node.get("net")?;
        // Newer files only have the name.
        let name = self.nets.get(net.text(1)).map(String::as_str);
        let name = name.unwrap_or_else(|| match net.text(2) {
            "" => net.text(1),
            name => name,
        });
        self.out.nets.contains(name).then(|| name.to_owned())
    }

    // Copper.

    fn track(&mut self, node: &Node) -> Outcomes<()> {
        let net = self.net_of(node);
        let Some(line) = drawn(node) else {
            return Ok(());
        };
        for layer in self.layers_of(node) {
            let Some(side) = line.sides.first() else {
                continue;
            };
            let mut object = draw::track(*side, layer, line.width)?;
            lock(&mut object, node)?;
            self.out.free.push((object, net.clone()));
        }
        Ok(())
    }

    fn via(&mut self, node: &Node) -> Outcomes<()> {
        let at = node.get("at").map(point).ok_or(Fault::Unreadable)?;
        let size = node.value("size").unwrap_or(0.0) * MIL;
        let hole = node.value("drill").unwrap_or(0.0) * MIL;
        let covers = match node.get("tenting") {
            Some(sides) => ["front", "back"].map(|side| sides.has(side)),
            None => self.covers_vias,
        };
        let flag = |key: &str, on| (key.to_owned(), FieldValue::Flag(on));
        let fields = vec![
            length("Diameter", size),
            length("HoleSize", hole),
            flag("TentedTop", covers[0]),
            flag("TentedBottom", covers[1]),
        ];
        let mut object = thing(ItemKind::Via, vec![at], fields)?;
        let ends = self.layers_of(node);
        if let (Some(first), Some(last)) = (ends.first(), ends.last()) {
            object.shape.put(29, &[*first as u8, *last as u8]);
        }
        lock(&mut object, node)?;
        let net = self.net_of(node);
        self.out.free.push((object, net));
        Ok(())
    }

    // Drawings.

    /// The objects of something drawn. What is on the layer for the board's edge also becomes a part of its shape.
    fn shape(&mut self, node: &Node, frame: Frame) -> Outcomes<Vec<Wired>> {
        let Some(line) = drawn(node).map(|d| d.placed(frame)) else {
            return Ok(Vec::new());
        };
        let edge = self.layers.get("Edge.Cuts").copied();
        let net = self.net_of(node);
        let mut out = Vec::new();
        for layer in self.layers_of(node) {
            if Some(layer) == edge {
                self.edges.extend(&line.sides);
            }
            draw::objects(&line, layer, net.as_ref(), &mut out)?;
        }
        Ok(out)
    }

    /// Puts in what `${NAME}` stands for.
    fn resolved(&self, text: &str) -> String {
        let mut out = String::new();
        let mut rest = text;
        while let Some((before, after)) = rest.split_once("${") {
            out += before;
            let Some((name, after)) = after.split_once('}') else {
                out += "${";
                rest = after;
                continue;
            };
            let title = self.file.get("title_block");
            let titled = |key: &str| title.and_then(|t| t.get(key)).map(|t| t.text(1).to_owned());
            let value = self.settings.variables.get(name).cloned();
            let value = value.or_else(|| match name {
                "REFERENCE" => Some(".Designator".to_owned()),
                "VALUE" => Some(".Comment".to_owned()),
                "TITLE" => titled("title"),
                "ISSUE_DATE" => titled("date"),
                "REVISION" => titled("rev"),
                "COMPANY" => titled("company"),
                _ => None,
            });
            match value {
                Some(value) => out += &value,
                None => out += &format!("${{{name}}}"),
            }
            rest = after;
        }
        out + rest
    }

    /// A text in a frame. In footprints, KiCad gives the angle as it is on the board, and the place as it is in the
    /// footprint.
    fn text(&mut self, node: &Node, frame: Frame, text: Option<&str>) -> Outcomes<Vec<Wired>> {
        let mut own = node.items().iter().skip(1).filter_map(Node::word);
        let text = text.or_else(|| own.find(|w| !matches!(*w, "user" | "locked")));
        let text = self.resolved(text.unwrap_or_default());
        if is_hidden(node) || text.trim().is_empty() {
            return Ok(Vec::new());
        }
        if node
            .get("effects")
            .and_then(|e| e.get("font"))
            .is_some_and(|f| f.get("face").is_some())
        {
            self.lose(Loss::Font);
        }
        let lettering = Lettering::of(node);
        let at = match node.get("at") {
            Some(_) => text_frame(node, frame),
            // A box has its text in the corner at the top.
            None => {
                let start = node.get("start").map(point).unwrap_or_default();
                Frame {
                    at: frame.place([start[0], start[1] - lettering.height]),
                    turn: frame.turn,
                }
            }
        };
        let mut out = Vec::new();
        for layer in self.layers_of(node) {
            let things = lettering.write(&text, at, layer)?;
            out.extend(things.into_iter().map(|t| (t, None)));
        }
        Ok(out)
    }

    /// A dimension as lines and a text, because Altium has other kinds.
    fn dimension(&mut self, node: &Node) -> Outcomes<()> {
        if let Some(text) = node.get("gr_text") {
            let things = self.text(text, Frame::default(), None)?;
            self.out.free.extend(things);
        }
        let points: Vec<_> = node
            .get("pts")
            .into_iter()
            .flat_map(|p| p.all("xy"))
            .map(point)
            .collect();
        let [a, b] = points[..] else {
            return Ok(());
        };
        let style = node.get("style");
        let width = style.and_then(|s| s.value("thickness")).unwrap_or(0.1) * MIL;
        let height = node.value("height").unwrap_or(0.0) * MIL;
        let [dx, dy] = [b[0] - a[0], b[1] - a[1]];
        let size = dx.hypot(dy).max(1e-9);
        let lines = match node.get("type").map_or("", |t| t.text(1)) {
            "aligned" => {
                // To the right of the way from the first place to the second, where Y goes down.
                let by = [dy / size * height, -dx / size * height];
                let [c, d] = [a, b].map(|p| [p[0] + by[0], p[1] + by[1]]);
                vec![(a, c), (b, d), (c, d)]
            }
            "orthogonal" => {
                let is_upright = node.value("orientation") == Some(1.0);
                let [c, d] = if is_upright {
                    let x = a[0] + height;
                    [[x, a[1]], [x, b[1]]]
                } else {
                    let y = a[1] - height;
                    [[a[0], y], [b[0], y]]
                };
                vec![(a, c), (b, d), (c, d)]
            }
            _ => vec![(a, b)],
        };
        for layer in self.layers_of(node) {
            for (from, to) in lines.iter().filter(|(from, to)| from != to) {
                let object = draw::track(Side::line(*from, *to), layer, width)?;
                self.out.free.push((object, None));
            }
        }
        Ok(())
    }

    // Footprints.

    fn footprint(&mut self, node: &Node) -> Outcomes<()> {
        let at = node.get("at").ok_or(Fault::Unreadable)?;
        let frame = Frame {
            at: point(at),
            turn: at.number(3).unwrap_or(0.0),
        };
        let is_on_bottom = node.get("layer").is_some_and(|l| l.text(1) == "B.Cu");
        let (library, name) = node.text(1).split_once(':').unwrap_or(("", node.text(1)));
        let labels = [("reference", "Reference"), ("value", "Value")]
            .map(|(old, new)| self.label_of(node, old, new));
        let [(designator, name_node), (comment, comment_node)] = labels;
        let mut things = Vec::new();
        for item in node.items() {
            match item.name() {
                "pad" => {
                    if let Some(net) = self.net_of(item) {
                        self.pads
                            .push((plain(&designator), plain(item.text(1)), net));
                    }
                    self.pad(node, item, frame, &mut things)?;
                }
                "fp_text" if matches!(item.text(1), "reference" | "value") => {}
                "property" if matches!(item.text(1), "Reference" | "Value") => {}
                "property" if item.get("layer").is_some() => {
                    things.extend(self.text(item, frame, Some(item.text(2)))?);
                }
                "fp_text" | "fp_text_box" => things.extend(self.text(item, frame, None)?),
                "image" => self.lose(Loss::Image),
                "model" => self.lose(Loss::Model),
                // Lines on copper are joined below.
                name if name.starts_with("fp_") && !self.is_bare_copper(item) => {
                    things.extend(self.shape(item, frame)?);
                }
                _ => {}
            }
        }
        let bridges = self.join(node, frame, &mut things)?;
        let overlay = if is_on_bottom {
            layers::BOTTOM_OVERLAY
        } else {
            layers::TOP_OVERLAY
        };
        let label = |label: Option<&Node>, text: &str, is_designator| -> Outcomes<_> {
            let Some(own) = label else {
                let plain = Lettering::of(node);
                let label = plain.label(text, frame, overlay, is_designator)?;
                return Ok((label, false));
            };
            let layer = own.get("layer").map_or("", |l| l.text(1));
            let layer = self.layers.get(layer).copied().unwrap_or(overlay);
            let place = text_frame(own, frame);
            let label = Lettering::of(own).label(text, place, layer, is_designator)?;
            Ok((label, !is_hidden(own)))
        };
        let labels = [
            label(name_node, &designator, true)?,
            label(comment_node, &comment, false)?,
        ];
        let about = |key: &str| {
            let old = node.all("property").find(|p| p.text(1) == key);
            old.map(|p| plain(p.text(2))).filter(|t| !t.is_empty())
        };
        let description = about("Description").or_else(|| about("ki_description"));
        let attributes = node.words("attr");
        let has = |name: &str| attributes.contains(&name);
        // Altium's numbers for net ties, and for parts that aren't in lists of parts.
        let is_tie = bridges || node.get("net_tie_pad_groups").is_some();
        let kind = match (is_tie, has("exclude_from_bom")) {
            (true, false) => 3,
            (true, true) => 4,
            // Graphical: the schematic doesn't have it, and comparing doesn't take it away.
            _ if has("board_only") => 2,
            (false, true) => 5,
            _ => 0,
        };
        self.out.parts.push(ImportedPart {
            wanted: Wanted {
                designator: plain(&designator),
                comment: plain(&comment),
                description: description.unwrap_or_default(),
                footprint: plain(name),
                footprint_library: plain(library),
                kind,
                ..Wanted::default()
            },
            description: node
                .get("descr")
                .map_or(String::new(), |d| plain(d.text(1))),
            at: frame.at,
            // KiCad turns a part over along another axis.
            rotation: frame.turn + if is_on_bottom { 180.0 } else { 0.0 },
            is_on_bottom,
            is_locked: node.has("locked"),
            labels,
            things,
        });
        Ok(())
    }

    fn is_bare_copper(&self, node: &Node) -> bool {
        let layer = node.get("layer").and_then(|l| self.layers.get(l.text(1)));
        let is_copper = layer.is_some_and(|l| self.copper.contains(l));
        is_copper && node.name() != "fp_text" && self.net_of(node).is_none()
    }

    /// Drawings on copper belong to no net in KiCad, and may touch each other and one of the footprint's pads. In
    /// Altium that is a short circuit. So what touches becomes one region, with the net of its pad. Returns whether
    /// one of them connects several nets.
    fn join(&mut self, node: &Node, frame: Frame, into: &mut Vec<Wired>) -> Outcomes<bool> {
        let mut drawings: BTreeMap<i32, Vec<Vec<At>>> = BTreeMap::new();
        for item in node.items().iter().filter(|i| i.name().starts_with("fp_")) {
            if !self.is_bare_copper(item) {
                continue;
            }
            let Some(line) = drawn(item).map(|d| d.placed(frame)) else {
                continue;
            };
            for layer in self.layers_of(item) {
                drawings
                    .entry(layer)
                    .or_default()
                    .extend(draw::covered(&line));
            }
        }
        let mut bridges = false;
        for (layer, rings) in drawings {
            for area in pour::merged(&rings) {
                let mut nets = BTreeSet::new();
                for pad in node.all("pad") {
                    if !self.layers_of(pad).contains(&layer) {
                        continue;
                    }
                    let at = pad.get("at").ok_or(Fault::Unreadable)?;
                    let place = Frame {
                        at: frame.place(point(at)),
                        turn: at.number(3).unwrap_or(0.0),
                    };
                    let outline = vec![vec![PadShape::of(pad, place).outline()]];
                    let own = std::slice::from_ref(&area);
                    if !pour::combined(own, &outline, OverlayRule::Intersect).is_empty() {
                        nets.extend(self.net_of(pad));
                    }
                }
                bridges |= nets.len() > 1;
                let net = nets.pop_first().filter(|_| nets.is_empty());
                into.push((region_of(layer, &area)?, net));
            }
        }
        Ok(bridges)
    }

    /// The text of a designator or a comment, and where it is. Newer files have them as properties.
    fn label_of<'n>(
        &self,
        node: &'n Node<'n>,
        old: &str,
        new: &str,
    ) -> (String, Option<&'n Node<'n>>) {
        let text = node.all("fp_text").find(|t| t.text(1) == old);
        let property = node.all("property").find(|t| t.text(1) == new);
        let found = text.or(property);
        let content = found.map_or("", |t| t.text(2));
        (self.resolved(content), found)
    }

    fn pad(
        &mut self,
        footprint: &Node,
        node: &Node,
        frame: Frame,
        into: &mut Vec<Wired>,
    ) -> Outcomes<()> {
        let at = node.get("at").ok_or(Fault::Unreadable)?;
        let place = Frame {
            at: frame.place(point(at)),
            turn: at.number(3).unwrap_or(0.0),
        };
        let all = self.layers_of(node);
        let has = |layer: i32| all.contains(&layer);
        let pad = PadShape::of(node, place);
        let net = self.net_of(node);
        let kind = node.text(2);
        let is_through = matches!(kind, "thru_hole" | "np_thru_hole");
        let copper: Vec<i32> = all
            .iter()
            .copied()
            .filter(|l| self.copper.contains(l))
            .collect();
        if copper.is_empty() && !is_through {
            for layer in all {
                into.push((draw::region(pad.outline(), layer)?, None));
            }
            return Ok(());
        }
        let layer = match copper[..] {
            [one] if !is_through => one,
            _ => layers::MULTI,
        };
        let (sides, turn, hole) = pad.altium();
        let size = sides.iter().copied().fold(f64::MAX, f64::min);
        let (shape, corner) = match pad.form {
            Form::Round => (crate::footprint::ROUND, None),
            Form::Rounded(part) => (ROUNDED_RECTANGLE, Some((part * 200.0).round() as i32)),
            Form::Rectangle => (RECTANGLE, None),
            // The rest of it follows as regions.
            Form::Other => (crate::footprint::ROUND, None),
        };
        let flag = |key: &str, on| (key.to_owned(), FieldValue::Flag(on));
        let mut fields = vec![
            (
                "Designator".to_owned(),
                FieldValue::Text(plain(node.text(1))),
            ),
            choice("Layer", layer),
            length("SizeX", sides[0]),
            length("SizeY", sides[1]),
            choice("Shape", shape),
            (
                "Rotation".to_owned(),
                FieldValue::Angle(turn.rem_euclid(360.0)),
            ),
        ];
        fields.extend(corner.map(|c| choice("Corner", c)));
        if layer == layers::MULTI {
            fields.push(length("HoleSize", hole[1]));
            fields.push(flag("Plated", kind != "np_thru_hole"));
            if hole[0] > hole[1] {
                fields.push(choice("HoleShape", SLOT));
                fields.push(length("HoleLength", hole[0]));
            }
        }
        let margin = |key: &str| node.value(key).or_else(|| footprint.value(key));
        if let Some(margin) = margin("solder_mask_margin") {
            fields.push(length("SolderMask", margin * MIL));
        }
        let sides = [
            (layers::TOP_SOLDER, layers::TOP, "TentedTop"),
            (layers::BOTTOM_SOLDER, layers::BOTTOM, "TentedBottom"),
        ];
        for (mask, side, key) in sides {
            if (layer == side || layer == layers::MULTI) && !has(mask) {
                fields.push(flag(key, true));
            }
        }
        if layer != layers::MULTI {
            let own = margin("solder_paste_margin").map(|m| m * MIL);
            let part = margin("solder_paste_margin_ratio").unwrap_or(self.paste_part);
            let by = own.unwrap_or(self.paste) + part * size;
            if !has(layers::TOP_PASTE) && !has(layers::BOTTOM_PASTE) {
                // Nothing is left of it.
                fields.push(length("PasteMask", -size / 2.0));
            } else if (by - self.paste).abs() > 1e-6 {
                fields.push(length("PasteMask", by));
            }
        }
        // A hole beside the middle of its pad: the record is about the hole.
        let center = if layer == layers::MULTI {
            place.at
        } else {
            pad.center
        };
        let mut object = thing(ItemKind::Pad, vec![center], fields)?;
        if layer == layers::MULTI && pad.center != place.at {
            let by = [pad.center[0] - place.at[0], pad.center[1] - place.at[1]];
            let straight = Frame {
                at: [0.0; 2],
                turn: -turn,
            };
            object.shape.set_hole_offset(straight.place(by));
        }
        into.push((object, net.clone()));
        if let Form::Other = pad.form {
            self.lose(Loss::Shape);
            let own = pad.rest(node);
            let wired = |layer: &i32| {
                if *layer <= layers::BOTTOM {
                    net.as_ref()
                } else {
                    None
                }
            };
            for layer in &all {
                for part in &own {
                    draw::objects(part, *layer, wired(layer), into)?;
                }
            }
        }
        Ok(())
    }

    // Areas.

    fn zones(&mut self) -> Outcomes<()> {
        let inside = self.file.all("footprint").flat_map(|f| f.all("zone"));
        let mut zones: Vec<&Node> = self.file.all("zone").chain(inside).collect();
        // Those with the highest number are filled first. Altium begins with the lowest.
        let priority = |zone: &&Node| -zone.value("priority").unwrap_or(0.0) as i64;
        zones.sort_by_key(priority);
        let mut names = BTreeSet::new();
        for zone in zones {
            let Some(outline) = zone.get("polygon").and_then(|p| corners(p)) else {
                continue;
            };
            let layers = self.layers_of(zone);
            if let Some(keepout) = zone.get("keepout") {
                self.keepout(keepout, &outline, &layers)?;
                continue;
            }
            let net = self.net_of(zone);
            for layer in layers {
                let filled = zone.all("filled_polygon");
                let filled = filled.filter(|f| {
                    let own = f.get("layer").map_or("", |l| l.text(1));
                    self.layers.get(own) == Some(&layer)
                });
                let rings: Vec<_> = filled.filter_map(corners).collect();
                // Holes are joined to the outside by a cut, which goes away here.
                let areas = (!rings.is_empty()).then(|| pour::merged(&rings));
                if !self.copper.contains(&layer) {
                    for area in areas.into_iter().flatten().flatten().take(1) {
                        self.out.free.push((draw::region(area, layer)?, None));
                    }
                    continue;
                }
                let given = zone.get("name").map_or(String::new(), |n| plain(n.text(1)));
                let base = match (given.is_empty(), &net) {
                    (false, _) => given,
                    (true, Some(net)) => plain(net),
                    (true, None) => "Polygon".to_owned(),
                };
                let mut name = base.clone();
                for number in 2.. {
                    if names.insert(name.to_uppercase()) {
                        break;
                    }
                    name = format!("{base} {number}");
                }
                self.area_rules(zone, &name);
                self.out.polygons.push(ImportedPolygon {
                    name,
                    layer,
                    net: net.clone(),
                    outline: outline.clone(),
                    copper: areas,
                });
            }
        }
        Ok(())
    }

    fn keepout(&mut self, node: &Node, outline: &[At], layers: &[i32]) -> Outcomes<()> {
        let keeps = |what: &str| node.get(what).is_some_and(|n| n.text(1) == "not_allowed");
        let pads = keeps("pads");
        let fields = [
            ("KeepoutVias", keeps("vias")),
            ("KeepoutTracks", keeps("tracks")),
            ("KeepoutCopper", keeps("copperpour")),
            ("KeepoutSmdPads", pads),
            ("KeepoutThPads", pads),
        ];
        if !fields.iter().any(|(_, on)| *on) {
            self.lose(Loss::Zone);
            return Ok(());
        }
        let is_everywhere = self.copper.iter().all(|l| layers.contains(l));
        let own: Vec<i32> = if is_everywhere {
            vec![layers::KEEP_OUT]
        } else {
            let copper = layers.iter().filter(|l| self.copper.contains(l));
            copper.copied().collect()
        };
        for layer in own {
            let mut object = draw::region(outline.to_vec(), layer)?;
            object.shape.set_field("Keepout", &FieldValue::Flag(true))?;
            for (key, on) in fields {
                object.shape.set_field(key, &FieldValue::Flag(on))?;
            }
            self.out.free.push((object, None));
        }
        Ok(())
    }

    /// How a polygon keeps away from other copper, and how it is connected to pads.
    fn area_rules(&mut self, zone: &Node, name: &str) {
        let scope = format!("InNamedPolygon('{}')", name.replace('\'', ""));
        let connect = zone.get("connect_pads");
        let size =
            |node: Option<&Node>, key: &str| node.and_then(|n| n.value(key)).map(|v| v * MIL);
        let clearance = size(connect, "clearance").unwrap_or(0.0);
        let fill = zone.get("fill");
        let gap = size(fill, "thermal_gap").unwrap_or(20.0);
        let width = size(fill, "thermal_bridge_width").unwrap_or(20.0);
        let how = connect.map_or("", |c| c.text(1));
        let (pads, holes) = match how {
            "yes" | "full" => ("Direct", "Direct"),
            "no" => ("NoConnect", "NoConnect"),
            "thru_hole_only" => ("Direct", "Relief"),
            _ => ("Relief", "Relief"),
        };
        let text = |key: &str, value: &str| (key.to_owned(), FieldValue::Text(value.to_owned()));
        if clearance > 0.0 {
            let gap = vec![length("GAP", clearance)];
            self.add_rule("Clearance", &scope, gap);
        }
        let connected = vec![
            text("CONNECTSTYLE", pads),
            length("AIRGAPWIDTH", gap),
            length("RELIEFCONDUCTORWIDTH", width),
            text("THPAD.CONNECTSTYLE", holes),
            length("THPAD.AIRGAPWIDTH", gap),
            length("THPAD.RELIEFCONDUCTORWIDTH", width),
            text(
                "VIA.CONNECTSTYLE",
                if pads == "NoConnect" { pads } else { "Direct" },
            ),
        ];
        self.add_rule("PolygonConnect", &scope, connected);
    }

    /// Adds a rule, or its scope to one that says the same.
    fn add_rule(&mut self, kind: &str, scope: &str, fields: Vec<(String, FieldValue)>) {
        let same =
            |r: &&mut DesignRule| r.kind == kind && r.fields == fields && r.scopes[0] != "All";
        if let Some(rule) = self.out.rules.iter_mut().find(same) {
            rule.scopes[0] += &format!(" Or {scope}");
            return;
        }
        let number = self.out.rules.iter().filter(|r| r.kind == kind).count();
        self.out.rules.push(DesignRule {
            position: None,
            kind: kind.to_owned(),
            name: format!("{kind}_{}", number + 1),
            comment: String::new(),
            unique_id: String::new(),
            enabled: true,
            priority: 0,
            scopes: [scope.to_owned(), "All".to_owned()],
            fields,
        });
    }

    // Rules.

    fn read_settings(&mut self) {
        let settings = self.settings.clone();
        for class in settings.classes.iter().skip(1) {
            let nets = self.out.nets.iter();
            let own = nets.filter(|n| settings.class_of(n) == Some(class.name.as_str()));
            self.out.classes.push(ObjectClass {
                position: None,
                kind: 0,
                name: plain(&class.name),
                members: own.cloned().collect(),
                is_system: false,
            });
        }
        let smallest = settings.limit("min_track_width");
        let hole = settings.limit("min_through_hole_diameter");
        let base = settings.classes.first().cloned().unwrap_or_default();
        let sizes = |class: &NetClass| {
            let width = class.width.or(base.width).unwrap_or(8.0);
            let via = class.via.or(base.via).unwrap_or(30.0);
            let drill = class.hole.or(base.hole).unwrap_or(15.0);
            let pair = class.pair_width.or(base.pair_width).unwrap_or(width);
            let gap = class.pair_gap.or(base.pair_gap).unwrap_or(8.0);
            let least = smallest.unwrap_or(width).min(width);
            let most: f64 = 200.0;
            [
                vec![
                    length("MINLIMIT", least),
                    length("PREFEREDWIDTH", width),
                    length("MAXLIMIT", most.max(width)),
                ],
                vec![
                    length(
                        "MINWIDTH",
                        settings.limit("min_via_diameter").unwrap_or(via).min(via),
                    ),
                    length("MAXWIDTH", most.max(via)),
                    length("WIDTH", via),
                    length("MINHOLEWIDTH", hole.unwrap_or(drill).min(drill)),
                    length("MAXHOLEWIDTH", most.max(drill)),
                    length("HOLEWIDTH", drill),
                ],
                vec![
                    length("MINLIMIT", gap.min(pair)),
                    length("MOSTFREQGAP", gap),
                    length("MAXLIMIT", most.max(gap)),
                ],
            ]
        };
        let kinds = ["Width", "RoutingVias", "DiffPairsRouting"];
        // The classes with the largest clearance come first, because the larger of two counts.
        let mut classes: Vec<&NetClass> = settings.classes.iter().skip(1).collect();
        classes.sort_by(|a, b| {
            b.clearance
                .partial_cmp(&a.clearance)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let base_gap = base.clearance.unwrap_or(8.0);
        for class in classes {
            let scope = format!("InNetClass('{}')", plain(&class.name));
            if let Some(gap) = class.clearance {
                self.add_rule("Clearance", &scope, vec![length("GAP", gap)]);
                if gap < base_gap
                    && let Some(rule) = self.out.rules.last_mut()
                {
                    rule.scopes[1].clone_from(&scope);
                }
            }
            for (kind, fields) in kinds.into_iter().zip(sizes(class)) {
                self.add_rule(kind, &scope, fields);
            }
        }
        let mut all = vec![("Clearance", vec![length("GAP", base_gap)])];
        all.extend(kinds.into_iter().zip(sizes(&base)));
        let limit = |kind: &'static str, field: &str, name: &str| {
            Some((kind, vec![length(field, settings.limit(name)?)]))
        };
        let holes = hole.map(|least| {
            let most = 400.0;
            (
                "HoleSize",
                vec![length("MINLIMIT", least), length("MAXLIMIT", most)],
            )
        });
        all.extend(
            [
                holes,
                limit("MinimumAnnularRing", "MINIMUMRING", "min_via_annular_width"),
                limit("HoleToHoleClearance", "GAP", "min_hole_to_hole"),
                limit("BoardOutlineClearance", "GAP", "min_copper_edge_clearance"),
            ]
            .into_iter()
            .flatten(),
        );
        // Without these, the rules of the empty board would find what nobody asked for. KiCad keeps parts apart by their
        // courtyards, which may touch.
        let silk = settings.limit("min_silk_clearance").unwrap_or(0.0);
        let sliver = self
            .file
            .get("setup")
            .and_then(|s| s.value("solder_mask_min_width"));
        all.extend([
            (
                "SilkToSolderMaskClearance",
                vec![length("MINSILKSCREENTOMASKGAP", silk)],
            ),
            (
                "SilkToSilkClearance",
                vec![length("SILKTOSILKCLEARANCE", silk)],
            ),
            (
                "MinimumSolderMaskSliver",
                vec![length("MINSOLDERMASKWIDTH", sliver.unwrap_or(0.0) * MIL)],
            ),
            (
                "ComponentClearance",
                vec![length("GAP", 0.0), length("VERTICALGAP", 0.0)],
            ),
        ]);
        all.push(("SolderMaskExpansion", vec![length("EXPANSION", self.mask)]));
        all.push(("PasteMaskExpansion", vec![length("EXPANSION", self.paste)]));
        for (kind, fields) in all {
            self.add_rule(kind, "All", fields);
        }
    }

    // The board's shape.

    fn outline(&mut self) -> Outcomes<()> {
        let mut rings = rings(std::mem::take(&mut self.edges));
        let size = |ring: &Vec<Side>| area(ring).abs();
        rings.sort_by(|a, b| size(b).total_cmp(&size(a)));
        let mut rings = rings.into_iter();
        let Some(outer) = rings.next() else {
            return Ok(());
        };
        let corner = |s: &Side| Corner {
            at: s.from,
            sweep: s.sweep,
        };
        self.out.shape = Some(Contour {
            corners: outer.iter().map(corner).collect(),
        });
        for ring in rings {
            let points: Vec<At> = ring.iter().flat_map(|s| s.points()).collect();
            let hole = thing(ItemKind::BoardCutout, points, Vec::new())?;
            self.out.free.push((hole, None));
        }
        Ok(())
    }

    /// KiCad's sheet has its zero at the top left. This puts the board where new boards are, and its origin to the
    /// place that was chosen for drill files, or else to the board's lower left corner.
    fn move_to_corner(&mut self) {
        use crate::symbol::Motion;
        let border = self.out.shape.as_ref().map(Contour::points);
        let places = border.unwrap_or_else(|| self.out.parts.iter().map(|p| p.at).collect());
        let least = |axis: usize| places.iter().map(|p| p[axis]).reduce(f64::min);
        let [x, y] = [0, 1].map(|axis| CORNER - least(axis).unwrap_or(0.0));
        let by = [x, y];
        let motion = Motion::Move { by };
        let moved = |at: &mut At| *at = [at[0] + x, at[1] + y];
        for part in &mut self.out.parts {
            moved(&mut part.at);
            part.labels.iter_mut().for_each(|(l, _)| l.apply(motion));
            part.things.iter_mut().for_each(|(t, _)| t.apply(motion));
        }
        self.out.free.iter_mut().for_each(|(t, _)| t.apply(motion));
        for polygon in &mut self.out.polygons {
            polygon.outline.iter_mut().for_each(moved);
            let areas = polygon.copper.iter_mut().flatten();
            areas.flatten().flatten().for_each(moved);
        }
        if let Some(shape) = &mut self.out.shape {
            shape.corners.iter_mut().for_each(|c| moved(&mut c.at));
        }
        let origin = self
            .file
            .get("setup")
            .and_then(|s| s.get("aux_axis_origin"));
        self.out.datum = origin.map_or([CORNER; 2], |o| {
            let [ox, oy] = point(o);
            [ox + x, oy + y]
        });
    }
}

fn text_frame(node: &Node, frame: Frame) -> Frame {
    let at = node.get("at");
    Frame {
        at: frame.place(at.map(point).unwrap_or_default()),
        turn: at.and_then(|a| a.number(3)).unwrap_or(0.0),
    }
}

fn lock(object: &mut crate::pcb::Thing, node: &Node) -> Outcomes<()> {
    if node.has("locked") {
        object.shape.set_field("Locked", &FieldValue::Flag(true))?;
    }
    Ok(())
}

fn corners(node: &Node) -> Option<Vec<At>> {
    let points: Vec<_> = node.get("pts")?.all("xy").map(point).collect();
    (points.len() >= 3).then_some(points)
}

/// Twice the area inside of an outline.
fn area(ring: &[Side]) -> f64 {
    let points: Vec<At> = ring.iter().flat_map(|s| s.points()).collect();
    let next = points.iter().cycle().skip(1);
    points
        .iter()
        .zip(next)
        .map(|(a, b)| a[0] * b[1] - a[1] * b[0])
        .sum()
}

/// Puts sides together that touch, and returns those that close.
fn rings(mut sides: Vec<Side>) -> Vec<Vec<Side>> {
    let away = |a: At, b: At| (a[0] - b[0]).hypot(a[1] - b[1]);
    sides.retain(|s| s.sweep != 0.0 || away(s.from, s.to) > 1e-3);
    let mut out = Vec::new();
    while let Some(first) = sides.pop() {
        let mut ring = vec![first];
        loop {
            let end = ring.last().map_or(first.to, |s| s.to);
            if away(end, first.from) <= TOGETHER {
                out.push(ring);
                break;
            }
            let near = |s: &Side| away(s.from, end).min(away(s.to, end));
            let next =
                (0..sides.len()).min_by(|a, b| near(&sides[*a]).total_cmp(&near(&sides[*b])));
            let Some(next) = next.filter(|n| near(&sides[*n]) <= TOGETHER) else {
                break;
            };
            let side = sides.swap_remove(next);
            let is_turned = away(side.to, end) < away(side.from, end);
            ring.push(if is_turned { side.turned() } else { side });
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Form {
    Round,
    Rectangle,
    /// With the radius of the corners as a part of the shorter side.
    Rounded(f64),
    /// One that a pad in Altium can't have.
    Other,
}

/// A pad as KiCad has it.
struct PadShape {
    /// The middle of its copper. The hole may be somewhere else.
    center: At,
    turn: f64,
    size: [f64; 2],
    form: Form,
    hole: [f64; 2],
}

impl PadShape {
    fn of(node: &Node, place: Frame) -> Self {
        let size = node.get("size");
        let size = [1, 2].map(|at| size.and_then(|s| s.number(at)).unwrap_or(0.0) * MIL);
        let drill = node.get("drill");
        let numbers: Vec<f64> = drill
            .into_iter()
            .flat_map(Node::items)
            .filter_map(|n| n.word()?.parse().ok())
            .filter(|n: &f64| n.abs() < 1e6)
            .collect();
        let hole = match numbers[..] {
            [one] => [one; 2],
            [x, y, ..] => [x, y],
            [] => [0.0; 2],
        };
        let offset = drill.and_then(|d| d.get("offset")).map(point);
        let ratio = node.value("roundrect_rratio").unwrap_or(0.0);
        let is_cut =
            node.value("chamfer_ratio").is_some_and(|r| r > 0.0) && node.get("chamfer").is_some();
        let form = match node.text(3) {
            "circle" | "oval" => Form::Round,
            "rect" => Form::Rectangle,
            "roundrect" if is_cut => Form::Other,
            "roundrect" if ratio > 0.0 => Form::Rounded(ratio.min(0.5)),
            "roundrect" => Form::Rectangle,
            "trapezoid" if node.get("rect_delta").is_none() => Form::Rectangle,
            _ => Form::Other,
        };
        Self {
            center: place.place(offset.unwrap_or_default()),
            turn: place.turn,
            size: if node.text(3) == "circle" {
                [size[0]; 2]
            } else {
                size
            },
            form,
            hole: hole.map(|h| h * MIL),
        }
    }

    /// The size, angle and hole for a pad in Altium, where a slot goes along X. Those that go along Y are turned.
    fn altium(&self) -> ([f64; 2], f64, [f64; 2]) {
        let [x, y] = self.size;
        let size = match self.form {
            Form::Other => [x.min(y); 2],
            _ => [x, y],
        };
        if self.hole[1] > self.hole[0] {
            let turned = [self.hole[1], self.hole[0]];
            return ([size[1], size[0]], self.turn + 90.0, turned);
        }
        (size, self.turn, self.hole)
    }

    fn frame(&self) -> Frame {
        Frame {
            at: self.center,
            turn: self.turn,
        }
    }

    /// The points around it, for layers where it isn't a pad.
    fn outline(&self) -> Vec<At> {
        let [x, y] = self.size.map(|s| s / 2.0);
        let radius = match self.form {
            Form::Round => x.min(y),
            Form::Rounded(part) => part * 2.0 * x.min(y),
            _ => 0.0,
        };
        let corners = [
            (1.0, 1.0, 0.0),
            (-1.0, 1.0, 90.0),
            (-1.0, -1.0, 180.0),
            (1.0, -1.0, 270.0),
        ];
        let mut out: Vec<At> = Vec::new();
        for (sx, sy, start) in corners {
            let middle = [sx * (x - radius), sy * (y - radius)];
            let steps = if radius > 0.0 { 12 } else { 0 };
            for step in 0..=steps {
                let turn = start
                    + if steps > 0 {
                        90.0 * f64::from(step) / 12.0
                    } else {
                        0.0
                    };
                let at = Frame { at: middle, turn }.place([radius, 0.0]);
                let at = self.frame().place(at);
                if out
                    .last()
                    .is_none_or(|last| (last[0] - at[0]).hypot(last[1] - at[1]) > 1e-3)
                {
                    out.push(at);
                }
            }
        }
        out
    }

    /// What a pad with its own shape has apart from the round middle that stands for it.
    fn rest(&self, node: &Node) -> Vec<Drawn> {
        let area = |points: Vec<At>| {
            let next = points.iter().cycle().skip(1);
            Drawn {
                sides: points
                    .iter()
                    .zip(next)
                    .map(|(a, b)| Side::line(*a, *b))
                    .collect(),
                is_filled: true,
                width: 0.0,
            }
        };
        let [x, y] = self.size.map(|s| s / 2.0);
        match node.text(3) {
            "custom" => {
                let own = node.get("primitives").map_or(&[][..], Node::items);
                let mut out: Vec<Drawn> = own
                    .iter()
                    .filter_map(drawn)
                    .map(|d| d.placed(self.frame()))
                    .collect();
                let anchor = node.get("options").and_then(|o| o.get("anchor"));
                if anchor.is_some_and(|a| a.text(1) == "rect") {
                    let corners = [[-x, -y], [x, -y], [x, y], [-x, y]];
                    out.push(area(corners.map(|c| self.frame().place(c)).to_vec()));
                }
                out
            }
            "trapezoid" => {
                // How much longer one side is than the other, up and across.
                let delta = node.get("rect_delta");
                let [dy, dx] =
                    [1, 2].map(|at| delta.and_then(|d| d.number(at)).unwrap_or(0.0) * MIL / 2.0);
                let corners = [
                    [-x + dx, -y - dy],
                    [x - dx, -y + dy],
                    [x + dx, y - dy],
                    [-x - dx, y + dy],
                ];
                vec![area(corners.map(|c| self.frame().place(c)).to_vec())]
            }
            _ => {
                let cut = node.value("chamfer_ratio").unwrap_or(0.0) * 2.0 * x.min(y);
                let cuts = node.words("chamfer");
                let corners = [
                    ("bottom_left", [-x, -y], [0.0, cut], [cut, 0.0]),
                    ("bottom_right", [x, -y], [-cut, 0.0], [0.0, cut]),
                    ("top_right", [x, y], [0.0, -cut], [-cut, 0.0]),
                    ("top_left", [-x, y], [cut, 0.0], [0.0, -cut]),
                ];
                let mut points = Vec::new();
                for (name, at, before, after) in corners {
                    if cuts.contains(&name) {
                        points.extend([before, after].map(|by| [at[0] + by[0], at[1] + by[1]]));
                    } else {
                        points.push(at);
                    }
                }
                vec![area(
                    points.iter().map(|p| self.frame().place(*p)).collect(),
                )]
            }
        }
    }
}
