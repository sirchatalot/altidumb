//! New objects, sheets and documents.

use std::hash::{BuildHasher, RandomState};

use altium_io::xml::Element;
use serde::{Deserialize, Serialize};

use super::canvas::Lettering;
use super::draw::Drawer;
use super::facts::Curve;
use super::plan::{element, elements};
use super::styles::{BLACK, new_fill, new_letters, new_line};
use super::values::{
    At, bounds, group, leaf, number, paint, point, set, set_point, text, whole, written, xy,
};
use super::views::Target;
use crate::ItemKind;
use crate::edit::Fault;
use crate::library::Outcomes;

/// What a new drawing begins with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Start {
    Blank,
    /// For those who make the board: its copper, holes, layers and sizes.
    Fabrication,
    /// For those who put the parts on: both sides, and the list of parts.
    Assembly,
}

/// A style that a new object needs: the element that names it, the list that it goes into, and the style.
pub type Needed = (String, &'static str, Element<'static>);

const MM: f64 = 96.0 / 25.4;

/// 32 digits, as Altium names the items of notes.
pub fn unique() -> String {
    let one = || RandomState::new().hash_one(std::time::SystemTime::now());
    format!("{:016x}{:016x}", one(), one())
}

pub const COMMON: &str = "Id=0;Anchor=Top Left;OriginatedFromTemplate=false";

/// The title that views, tables and notes have.
pub fn title_element(words: &str) -> String {
    format!(
        "ElementItems{{ElementItemData:LinkedTextDrawingItemData{{Name=Title;Color#000000;FontStyleId=0;\
         HorizontalAlignment=Left;HorizontalAlignmentV2=0;IsShow=true;ManualOffset{{X=0;Y=0}};ManualPositioning=false;\
         Scaled=false;Title={words};UseDocumentFont=true;VerticalAlignment=Top;VerticalAlignmentV2=0}}}}"
    )
}

/// What all views of a board have in common.
pub fn view(words: &str) -> String {
    format!(
        "{COMMON};{};BoardSourceName@board;CustomScale=1;Location{{X=0;Y=0}};Rotation=Ccw0;RotationV2=0;\
         Scale{{Denominator=1;Numenator=1}};ShowTitle=true;Title={words};TitleColor#000000;TitleFontStyleId=0;\
         UseCustomScale=false;UseDocumentFontForTitle=true",
        title_element(words)
    )
}

pub const SETTINGS: &str = "Color@media#000000;ComponentDesignator;ComponentGeometrySource=AssemblyDrawing;Designator~;\
    DesignatorColor@media#000000;DesignatorLocation=CenterFit;DissectedFillingStyleId=0;FontStyleId=0;\
    ManualOffset{X=0;Y=0};ManualRotation=0;ManualScale{X=0;Y=0};ParameterInsertions;ReferenceMarkerDisplayMode=None;\
    ShowComponent=true;ShowDesignator=true;TextOrientation=AlongTheComponent;UniqueId~";

/// The same for what the whole view shows.
pub const MORE_SETTINGS: &str = "ViewComponentDisplaySettingsData{ComponentCaptionSource=Designator;FontStyleId=0;MaskaColor@media#800080;\
    MaxAutoFitFontSize=12;MinAutoFitFontSize=5;PastaColor@media#808080;ShowMaska=false;ShowPasta=false;\
    ShowSmdPads=false;ShowThroughHolePads=false;ShowTopology=false;SmdPadsColor@media#00B0F0;\
    ThroughHolePadsColor@media#92D050;TopologyColor@media#FF0000;UseDocumentFontForDesignators=true;\
    Variant=Document}";

/// Names, numbers and whether they are shown at first.
const DRILL_COLUMNS: [(&str, &str, bool); 12] = [
    ("DrillSymbol", "Symbol", true),
    ("CountHoles", "Count", true),
    ("HoleSize", "Hole Size", true),
    ("Plated", "Plated", true),
    ("HoleType", "Hole Type", true),
    ("DrillLayerPair", "Drill Layer Pair", true),
    ("ViaPad", "Via / Pad", true),
    ("PadShape", "Pad Shape", false),
    ("Template", "Template", false),
    ("Description", "Description", false),
    ("HoleTolerance", "Hole Tolerance", false),
    ("HoleLength", "Hole Length", false),
];

/// Lengths as tables write them.
const TABLE_UNITS: &str = "ShowDualUnits=false;ShowUnitNames=true";

fn drill_table() -> String {
    let columns: Vec<String> = DRILL_COLUMNS
        .iter()
        .enumerate()
        .map(|(i, (_, name, shown))| {
            format!(
                "a:KeyValueOfintDrillTableColumnA8rmZfqX{{a:Key={i};a:Value{{Align=Left;HAlign=0;Name={name};\
                 Position={i};SortOrder~;VAlign=1;Visible={shown};Width=0}}}}"
            )
        })
        .collect();
    format!(
        "{COMMON};{};BoardSourceName@board;BottomLayer~;Columns@arrays{{{}}};DualUnits=Imperial;DualUnitsV2=1;\
         DualValuePrecision=-1;EvenLineColor#F3F3F3;ImperialPrecision=0;IsShowFooter=true;IsShowTitle=true;\
         LabelFontStyleId=0;LayerPair~;LineStyleId=0;Location{{X=0;Y=0}};MetricPrecision=0;NonEvenLineColor#D9D9D9;\
         PadsVias=All;PadsViasV2=3;PlatedNonPlatedVisibility=All;PlatedNonPlatedVisibilityV2=3;{TABLE_UNITS};\
         ShowUnits=false;TextColor#000000;Title=Drill Table;TitleFontStyleId=0;TitleTextColor#000000;TopLayer~;\
         Units=Metric;UnitsV1=Metric;UnitsV2=0;UseDocumentDualUnits=true;UseDocumentFont=true;\
         UseDocumentFontForTitle=true;UseDocumentUnits=true;ValuePrecision=-1;Version=3",
        title_element("Drill Table"),
        columns.join(";"),
    )
}

fn stack_legend() -> String {
    format!(
        "{COMMON};{};BoardSourceName@board;BetweenLayersSpace=5.6692913385826778;CoreViewLayerHeight=15.118110236220472;\
         DielectricLayerTextColor#000000;DielectricLayerTextFontStyleId=0;DrawBreakLine=false;DualUnits=Imperial;\
         DualUnitsV2=1;DualValuePrecision=-1;HatchSpace=10;HatchedLineStyleId=0;ImperialPrecision=0;\
         IsAlignTableRows=false;IsShowDrillPairs=true;IsShowFooter=true;IsShowHeader=true;IsShowTitle=true;\
         IsShowUnits=false;LineStyleId=0;Location{{X=0;Y=0}};MaxLayerHeight=113.38582677165356;MetricPrecision=0;\
         MinLayerHeight=3.7795275590551181;PrepregViewLayerHeight=11.338582677165356;RelationWidth=45.354330708661422;\
         ShowDualUnits=false;ShowTrueWidth=false;ShowUnitNames=true;SignalLayerTextColor#000000;\
         SignalLayerTextFontStyleId=0;SourceStack;SourceStackId;TextColor#000000;TextFontStyleId=0;\
         Title=Layer Stack Legend;TitleFontStyleId=0;TitleTextColor#000000;Units=Metric;UnitsV1=Metric;UnitsV2=0;\
         UseDocumentDualUnits=true;UseDocumentFont=true;UseDocumentFontForTitle=true;UseDocumentUnits=true;\
         UsualLayerTextColor#A9A9A9;UsualLayerTextFontStyleId=0;ValuePrecision=3;Version=1;\
         ViewLayerHeight=7.5590551181102361;ViewLineStyleId=0;ViewScale{{Denominator=1;Numenator=100}};\
         ViewWidth=132.28346456692913",
        title_element("Layer Stack Legend")
    )
}

fn bill_of_materials() -> String {
    // What is in each column, with the number of its kind and its width in millimeters.
    let columns = [
        ("Quantity", "Center", 2, 18.0),
        ("Designator", "Left", 0, 60.0),
        ("Comment", "Left", 0, 45.0),
        ("Description", "Left", 0, 70.0),
    ];
    let columns: Vec<String> = columns
        .iter()
        .enumerate()
        .map(|(i, (name, align, kind, width))| {
            format!(
                "BomColumnInfo{{Align={align};DataType={kind};Id={i};Name={name};Order~;SourcePattern=\u{E000}{name}\u{E001};\
                 Width={}}}",
                written(width * MM)
            )
        })
        .collect();
    format!(
        "{COMMON};{};BoardSourceName@board;CurrentPage=1;CurrentVariation{{SelectionType=ByVariant;SelectionTypeV2=1;\
         Variant=Default}};DataSource=-1;DataSourceKind=Plate;DataSourceKindV2=0;DualUnits=Imperial;DualUnitsV2=1;\
         DualValuePrecision=-1;EvenRowColor#D9D9D9;IsShowTitle=true;IsTableHeaderBottom=false;LabelFontStyleId=0;\
         LimitPageHeight=false;LineStyleId=0;Location{{X=0;Y=0}};MaxPageHeight=0;NonEvenRowColor#F3F3F3;PageGroupId=0;\
         ShowDualUnits=false;ShowEmptyLines=false;ShowNotFitted=false;ShowUnitNames=true;ShowedColumns{{{}}};\
         TextColor#000000;Title=Bill Of Materials;TitleFontStyleId=0;TitleTextColor#000000;Units=Metric;UnitsV2=0;\
         UseDocumentDualUnits=true;UseDocumentFont=true;UseDocumentUnits=true;UseTitleDocumentFont=true;\
         ValuePrecision=-1;ViewMode=Base;ViewSide=All;ViewSideV2=0",
        title_element("Bill Of Materials"),
        columns.join(";"),
    )
}

/// An object of a kind with a plan for what is in it.
pub fn object(kind: &str, plan: &str) -> Element<'static> {
    let mut item = Element::new("Item");
    item.attributes = format!(" i:type=\"{kind}\"").into();
    for mut part in elements(plan) {
        braces(&mut part);
        item.push(part);
    }
    item
}

/// Plans can't have curly brackets in texts, so that these stand for them.
fn braces(part: &mut Element<'static>) {
    let words = part.text();
    if words.contains('\u{E000}') {
        part.set_text(&words.replace('\u{E000}', "{").replace('\u{E001}', "}"));
    }
    part.children_mut().for_each(braces);
}

const ANCHOR: &str = "AnchorType=PointOnPage;AnchorType2=PointOnPage;AnchorTypeV3=0;ContentPoint{X=0;Y=0};\
    PointOnPage{X=0;Y=0};Snap~;SnapDesignationData=None;SnapDesignationDataV2=0;SnapId~;SnapIdV2~;\
    SnapPointOffset{X=0;Y=0};SnapTargetItemId=0";

const SOURCE: &str = "CalloutSource{BorderStyle=None;BorderStyleV2=0;ComponentParameter{BomColumnType=Designator;\
    BomColumnTypeV2=2;DataType=0;ParameterSource~;ParameterSourceV2~;SchematicParameter};CustomText=Text;NoteElementId;\
    SymbolReference=0.5;TextAboveLine;TextAboveReference=0.5;TextBelowLine;TextBelowReference=0.5}";

/// What an anchor can be tied to in a view, in the positions that the view has.
pub enum Part {
    Point(At),
    Line([At; 2]),
    Arc(Curve),
}

/// An anchor at a point, tied to something in a view if that is near. Dimensions of angles only want lines.
pub fn anchor_at(drawer: &Drawer, at: At, only_lines: bool) -> Element<'static> {
    /// This far away things are still found, in units of the paper.
    const REACH: f64 = 8.0;
    let mut line: Option<(f64, i64, Target, Part)> = None;
    let mut corner: Option<(f64, i64, Target, Part)> = None;
    let distance = |p: At| (p[0] - at[0]).hypot(p[1] - at[1]);
    for (view, place, item) in drawer.views_at(at, REACH) {
        for target in drawer.targets_of(item) {
            let ring = &target.points;
            let count = if target.is_closed {
                ring.len()
            } else {
                ring.len().saturating_sub(1)
            };
            let on_paper: Vec<At> = ring.iter().map(|p| place.place.apply(*p)).collect();
            let mut near_corner = None;
            let mut near_line = None;
            for (i, p) in on_paper.iter().enumerate() {
                let limit = near_corner.or(corner.as_ref().map(|c| (c.0, 0)));
                if !only_lines && distance(*p) < limit.map_or(REACH, |l: (f64, usize)| l.0) {
                    near_corner = Some((distance(*p), i));
                }
            }
            for i in 0..count {
                let (a, b) = (on_paper[i], on_paper[(i + 1) % ring.len()]);
                // Only lines that can be seen as such, and not the pieces of a curve.
                let long = (b[0] - a[0]).hypot(b[1] - a[1]);
                let far = distance(crate::copper::nearest((a, b), at));
                let limit = near_line.or(line.as_ref().map(|c| (c.0, 0)));
                if long > 2.0 * REACH && far < limit.map_or(REACH, |l: (f64, usize)| l.0) {
                    near_line = Some((far, i));
                }
            }
            let copy = || Target {
                owner: target.owner.clone(),
                designation: target.designation,
                points: Vec::new(),
                is_closed: false,
                curve: None,
            };
            if let Some((far, i)) = near_corner {
                corner = Some((far, view, copy(), Part::Point(ring[i])));
            }
            if let Some((far, i)) = near_line {
                let ends = [ring[i], ring[(i + 1) % ring.len()]];
                line = Some((far, view, copy(), Part::Line(ends)));
            }
        }
    }
    let Some((_, view, target, part)) = corner.or(line) else {
        let mut anchor = group("Anchor", elements(ANCHOR));
        set_point(&mut anchor, "ContentPoint", at);
        set_point(&mut anchor, "PointOnPage", at);
        return anchor;
    };
    let page = match &part {
        Part::Point(p) => drawer.views[&view].place.apply(*p),
        _ => at,
    };
    snapped(&target, &part, view, page)
}

/// An anchor at a part of something in a view, for a point of the paper.
pub fn snapped(target: &Target, part: &Part, view: i64, page: At) -> Element<'static> {
    let mut anchor = group("Anchor", elements(ANCHOR));
    set_point(&mut anchor, "ContentPoint", page);
    set_point(&mut anchor, "PointOnPage", page);
    let short = |v: f64| {
        let text = format!("{v:.7}");
        let text = text.trim_end_matches('0').trim_end_matches('.');
        if text == "-0" { "0" } else { text }.to_owned()
    };
    let owner = &target.owner;
    let list = |points: &[At]| {
        let all: Vec<String> = points.iter().flatten().map(|v| short(*v)).collect();
        all.join(", ")
    };
    let mark = |[x, y]: &At| {
        let parts = vec![leaf("X", &written(*x)), leaf("Y", &written(*y))];
        group("PointData", parts)
    };
    let marks = |points: &[At]| group("Points", points.iter().map(mark).collect());
    let none = || super::values::nil("Arc");
    let (id, arc, points, kind) = match part {
        Part::Point(at) => (format!("Point: {}", list(&[*at])), none(), marks(&[*at]), 0),
        Part::Line(ends) => (format!("Line: {}", list(ends)), none(), marks(ends), 2),
        Part::Arc(curve) => {
            let [start, middle, end] = curve.ends;
            let four = [start, end, middle, curve.center];
            let four = four.map(|[x, y]| format!("{},{}", short(x), short(y)));
            let parts = vec![
                xy("Center", curve.center),
                xy("EndPoint", end),
                xy("MiddlePoint", middle),
                leaf("Radius", &written(curve.radius)),
                xy("StartPoint", start),
            ];
            let id = format!("Arc:{}", four.join(", "));
            (id, group("Arc", parts), super::values::nil("Points"), 3)
        }
    };
    let id = format!("GI|{owner}|{id}");
    let (number, name) = target.designation;
    let number = number.to_string();
    let snap = group(
        "Snap",
        vec![
            arc,
            leaf("GroupId", "GI"),
            leaf("ItemId", owner),
            points,
            leaf("SnapDesignation", &number),
            leaf("SnapType", &kind.to_string()),
        ],
    );
    for (name, value) in [
        ("AnchorType", "Snap"),
        ("AnchorType2", "Snap"),
        ("AnchorTypeV3", "2"),
        ("SnapDesignationData", name),
        ("SnapDesignationDataV2", &number),
        ("SnapId", &id),
        ("SnapIdV2", &id),
        ("SnapTargetItemId", &view.to_string()),
    ] {
        set(&mut anchor, name, value);
    }
    if let Some(own) = anchor.at_mut("Snap") {
        *own = snap;
    }
    anchor
}

pub const OUTLINE: &str = "Board Outline";

pub fn page_point(anchor: &Element) -> Option<At> {
    point(anchor, "PointOnPage")
}

pub fn renamed(mut element: Element<'static>, name: &str) -> Element<'static> {
    element.name = name.to_owned().into();
    element
}

fn letters(size: f64, bold: bool) -> Element<'static> {
    new_letters(&Lettering {
        family: "Arial".to_owned(),
        size,
        bold,
        italic: false,
        underlined: false,
        color: BLACK,
    })
}

pub fn font(path: &str, size: f64, bold: bool) -> Needed {
    (path.to_owned(), "FontStyles", letters(size, bold))
}

pub fn stroke(path: &str, millimeters: f64) -> Needed {
    (
        path.to_owned(),
        "LineStyles",
        new_line(millimeters * MM, BLACK, 0),
    )
}

pub fn note_element(words: &str) -> Element<'static> {
    let mut made = element(
        "NoteElement{BorderStyle=None;BorderStyleV2=0;FirstLineIndent=0;Id;Postfix=.;Text}",
    );
    set(&mut made, "Id", &unique());
    set(&mut made, "Text", words);
    made
}

pub fn shown_layer(id: i64, color: scene::Color) -> Element<'static> {
    let parts = vec![
        paint("Color", color),
        leaf("V7LayerId", &id.to_string()),
        leaf("Visible", "true"),
    ];
    group("BoardLayerDisplayData", parts)
}

/// The largest usual scale at which something fits into a space.
pub fn fitting(size: At, space: At) -> (i32, i32) {
    let fits = |(a, b): &&(i32, i32)| {
        let scale = f64::from(*a) / f64::from(*b);
        size[0] * scale <= space[0] && size[1] * scale <= space[1]
    };
    let found = super::sections::SCALES.iter().find(fits).copied();
    found.unwrap_or((1, 20))
}

fn rect_of(points: &[At]) -> Option<[f64; 4]> {
    let [l, b, r, t] = super::canvas::around(points.iter().copied())?;
    Some([l, b, (r - l).max(1.0), (t - b).max(1.0)])
}

/// Makes an object from the points that somebody clicked on.
pub fn item(
    kind: ItemKind,
    points: &[At],
    drawer: &Drawer,
) -> Outcomes<(Element<'static>, Vec<Needed>)> {
    let at = *points.first().ok_or(Fault::Points)?;
    let facts = &drawer.shared.facts;
    let title = || font("TitleFontStyleId", 14.0, false);
    let text_font = |path: &str| font(path, 10.0, false);
    let mut styles = vec![
        title(),
        ("FontStyleId".to_owned(), "FontStyles", letters(14.0, false)),
    ];
    let size = [facts.area[2] - facts.area[0], facts.area[3] - facts.area[1]];
    let mut made = match kind {
        ItemKind::Line => {
            let end = *points.get(1).ok_or(Fault::Points)?;
            let parts = vec![
                xy("EndPoint", end),
                xy("StartPoint", at),
                leaf("StyleId", "0"),
            ];
            let mut made = object("Line", COMMON);
            parts.into_iter().for_each(|p| made.push(p));
            return Ok((made, vec![stroke("StyleId", 0.2)]));
        }
        ItemKind::Rectangle => {
            let area = rect_of(points)
                .filter(|_| points.len() > 1)
                .ok_or(Fault::Points)?;
            let mut made = object(
                "Rectangle",
                &format!("{COMMON};FillStyleId=0;LineStyleId=0"),
            );
            [
                bounds("Rect", area),
                leaf("Rotation", "0"),
                leaf("Version", "1"),
            ]
            .into_iter()
            .for_each(|p| made.push(p));
            let fill = (
                "FillStyleId".to_owned(),
                "FillStyles",
                new_fill([255, 255, 255, 0]),
            );
            return Ok((made, vec![fill, stroke("LineStyleId", 0.2)]));
        }
        ItemKind::Text | ItemKind::TextFrame => {
            let area = match points {
                [_, _, ..] => rect_of(points).ok_or(Fault::Points)?,
                _ => [at[0], at[1], 150.0, 18.0],
            };
            let plan = format!(
                "{COMMON};ClipToBounds=false;Color#000000;FillStyleId=0;FontStyleId=0;HorizontalAlignment=Left;Rect;\
                 Rotation=Ccw0;Rotation2=0;Text=Text;UseDocumentFont=true;Version=1;VerticalAlignment=Center"
            );
            let mut made = object("Text", &plan);
            if let Some(rect) = made.at_mut("Rect") {
                *rect = bounds("Rect", area);
            }
            let fill = (
                "FillStyleId".to_owned(),
                "FillStyles",
                new_fill([255, 255, 255, 0]),
            );
            return Ok((made, vec![fill, text_font("FontStyleId")]));
        }
        ItemKind::Note => {
            let plan = format!(
                "{COMMON};{};ElementFontStyleId=0;ElementTextColor#000000;Elements;HorizontalSpacing=7.5590551181102361;\
                 StartPoint{{X=0;Y=0}};Title=NOTES:;TitleFont~;TitleFontStyleId=0;TitleTextColor#000000;\
                 TitleVisible=true;UseDocumentFontForElements=true;UseDocumentFontForTitle=true;\
                 VerticalSpacing=7.5590551181102361;Width=300",
                title_element("NOTES:")
            );
            let mut made = object("Note", &plan);
            set_point(&mut made, "StartPoint", at);
            if let Some(elements) = made.at_mut("Elements") {
                elements.push(note_element("Text"));
            }
            styles.push(text_font("ElementFontStyleId"));
            return Ok((made, styles));
        }
        ItemKind::Callout => return callout(points, drawer),
        ItemKind::LinearDimension => return dimension(points, drawer),
        ItemKind::AssemblyView => {
            let plan = format!(
                "{};BoardShapeLineStyleId=0;ComponentDisplaySettings;ComponentLineStyleId=0;\
                 DefaultComponentDisplaySettings{{{SETTINGS}}};HoleDisplayMode=MinimumDiameter;\
                 MinimumHoleDiameter=5.6692913385826778;ProjectionInformation~;ShowNoBom=false;ShowSilkScreen=false;\
                 ShowedLayers;SilkScreenColor@media#000000;SilkScreenDisplayMode=None;UseProjection=false;\
                 {MORE_SETTINGS};\
                 ViewSide=Top;ViewSideV2=0",
                view("=ViewSide View")
            );
            styles.push(stroke("BoardShapeLineStyleId", 0.5));
            styles.push(stroke("ComponentLineStyleId", 0.2));
            styles.push((
                "DissectedFillingStyleId".to_owned(),
                "FillStyles",
                new_fill([255, 255, 255, 0]),
            ));
            object("BoardAssemblyViewData", &plan)
        }
        ItemKind::FabricationView => {
            let plan = format!(
                "{};BoardShapeLineStyleId=0;DefaultLayerColor#000000;DrawingMode=Full;DrawingModeV2=0;\
                 FullDrawingColor#000000;LayerV6Id=1;LayerV7Id=1;PolygonFillMode=Filled;PolygonFillModeV2=0;\
                 ShowOutOfBoardCopper=false;ShowedLayers;SimplifiedDrawingLineStyleId=0;UseDefaultLayerColor=true;\
                 ViewSide=Top;ViewSideV2=1",
                view("=ViewLayerName")
            );
            styles.push(stroke("BoardShapeLineStyleId", 0.5));
            styles.push(stroke("SimplifiedDrawingLineStyleId", 0.2));
            let mut made = object("BoardFabricationViewData", &plan);
            if let Some(layers) = made.at_mut("ShowedLayers") {
                layers.push(shown_layer(1, [255, 0, 0, 255]));
            }
            made
        }
        ItemKind::DrillView => {
            let plan = format!(
                "{};BoardLineStyleId=0;LayerPair~;LayerPairV2~;TextColor#00000000;Version=1;ViewSide=Top;ViewSideV2=0",
                view("Drill View")
            );
            styles.push(stroke("BoardLineStyleId", 0.5));
            object("DrillViewView", &plan)
        }
        ItemKind::DrillTable => {
            styles.extend([text_font("LabelFontStyleId"), stroke("LineStyleId", 0.2)]);
            object("DrillTableBoardView", &drill_table())
        }
        ItemKind::LayerStackLegend => {
            let texts = [
                "TextFontStyleId",
                "DielectricLayerTextFontStyleId",
                "SignalLayerTextFontStyleId",
                "UsualLayerTextFontStyleId",
            ];
            styles.extend(texts.map(text_font));
            styles.extend(
                ["LineStyleId", "HatchedLineStyleId", "ViewLineStyleId"].map(|p| stroke(p, 0.1)),
            );
            object("LayerStackLegendView", &stack_legend())
        }
        ItemKind::BillOfMaterials => {
            styles.extend([text_font("LabelFontStyleId"), stroke("LineStyleId", 0.2)]);
            object("BillOfMaterialsView", &bill_of_materials())
        }
        other => return super::place::item(other, points, drawer),
    };
    if made.at("Scale").is_some() {
        // As large as the document says, unless that is more than half of the sheet.
        let [a, b] =
            ["Scale/Numenator", "Scale/Denominator"].map(|p| text(&drawer.shared.options, p));
        let wanted = a
            .parse()
            .ok()
            .zip(b.parse().ok())
            .filter(|(a, b)| *a > 0 && *b > 0)
            .unwrap_or((1, 1));
        let most = fitting(size, [700.0, 500.0]);
        let scale = |(a, b): (i32, i32)| f64::from(a) / f64::from(b);
        let (a, b) = if scale(wanted) > scale(most) {
            most
        } else {
            wanted
        };
        set(&mut made, "Scale/Numenator", &a.to_string());
        set(&mut made, "Scale/Denominator", &b.to_string());
    }
    set_point(&mut made, "Location", at);
    Ok((made, styles))
}

fn callout(points: &[At], drawer: &Drawer) -> Outcomes<(Element<'static>, Vec<Needed>)> {
    let &[tip, elbow, ..] = points else {
        return Err(Fault::Points);
    };
    let anchor = anchor_at(drawer, tip, false);
    let plan = format!(
        "{COMMON};ArrowStyleId=0;BackgroundColor#FFFFFF00;BorderAutoSize=true;BorderHeight=37.795275590551178;\
         BorderLineStyleId=0;BorderWidth=37.795275590551178;ElbowLength=7.5590551181102361;ElbowPosition=Left;\
         ElbowPositionV2=1;ElbowStyle=ElbowBeforeTag;ElbowStyleV2=1;FontStyleId=0;ForegroundTextColor#000000;\
         Leader{{X=0;Y=0}};LineStyleId=0;Prefix;Sources{{{SOURCE}}};Symbol=0;SymbolContour=false;SymbolReference=0.5;\
         TargetAnchor;TargetAnchors{{Anchors;Sources{{{SOURCE}}}}};UseDocumentFont=true"
    );
    let mut made = object("Callout", &plan);
    let from = page_point(&anchor).unwrap_or(tip);
    set_point(
        &mut made,
        "Leader",
        [elbow[0] - from[0], elbow[1] - from[1]],
    );
    if let Some(all) = made.at_mut("TargetAnchors/Anchors") {
        all.push(renamed(anchor.clone(), "DimensionAnchor"));
    }
    if let Some(own) = made.at_mut("TargetAnchor") {
        *own = renamed(anchor, "TargetAnchor");
    }
    super::change::turn_callout(&mut made);
    let styles = vec![
        arrow(),
        font("FontStyleId", 10.0, false),
        stroke("LineStyleId", 0.2),
        stroke("BorderLineStyleId", 0.2),
    ];
    Ok((made, styles))
}

pub fn arrow() -> Needed {
    let plan = "ArrowStyleData{FullLength=24;HeadStyle=FilledArrow;HeadStyleV2=1;Id=0;Length=12.472440944881891;\
        Width=4.1574803149606305}";
    ("ArrowStyleId".to_owned(), "ArrowStyles", element(plan))
}

/// A dimension from its two ends and the place of its line. It is level or upright, by where that is.
fn dimension(points: &[At], drawer: &Drawer) -> Outcomes<(Element<'static>, Vec<Needed>)> {
    let &[from, to, place, ..] = points else {
        return Err(Fault::Points);
    };
    let plan = format!(
        "{COMMON};ArrowStyleId=0;DimensionLineStyleId=0;DualTolerancePrecision=-1;DualUnits=Imperial;DualUnitsV2=1;\
         DualValuePrecision=-1;ExtensionLineStyleId=0;ExtensionLinesGap=1.5118110236220477;\
         ExtensionLinesOffset=1.5118110236220477;FontStyleId=0;IsValueOverridden=false;NegativeTolerance=0;\
         OverriddenValue=0;PositiveTolerance=0;ShowDualUnits=false;ShowUnitNames=true;TextColor#000000;TextPrefix;\
         TextSuffix;ToleranceFontStyleId=0;TolerancePrecision=-1;ToleranceTextColor#000000;ToleranceType=None;\
         ToleranceTypeV2=0;ToleranceUseDocumentFont=true;UseDocumentDualUnits=true;UseDocumentFont=true;\
         UseDocumentUnits=true;ValuePrecision=-1;AdditionalText;ArrowPosition=Inside;ArrowPositionV2=0;\
         DimensionReferencePoint{{X=0;Y=0}};EndAnchor;ExtensionsDirection{{X=0;Y=1}};HasBrokenSnaps=false;\
         ShowAdditionalText=false;StartAnchor;TextPosition=InsideAligned;TextPositionV2=2;Units=Metric;UnitsV2=0"
    );
    let mut made = object("LinearDimension", &plan);
    let anchors = [from, to].map(|p| anchor_at(drawer, p, false));
    let [start, end] = &anchors;
    let same_line = text(start, "SnapType") == text(end, "SnapType")
        && text(start, "SnapId") == text(end, "SnapId");
    let view = anchors
        .iter()
        .find_map(|a| drawer.views.get(&whole(a, "SnapTargetItemId")?));
    // On the paper: which way the line is away from the points.
    let ends = [start, end].map(|a| page_point(a).unwrap_or(from));
    let middle = [0, 1].map(|i| f64::midpoint(ends[0][i], ends[1][i]));
    let away = [0, 1].map(|i| (place[i] - middle[i]).abs() - (ends[0][i] - ends[1][i]).abs() / 2.0);
    let mut out = if away[1] >= away[0] {
        [0.0, 1.0]
    } else {
        [1.0, 0.0]
    };
    let line: Vec<At> = start
        .at("Snap/Points")
        .into_iter()
        .flat_map(Element::children)
        .filter_map(|p| Some([number(p, "X")?, number(p, "Y")?]))
        .collect();
    if let (true, [a, b], Some(view)) = (
        same_line && !text(start, "SnapId").is_empty(),
        &line[..],
        view,
    ) {
        let [a, b] = [a, b].map(|p| view.place.apply(*p));
        let long = (b[0] - a[0]).hypot(b[1] - a[1]).max(1e-9);
        out = [-(b[1] - a[1]) / long, (b[0] - a[0]) / long];
    }
    // Level and upright ones are exactly that.
    set_point(
        &mut made,
        "ExtensionsDirection",
        out.map(|v| (v * 1e9).round() / 1e9),
    );
    for (name, anchor) in ["StartAnchor", "EndAnchor"].into_iter().zip(anchors) {
        if let Some(own) = made.at_mut(name) {
            *own = renamed(anchor, name);
        }
    }
    // Where the line is depends on the ends, and which ends are meant on the side that the line is on.
    for _ in 0..2 {
        let base = drawer.measured(&made).map_or(middle, |m| m.base);
        set_point(
            &mut made,
            "DimensionReferencePoint",
            [place[0] - base[0], place[1] - base[1]],
        );
    }
    let styles = vec![
        arrow(),
        font("FontStyleId", 10.0, false),
        font("ToleranceFontStyleId", 10.0, false),
        stroke("DimensionLineStyleId", 0.1),
        stroke("ExtensionLineStyleId", 0.1),
    ];
    Ok((made, styles))
}

/// A picture between two corners. `None` if it is of a kind that can't be read.
pub fn graphic([a, b]: [At; 2], picture: &crate::Picture) -> Option<Element<'static>> {
    use base64::Engine;
    let data = base64::engine::general_purpose::STANDARD.encode(picture.to_png()?);
    let plan =
        format!("{COMMON};Bitmap;Bitmap2~;MaintainAspectRatio=true;Rect;Rotation=Ccw0;Rotation2=0");
    let mut made = object("Picture", &plan);
    set(&mut made, "Bitmap", &data);
    *made.at_mut("Rect")? = bounds("Rect", rect_of(&[a, b])?);
    Some(made)
}

/// An empty sheet of the same size as another, which may have a border and a title block of its own.
pub fn sheet_like(page: &Element<'static>, pages: &Element<'static>) -> Element<'static> {
    let mut made = page.clone();
    let most = |path: &str| {
        pages
            .children()
            .filter_map(|p| whole(p, path))
            .max()
            .unwrap_or(0)
    };
    set(&mut made, "Id", &(most("Id") + 1).to_string());
    let items = pages
        .children()
        .filter_map(|p| p.at("Items"))
        .flat_map(Element::children);
    let first = items.filter_map(|i| whole(i, "Id")).max().unwrap_or(0) + 1;
    if let Some(own) = made.at_mut("Items") {
        own.remove(|i| text(i, "OriginatedFromTemplate") != "true");
        for (item, number) in own.children_mut().zip(first..) {
            set(item, "Id", &number.to_string());
        }
    }
    made
}
