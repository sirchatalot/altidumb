//! An empty drawing, with the settings that every one has, and a border and a title block of our own.

use altium_io::xml::Element;

use super::plan::elements;
use super::values::written;

/// What layers are for, as Altium calls and numbers it, with the kind of dielectric, a color and one for what is
/// behind hatching.
const GOALS: [(&str, i32, i32, &str, Option<&str>); 14] = [
    ("PasteMask", 3, 0, "8C8C8C", None),
    ("Legend", 7, 0, "E0C000", None),
    ("SolderMask", 5, 0, "2E8B57", None),
    ("Signal", 1, 0, "000000", Some("F0A860")),
    ("Signal", 11, 0, "000000", Some("F0A860")),
    ("InternalPlane", 2, 0, "000000", Some("D08A40")),
    ("Dielectric", 0, 1, "D9DEC0", None),
    ("Dielectric", 0, 2, "C6CF9F", None),
    ("Other", 14, 1, "000000", Some("A8B8C8")),
    ("Other", 15, 2, "000000", Some("98989C")),
    ("Other", 16, 0, "7890A8", None),
    ("Other", 17, 0, "BBBBBB", None),
    ("Dielectric", 12, 1, "D9DEC0", None),
    ("Dielectric", 12, 2, "C6CF9F", None),
];

const COLUMNS: [(i32, &str); 22] = [
    (0, "Layer"),
    (1, "Material"),
    (2, "Thickness"),
    (3, "Dielectric Material"),
    (4, "Type"),
    (5, "Gerber"),
    (6, "Df"),
    (7, "Dk"),
    (8, "Process"),
    (9, "Manufacturer"),
    (10, "Frequency"),
    (11, "GlassTransTemp"),
    (12, "Comment"),
    (13, "Note"),
    (14, "Weight"),
    (15, "Description"),
    (16, "Constructions"),
    (17, "Solid"),
    (18, "Resin"),
    (19, "#"),
    (-3, "Visible"),
    (-2, "Pattern"),
];

/// Parameters that every document has, and the user's own among them.
const PARAMETERS: &str = "BOMPageNumber BOMTotalPages CurrentDate CurrentTime DocumentFullPathAndName DocumentName \
    DocumentScale DocumentUnits ModifiedDate VersionControl_RevNumber VersionControl_PrjFolderRevNumber \
    VersionControl_PCBDocumentRevNumber ProjectName Revision SheetNumber SheetNumber_OneSheet SheetTotal \
    ViewLayerName ViewSide ViewScale ViewLabel ViewVariantName FootprintName ComponentName Application_BuildNumber \
    Time Date ApprovedBy CheckedBy Author CompanyName DrawnBy Engineer Organization Address1 Address2 Address3 \
    Address4 Title DocumentNumber ImagePath Rule";

/// What a layer looks like, either with the number of its style or inside an element of its own.
fn goals(tuple: &str, by_name: bool, inside: bool) -> String {
    let one = |(i, (name, code, kind, color, back)): (
        usize,
        &(&str, i32, i32, &str, Option<&str>),
    )| {
        let first = if by_name {
            (*name).to_owned()
        } else {
            code.to_string()
        };
        let (pattern, twin, width, scale) = match back {
            Some(_) => ("Ansi31", 1, "0.52913385826771664", 3),
            None => ("Solid", 0, "0.37795275590551181", 5),
        };
        let back = back.unwrap_or("FFFFFF");
        let id = if inside { 0 } else { i };
        let style = format!(
            "Color#{color};HatchBackColor#{back};HatchLineThickness={width};HatchSpacingScale={scale};Id={id};\
             Pattern={pattern};PatternV2={twin};Rotation=0"
        );
        let style = if inside {
            format!("FillStyle{{{style}}}")
        } else {
            style
        };
        format!("a:{tuple}{{a:m_Item1={first};a:m_Item2={kind};a:m_Item3{{{style}}}}}")
    };
    GOALS
        .iter()
        .enumerate()
        .map(one)
        .collect::<Vec<_>>()
        .join(";")
}

fn options() -> String {
    let dashes = [
        ("Solid", ""),
        ("Dashed", "2.5 1.25"),
        ("Phantom", "12.5 2.5 2.5 2.5 2.5 2.5"),
        ("Chain", "12.5 2.5 2.5 2.5"),
        ("Center", "30 2.5 2.5 2.5"),
        ("Stitch", "1 1.25"),
    ];
    let dashes = dashes.iter().enumerate().map(|(i, (name, lengths))| {
        let pattern = match lengths
            .split(' ')
            .filter(|l| !l.is_empty())
            .map(|l| format!("a:double={l}"))
            .collect::<Vec<_>>()
        {
            none if none.is_empty() => "DashPattern@arrays~".to_owned(),
            some => format!("DashPattern@arrays{{{}}}", some.join(";")),
        };
        format!("LineDashPatternPresetData{{{pattern};Id={i};IsSystem=true;Name={name}}}")
    });
    let widths = super::styles::THICKNESSES
        .iter()
        .enumerate()
        .map(|(i, mm)| {
            let name = [
                "Thin", "Normal", "Thick", "Thick(2)", "Thick(3)", "Thick(4)", "Thick(5)",
            ][i];
            let width = written(mm / 25.4 * 96.0);
            format!(
                "LineThicknessPresetData{{Id={i};IsSystem=false;Name={name};Thickness={width}}}"
            )
        });
    format!(
        "DocumentOptions{{AssemblyVariant=Default;AssemblyVariantV2=Default;BomDataSource=Plate;BomDataSourceV2=0;\
         BomGroupPattern{{{BY_COMMENT}}};BorderColor@media#000000;BottomAssemblyLayerId=59;DecimalSeparator=.;\
         DualNominalPrecision=3;DualTolerancePrecision=3;DualUnits=Inches;DualUnitsV2=2;FontStyleId=1;\
         GridColor#C0C0C0;GridMultiplier=10;GridSize=9.6;GridVisible=true;IterateZonesAcrossSheets=false;\
         LayerColors@system{{{}}};LayerColorsV2@system{{{}}};LineStyleSettings{{DashPatternPresets{{{}}};\
         ThicknessPresets{{{}}}}};NonFittedComponentDisplayMode=MeshBox;NonFittedHatchingPatternStyleId=1;\
         NotesOrder=0;PrimaryNominalPrecision=2;PrimaryTolerancePrecision=2;ProjectionHoleDisplayMode=0;\
         Scale{{Denominator=1;Numenator=1}};SheetColor@media#FFFFFF;SnapEnabled=true;SnapToCircleCenters=true;\
         SnapToComponentReferences=true;SnapToGrid=true;SnapToLineCenters=true;SnapToPrimitiveBoundaries=true;\
         SnapToVertices=true;SnapToVisible=true;SnappingDistance=3.84;SnappingDistanceMultiplier=0;\
         TopAssemblyLayerId=58;ZoneLetterPosition=Rows;ZoneOrigin=TopLeft}}",
        goals("TupleOfGoalTypeDataintFillStylerL_PHwrUS", true, false),
        goals("TupleOfintintFillStyleRVNmsjj0", false, false),
        dashes.collect::<Vec<_>>().join(";"),
        widths.collect::<Vec<_>>().join(";"),
    )
}

const BY_COMMENT: &str = "BomColumn{BomColumnType=Comment;BomColumnTypeV2=4;DataType=0;ParameterSource~;ParameterSourceV2~;SchematicParameter}";

fn stack_logic() -> String {
    let names = COLUMNS
        .iter()
        .map(|(key, name)| format!("a:KeyValuePairOfintstring{{a:key={key};a:value={name}}}"));
    format!(
        "LayerStackLogic{{ColumnNames@generic{{{}}};HidedLayers;Patterns@system{{{}}};PatternsV2@system{{{}}};\
         ShowedColumns@arrays{{a:int=1;a:int=0;a:int=2;a:int=3;a:int=4;a:int=5}};TableLayerValues@system;\
         TotalName=Total thickness;TotalValue~}}",
        names.collect::<Vec<_>>().join(";"),
        goals("TupleOfGoalTypeDataintPatternDataDatarL_PHwrUS", true, true),
        goals("TupleOfintintPatternDataDataRVNmsjj0", false, true),
    )
}

/// The parts of the title block. Lines are from and to, in units of the paper from its lower right corner.
fn title_block([width, _]: [f64; 2], first: i64) -> String {
    const WIDE: f64 = 430.0;
    const MARGIN: f64 = 19.2;
    let (left, right) = (width - MARGIN - WIDE, width - MARGIN);
    let (bottom, step) = (MARGIN, 24.0);
    let top = bottom + 3.0 * step;
    let lines = [
        [left, top, right, top],
        [left, bottom, left, top],
        [left, bottom + step, right, bottom + step],
        [left, bottom + 2.0 * step, right, bottom + 2.0 * step],
        [left + 215.0, bottom, left + 215.0, bottom + 2.0 * step],
        [left + 325.0, bottom, left + 325.0, bottom + step],
    ];
    let texts = [
        // Text, where it is from the left and from below, and its width.
        ("=Title", 0.0, 2.0, WIDE),
        ("=CompanyName", 0.0, 1.0, 215.0),
        ("Document", 215.0, 1.0, 65.0),
        ("=DocumentNumber", 275.0, 1.0, 155.0),
        ("Revision", 0.0, 0.0, 65.0),
        ("=Revision", 60.0, 0.0, 155.0),
        ("Scale", 215.0, 0.0, 45.0),
        ("=DocumentScale", 255.0, 0.0, 70.0),
        ("Sheet", 325.0, 0.0, 45.0),
        ("=SheetNumber", 365.0, 0.0, 30.0),
        ("/", 383.0, 0.0, 20.0),
        ("=SheetTotal", 392.0, 0.0, 35.0),
    ];
    let common = |i: usize| {
        format!(
            "Id={};Anchor=Top Left;OriginatedFromTemplate=true",
            first + i as i64
        )
    };
    let lines = lines.iter().enumerate().map(|(i, [x1, y1, x2, y2])| {
        format!(
            "Item:Line{{{};EndPoint{{X={x2};Y={y2}}};StartPoint{{X={x1};Y={y1}}};StyleId=1}}",
            common(i)
        )
    });
    let count = lines.len();
    let texts = texts.iter().enumerate().map(|(i, (words, x, row, wide))| {
        let font = if i == 0 { 2 } else { 1 };
        // Altium's own title blocks have names and values apart, and no expressions.
        format!(
            "Item:Text{{{};ClipToBounds=false;Color#000000;FillStyleId=1;FontStyleId={font};HorizontalAlignment=Left;\
             Rect{{Height={step};Width={};X={};Y={}}};Rotation=Ccw0;Rotation2=0;Text={words};UseDocumentFont=false;\
             Version=1;VerticalAlignment=Center}}",
            common(count + i),
            (wide - 8.0).max(10.0),
            left + x + 6.0,
            bottom + row * step,
        )
    });
    lines.chain(texts).collect::<Vec<_>>().join(";")
}

/// The XML of an empty drawing on a sheet of A3.
pub fn document() -> String {
    let size = [420.0, 297.0].map(|mm: f64| mm / 25.4 * 96.0);
    let parameters = PARAMETERS.split_whitespace();
    let parameters = parameters
        .map(|n| format!("DrawingDocumentParameterData{{Name={n};Value~;Version@system~}}"));
    let plan = format!(
        "Id=0;ArrowStyles;BillOfMaterialsInformation~;BillOfMaterialsLogic{{ColumnNames@generic;DataSource=Plate;\
         GroupPattern{{{BY_COMMENT}}};TableValues@generic~}};BoardAssemblyInformation~;BoardFabricationInformation~;\
         BoardLayersGeometryInformation~;BoardProjectionInformation~;{};DrillTableInformation~;\
         DrillTableLogic{{AssignedSymbols;Grouping@arrays{{a:int=2;a:int=10;a:int=3}};SymbolFontStyle{{\
         Decorations=None;DecorationsV2=0;FamilyName=Arial;Id=0;Size=12}};SymbolLineStyle{{Color#000000;\
         DashPattern@arrays~;DashPatternPresetId~;Id=0;Thickness=0.4;ThicknessPresetId~}};SyncSymbolsWithPcb=false}};\
         EmbeddedInformation;FeatureData;FillStyles{{FillStyle{{Color#FFFFFF00;HatchBackColor#FFFFFF;\
         HatchLineThickness=0.37795275590551181;HatchSpacingScale=5;Id=1;Pattern=Solid;PatternV2=0;Rotation=0}}}};\
         FontStyles{{FontStyleData{{Decorations=None;DecorationsV2=0;FamilyName=Arial;Id=1;Size=10}};FontStyleData{{\
         Decorations=Bold;DecorationsV2=2;FamilyName=Arial;Id=2;Size=14}}}};\
         FormatAppVersion@system{{a:_Build=-1;a:_Major=21;a:_Minor=3;a:_Revision=-1}};FormatVersion=21;\
         InvertedMaskCleaned=true;IsPanel=false;ItemGUID~;LastUpdate=0001-01-01T00:00:00;LayerStackInformation~;{};\
         LineStyles{{LineStyleData{{Color#000000;DashPattern@arrays~;DashPatternPresetId=0;Id=1;\
         Thickness=0.75590551181102383;ThicknessPresetId=1}}}};MeasurementSystem=Metric;MeasurementSystemV2=0;\
         Pages{{Page{{Id=1;HorizontalZoneCount=8;Items{{{}}};Margin{{Bottom=19.2;Left=19.2;Right=19.2;Top=19.2}};\
         ShowZones=true;Size{{Height={};Width={}}};StandardSizeName=A3;TemplateFileName;VerticalZoneCount=6}}}};\
         Parameters{{{}}};ParametersData~;RevisionGUID~;SourceDocumentName;VaultGUID~;ViewMode=Continuous",
        options(),
        stack_logic(),
        title_block(size, 1),
        written(size[1]),
        written(size[0]),
        parameters.collect::<Vec<_>>().join(";"),
    );
    let mut document = Element::new("Document");
    document.attributes = " xmlns=\"http://schemas.datacontract.org/2004/07/Altium.Designer.PcbDrawing.DataSerialization.V1\" \
        xmlns:i=\"http://www.w3.org/2001/XMLSchema-instance\""
        .into();
    let now = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
    for mut part in elements(&plan) {
        if part.name == "LastUpdate" {
            part.set_text(&now);
        }
        document.push(part);
    }
    document.to_string()
}
