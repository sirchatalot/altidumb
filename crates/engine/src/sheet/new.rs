//! New objects on sheets, with the fields and values Altium gives them.

use altium_io::Params;

use super::{Group, Sheet, kind, links, put_entry};
use crate::edit::{Fault, FieldValue};
use crate::handles::At;
use crate::library::Outcomes;
use crate::symbol::{Item, ItemKind, NewItem, fields, put_bounds, raw};

/// Builds an object. Its place in the order and its id come when it is added.
pub(crate) fn build(new: &NewItem) -> Outcomes<Group> {
    let point = |i: usize| -> Outcomes<At> {
        let [x, y] = new.points.get(i).ok_or(Fault::Points)?;
        Ok((raw(*x), raw(*y)))
    };
    let record = |fields: &str| {
        let text = format!("{fields}|UniqueID=AAAAAAAA\0");
        Params::parse(text.as_bytes())
    };
    let put = |p: &mut Params, at: At| {
        fields::set_length(p, "Location.X", at.0);
        fields::set_length(p, "Location.Y", at.1);
    };
    let mut p = match new.kind {
        ItemKind::Wire | ItemKind::Bus => {
            let points = (0..new.points.len())
                .map(point)
                .collect::<Outcomes<Vec<_>>>()?;
            let points = links::simplify(points);
            if points.len() < 2 || points[0] == points[1] {
                return Err(Fault::Points);
            }
            let number = if new.kind == ItemKind::Wire {
                kind::WIRE
            } else {
                kind::BUS
            };
            let mut p = record(&format!(
                "|RECORD={number}|IndexInSheet=1|OwnerPartId=-1|LineWidth=1|Color=8388608"
            ));
            links::set_path(&mut p, &points);
            p
        }
        ItemKind::BusEntry => {
            let (from, to) = (point(0)?, point(0)?);
            let mut p =
                record("|RECORD=37|IndexInSheet=1|OwnerPartId=-1|LineWidth=1|Color=8388608");
            put(&mut p, from);
            let step = raw(100.0);
            fields::set_length(&mut p, "Corner.X", to.0 + step);
            fields::set_length(&mut p, "Corner.Y", to.1 + step);
            p
        }
        ItemKind::Junction => {
            let mut p = record("|RECORD=29|IndexInSheet=1|OwnerPartId=-1|Color=128");
            put(&mut p, point(0)?);
            p
        }
        ItemKind::NetLabel => {
            let mut p = record(
                "|RECORD=25|IndexInSheet=1|OwnerPartId=-1|Color=128|FontID=1|Text=NetLabel1",
            );
            put(&mut p, point(0)?);
            p
        }
        ItemKind::PowerPort => {
            let mut p = record(
                "|RECORD=17|IndexInSheet=1|OwnerPartId=-1|Style=2|ShowNetName=T|Orientation=1\
                 |Color=128|FontID=1|Text=VCC",
            );
            put(&mut p, point(0)?);
            p
        }
        ItemKind::OffSheetConnector => {
            // Without a style, it points to the left.
            let mut p = record(
                "|RECORD=17|IndexInSheet=1|OwnerPartId=-1|ShowNetName=T|Color=128|FontID=1\
                 |Text=OffSheet|IsCrossSheetConnector=T",
            );
            put(&mut p, point(0)?);
            p
        }
        ItemKind::ParameterSet => {
            let mut p =
                record("|RECORD=43|IndexInSheet=1|OwnerPartId=-1|Color=255|Name=Parameter Set");
            put(&mut p, point(0)?);
            p
        }
        ItemKind::DifferentialPair => {
            let mut p = record("|RECORD=43|IndexInSheet=1|OwnerPartId=-1|Color=255|Name=DIFFPAIR");
            put(&mut p, point(0)?);
            let own = set_parameter(&p, "DifferentialPair", "True");
            return finish(new, vec![Item::text(&p), own]);
        }
        ItemKind::Blanket => {
            let points = (0..new.points.len()).map(point);
            let points = points.collect::<Outcomes<Vec<_>>>()?;
            if points.len() < 3 {
                return Err(Fault::Points);
            }
            let mut p = record(
                "|RECORD=225|IndexInSheet=1|OwnerPartId=-1|Color=255|AreaColor=16777215\
                 |LineStyle=1|LineStyleExt=1",
            );
            links::set_path(&mut p, &points);
            put_bounds(&mut p);
            p
        }
        ItemKind::SignalHarness => {
            let points = (0..new.points.len()).map(point);
            let points = links::simplify(points.collect::<Outcomes<Vec<_>>>()?);
            if points.len() < 2 || points[0] == points[1] {
                return Err(Fault::Points);
            }
            let mut p =
                record("|RECORD=218|IndexInSheet=1|OwnerPartId=-1|LineWidth=2|Color=15187117");
            links::set_path(&mut p, &points);
            p
        }
        ItemKind::HarnessConnector => {
            let (a, b) = (point(0)?, point(1)?);
            let (low, high) = ((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1)));
            let step = raw(100.0);
            let height = (high.1 - low.1).max(2 * step);
            // Altium's have no id.
            let mut p = Params::parse(
                b"|RECORD=215|IndexInSheet=1|OwnerPartId=-1|LineWidth=1|Color=13213327\
                  |AreaColor=16511725\0",
            );
            put(&mut p, (low.0, high.1));
            fields::set_length(&mut p, "XSize", (high.0 - low.0).max(2 * step));
            fields::set_length(&mut p, "YSize", height);
            // The harness attaches in the middle, on the grid.
            let middle = (height / 2 / step).max(1) * step;
            fields::set_length(&mut p, "PrimaryConnectionPosition", middle);
            let mut text = Params::parse(
                b"|RECORD=217|OwnerIndex=0|OwnerIndexAdditionalList=T|IndexInSheet=-1\
                  |OwnerPartId=-1|Color=8388608|FontID=1|Text=Harness\0",
            );
            put(&mut text, (low.0 + step, high.1));
            return finish(new, vec![Item::text(&p), Item::text(&text)]);
        }
        ItemKind::Port => {
            let (a, b) = (point(0)?, point(1)?);
            let mut p = record(
                "|RECORD=18|IndexInSheet=1|OwnerPartId=-1|Style=3|Alignment=1|Color=128|FontID=1\
                 |AreaColor=8454143|TextColor=128|Name=Port|Height=10",
            );
            put(&mut p, (a.0.min(b.0), a.1));
            let width = (b.0 - a.0).abs().max(raw(100.0));
            fields::set_length(&mut p, "Width", width);
            p
        }
        ItemKind::NoErc => {
            let mut p = record(
                "|RECORD=22|IndexInSheet=1|OwnerPartId=-1|Color=255|Orientation=1\
                 |Symbol=Thin Cross|IsActive=T|SuppressAll=T",
            );
            put(&mut p, point(0)?);
            p
        }
        ItemKind::SheetSymbol => {
            let (a, b) = (point(0)?, point(1)?);
            let (low, high) = ((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1)));
            let mut p = record(
                "|RECORD=15|IndexInSheet=1|OwnerPartId=-1|Color=128|AreaColor=8454016|IsSolid=T",
            );
            p.set("SymbolType", "Normal");
            put(&mut p, (low.0, high.1));
            fields::set_length(&mut p, "XSize", high.0 - low.0);
            fields::set_length(&mut p, "YSize", high.1 - low.1);
            return finish(new, with_names(&p, (low.0, high.1)));
        }
        ItemKind::Note => {
            // As in the samples, except that they all say "Author" and nobody's name.
            let mut p = record(
                "|RECORD=209|IndexInSheet=1|OwnerPartId=-1|AreaColor=9895935|FontID=1|IsSolid=T\
                 |ShowBorder=T|Alignment=1|WordWrap=T|ClipToRect=T|Text=Note|TextMargin=5|Author=Author",
            );
            let (a, b) = (point(0)?, point(1)?);
            put(&mut p, (a.0.min(b.0), a.1.min(b.1)));
            fields::set_length(&mut p, "Corner.X", a.0.max(b.0));
            fields::set_length(&mut p, "Corner.Y", a.1.max(b.1));
            p
        }
        // Drawings are as in symbols, but belong to no part.
        _ => {
            let mut item = new.shape(-1)?;
            item.change(|p| {
                p.remove("IsNotAccesible");
                fields::set(p, "IndexInSheet", "1");
            });
            return finish(new, vec![item]);
        }
    };
    if p.get("UniqueID").is_none() {
        fields::set(&mut p, "UniqueID", "AAAAAAAA");
    }
    finish(new, vec![Item::text(&p)])
}

/// An empty A4 sheet, with the settings that current versions of Altium write.
pub(crate) fn new_sheet() -> crate::Result<Vec<u8>> {
    let block = |text: &str| [&(text.len() as u32).to_le_bytes(), text.as_bytes()].concat();
    let header = |weight: &str| {
        format!("|HEADER=Protel for Windows - Schematic Capture Binary File Version 5.0{weight}\0")
    };
    let id = crate::symbol::unique_id();
    let settings = "|RECORD=31|FontIdCount=1|Size1=10|FontName1=Times New Roman|UseMBCS=T|IsBOC=T\
                    |HotSpotGridOn=T|HotSpotGridSize=4|SheetStyle=0|SystemFont=1|BorderOn=T\
                    |TitleBlockOn=T|SheetNumberSpaceSize=4|AreaColor=16317695|SnapGridOn=T\
                    |SnapGridSize=10|VisibleGridOn=T|VisibleGridSize=10|CustomX=1500|CustomY=950\
                    |CustomXZones=6|CustomYZones=4|CustomMarginWidth=20|DisplayUnit=0\0";
    let mut file = altium::compound::CompoundFile::create()?;
    let first = header(&format!("|Weight=1|MinorVersion=9|UniqueID={id}"));
    let records = [block(&first), block(settings)].concat();
    file.write_stream(super::STREAM, &records)?;
    file.write_stream(super::HARNESSES, &block(&header("")))?;
    file.write_stream("/Storage", &block("|HEADER=Icon storage\0"))?;
    Ok(file.into_bytes()?)
}

/// A wire through some points, unless they are all the same.
pub(super) fn wire(points: &[At]) -> Option<Group> {
    let mils = |v: i32| f64::from(v) / 10_000.0;
    let new = NewItem {
        kind: ItemKind::Wire,
        points: points.iter().map(|p| [mils(p.0), mils(p.1)]).collect(),
        motions: Vec::new(),
        fields: Vec::new(),
    };
    build(&new).ok()
}

/// A parameter of a parameter set, which isn't shown.
pub(crate) fn set_parameter(set: &Params, name: &str, value: &str) -> Item {
    let mut p = Params::parse(
        b"|RECORD=41|OwnerIndex=0|OwnerPartId=-1|Color=8388608|FontID=1|IsHidden=T|UniqueID=AAAAAAAA\0",
    );
    for key in ["Location.X", "Location.Y"] {
        fields::set_length(&mut p, key, fields::length(set, key));
    }
    fields::set(&mut p, "Text", value);
    fields::set(&mut p, "Name", name);
    fields::set(&mut p, "UniqueID", &crate::symbol::unique_id());
    Item::text(&p)
}

/// Sheet symbols own the texts for their designator and file.
fn with_names(symbol: &Params, corner: At) -> Group {
    let name = |record: i32, text: &str, y: i32| {
        let mut p = Params::parse(
            format!(
                "|RECORD={record}|OwnerIndex=0|IndexInSheet=-1|OwnerPartId=-1|Color=8388608\
                 |FontID=1|Text={text}|UniqueID=AAAAAAAA\0"
            )
            .as_bytes(),
        );
        fields::set_length(&mut p, "Location.X", corner.0);
        fields::set_length(&mut p, "Location.Y", y);
        Item::text(&p)
    };
    vec![
        Item::text(symbol),
        name(kind::SHEET_NAME, "Designator", corner.1 + raw(100.0)),
        name(kind::SHEET_FILE, "File Name", corner.1),
    ]
}

fn finish(new: &NewItem, mut group: Group) -> Outcomes<Group> {
    for (key, value) in &new.fields {
        set_field(&mut group[0], key, value)?;
    }
    for motion in &new.motions {
        group.iter_mut().for_each(|item| motion.apply(item));
    }
    Ok(group)
}

/// Sets a field of an object on a sheet.
pub(crate) fn set_field(item: &mut Item, key: &str, value: &FieldValue) -> Outcomes<()> {
    // Names of ports and entries are fields of their own, and an empty one would vanish.
    if let (FieldValue::Text(text), "Name" | "Text") = (value, key)
        && text.is_empty()
        && matches!(
            item.kind(),
            kind::NET_LABEL | kind::POWER | kind::PORT | kind::HARNESS_ENTRY | kind::HARNESS_TYPE
        )
    {
        return Err(Fault::NoName);
    }
    item.set_field(key, value)
}

impl Sheet {
    /// Adds an entry to the sheet symbol or harness connector at a point.
    pub fn add_entry(&mut self, new: &NewItem) -> Outcomes<usize> {
        let [x, y] = *new.points.first().ok_or(Fault::Points)?;
        let at = (raw(x), raw(y));
        let is_harness = new.kind == ItemKind::HarnessEntry;
        let (wanted, missing) = match is_harness {
            true => (kind::HARNESS_CONNECTOR, Fault::NoConnector),
            false => (kind::SHEET_SYMBOL, Fault::NoSymbol),
        };
        let symbols = self.items.iter().enumerate().rev();
        let mut symbols = symbols.filter(|(_, i)| i.kind() == wanted);
        let slack = raw(50.0);
        let found = symbols.find(|(_, symbol)| {
            let corners = symbol.handles();
            let (low, high) = (corners[0], corners[4]);
            (low.0 - slack..=high.0 + slack).contains(&at.0)
                && (low.1 - slack..=high.1 + slack).contains(&at.1)
        });
        let (owner, symbol) = found.ok_or(missing)?;
        let symbol = symbol.params().ok_or(Fault::Unreadable)?;
        let text: &[u8] = if is_harness {
            b"|RECORD=216|OwnerIndex=0|OwnerIndexAdditionalList=T|IndexInSheet=1|OwnerPartId=-1\
              |DistanceFromTop=1|Color=7354880|AreaColor=8454143|TextColor=7354880|TextFontID=1\
              |TextStyle=Full|Name=Entry|UniqueID=AAAAAAAA\0"
        } else {
            b"|RECORD=16|OwnerIndex=0|IndexInSheet=1|OwnerPartId=-1|DistanceFromTop=1|Color=128\
              |AreaColor=8454143|TextColor=128|TextFontID=1|TextStyle=Full|Name=Entry\
              |UniqueID=AAAAAAAA|Style=3|ArrowKind=Block & Triangle\0"
        };
        let mut p = Params::parse(text);
        fields::set(&mut p, "UniqueID", &crate::symbol::unique_id());
        put_entry(&symbol, &mut p, at);
        let mut item = Item::text(&p);
        for (key, value) in &new.fields {
            set_field(&mut item, key, value)?;
        }
        Ok(self.add_child(owner, item))
    }
}
