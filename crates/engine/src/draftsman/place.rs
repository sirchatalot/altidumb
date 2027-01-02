//! New objects of the kinds that are tied to arcs, edges and other views, and the rarer views and tables.
//!
//! What is in each is what Altium writes, in the same order. See `new.rs` for the others.

use altium_io::xml::Element;

use super::canvas::around;
use super::draw::{Drawer, ViewPlace, kind_of, scale_of};
use super::measures::crossing;
use super::new::{
    COMMON, Needed, anchor_at, arrow, font, object, page_point, renamed, stroke, title_element,
    view,
};
use super::notes::{anchor, dot, minus, unit};
use super::plan::element;
use super::styles::new_fill;
use super::values::{At, bounds, choose, set, set_point, text, whole, written};
use super::views::Target;
use crate::ItemKind;
use crate::edit::Fault;
use crate::library::Outcomes;

type Made = Outcomes<(Element<'static>, Vec<Needed>)>;

/// This far away things are still found, in units of the paper.
const REACH: f64 = 8.0;

/// What all dimensions have, in two parts: others come between them.
const DIMENSION: &str = "ArrowStyleId=0;DimensionLineStyleId=0;DualTolerancePrecision=-1;DualUnits=Imperial;DualUnitsV2=1;\
    DualValuePrecision=-1;ExtensionLineStyleId=0;ExtensionLinesGap=1.5118110236220477;\
    ExtensionLinesOffset=1.5118110236220477;FontStyleId=0;IsValueOverridden=false;NegativeTolerance=0;\
    OverriddenValue=0;PositiveTolerance=0;ShowDualUnits=false;ShowUnitNames=true;TextColor#000000;TextPrefix;\
    TextSuffix;ToleranceFontStyleId=0;TolerancePrecision=-1;ToleranceTextColor#000000;ToleranceType=None;\
    ToleranceTypeV2=0;ToleranceUseDocumentFont=true;UseDocumentDualUnits=true;UseDocumentFont=true;\
    UseDocumentUnits=true;ValuePrecision=-1";

/// The columns of a table of transmission lines, and whether they are shown at first.
const LINE_COLUMNS: [(&str, bool); 12] = [
    ("Impedance Id", true),
    ("Transmission Line", true),
    ("Target Impedance", true),
    ("Calculated Impedance", true),
    ("Trace layer", true),
    ("Wide Trace Width", true),
    ("Narrow Trace Width", true),
    ("Gap", false),
    ("Reference layers", true),
    ("Substack", true),
    ("Clearance", true),
    ("Target Tolerance", true),
];

fn dimension_styles() -> Vec<Needed> {
    vec![
        arrow(),
        font("FontStyleId", 10.0, false),
        font("ToleranceFontStyleId", 10.0, false),
        stroke("DimensionLineStyleId", 0.1),
        stroke("ExtensionLineStyleId", 0.1),
    ]
}

fn clear(path: &str) -> Needed {
    (path.to_owned(), "FillStyles", new_fill([255, 255, 255, 0]))
}

fn put(made: &mut Element<'static>, name: &str, anchor: Element<'static>) {
    if let Some(own) = made.at_mut(name) {
        *own = renamed(anchor, name);
    }
}

pub fn item(kind: ItemKind, points: &[At], drawer: &Drawer) -> Made {
    match kind {
        ItemKind::Arc => arc(points),
        ItemKind::FullCircle => circle(points),
        ItemKind::Polygon | ItemKind::Region => region(points),
        ItemKind::Table => table(points),
        ItemKind::RadialDimension | ItemKind::DiametralDimension => round(kind, points, drawer),
        ItemKind::AngularDimension => angular(points, drawer),
        ItemKind::OrdinateDimension => ordinate(points, drawer),
        ItemKind::CenterMark => center_mark(points, drawer),
        ItemKind::SurfaceFinish => surface_finish(points, drawer),
        ItemKind::DetailView => detail(points, drawer),
        ItemKind::ComponentView => component(points, drawer),
        ItemKind::RegionView => regions(points, drawer),
        ItemKind::RealisticView => realistic(points, drawer),
        ItemKind::IsometricView => isometric(points),
        ItemKind::ViaTypeView => via_type(points),
        ItemKind::TransmissionLineTable => transmission_lines(points),
        _ => Err(Fault::Field("This object".to_owned())),
    }
}

// ---- Shapes

fn arc(points: &[At]) -> Made {
    let &[center, edge, start, end, ..] = points else {
        return Err(Fault::Points);
    };
    let [x, y] = minus(edge, center);
    let degrees = |p: At| {
        let [x, y] = minus(p, center);
        y.atan2(x).to_degrees().rem_euclid(360.0)
    };
    // Altium's go clockwise, and ours are drawn the other way.
    let plan = format!(
        "{COMMON};CenterPoint{{X=0;Y=0}};EndAngle={};ExtremePoint1{{X=0;Y=0}};ExtremePoint2{{X=0;Y=0}};\
         IsClockwiseAngle=false;LineStyleId=0;MiddlePoint{{X=0;Y=0}};Radius={};StartAngle={}",
        written(degrees(start)),
        written(x.hypot(y).max(0.1)),
        written(degrees(end)),
    );
    let mut made = object("Arc", &plan);
    set_point(&mut made, "CenterPoint", center);
    super::change::sync_arc(&mut made).ok_or(Fault::Points)?;
    Ok((made, vec![stroke("LineStyleId", 0.2)]))
}

fn circle(points: &[At]) -> Made {
    let &[center, edge, ..] = points else {
        return Err(Fault::Points);
    };
    let [x, y] = minus(edge, center);
    let plan = format!(
        "{COMMON};Center{{X=0;Y=0}};FillStyleId=0;LineStyleId=0;Radius={};Version=1",
        written(x.hypot(y).max(0.1))
    );
    let mut made = object("Circle", &plan);
    set_point(&mut made, "Center", center);
    Ok((made, vec![clear("FillStyleId"), stroke("LineStyleId", 0.2)]))
}

fn region(points: &[At]) -> Made {
    if points.len() < 3 {
        return Err(Fault::Points);
    }
    let mut made = object(
        "Region",
        &format!("{COMMON};FillStyleId=0;LineStyleId=0;Segments;Version=1"),
    );
    let corner = |at: &At| {
        let mut segment = element(
            "Segment{Angle1=0;Angle2=0;Center{X=0;Y=0};Kind=Line;KindV2=0;Point{X=0;Y=0};Radius=0}",
        );
        set_point(&mut segment, "Point", *at);
        segment
    };
    if let Some(segments) = made.at_mut("Segments") {
        points.iter().map(corner).for_each(|s| segments.push(s));
    }
    Ok((made, vec![clear("FillStyleId"), stroke("LineStyleId", 0.2)]))
}

/// A cell of a table, which has everything that the table has.
pub fn cell(width: f64) -> Element<'static> {
    element(&format!(
        "TableCell{{CellBackgroundColor#FFFFFF00;CellPaddingHorizontal=3;CellPaddingVertical=3;ColumnSpan=1;\
         ColumnWidth={};HorizontalTextAlignment=0;RowHeight=0;RowSpan=1;Text;TextColor#000000;TextFontId=0;\
         VerticalTextAlignment=1}}",
        written(width)
    ))
}

fn table(points: &[At]) -> Made {
    const START: usize = 3;
    let &[a, b, ..] = points else {
        return Err(Fault::Points);
    };
    let [l, low, r, high] = around([a, b]).ok_or(Fault::Points)?;
    let (wide, tall) = ((r - l).max(20.0), (high - low).max(20.0));
    let plan = format!(
        "{COMMON};FillStyleId=-1;LineStyleId=0;Rect;Rotation=0;Version=1;CellBackgroundColor#FFFFFF00;\
         CellPaddingHorizontal=3;CellPaddingVertical=3;ColumnWidth=100;{};HorizontalTextAlignment=0;\
         InnerLineStyleId=0;IsShowTitle=false;Payload;RowHeight=0;Rows;TextColor#000000;TextFontId=0;Title=Table;\
         TitleFontStyleId=0;TitleTextColor#000000;UseDocumentFont=false;UseDocumentFontForTitle=true;\
         VerticalTextAlignment=0",
        title_element("Table")
    );
    let mut made = object("Table", &plan);
    if let Some(rect) = made.at_mut("Rect") {
        *rect = bounds("Rect", [l, low, wide, tall]);
    }
    if let Some(rows) = made.at_mut("Rows") {
        for _ in 0..START {
            let mut row = Element::new("ArrayOfTableCell");
            (0..START).for_each(|_| row.push(cell(wide / START as f64)));
            rows.push(row);
        }
    }
    let styles = vec![
        font("TitleFontStyleId", 14.0, false),
        font("FontStyleId", 14.0, false),
        font("TextFontId", 10.0, false),
        stroke("LineStyleId", 0.2),
        stroke("InnerLineStyleId", 0.2),
    ];
    Ok((made, styles))
}

// ---- What belongs to something in a view

/// A point of something round in a view, and its middle on the paper.
fn round_anchor(drawer: &Drawer, at: At) -> Option<(Element<'static>, At)> {
    let mut best: Option<(f64, i64, Target, At)> = None;
    for (id, view, item) in drawer.views_at(at, REACH) {
        for target in drawer.targets_of(item) {
            let Some(curve) = target.curve else { continue };
            let center = view.place.apply(curve.center);
            let radius = curve.radius * view.scale;
            let [x, y] = minus(at, center);
            let from_edge = (x.hypot(y) - radius).abs();
            // A whole circle can also be clicked in its middle.
            let far = if target.is_hole() && x.hypot(y) < radius {
                0.0
            } else {
                from_edge
            };
            let ends = curve.ends.map(|p| view.place.apply(p));
            let [a, m, b] = ends.map(|p| {
                let [x, y] = minus(p, center);
                y.atan2(x).to_degrees()
            });
            let here = y.atan2(x).to_degrees();
            let (from, to) = if (m - a).rem_euclid(360.0) <= (b - a).rem_euclid(360.0) {
                (a, b)
            } else {
                (b, a)
            };
            let is_on = target.is_hole()
                || (here - from + 3.0).rem_euclid(360.0) <= (to - from).rem_euclid(360.0) + 6.0;
            if is_on && far < best.as_ref().map_or(REACH, |b| b.0) {
                best = Some((far, id, target, center));
            }
        }
    }
    let (_, id, target, center) = best?;
    Some((target.arc_anchor(id, at)?, center))
}

/// The radius or the diameter of an arc or a hole.
fn round(kind: ItemKind, points: &[At], drawer: &Drawer) -> Made {
    let &[at, elbow, ..] = points else {
        return Err(Fault::Points);
    };
    let (anchor, center) = round_anchor(drawer, at).ok_or(Fault::NothingRound)?;
    let leader = minus(elbow, center);
    let is_left = leader[0] < 0.0;
    let mut made = if kind == ItemKind::DiametralDimension {
        // This kind has numbers where the others have names.
        let plan = format!(
            "{COMMON};{DIMENSION};AdditionalText;ArrowPosition=0;ElbowPosition={};Leader{{X=0;Y=0}};\
             ShowAdditionalText=false;TargetAnchor;TextPosition=4;Units=0",
            i32::from(is_left)
        );
        object("DiametralDimension", &plan)
    } else {
        let (name, code) = if is_left { ("Right", 1) } else { ("Left", 0) };
        let plan = format!(
            "{COMMON};{DIMENSION};AdditionalText;ArrowPosition=Outside;ArrowPositionV2=0;ElbowPosition={name};\
             ElbowPositionV2={code};Leader{{X=0;Y=0}};ShowAdditionalText=false;TargetAnchor;\
             TextPosition=OnTopOfElbow;TextPositionV2=2;Units=Metric;UnitsV2=0;ValueMode=Radius;ValueModeV2=0"
        );
        object("RadialDimension", &plan)
    };
    let before = if kind == ItemKind::DiametralDimension {
        "Ø"
    } else {
        "R"
    };
    set(&mut made, "TextPrefix", before);
    set_point(&mut made, "Leader", leader);
    put(&mut made, "TargetAnchor", anchor);
    Ok((made, dimension_styles()))
}

/// The nearest straight edge in a view, and its ends on the paper.
fn line_anchor(drawer: &Drawer, at: At) -> Option<(Element<'static>, [At; 2])> {
    let made = anchor_at(drawer, at, true);
    let found = anchor(&made)?;
    let &[a, b] = &found.points[..] else {
        return None;
    };
    let place = drawer.views.get(&found.view?)?.place;
    Some((made, [place.apply(a), place.apply(b)]))
}

/// Which of the four sectors between two lines a direction is in: whether it goes along with each of them.
pub fn sector(ends: [[At; 2]; 2], way: At) -> Option<[i32; 2]> {
    let [a, b] = ends.map(|[from, to]| unit(minus(to, from)));
    let (a, b) = (a?, b?);
    let turned = a[0] * b[1] - a[1] * b[0];
    if turned.abs() < 1e-6 {
        return None;
    }
    // As far along the first and the second line as it takes to get there.
    let along = (way[0] * b[1] - way[1] * b[0]) / turned;
    let other = (a[0] * way[1] - a[1] * way[0]) / turned;
    Some([along, other].map(|v| if v < 0.0 { -1 } else { 1 }))
}

fn angular(points: &[At], drawer: &Drawer) -> Made {
    let &[first, second, words, ..] = points else {
        return Err(Fault::Points);
    };
    let find = |at: At| line_anchor(drawer, at).ok_or(Fault::NothingStraight);
    let ((a, ends_a), (b, ends_b)) = (find(first)?, find(second)?);
    let center = crossing(ends_a, ends_b).ok_or(Fault::NothingStraight)?;
    let way = minus(words, center);
    let [x, y] = sector([ends_a, ends_b], way).ok_or(Fault::NothingStraight)?;
    let plan = format!(
        "{COMMON};{DIMENSION};ArrowPosition=Automatic;ArrowPositionV2=0;ElbowPosition=Automatic;ElbowPositionV2=0;\
         LineAnchor1;LineAnchor2;SelectionSector{{XSign={x};YSign={y}}};TargetSector{{XSign={x};YSign={y}}};\
         TextLocation{{X=0;Y=0}}"
    );
    let mut made = object("AngularDimension", &plan);
    put(&mut made, "LineAnchor1", a);
    put(&mut made, "LineAnchor2", b);
    set_point(&mut made, "TextLocation", way);
    Ok((made, dimension_styles()))
}

/// The point that everything is measured from, what is measured, and where the numbers are.
fn ordinate(points: &[At], drawer: &Drawer) -> Made {
    let [zero, others @ .., last] = points else {
        return Err(Fault::Points);
    };
    if others.is_empty() {
        return Err(Fault::Points);
    }
    let zero = anchor_at(drawer, *zero, false);
    let from = page_point(&zero).ok_or(Fault::Points)?;
    let anchors: Vec<_> = others
        .iter()
        .map(|at| anchor_at(drawer, *at, false))
        .collect();
    let on_paper = anchors.iter().filter_map(page_point).chain([from]);
    let [l, b, r, t] = around(on_paper).ok_or(Fault::Points)?;
    // The side on which it is farthest away from all points.
    let sides = [
        (last[0] - r, [1.0, 0.0]),
        (l - last[0], [-1.0, 0.0]),
        (last[1] - t, [0.0, 1.0]),
        (b - last[1], [0.0, -1.0]),
    ];
    let side = sides.into_iter().max_by(|a, b| a.0.total_cmp(&b.0));
    let out = side.map_or([0.0, 1.0], |(_, out)| out);
    let plan = format!(
        "{COMMON};ArrowStyle{{FullLength=24;HeadStyle=FilledArrow;HeadStyleV2=1;Id=0;Length=12.472440944881891;\
         Width=4.1574803149606305}};BaseLineDirection{{X=0;Y=0}};BaseLineOffset={};DimensionAnchorInfos;\
         DimensionAnchors;DimensionLineStyleId=0;DualTolerancePrecision=-1;DualUnits=Imperial;DualUnitsV2=1;\
         DualValuePrecision=-1;ExtensionLineStyleId=0;ExtensionLinesGap=1.5118110236220477;\
         ExtensionLinesOffset=1.5118110236220477;ExtentionLineTextTransition=37.795275590551185;FontStyleId=0;\
         ShowDualUnits=false;ShowUnitNames=true;TextColor#000000;TextPrefix;TextSuffix;ToleranceFontStyleId=0;\
         TolerancePrecision=-1;ToleranceTextColor#000000;ToleranceUseDocumentFont=true;Units=Metric;UnitsV2=0;\
         UseDocumentFont=true;ValuePrecision=-1;ZeroDimensionAnchor",
        written(dot(minus(*last, from), out).max(0.0))
    );
    let mut made = object("OrdinateDimensionsItem", &plan);
    set_point(&mut made, "BaseLineDirection", out);
    for anchor in anchors {
        let info = element(
            "DimensionAnchorInfo{NegativeTolerance=0;PositiveTolerance=0;ToleranceType=None;ToleranceTypeV2=0}",
        );
        if let Some(all) = made.at_mut("DimensionAnchorInfos") {
            all.push(info);
        }
        if let Some(all) = made.at_mut("DimensionAnchors") {
            all.push(renamed(anchor, "DimensionAnchor"));
        }
    }
    put(&mut made, "ZeroDimensionAnchor", zero);
    let mut styles = dimension_styles();
    styles.remove(0);
    Ok((made, styles))
}

fn center_mark(points: &[At], drawer: &Drawer) -> Made {
    let at = *points.first().ok_or(Fault::Points)?;
    let found = round_anchor(drawer, at);
    let plan = format!("{COMMON};FreePoint{{X=0;Y=0}};LineStyleId=0;Rotation=0;TargetAnchor~");
    let mut made = object("CenterMark", &plan);
    let middle = found.as_ref().map_or(at, |(_, center)| *center);
    set_point(&mut made, "FreePoint", middle);
    if let Some((anchor, _)) = found {
        put(&mut made, "TargetAnchor", anchor);
    }
    Ok((made, vec![stroke("LineStyleId", 0.1)]))
}

fn surface_finish(points: &[At], drawer: &Drawer) -> Made {
    let at = *points.first().ok_or(Fault::Points)?;
    let plan = format!(
        "{COMMON};AllowDifferentRequirements=false;ArrowStyleId=0;Direction~;ExtensionLineStyleId=0;\
         ExtensionLinesGap=2;ExtensionLinesOffset=2;FirstRequirement~;FontStyleId=0;FrameShift{{X=0;Y=0}};\
         FreePoint{{X=0;Y=0}};LayAndOrientationSymbol=None;MachiningAllowance~;ManufacturingMethod~;\
         SecondRequirement=Ra 6.3;Symbol=AnyProcessPermitted;SymbolLineStyleId=0;TargetAnchor~;TextColor#000000;\
         UseDocumentFontForText=true;WithLeader=false"
    );
    let mut made = object("SurfaceFinish", &plan);
    set_point(&mut made, "FreePoint", at);
    if let Some((anchor, [a, b])) = line_anchor(drawer, at) {
        // It is along the edge, as far from its middle as was clicked.
        let middle = [f64::midpoint(a[0], b[0]), f64::midpoint(a[1], b[1])];
        let view = whole(&anchor, "SnapTargetItemId").and_then(|id| drawer.views.get(&id));
        if let (Some(way), Some(view)) = (unit(minus(b, a)), view) {
            let far = dot(minus(at, middle), way) / view.scale;
            set_point(&mut made, "FrameShift", [far, 0.0]);
        }
        put(&mut made, "TargetAnchor", anchor);
    }
    let styles = vec![
        arrow(),
        font("FontStyleId", 10.0, false),
        stroke("SymbolLineStyleId", 0.2),
        stroke("ExtensionLineStyleId", 0.1),
    ];
    Ok((made, styles))
}

// ---- Views

/// What is written in the title, as a part of a plan.
fn plain_view(kind: &str, words: &str, more: &str, at: At) -> Element<'static> {
    let mut made = object(kind, &format!("{};{more}", view(words)));
    set_point(&mut made, "Location", at);
    made
}

fn titles() -> Vec<Needed> {
    vec![
        font("TitleFontStyleId", 14.0, false),
        font("FontStyleId", 14.0, false),
    ]
}

fn scaled(made: &mut Element<'static>, (a, b): (i32, i32)) {
    set(made, "Scale/Numenator", &a.to_string());
    set(made, "Scale/Denominator", &b.to_string());
}

/// The view that a detail can be of, at a point of the paper: the one in front.
fn source_at<'a>(drawer: &Drawer<'a>, at: At) -> Option<(i64, ViewPlace, &'a Element<'static>)> {
    let all = drawer.views_at(at, 0.0);
    let can = |kind: &str| {
        matches!(
            kind,
            "BoardAssemblyViewData" | "BoardFabricationViewData" | "DrillViewView"
        )
    };
    all.into_iter().rfind(|(.., item)| can(kind_of(item)))
}

fn detail(points: &[At], drawer: &Drawer) -> Made {
    let &[center, edge, at, ..] = points else {
        return Err(Fault::Points);
    };
    let (id, view, source) = source_at(drawer, center).ok_or(Fault::NoView)?;
    let middle = view.place.back().ok_or(Fault::NoView)?.apply(center);
    let [x, y] = minus(edge, center);
    let radius = (x.hypot(y) / view.scale).max(0.5);
    // The first letter that no other detail has.
    let used: Vec<String> = drawer
        .items
        .iter()
        .filter(|i| kind_of(i) == "BoardDetailViewData")
        .map(|i| text(i, "Label"))
        .collect();
    let label = ('A'..='Z').map(String::from).find(|l| !used.contains(l));
    let more = format!(
        "ConnectionLineStyleId=0;DetailAreaBorderLineStyleId=0;DisplayMode=WithLeader;DisplayModeV2=1;Label={};\
         Leader{{X=40;Y=40}};RectVector{{X={radius};Y={radius}}};Shape=0;SourceAreaBorderLineStyleId=0;\
         SourceAreaCenter{{X=0;Y=0}};SourceAreaRadius={radius};SourceViewId={id}",
        label.unwrap_or_else(|| "A".to_owned()),
        radius = written(radius),
    );
    let mut made = plain_view(
        "BoardDetailViewData",
        "DETAIL =ViewLabel (Scale =ViewScale)",
        &more,
        at,
    );
    set_point(&mut made, "SourceAreaCenter", middle);
    // The smallest usual scale at which it is at least twice as large.
    let wanted = 2.0 * scale_of(source, "Scale");
    let usual = super::sections::SCALES.iter().copied();
    let larger = usual.filter(|(a, b)| f64::from(*a) / f64::from(*b) >= wanted - 1e-9);
    let ratio = |(a, b): &(i32, i32)| f64::from(*a) / f64::from(*b);
    let scale = larger.min_by(|a, b| ratio(a).total_cmp(&ratio(b)));
    scaled(&mut made, scale.unwrap_or((10, 1)));
    let mut styles = titles();
    styles.extend(
        [
            ("ConnectionLineStyleId", 0.2),
            ("DetailAreaBorderLineStyleId", 0.2),
            ("SourceAreaBorderLineStyleId", 0.2),
        ]
        .map(|(path, width)| stroke(path, width)),
    );
    Ok((made, styles))
}

/// A part of its own, which is clicked in a view of the board.
fn component(points: &[At], drawer: &Drawer) -> Made {
    let &[on, at, ..] = points else {
        return Err(Fault::Points);
    };
    let name = drawer.part_at(on).ok_or(Fault::NoPart)?;
    let settings = super::new::SETTINGS
        .replace("AssemblyDrawing", "Default")
        .replace("ShowDesignator=true", "ShowDesignator=false");
    let more = format!(
        "BoardShapeLineStyleId=0;ComponentDesignator;ComponentDisplaySettings{{{settings}}};ComponentLineStyleId=0;\
         DistanceToBoard=56.692913385826778;HoleDisplayMode=MinimumDiameter;MinimumHoleDiameter=5.6692913385826778;\
         ProjectionInformation~;ShowSilkScreen=false;ShowSmdPads=false;ShowThroughHolePads=false;\
         SilkScreenDisplayMode=None;SmdPadsColor@media#00B0F0;ThroughHolePadsColor@media#92D050;\
         UseProjection=true;Variant=Document;{};ViewSide=Top;ViewSideV2=0",
        super::new::MORE_SETTINGS
    );
    let mut made = plain_view("ComponentViewData", "", &more, at);
    for path in [
        "Title",
        "ComponentDesignator",
        "ComponentDisplaySettings/ComponentDesignator",
    ] {
        set(&mut made, path, &name);
    }
    super::change::sync_title(&mut made);
    // Parts are small. As large as fits into a part of the sheet.
    let size = drawer.size_of_part(&name).unwrap_or([50.0; 2]);
    scaled(&mut made, super::new::fitting(size, [250.0, 250.0]));
    let mut styles = titles();
    styles.extend([
        stroke("BoardShapeLineStyleId", 0.5),
        stroke("ComponentLineStyleId", 0.2),
        clear("DissectedFillingStyleId"),
    ]);
    Ok((made, styles))
}

/// The size of the board at a scale that leaves space on the sheet, and that scale.
fn board_scale(drawer: &Drawer) -> ((i32, i32), At) {
    let [l, b, r, t] = drawer.shared.facts.area;
    let size = [r - l, t - b];
    let scale = super::new::fitting(size, [500.0, 400.0]);
    let times = f64::from(scale.0) / f64::from(scale.1);
    (scale, size.map(|v| v * times))
}

fn regions(points: &[At], drawer: &Drawer) -> Made {
    /// One for each stack of layers, light enough for lines on top.
    const PAINTS: [[u8; 4]; 4] = [
        [226, 239, 218, 255],
        [255, 242, 204, 255],
        [221, 235, 247, 255],
        [252, 228, 214, 255],
    ];
    let at = *points.first().ok_or(Fault::Points)?;
    let mut made = plain_view(
        "BoardRegionViewData",
        "Region View (Scale =ViewScale)",
        "BorderLineStyleId=0;RegionFillStyleIds@arrays",
        at,
    );
    scaled(&mut made, board_scale(drawer).0);
    let mut styles = titles();
    styles.push(stroke("BorderLineStyleId", 0.2));
    let mut stacks: Vec<&String> = Vec::new();
    for (stack, _) in &drawer.shared.facts.regions {
        if !stacks.contains(&stack) {
            stacks.push(stack);
        }
    }
    for (i, stack) in stacks.into_iter().enumerate() {
        // Styles are found by the name of the element, so that each gets one of its own until then.
        let name = format!("Value{i}");
        let mut pair = element("a:KeyValueOfstringint{a:Key;a:Value=0}");
        set(&mut pair, "Key", stack);
        if let Some(value) = pair.at_mut("Value") {
            value.name = format!("a:{name}").into();
        }
        if let Some(all) = made.at_mut("RegionFillStyleIds") {
            all.push(pair);
        }
        let paint = PAINTS[i % PAINTS.len()];
        styles.push((name, "FillStyles", new_fill(paint)));
    }
    Ok((made, styles))
}

/// Gives the fills of regions their right name again, once they have their numbers.
pub fn finish(made: &mut Element<'static>) {
    let pairs = made.at_mut("RegionFillStyleIds").into_iter();
    for child in pairs
        .flat_map(Element::children_mut)
        .flat_map(Element::children_mut)
    {
        if child.local().starts_with("Value") {
            child.name = "a:Value".into();
        }
    }
}

fn realistic(points: &[At], drawer: &Drawer) -> Made {
    let at = *points.first().ok_or(Fault::Points)?;
    let (scale, [wide, high]) = board_scale(drawer);
    let more = format!(
        "Height={};MaintainAspectRatio=true;Settings{{Bitmap~;CameraSettings{{FoldingRate=0;Fov=5;LookAtX=0;\
         LookAtY=0;LookAtZ=0;QuatW=1;QuatX=0;QuatY=0;QuatZ=0;ScreenHeight=0;ScreenWidth=0;UpX=0;UpY=1;UpZ=0;Zoom=0}};\
         Resolution=300;Variant=Document;ViewConfiguration@system~;ViewSideDataV2=0;Width={}}};Width={}",
        written(high),
        (wide / 96.0 * 300.0).round().max(1.0),
        written(wide),
    );
    let mut made = plain_view("BoardRealisticViewData", "Realistic View", &more, at);
    scaled(&mut made, scale);
    Ok((made, titles()))
}

fn isometric(points: &[At]) -> Made {
    let at = *points.first().ok_or(Fault::Points)?;
    let made = plain_view(
        "BoardProjectionViewData",
        "View from =ViewSide side (Scale =ViewScale)",
        "BoardShapeLineStyleId=0;ProjectionInformation~;ShowNoBom=false;Variant=Document;ViewSide=ISOFront",
        at,
    );
    let mut styles = titles();
    styles.push(stroke("BoardShapeLineStyleId", 0.1));
    Ok((made, styles))
}

fn via_type(points: &[At]) -> Made {
    let at = *points.first().ok_or(Fault::Points)?;
    let mut made = plain_view(
        "ViaTypeViewData",
        "Via Type =ViaType (Scale =ViewScale)",
        "CoverFillId=0;HoleFillId=0;LineStyleId=0;PlugFillId=0;Side=0;SourceStackId~;ViaType=1",
        at,
    );
    scaled(&mut made, (16, 1));
    let mut styles = titles();
    styles.push(stroke("LineStyleId", 0.2));
    for (path, paint) in [
        ("CoverFillId", [112, 173, 71, 255]),
        ("PlugFillId", [217, 217, 217, 255]),
        ("HoleFillId", [255, 255, 255, 255]),
    ] {
        styles.push((path.to_owned(), "FillStyles", new_fill(paint)));
    }
    Ok((made, styles))
}

fn transmission_lines(points: &[At]) -> Made {
    let at = *points.first().ok_or(Fault::Points)?;
    let columns: Vec<String> = LINE_COLUMNS
        .iter()
        .enumerate()
        .map(|(i, (name, shown))| {
            format!(
                "TransmissionLineColumnData{{Align=0;Caption={name};Order={i};Type={i};Visible={shown};Width=0}}"
            )
        })
        .collect();
    let plan = format!(
        "{COMMON};{};BoardSourceName@board;CaptionFontStyle=0;CaptionTextColor#000000;CaptionUseDocumentFont=true;\
         Columns{{{}}};DualUnits=1;DualValuePrecision=3;EvenRowColor#F3F3F3;HorizontalAlignment=0;LineStyle=0;\
         Location{{X=0;Y=0}};OddRowColor#D9D9D9;RowsFontStyle=0;RowsTextColor#000000;RowsUseDocumentFont=true;\
         ShowDualUnits=false;ShowUnitNames=true;Size{{Height=0;Width=0}};Units=0;UseDocumentDualUnits=true;\
         UseDocumentUnits=true;ValuePrecision=3;VerticalAlignment=2;VisibleLines@arrays~",
        title_element("Transmission Line Structure Table"),
        columns.join(";"),
    );
    let mut made = object("TransmissionLineTableData", &plan);
    set_point(&mut made, "Location", at);
    let styles = vec![
        font("FontStyleId", 14.0, false),
        font("CaptionFontStyle", 10.0, false),
        font("RowsFontStyle", 10.0, false),
        stroke("LineStyle", 0.2),
    ];
    Ok((made, styles))
}

/// Writes which way the line of a round dimension bends: with names in some kinds, and numbers in others.
pub fn bend(item: &mut Element<'static>) {
    let goes_left = super::values::point(item, "Leader").is_some_and(|[x, _]| x < 0.0);
    let (name, code) = if goes_left { ("Right", 1) } else { ("Left", 0) };
    if text(item, "ElbowPosition").parse::<i32>().is_ok() {
        set(item, "ElbowPosition", &code.to_string());
    } else {
        let is_new = item.at("ElbowPositionV2").is_some();
        choose(item, "ElbowPosition", name, is_new.then_some(code));
    }
}

/// Writes which sector an angular dimension is in, after its text was moved.
pub fn turn_angle(item: &mut Element<'static>, ends: [[At; 2]; 2]) {
    let way = super::values::point(item, "TextLocation");
    if let Some([x, y]) = way.and_then(|w| sector(ends, w)) {
        set(item, "TargetSector/XSign", &x.to_string());
        set(item, "TargetSector/YSign", &y.to_string());
    }
}
