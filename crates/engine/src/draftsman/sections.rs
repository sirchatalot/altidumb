//! What Properties says about the objects of a drawing. The names of fields are paths in their elements, or start with
//! a word and a colon for what takes more than writing a value: see `change.rs`.

use altium_io::xml::Element;

use super::canvas::MIL;
use super::draw::{Shared, kind_of, named_scale, quarters_of, scale_of, size_of};
use super::styles::THICKNESSES;
use super::values::{color, flag, number, point, rectangle, text, whole, written};
use crate::special::Scope;
use crate::{Section, Value};

/// What the file calls a kind of object, and what Altium's interface does.
const KINDS: [(&str, &str); 31] = [
    ("BoardAssemblyViewData", "Board Assembly View"),
    ("BoardFabricationViewData", "Board Fabrication View"),
    ("DrillViewView", "Drill Drawing View"),
    ("DrillTableBoardView", "Drill Table"),
    ("LayerStackLegendView", "Layer Stack Legend"),
    ("BillOfMaterialsView", "Bill Of Materials"),
    ("LinearDimension", "Linear Dimension"),
    ("Callout", "Callout"),
    ("Note", "Note"),
    ("Text", "Text"),
    ("Line", "Line"),
    ("Rectangle", "Rectangle"),
    ("Picture", "Graphic"),
    ("BoardProjectionViewData", "Board Isometric View"),
    ("BoardRealisticViewData", "Board Realistic View"),
    ("BoardDetailViewData", "Board Detail View"),
    ("BoardRegionViewData", "Board Region View"),
    ("ComponentViewData", "Component View"),
    ("ViaTypeViewData", "Via Type View"),
    (
        "TransmissionLineTableData",
        "Transmission Line Structure Table",
    ),
    ("Table", "Table"),
    ("RadialDimension", "Radial Dimension"),
    ("DiametralDimension", "Diametral Dimension"),
    ("AngularDimension", "Angular Dimension"),
    ("OrdinateDimensionsItem", "Ordinate Dimension"),
    ("AxisScale", "Axis Scale"),
    ("CenterMark", "Center Mark"),
    ("SurfaceFinish", "Surface Finish"),
    ("Arc", "Arc"),
    ("Circle", "Circle"),
    ("Region", "Region"),
];

pub fn is_known(kind: &str) -> bool {
    KINDS.iter().any(|(own, _)| *own == kind)
}

/// The kind of an item, and what to call it.
pub fn name_of(item: &Element, scope: &Scope) -> (&'static str, String) {
    let own = kind_of(item);
    let kind = KINDS
        .iter()
        .find(|(name, _)| *name == own)
        .map(|(_, kind)| *kind);
    let Some(kind) = kind else {
        return ("Object", own.to_owned());
    };
    let words = match own {
        "Text" => text(item, "Text"),
        "BoardAssemblyViewData" => format!("{} View", text(item, "ViewSide")),
        _ => text(item, "Title"),
    };
    let words = super::draw::resolved(scope, &words);
    (kind, words.lines().next().unwrap_or_default().to_owned())
}

/// Scales to choose from: the numerator and the denominator.
pub const SCALES: [(i32, i32); 13] = [
    (100, 1),
    (50, 1),
    (20, 1),
    (10, 1),
    (5, 1),
    (4, 1),
    (2, 1),
    (1, 1),
    (1, 2),
    (1, 4),
    (1, 5),
    (1, 10),
    (1, 20),
];
pub const SIDES: [(i32, &str); 6] = [
    (0, "Top"),
    (1, "Bottom"),
    (2, "Left"),
    (3, "Right"),
    (4, "Front"),
    (5, "Back"),
];
/// The directions of isometric views, as files have them.
pub const ISOMETRIC: [(i32, &str); 4] = [
    (0, "ISOTop"),
    (1, "ISOBottom"),
    (2, "ISOFront"),
    (3, "ISOBack"),
];
const ISOMETRIC_LABELS: [(i32, &str); 4] = [(0, "Top"), (1, "Bottom"), (2, "Front"), (3, "Back")];
const SHAPES: [(i32, &str); 2] = [(0, "Circle"), (1, "Rectangle")];
pub const TURNS: [(i32, &str); 4] = [(0, "0°"), (1, "90°"), (2, "180°"), (3, "270°")];
pub const ACROSS: [(i32, &str); 3] = [(0, "Left"), (1, "Center"), (2, "Right")];
pub const DOWN: [(i32, &str); 3] = [(0, "Top"), (1, "Center"), (2, "Bottom")];
pub const DASHES: [(i32, &str); 6] = [
    (0, "Solid"),
    (1, "Dashed"),
    (2, "Phantom"),
    (3, "Chain"),
    (4, "Center"),
    (5, "Stitch"),
];
// Altium has more of these. Their names in files aren't known, and a wrong one could make a file unreadable.
pub const TOLERANCES: [(i32, &str); 2] = [(0, "None"), (1, "Symmetric")];
pub const PLACES: [(i32, &str); 4] = [
    (0, "Outside"),
    (1, "Inside"),
    (2, "InsideAligned"),
    (3, "OutsideAligned"),
];
/// Where a view with parts has most of its settings.
pub const VIEW_SETTINGS: &str = "ViewComponentDisplaySettingsData";
const FIRST_MECHANICAL: i64 = 57;
const PLACE_LABELS: [(i32, &str); 4] = [
    (0, "Outside"),
    (1, "Inside"),
    (2, "Inside Aligned"),
    (3, "Outside Aligned"),
];
/// More cells than this are too many for a list.
pub const MOST_CELLS: usize = 400;
pub const UNITS: [(i32, &str); 3] = [(0, "Metric"), (1, "Imperial"), (2, "Inches")];
/// Sizes of paper in millimeters, wide. The letters are as in the file.
pub const PAPERS: [(&str, [f64; 2]); 11] = [
    ("A4", [297.0, 210.0]),
    ("A3", [420.0, 297.0]),
    ("A2", [594.0, 420.0]),
    ("A1", [841.0, 594.0]),
    ("A0", [1189.0, 841.0]),
    ("Letter", [279.4, 215.9]),
    ("Legal", [355.6, 215.9]),
    ("Tabloid", [431.8, 279.4]),
    ("C", [558.8, 431.8]),
    ("D", [863.6, 558.8]),
    ("E", [1117.6, 863.6]),
];

/// The number of a name in a list of choices.
pub fn code_of(list: &[(i32, &str)], name: &str) -> i32 {
    list.iter()
        .find(|(_, n)| *n == name)
        .map_or(-1, |(code, _)| *code)
}

fn rgb(element: &Element, path: &str) -> Value {
    let [r, g, b, _] = color(element, path).unwrap_or([0, 0, 0, 255]);
    Value::Color([r, g, b])
}

fn length(element: &Element, path: &str) -> Value {
    Value::Length(number(element, path).unwrap_or(0.0) * MIL)
}

fn scale_row(section: Section, item: &Element, name: &str) -> Section {
    let scale = scale_of(item, "Scale");
    let named: Vec<_> = SCALES
        .iter()
        .map(|(a, b)| named_scale(f64::from(*a) / f64::from(*b)))
        .collect();
    let mut choices: Vec<(i32, &str)> = named
        .iter()
        .enumerate()
        .map(|(i, n)| (i as i32, n.as_str()))
        .collect();
    let now = SCALES
        .iter()
        .position(|(a, b)| (f64::from(*a) / f64::from(*b) - scale).abs() < 1e-9);
    let own = named_scale(scale);
    if now.is_none() {
        choices.push((-1, &own));
    }
    section
        .choice(name, "scale:", now.map_or(-1, |i| i as i32), &choices)
        .text("Custom Scale", scale.to_string())
        .key("scale:custom")
}

fn letters(
    section: Section,
    item: &Element,
    shared: &Shared,
    [font, document, paint]: [&str; 3],
) -> Section {
    let style = shared.styles.letters(item, font, document, paint);
    let key = |what: &str| format!("font:{what}:{font}:{document}");
    section
        .text("Font", style.family.clone())
        .key(&key("family"))
        .text("Font Size", written(style.size))
        .key(&key("size"))
        .flag("Bold", style.bold)
        .key(&key("bold"))
        .flag("Italic", style.italic)
        .key(&key("italic"))
        .row("Color", rgb(item, paint))
        .key(&format!("color:{paint}"))
}

fn line(section: Section, item: &Element, shared: &Shared, path: &str) -> Section {
    let stroke = shared.styles.line(item, path);
    let millimeters = stroke.width / 96.0 * 25.4;
    let now = THICKNESSES
        .iter()
        .position(|t| (t - millimeters).abs() < 1e-3);
    let mut names: Vec<(i32, String)> = THICKNESSES
        .iter()
        .enumerate()
        .map(|(i, t)| (i as i32, format!("{t} mm")))
        .collect();
    if now.is_none() {
        names.push((-1, format!("{millimeters:.3} mm")));
    }
    let names: Vec<(i32, &str)> = names.iter().map(|(i, n)| (*i, n.as_str())).collect();
    let dash = shared.styles.dash_of(item, path);
    let [r, g, b, _] = stroke.color;
    section
        .choice(
            "Line Style",
            &format!("line:dash:{path}"),
            dash as i32,
            &DASHES,
        )
        .choice(
            "Thickness",
            &format!("line:width:{path}"),
            now.map_or(-1, |i| i as i32),
            &names,
        )
        .row("Color", Value::Color([r, g, b]))
        .key(&format!("line:color:{path}"))
}

pub fn of(
    item: &Element<'static>,
    shared: &Shared,
    page: &Element<'static>,
    scope: &Scope,
) -> Vec<Section> {
    let kind = kind_of(item);
    let mut all = Vec::new();
    let place = ["Location", "StartPoint", "Center"]
        .into_iter()
        .find(|n| point(item, n).is_some() && kind != "Line");
    let mut general = Section::new("General");
    if let Some(name) = place {
        let [x, y] = point(item, name).unwrap_or_default();
        general = general
            .row("(X/Y)", Value::Point([x * MIL, y * MIL]))
            .key(&format!("point:{name}"));
    }
    if let Some([x, y, _, _]) = rectangle(item, "Rect") {
        general = general
            .row("(X/Y)", Value::Point([x * MIL, y * MIL]))
            .key("point:Rect")
            .row("Width", length(item, "Rect/Width"))
            .key("length:Rect/Width")
            .row("Height", length(item, "Rect/Height"))
            .key("length:Rect/Height");
    }
    match kind {
        "BoardAssemblyViewData" | "BoardFabricationViewData" | "DrillViewView" => {
            let sides = if kind == "BoardAssemblyViewData" {
                &SIDES[..]
            } else {
                &SIDES[..2]
            };
            general = scale_row(general, item, "Scale")
                .choice(
                    "View Side",
                    "side:",
                    code_of(&SIDES, &text(item, "ViewSide")),
                    sides,
                )
                .choice(
                    "Rotation",
                    "turn:RotationV2",
                    quarters_of(item) as i32,
                    &TURNS,
                );
            if kind == "BoardFabricationViewData" {
                let layers = shared
                    .facts
                    .art
                    .iter()
                    .filter(|a| a.is_copper || !a.things.is_empty());
                let names: Vec<(i32, &str)> =
                    layers.map(|a| (a.id as i32, a.name.as_str())).collect();
                let own = layer_of(item) as i32;
                general = general.choice("Layer", "layer:", own, &names);
            }
            all.push(general);
            if kind == "BoardFabricationViewData" {
                all.push(layers(item, shared));
            }
            all.push(title(
                item,
                shared,
                "ShowTitle",
                "UseDocumentFontForTitle",
                "TitleColor",
            ));
            let edge = if kind == "DrillViewView" {
                "BoardLineStyleId"
            } else {
                "BoardShapeLineStyleId"
            };
            all.push(line(Section::new("Board Line"), item, shared, edge));
            if kind == "BoardAssemblyViewData" {
                all.push(line(
                    Section::new("Component Line"),
                    item,
                    shared,
                    "ComponentLineStyleId",
                ));
                let mut shows = Section::new("Components")
                    .flag("Show Silkscreen", flag(item, "ShowSilkScreen"))
                    .key("silkscreen:");
                if flag(item, "ShowSilkScreen") {
                    shows = shows
                        .row("Silkscreen Color", rgb(item, "SilkScreenColor"))
                        .key("color:SilkScreenColor");
                }
                let shows = shows
                    .flag("Show Designators", shows_designators(item))
                    .key("designators:")
                    .row("Minimum Hole Diameter", length(item, "MinimumHoleDiameter"))
                    .key("length:MinimumHoleDiameter");
                all.push(shows);
                if matches!(text(item, "ViewSide").as_str(), "Top" | "Bottom") {
                    all.push(more_data(item));
                    all.push(layers(item, shared));
                }
            }
        }
        "BoardProjectionViewData"
        | "ComponentViewData"
        | "BoardRegionViewData"
        | "ViaTypeViewData"
        | "BoardDetailViewData" => {
            if kind == "ComponentViewData" {
                general = general.text("Component", text(item, "ComponentDesignator"));
            }
            let side = text(item, "ViewSide");
            let code = |names: &[(i32, &str)]| names.iter().find(|(_, n)| *n == side).map(|n| n.0);
            general = match (code(&SIDES), code(&ISOMETRIC)) {
                (Some(code), _) => general.choice("View Side", "side:ViewSide", code, &SIDES),
                (_, Some(code)) => {
                    general.choice("View Side", "isometric:ViewSide", code, &ISOMETRIC_LABELS)
                }
                _ if side.is_empty() => general,
                _ => general.text("View Side", side.clone()),
            };
            general = scale_row(general, item, "Scale");
            if kind == "BoardDetailViewData" {
                let shape = whole(item, "Shape").unwrap_or(0) as i32;
                general = general
                    .text("Label", text(item, "Label"))
                    .key("text:Label")
                    .choice("Shape", "code:Shape", shape, &SHAPES);
                if shape == 0 {
                    general = general
                        .row("Radius", length(item, "SourceAreaRadius"))
                        .key("length:SourceAreaRadius");
                }
            }
            if item.at("Rotation").is_some() {
                let turn = quarters_of(item) as i32;
                general = general.choice("Rotation", "turn:RotationV2", turn, &TURNS);
            }
            all.push(general);
            all.push(title(
                item,
                shared,
                "ShowTitle",
                "UseDocumentFontForTitle",
                "TitleColor",
            ));
            for (name, path) in [
                ("Board Line", "BoardShapeLineStyleId"),
                ("Component Line", "ComponentLineStyleId"),
                ("Border", "BorderLineStyleId"),
                ("Border", "DetailAreaBorderLineStyleId"),
                ("Source Area", "SourceAreaBorderLineStyleId"),
                ("Leader", "ConnectionLineStyleId"),
                ("Line", "LineStyleId"),
            ] {
                if item.at(path).is_some() {
                    all.push(line(Section::new(name), item, shared, path));
                }
            }
        }
        "BoardRealisticViewData" => {
            general = general
                .row("Width", length(item, "Width"))
                .key("length:Width")
                .row("Height", length(item, "Height"))
                .key("length:Height");
            let side = whole(item, "Settings/ViewSideDataV2").and_then(|s| i32::try_from(s).ok());
            let has_own = !text(item, "Settings/Bitmap").is_empty();
            if let Some(side @ 0..=1) = side.filter(|_| !has_own) {
                let key = "code:Settings/ViewSideDataV2";
                general = general.choice("View Side", key, side, &SIDES[..2]);
            }
            all.push(general);
            all.push(title(
                item,
                shared,
                "ShowTitle",
                "UseDocumentFontForTitle",
                "TitleColor",
            ));
        }
        "TransmissionLineTableData" => {
            all.push(general);
            let paint = ["RowsFontStyle", "RowsUseDocumentFont", "RowsTextColor"];
            all.push(letters(Section::new("Text"), item, shared, paint));
            all.push(line(Section::new("Lines"), item, shared, "LineStyle"));
            all.push(columns(item, kind));
        }
        "Table" => {
            let [down, across] = size_of_table(item).map(|n| n.to_string());
            general = general.text("Rows", down).key("count:rows");
            all.push(general.text("Columns", across).key("count:columns"));
            all.push(title(
                item,
                shared,
                "IsShowTitle",
                "UseDocumentFontForTitle",
                "TitleTextColor",
            ));
            all.push(line(Section::new("Border"), item, shared, "LineStyleId"));
            all.push(line(
                Section::new("Lines"),
                item,
                shared,
                "InnerLineStyleId",
            ));
            all.push(cells(item));
        }
        "RadialDimension"
        | "DiametralDimension"
        | "AngularDimension"
        | "AxisScale"
        | "OrdinateDimensionsItem" => {
            let mut value = Section::new("Value");
            if matches!(
                kind,
                "RadialDimension" | "DiametralDimension" | "AngularDimension"
            ) {
                let measured = super::draw::measured_text(shared, page, item, scope.clone());
                value = value.text("Shown", measured);
            }
            // An angle would have to be written in degrees.
            if matches!(kind, "RadialDimension" | "DiametralDimension") {
                value = value
                    .flag("Override", flag(item, "IsValueOverridden"))
                    .key("flag:IsValueOverridden")
                    .row("Value", length(item, "OverriddenValue"))
                    .key("length:OverriddenValue");
            }
            value = value
                .text("Prefix", text(item, "TextPrefix"))
                .key("text:TextPrefix")
                .text("Suffix", text(item, "TextSuffix"))
                .key("text:TextSuffix");
            if kind != "AngularDimension" {
                value = value
                    .flag("Show Dual Units", flag(item, "ShowDualUnits"))
                    .key("flag:ShowDualUnits")
                    .flag("Show Unit Names", flag(item, "ShowUnitNames"))
                    .key("flag:ShowUnitNames");
            }
            all.push(value);
            all.push(letters(
                Section::new("Text"),
                item,
                shared,
                ["FontStyleId", "UseDocumentFont", "TextColor"],
            ));
            for (name, path) in [
                ("Dimension Line", "DimensionLineStyleId"),
                ("Extension Line", "ExtensionLineStyleId"),
            ] {
                all.push(line(Section::new(name), item, shared, path));
            }
        }
        "CenterMark" => all.push(line(Section::new("Line"), item, shared, "LineStyleId")),
        "SurfaceFinish" => {
            let mut words = Section::new("Surface Finish");
            for (name, path) in [
                ("First Requirement", "FirstRequirement"),
                ("Second Requirement", "SecondRequirement"),
                ("Manufacturing Method", "ManufacturingMethod"),
            ] {
                words = words
                    .text(name, text(item, path))
                    .key(&format!("text:{path}"));
            }
            all.push(words);
            all.push(letters(
                Section::new("Text"),
                item,
                shared,
                ["FontStyleId", "UseDocumentFontForText", "TextColor"],
            ));
            all.push(line(
                Section::new("Line"),
                item,
                shared,
                "SymbolLineStyleId",
            ));
        }
        "Arc" => {
            let degrees = |path: &str| written(number(item, path).unwrap_or(0.0));
            all.push(
                general
                    .row("Radius", length(item, "Radius"))
                    .key("arc:Radius")
                    .text("Start Angle", degrees("StartAngle"))
                    .key("arc:StartAngle")
                    .text("End Angle", degrees("EndAngle"))
                    .key("arc:EndAngle"),
            );
            all.push(line(Section::new("Line"), item, shared, "LineStyleId"));
        }
        "DrillTableBoardView" | "LayerStackLegendView" | "BillOfMaterialsView" => {
            all.push(general);
            let (document, font) = match kind {
                "BillOfMaterialsView" => ("UseTitleDocumentFont", "LabelFontStyleId"),
                "DrillTableBoardView" => ("UseDocumentFontForTitle", "LabelFontStyleId"),
                _ => ("UseDocumentFontForTitle", "TextFontStyleId"),
            };
            all.push(title(
                item,
                shared,
                "IsShowTitle",
                document,
                "TitleTextColor",
            ));
            all.push(letters(
                Section::new("Text"),
                item,
                shared,
                [font, "UseDocumentFont", "TextColor"],
            ));
            all.push(line(Section::new("Lines"), item, shared, "LineStyleId"));
            if item.at("IsShowFooter").is_some() {
                let footer = flag(item, "IsShowFooter");
                all.push(
                    Section::new("Footer")
                        .flag("Show Footer", footer)
                        .key("flag:IsShowFooter"),
                );
            }
            if kind != "LayerStackLegendView" {
                all.push(columns(item, kind));
            }
        }
        "LinearDimension" => {
            let measured = super::draw::measured_text(shared, page, item, scope.clone());
            let overridden = flag(item, "IsValueOverridden");
            all.push(
                Section::new("Value")
                    .text("Shown", measured)
                    .flag("Override", overridden)
                    .key("flag:IsValueOverridden")
                    .row("Value", length(item, "OverriddenValue"))
                    .key("length:OverriddenValue")
                    .text("Prefix", text(item, "TextPrefix"))
                    .key("text:TextPrefix")
                    .text("Suffix", text(item, "TextSuffix"))
                    .key("text:TextSuffix")
                    .flag("Show Dual Units", flag(item, "ShowDualUnits"))
                    .key("flag:ShowDualUnits")
                    .flag("Show Unit Names", flag(item, "ShowUnitNames"))
                    .key("flag:ShowUnitNames")
                    .choice(
                        "Text Position",
                        "place:",
                        code_of(&PLACES, &text(item, "TextPosition")),
                        &PLACE_LABELS,
                    ),
            );
            let kind = code_of(&TOLERANCES, &text(item, "ToleranceType"));
            all.push(
                Section::new("Tolerance")
                    .choice("Tolerance Type", "tolerance:", kind, &TOLERANCES)
                    .row("Tolerance", length(item, "PositiveTolerance"))
                    .key("length:PositiveTolerance"),
            );
            all.push(letters(
                Section::new("Text"),
                item,
                shared,
                ["FontStyleId", "UseDocumentFont", "TextColor"],
            ));
            all.push(line(
                Section::new("Dimension Line"),
                item,
                shared,
                "DimensionLineStyleId",
            ));
        }
        "Callout" => {
            let source = item.at("Sources").and_then(|s| s.children().next());
            let is_note = source.is_some_and(|s| text(s, "SourceType") == "NoteItem");
            let words = source.map(|s| text(s, "CustomText")).unwrap_or_default();
            let mut section = Section::new("Callout").choice(
                "Source Text",
                "source:",
                i32::from(is_note),
                &[(0, "Custom Text"), (1, "Note Item")],
            );
            if is_note {
                let notes = note_items(page);
                let own = source.map(|s| text(s, "NoteElementId")).unwrap_or_default();
                let now = notes
                    .iter()
                    .position(|(id, _)| *id == own)
                    .map_or(-1, |i| i as i32);
                let names: Vec<(i32, &str)> = notes
                    .iter()
                    .enumerate()
                    .map(|(i, (_, n))| (i as i32, n.as_str()))
                    .collect();
                section = section.choice("Note Item", "note:", now, &names);
            } else {
                section = section.text("Text", words).key("callout:text");
            }
            all.push(section);
            let paint = ["FontStyleId", "UseDocumentFont", "ForegroundTextColor"];
            all.push(letters(Section::new("Text"), item, shared, paint));
            all.push(line(Section::new("Line"), item, shared, "LineStyleId"));
        }
        "Note" => {
            all.push(
                general
                    .row("Width", length(item, "Width"))
                    .key("length:Width"),
            );
            all.push(title(
                item,
                shared,
                "TitleVisible",
                "UseDocumentFontForTitle",
                "TitleTextColor",
            ));
            let paint = [
                "ElementFontStyleId",
                "UseDocumentFontForElements",
                "ElementTextColor",
            ];
            all.push(letters(Section::new("Text"), item, shared, paint));
            let mut items = Section::new("Items");
            for (i, element) in item
                .at("Elements")
                .into_iter()
                .flat_map(Element::children)
                .enumerate()
            {
                items = items
                    .text((i + 1).to_string(), text(element, "Text"))
                    .key(&format!("note:text:{i}"))
                    .flag(
                        format!("{} Border", i + 1).as_str(),
                        text(element, "BorderStyle") != "None",
                    )
                    .key(&format!("note:border:{i}"));
            }
            all.push(items.text("Add", "").key("note:add"));
        }
        "Text" => {
            all.push(general);
            let words = Section::new("Text")
                .text("Text", text(item, "Text"))
                .key("text:Text");
            let words = letters(
                words,
                item,
                shared,
                ["FontStyleId", "UseDocumentFont", "Color"],
            );
            all.push(
                words
                    .choice(
                        "Horizontal",
                        "across:",
                        code_of(&ACROSS, &text(item, "HorizontalAlignment")),
                        &ACROSS,
                    )
                    .choice(
                        "Vertical",
                        "down:",
                        code_of(&DOWN, &text(item, "VerticalAlignment")),
                        &DOWN,
                    ),
            );
        }
        "Line" => {
            let ends = ["StartPoint", "EndPoint"].map(|n| point(item, n).unwrap_or_default());
            let [start, end] = ends.map(|p| Value::Point(p.map(|v| v * MIL)));
            all.push(
                general
                    .row("Start (X/Y)", start)
                    .key("point:StartPoint")
                    .row("End (X/Y)", end)
                    .key("point:EndPoint"),
            );
            all.push(line(Section::new("Line"), item, shared, "StyleId"));
        }
        "Rectangle" | "Circle" | "Region" => {
            if kind == "Circle" {
                general = general
                    .row("Radius", length(item, "Radius"))
                    .key("length:Radius");
            }
            all.push(general);
            all.push(line(Section::new("Border"), item, shared, "LineStyleId"));
            let fill = shared.styles.fill(item, "FillStyleId");
            let paint = match fill {
                Some((super::canvas::Filling::Solid(paint), _)) => paint,
                Some((super::canvas::Filling::Hatch { color, .. }, _)) => color,
                None => [255, 255, 255, 0],
            };
            all.push(
                Section::new("Fill")
                    .flag("Filled", paint[3] > 0)
                    .key("fill:on")
                    .row("Color", Value::Color([paint[0], paint[1], paint[2]]))
                    .key("fill:color"),
            );
        }
        "Picture" => all.push(general),
        _ => all.push(Section::new("General").text("Kind", kind)),
    }
    all.retain(|s| !s.rows.is_empty());
    all
}

/// The layer that a view of copper is named after. Older files have it by another number.
pub fn layer_of(item: &Element) -> i64 {
    whole(item, "LayerV7Id")
        .or_else(|| whole(item, "LayerV6Id"))
        .unwrap_or(1)
}

/// What a view with parts can show of the board besides them, with what it is called in the file.
const MORE: [(&str, &str, &str); 5] = [
    ("Topology", "ShowTopology", "TopologyColor"),
    ("SMD", "ShowSmdPads", "SmdPadsColor"),
    (
        "Through-Hole",
        "ShowThroughHolePads",
        "ThroughHolePadsColor",
    ),
    ("Mask", "ShowMaska", "MaskaColor"),
    // "Paste" alone is the command, and would be translated as that.
    ("Paste Mask", "ShowPasta", "PastaColor"),
];

fn more_data(item: &Element) -> Section {
    let mut section = Section::new("Show Additional Data");
    let Some(more) = item.at(VIEW_SETTINGS) else {
        return section;
    };
    for (label, shows, paint) in MORE {
        let on = flag(more, shows);
        section = section.flag(label, on).key(&format!("more:{shows}"));
        if on && more.at(paint).is_some() {
            section = section
                .row("Color", rgb(more, paint))
                .key(&format!("color:{VIEW_SETTINGS}/{paint}"));
        }
    }
    section
}

/// The layers that can be shown together. Views with parts have their own settings for all but the mechanical ones.
fn layers(item: &Element, shared: &Shared) -> Section {
    let mut section = Section::new("Layers");
    let has_parts = kind_of(item) == "BoardAssemblyViewData";
    let shown = item
        .at("ShowedLayers")
        .into_iter()
        .flat_map(Element::children);
    let shown: Vec<_> = shown.collect();
    for art in &shared.facts.art {
        if art.things.is_empty() || has_parts && art.id < FIRST_MECHANICAL {
            continue;
        }
        let own = shown.iter().find(|l| whole(l, "V7LayerId") == Some(art.id));
        let own = own.filter(|l| flag(l, "Visible"));
        section = section
            .flag(&art.name, own.is_some())
            .key(&format!("shown:{}", art.id));
        if let Some(own) = own.filter(|_| has_parts) {
            section = section
                .row("Color", rgb(own, "Color"))
                .key(&format!("shade:{}", art.id));
        }
    }
    section
}

/// What the title of a view says and looks like.
fn title(item: &Element, shared: &Shared, shown: &str, document: &str, paint: &str) -> Section {
    let section = Section::new("Title")
        .flag("Show Title", flag(item, shown))
        .key(&format!("flag:{shown}"))
        .text("Title", text(item, "Title"))
        .key("title:");
    letters(section, item, shared, ["TitleFontStyleId", document, paint])
}

pub fn shows_designators(item: &Element) -> bool {
    let first = item
        .at("ElementItems")
        .into_iter()
        .flat_map(Element::children);
    let mut captions = first.filter_map(|e| e.at("DesignatorData"));
    match captions.next() {
        Some(caption) => flag(caption, "IsShow") || captions.any(|c| flag(c, "IsShow")),
        None => item
            .at("DefaultComponentDisplaySettings")
            .is_some_and(|d| flag(d, "ShowDesignator")),
    }
}

/// The items of all notes on a page, by their ids.
pub fn note_items(page: &Element) -> Vec<(String, String)> {
    let items = page.at("Items").into_iter().flat_map(Element::children);
    let notes = items
        .filter(|i| kind_of(i) == "Note")
        .filter_map(|n| n.at("Elements"));
    notes
        .flat_map(|elements| elements.children().enumerate())
        .map(|(i, element)| {
            let words: String = text(element, "Text").chars().take(40).collect();
            (text(element, "Id"), format!("{}. {words}", i + 1))
        })
        .collect()
}

/// How many rows and columns a table has that was written by hand.
pub fn size_of_table(item: &Element) -> [usize; 2] {
    let rows = item.at("Rows").into_iter().flat_map(Element::children);
    let sizes: Vec<_> = rows.map(|r| r.children().count()).collect();
    [sizes.len(), sizes.into_iter().max().unwrap_or(0)]
}

/// The texts of a table that was written by hand, by row and column.
fn cells(item: &Element) -> Section {
    let mut section = Section::new("Cells");
    let rows = item.at("Rows").into_iter().flat_map(Element::children);
    let all = rows.enumerate().flat_map(|(r, row)| {
        row.children()
            .enumerate()
            .map(move |(c, cell)| (r, c, cell))
    });
    for (r, c, cell) in all.take(MOST_CELLS) {
        section = section
            .text(format!("{}, {}", r + 1, c + 1), text(cell, "Text"))
            .key(&format!("cell:{r}:{c}"));
    }
    section
}

/// Which columns a table has.
fn columns(item: &Element, kind: &str) -> Section {
    let mut section = Section::new("Columns");
    if kind == "TransmissionLineTableData" {
        let all = item.at("Columns").into_iter().flat_map(Element::children);
        for (i, column) in all.enumerate() {
            section = section
                .flag(&text(column, "Caption"), flag(column, "Visible"))
                .key(&format!("line column:{i}"));
        }
        return section;
    }
    if kind == "DrillTableBoardView" {
        for column in item.at("Columns").into_iter().flat_map(Element::children) {
            let (key, value) = (text(column, "Key"), column.at("Value"));
            let Some(value) = value else { continue };
            section = section
                .flag(&text(value, "Name"), flag(value, "Visible"))
                .key(&format!("column:{key}"));
        }
        return section;
    }
    for (i, column) in item
        .at("ShowedColumns")
        .into_iter()
        .flat_map(Element::children)
        .enumerate()
    {
        section = section
            .row(text(column, "Name"), length(column, "Width"))
            .key(&format!("width:{i}"));
    }
    section
}

/// Whether the program knows the value of a parameter by itself. Views have some of their own.
fn is_worked_out(name: &str) -> bool {
    crate::special::is_worked_out(&name.to_ascii_uppercase())
        || ["BOM", "View", "VersionControl_", "SheetNumber"]
            .iter()
            .any(|start| name.starts_with(start))
        || ["DocumentScale", "DocumentUnits", "SheetTotal"].contains(&name)
}

/// What Properties shows when nothing is selected.
pub fn document(shared: &Shared, page: &Element, parameters: &[(String, String)]) -> Vec<Section> {
    let options = &shared.options;
    let now = size_of(page).map(|v| v / 96.0 * 25.4);
    let names: Vec<(i32, &str)> = PAPERS
        .iter()
        .enumerate()
        .map(|(i, (n, _))| (i as i32, *n))
        .collect();
    let same = |size: &[f64; 2]| (size[0] - now[0]).abs() < 0.5 && (size[1] - now[1]).abs() < 0.5;
    let paper = PAPERS.iter().position(|(_, size)| same(size));
    let mut names = names;
    if paper.is_none() {
        names.push((-1, "Custom"));
    }
    let [width, height] = size_of(page).map(|v| Value::Length(v * MIL));
    let general = Section::new("General").choice(
        "Units",
        "page:units",
        match shared.units.main {
            super::units::Unit::Millimeters => 0,
            super::units::Unit::Mils => 1,
            super::units::Unit::Inches => 2,
        },
        &UNITS,
    );
    let sheet = Section::new("Page Options")
        .choice(
            "Sheet Size",
            "page:paper",
            paper.map_or(-1, |i| i as i32),
            &names,
        )
        .row("Width", width)
        .key("page:width")
        .row("Height", height)
        .key("page:height")
        .flag("Show Zones", flag(page, "ShowZones"))
        .key("page:zones")
        .row("Sheet Color", rgb(options, "SheetColor"))
        .key("page:color");
    let mut own = Section::new("Parameters");
    for (name, value) in parameters.iter().filter(|(n, _)| !is_worked_out(n)) {
        let shown = if value == "*" { "" } else { value };
        own = own
            .text(name.clone(), shown)
            .key(&format!("parameter:{name}"));
    }
    vec![scale_row(general, options, "Scale"), sheet, own]
}
