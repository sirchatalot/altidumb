//! Special strings, project parameters, and schematic/PCB expressions.
//!
//! Schematics evaluate strings starting with `=` (parameter indirection, concatenation with `+`
//! and single-quoted literals, arithmetic, and common functions). Boards evaluate `.Name` special
//! strings, embedded `'.Name'` placeholders, and `=` expressions. Raw expressions always stay
//! untouched in the file; only displayed and compiled values are resolved.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use altium::sch::{Component, Document as SheetDocument, Parameter};
use chrono::{DateTime, Local};

use crate::above::Above;
use crate::{Document, Kind, Project};

/// Recursion limit for chained parameter indirection (`Comment = =Value`, `Value = =C_BST`).
const MAX_DEPTH: usize = 16;
/// How deep the parentheses, functions and signs of an expression can be nested, with those of the parameters in it.
const MAX_NESTING: usize = 64;
/// How many parameters, and how many bytes of their values, one text can be made of. Parameters that each use the
/// next one several times would otherwise take forever.
const MAX_PARAMETERS: usize = 2_000;
const MAX_BYTES: usize = 256 * 1024;

/// How far the evaluation of one text has come.
#[derive(Default)]
struct Progress {
    /// The parameters that are being resolved, with the number of their layer.
    visited: Vec<(usize, String)>,
    nesting: usize,
    parameters: usize,
    bytes: usize,
}

impl Progress {
    /// Whether the text is too much work, and stays as it is.
    fn is_too_much(&self) -> bool {
        self.parameters > MAX_PARAMETERS || self.bytes > MAX_BYTES
    }
}

/// Project and file context used to resolve special strings on a sheet or board.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Context {
    /// Full path of the document, if it has one.
    pub document_path: Option<PathBuf>,
    /// File name of the document (e.g. `Board.PcbDoc` or `Sheet.SchDoc`).
    pub document_name: String,
    /// Full path of the owning `.PrjPcb`, if any.
    pub project_path: Option<PathBuf>,
    /// Project parameters, as saved in `[Parameter1]`, `[Parameter2]`, ...
    pub parameters: Vec<(String, String)>,
    /// What a sheet gets from its sheet symbols and the sheets that they are on.
    pub above: Above,
    /// 1-based sheet index and total schematic count in the project, when known.
    pub sheet_number: Option<usize>,
    pub sheet_total: Option<usize>,
    /// Active assembly variant name, if any.
    pub variant: Option<String>,
    /// When the file on disk was last changed, as `(YYYY-MM-DD, HH:MM:SS)` in local time, if known.
    pub modified: Option<(String, String)>,
    /// How sheets are drawn.
    pub display: crate::SheetDisplay,
}

impl Context {
    /// Context for a document, discovering its owning `.PrjPcb` from the filesystem if present.
    pub fn for_path(path: &Path) -> Self {
        match Project::find_for(path) {
            Some(project) => Self::from_project(path, &project),
            None => Self::standalone(path),
        }
    }

    /// Context for a document in a project that is known, if that lists it. Otherwise its project is looked for.
    pub fn in_project(path: &Path, project: Option<&Path>) -> Self {
        let project = project.and_then(|p| Project::open(p).ok());
        match project.filter(|p| p.lists(path)) {
            Some(project) => Self::from_project(path, &project),
            None => Self::for_path(path),
        }
    }

    /// Context for a document that does not belong to a known project.
    pub fn standalone(path: &Path) -> Self {
        Self {
            document_path: Some(path.to_owned()),
            document_name: file_name(path),
            project_path: None,
            parameters: Vec::new(),
            above: Above::default(),
            sheet_number: None,
            sheet_total: None,
            variant: None,
            modified: file_modified(path),
            display: crate::SheetDisplay::default(),
        }
    }

    /// Context for a document inside an open project.
    pub fn from_project(path: &Path, project: &Project) -> Self {
        Self::among(path, project, &|_| None)
    }

    /// The same where other documents of the project are open, and can have changes that aren't saved.
    pub fn among(
        path: &Path,
        project: &Project,
        open: &dyn Fn(&Path) -> Option<Arc<Document>>,
    ) -> Self {
        let sheets: Vec<&Path> = project
            .documents
            .iter()
            .filter(|d| d.kind == Some(Kind::Schematic))
            .map(|d| d.path.as_path())
            .collect();
        let sheet_number = sheets
            .iter()
            .position(|p| same_file(p, path))
            .map(|i| i + 1);
        let sheet_total = (!sheets.is_empty()).then_some(sheets.len());
        Self {
            document_path: Some(path.to_owned()),
            document_name: file_name(path),
            project_path: Some(project.path.clone()),
            parameters: project.parameters.clone(),
            above: Above::of(path, project, open),
            sheet_number,
            sheet_total,
            variant: None,
            modified: file_modified(path),
            display: crate::SheetDisplay::default(),
        }
    }

    /// The same for a variant of the project, or for the design without variations.
    pub fn with_variant(&self, name: Option<&str>) -> Self {
        Self {
            variant: name.map(str::to_owned),
            ..self.clone()
        }
    }

    /// Looks up a custom project parameter by name, ignoring ASCII case.
    pub fn parameter(&self, name: &str) -> Option<&str> {
        self.parameters
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// The owning project's file name (e.g. `Board.PrjPcb`).
    pub fn project_name(&self) -> Option<String> {
        self.project_path.as_deref().map(file_name)
    }

    /// Document file name without its extension (e.g. `Board`).
    pub fn document_stem(&self) -> String {
        Path::new(&self.document_name)
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }
}

/// Extra board-level facts available to PCB special strings (`.Layer_Name`, `.Track_Count`, ...).
#[derive(Debug, Clone, Copy, Default)]
pub struct BoardInfo<'a> {
    pub layer_name: &'a str,
    pub designator: Option<&'a str>,
    pub comment: Option<&'a str>,
    pub pattern: Option<&'a str>,
    pub layer_count: usize,
    pub component_count: usize,
    pub net_count: usize,
    pub track_count: usize,
    pub arc_count: usize,
    pub pad_count: usize,
    pub via_count: usize,
    pub fill_count: usize,
    pub region_count: usize,
}

/// Whether any PCB text in a list references a board count special string (`.Track_Count`, ...).
/// Used to avoid redrawing texts when unrelated objects change.
pub fn uses_board_counts(texts: &[altium::pcb::Text]) -> bool {
    const COUNTS: [&str; 9] = [
        "LAYER_COUNT",
        "COMPONENT_COUNT",
        "NET_COUNT",
        "TRACK_COUNT",
        "ARC_COUNT",
        "PAD_COUNT",
        "VIA_COUNT",
        "FILL_COUNT",
        "REGION_COUNT",
    ];
    texts.iter().any(|t| {
        let upper = t.text.to_ascii_uppercase();
        COUNTS.iter().any(|k| upper.contains(k))
    })
}

/// Ordered layers of parameters from highest to lowest precedence.
#[derive(Debug, Clone, Default)]
pub struct Scope {
    layers: Vec<BTreeMap<String, String>>,
    builtins: BTreeMap<String, String>,
}

impl Scope {
    pub fn new(context: &Context) -> Self {
        let mut scope = Self::default();
        if !context.parameters.is_empty() {
            scope.push_pairs(&context.parameters);
        }
        scope.fill_schematic_builtins(context);
        scope
    }

    /// What texts on a sheet can use. The sheet's own parameters come before those of the sheets above it, and what its
    /// sheet symbol says comes before both, as in [`Netlist::scope_for`](crate::Netlist::scope_for).
    pub fn of_sheet(context: &Context, doc: &SheetDocument) -> Self {
        let mut scope = Self::new(context);
        for layer in &context.above.sheets {
            scope.push_pairs(layer);
        }
        scope.push_sheet(doc);
        for layer in &context.above.symbols {
            scope.push_pairs(layer);
        }
        scope
    }

    /// Adds a parameter layer with higher priority than previously added layers.
    /// Call from lowest priority to highest, or build with [`Scope::with_layers`].
    pub fn push_pairs(&mut self, pairs: &[(String, String)]) {
        let mut map = BTreeMap::new();
        for (name, value) in pairs {
            map.entry(name.trim().to_ascii_uppercase())
                .or_insert_with(|| value.clone());
        }
        self.layers.insert(0, map);
    }

    /// Adds sheet-level parameters (those owned by the sheet itself, not sheet symbols or directives).
    pub fn push_sheet(&mut self, doc: &SheetDocument) {
        let mut map = BTreeMap::new();
        for p in sheet_parameters(doc) {
            map.entry(p.name.trim().to_ascii_uppercase())
                .or_insert_with(|| p.value.clone());
        }
        self.layers.insert(0, map);
    }

    /// Adds a component's own parameters and built-in properties (`CurrentFootprint`, `Description`, ...).
    pub fn push_component(&mut self, component: &Component) {
        let mut map = BTreeMap::new();
        for p in &component.parameters {
            map.entry(p.name.trim().to_ascii_uppercase())
                .or_insert_with(|| p.value.clone());
        }
        let footprint = component
            .current_footprint()
            .and_then(|m| m.model_name.as_deref())
            .unwrap_or_default();
        map.entry("CURRENTFOOTPRINT".to_owned())
            .or_insert_with(|| footprint.to_owned());
        if let Some(desc) = &component.description {
            map.entry("DESCRIPTION".to_owned())
                .or_insert_with(|| desc.clone());
        }
        if let Some(lib_ref) = &component.lib_reference {
            map.entry("LIBREFERENCE".to_owned())
                .or_insert_with(|| lib_ref.clone());
            map.entry("LIBRARYREFERENCE".to_owned())
                .or_insert_with(|| lib_ref.clone());
        }
        self.layers.insert(0, map);
    }

    /// Adds a single map of pre-uppercased names at the highest priority.
    pub fn push_map(&mut self, map: BTreeMap<String, String>) {
        if !map.is_empty() {
            self.layers.insert(0, map);
        }
    }

    fn fill_schematic_builtins(&mut self, context: &Context) {
        let b = &mut self.builtins;
        if !context.document_name.is_empty() {
            b.insert("DOCUMENTNAME".to_owned(), context.document_name.clone());
        }
        if let Some(path) = &context.document_path {
            b.insert(
                "DOCUMENTFULLPATHANDNAME".to_owned(),
                path.to_string_lossy().into_owned(),
            );
        } else if !context.document_name.is_empty() {
            b.insert(
                "DOCUMENTFULLPATHANDNAME".to_owned(),
                context.document_name.clone(),
            );
        }
        if let Some(name) = context.project_name() {
            b.insert("PROJECTNAME".to_owned(), name);
        }
        if let Some(path) = &context.project_path {
            b.insert(
                "PROJECTFULLPATHANDNAME".to_owned(),
                path.to_string_lossy().into_owned(),
            );
        }
        if let Some(n) = context.sheet_number {
            b.insert("SHEETNUMBER".to_owned(), n.to_string());
        }
        if let Some(total) = context.sheet_total {
            b.insert("SHEETTOTAL".to_owned(), total.to_string());
        }
        if let Some((date, time)) = &context.modified {
            b.insert("MODIFIEDDATE".to_owned(), date.clone());
            b.insert("MODIFIEDTIME".to_owned(), time.clone());
        }
        b.insert(
            "VARIANTNAME".to_owned(),
            context
                .variant
                .clone()
                .unwrap_or_else(|| "No Variations".to_owned()),
        );
        b.insert(
            "APPLICATION_BUILDNUMBER".to_owned(),
            format!("Altidumb {}", crate::VERSION),
        );
    }

    fn fill_pcb_builtins(&mut self, context: &Context, board: &BoardInfo<'_>) {
        let b = &mut self.builtins;
        if let Some(d) = board.designator {
            b.insert("DESIGNATOR".to_owned(), d.to_owned());
        }
        if let Some(c) = board.comment {
            b.insert("COMMENT".to_owned(), c.to_owned());
        }
        if let Some(p) = board.pattern {
            b.insert("PATTERN".to_owned(), p.to_owned());
        }
        if !board.layer_name.is_empty() {
            b.insert("LAYER_NAME".to_owned(), board.layer_name.to_owned());
        }
        if !context.document_name.is_empty() {
            b.insert(
                "PCB_FILE_NAME_NO_PATH".to_owned(),
                context.document_name.clone(),
            );
            b.insert("PCB_FILE_NAME_NO_EXT".to_owned(), context.document_stem());
            b.insert("PLOT_FILE_NAME".to_owned(), context.document_name.clone());
        }
        if let Some(path) = &context.document_path {
            b.insert(
                "PCB_FILE_NAME".to_owned(),
                path.to_string_lossy().into_owned(),
            );
        } else if !context.document_name.is_empty() {
            b.insert("PCB_FILE_NAME".to_owned(), context.document_name.clone());
        }
        b.insert("LAYER_COUNT".to_owned(), board.layer_count.to_string());
        b.insert(
            "COMPONENT_COUNT".to_owned(),
            board.component_count.to_string(),
        );
        b.insert("NET_COUNT".to_owned(), board.net_count.to_string());
        b.insert("TRACK_COUNT".to_owned(), board.track_count.to_string());
        b.insert("ARC_COUNT".to_owned(), board.arc_count.to_string());
        b.insert("PAD_COUNT".to_owned(), board.pad_count.to_string());
        b.insert("VIA_COUNT".to_owned(), board.via_count.to_string());
        b.insert("FILL_COUNT".to_owned(), board.fill_count.to_string());
        b.insert("REGION_COUNT".to_owned(), board.region_count.to_string());
    }

    /// Resolves a schematic string (`=...`), preserving plain text unchanged.
    /// When resolving the value of a parameter `own_name` defined in layer `own_layer`,
    /// a self-reference like `C_BST = =C_BST` skips `own_layer` and inherits from outer scopes.
    pub fn resolve_schematic(&self, raw: &str, skip: Option<(usize, &str)>) -> String {
        let mut progress = Progress::default();
        if let Some((layer, name)) = skip {
            let name = name.trim().to_ascii_uppercase();
            progress.visited.push((layer, name));
        }
        self.eval_text(raw, &mut progress, 0)
    }

    /// The value of a parameter, with what is in it resolved.
    fn eval_parameter(&self, name: &str, progress: &mut Progress, depth: usize) -> Option<String> {
        let (layer, value) = self.lookup(name, &progress.visited)?;
        progress.parameters += 1;
        progress.bytes += value.len();
        if progress.is_too_much() {
            return None;
        }
        let name = name.trim().to_ascii_uppercase();
        progress.visited.push((layer, name));
        let resolved = self.eval_text(&value, progress, depth + 1);
        progress.visited.pop();
        Some(resolved)
    }

    fn eval_text(&self, raw: &str, progress: &mut Progress, depth: usize) -> String {
        let Some(rest) = raw.strip_prefix('=') else {
            return raw.to_owned();
        };
        if depth >= MAX_DEPTH {
            return raw.to_owned();
        }
        let expr = rest.trim();
        if expr.is_empty() {
            return raw.to_owned();
        }
        // Direct parameter name lookup first (handles names with spaces or hyphens like `Part Number`).
        if let Some(value) = self.eval_parameter(expr, progress, depth) {
            return value;
        }
        // Otherwise parse as a formula / concatenation expression.
        if !looks_like_expression(expr) {
            return raw.to_owned();
        }
        match eval_expression(expr, self, progress, depth) {
            Some(value) => value.into_string(),
            None => raw.to_owned(),
        }
    }

    /// Looks up a parameter name across layers, skipping any `(layer, name)` already being resolved.
    fn lookup(&self, name: &str, visited: &[(usize, String)]) -> Option<(usize, String)> {
        let key = name.trim().to_ascii_uppercase();
        if key.is_empty() {
            return None;
        }
        let mut unset = None;
        for (layer, map) in self.layers.iter().enumerate() {
            if visited.iter().any(|(l, k)| *l == layer && *k == key) {
                continue;
            }
            if let Some(value) = map.get(&key) {
                // Altium saves the parameters that it works out itself without a value or with `*`.
                if matches!(value.trim(), "" | "*") && is_worked_out(&key) {
                    unset = Some(layer);
                    break;
                }
                return Some((layer, value.clone()));
            }
        }
        let builtin_layer = self.layers.len();
        if !visited
            .iter()
            .any(|(l, k)| *l == builtin_layer && *k == key)
        {
            if let Some(value) = self.builtins.get(&key) {
                return Some((builtin_layer, value.clone()));
            }
            if let Some(value) = clock_builtin(&key) {
                return Some((builtin_layer, value));
            }
        }
        // Nobody knows the number of a sheet without a project, for example.
        unset.map(|layer| (layer, String::new()))
    }
}

/// Whether Altium works a parameter out itself, by its name in capitals.
pub(crate) fn is_worked_out(key: &str) -> bool {
    matches!(
        key,
        "SHEETNUMBER"
            | "SHEETTOTAL"
            | "DOCUMENTNAME"
            | "DOCUMENTFULLPATHANDNAME"
            | "PROJECTNAME"
            | "PROJECTFULLPATHANDNAME"
            | "VARIANTNAME"
            | "APPLICATION_BUILDNUMBER"
            | "CURRENTDATE"
            | "CURRENTTIME"
            | "MODIFIEDDATE"
            | "MODIFIEDTIME"
    )
}

/// Sheet-level parameters (`RECORD=41` owned by the sheet record 0, not by sheet symbols, ports,
/// parameter sets, or blankets).
pub fn sheet_parameters(doc: &SheetDocument) -> impl Iterator<Item = &Parameter> {
    let owned_elsewhere: std::collections::HashSet<i32> = doc
        .ports
        .iter()
        .map(|p| &p.common)
        .chain(doc.sheet_symbols.iter().map(|p| &p.common))
        .chain(doc.parameter_sets.iter().map(|p| &p.common))
        .chain(doc.blankets.iter().map(|p| &p.common))
        .filter_map(|c| c.source_index)
        .collect();
    doc.parameters
        .iter()
        .filter(move |p| !owned_elsewhere.contains(&p.common.owner_index))
}

/// Parameters attached to a specific sheet symbol (`RECORD=41` with `OwnerIndex` equal to the
/// sheet symbol's record position).
pub fn sheet_symbol_parameters(doc: &SheetDocument, symbol_index: usize) -> Vec<(String, String)> {
    let Some(owner) = doc
        .sheet_symbols
        .get(symbol_index)
        .and_then(|s| s.common.source_index)
    else {
        return Vec::new();
    };
    doc.parameters
        .iter()
        .filter(|p| p.common.owner_index == owner)
        .map(|p| (p.name.clone(), p.value.clone()))
        .collect()
}

/// Resolves a schematic text string or parameter on a sheet.
pub fn resolve_on_sheet(
    context: &Context,
    doc: &SheetDocument,
    component: Option<&Component>,
    raw: &str,
    own_parameter: Option<&str>,
) -> String {
    if !raw.starts_with('=') {
        return raw.to_owned();
    }
    let mut scope = Scope::of_sheet(context, doc);
    if let Some(component) = component {
        scope.push_component(component);
    }
    let skip = own_parameter.map(|name| (0, name));
    scope.resolve_schematic(raw, skip)
}

/// Resolves a PCB text string:
/// - Standalone `.Name` (built-in PCB special strings and custom project parameters)
/// - Embedded `'.Name'` placeholders inside static text (Altium's PCB concatenation syntax)
/// - Leading `=...` expressions referencing project parameters and built-in PCB special strings
pub fn resolve_pcb(context: &Context, board: &BoardInfo<'_>, raw: &str) -> String {
    let mut scope = Scope::new(context);
    scope.fill_pcb_builtins(context, board);

    // 1. Standalone `.Name`
    let trimmed = raw.trim();
    if let Some(name) = trimmed.strip_prefix('.')
        && !name.is_empty()
        && !name.contains(['\'', '"', ' ', '\t', '\r', '\n'])
        && let Some(value) = resolve_pcb_token(&scope, name, &mut Progress::default())
    {
        return value;
    }

    // 2. Leading `=...` expression (formulas, concatenation, or `=ProjectRev`)
    if raw.starts_with('=') {
        return scope.resolve_schematic(raw, None);
    }

    // 3. Embedded `'.Name'` placeholders (e.g. `Board: '.BoardName' Rev '.ProjectRev'`)
    if raw.contains("'.") {
        return expand_quoted_pcb_tokens(raw, &scope);
    }

    raw.to_owned()
}

fn resolve_pcb_token(scope: &Scope, name: &str, progress: &mut Progress) -> Option<String> {
    let value = scope.eval_parameter(name, progress, 0)?;
    (!progress.is_too_much()).then_some(value)
}

fn expand_quoted_pcb_tokens(raw: &str, scope: &Scope) -> String {
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len());
    let mut progress = Progress::default();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\''
            && i + 2 < bytes.len()
            && bytes[i + 1] == b'.'
            && let Some(end_rel) = raw[i + 2..].find('\'')
        {
            let name = &raw[i + 2..i + 2 + end_rel];
            if !name.is_empty()
                && !name.contains(['\r', '\n'])
                && let Some(value) = resolve_pcb_token(scope, name, &mut progress)
            {
                out.push_str(&value);
                i += 2 + end_rel + 1;
                continue;
            }
        }
        let ch = raw[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn clock_builtin(upper_key: &str) -> Option<String> {
    match upper_key {
        "CURRENTDATE" | "PRINT_DATE" => Some(format_time(SystemTime::now()).0),
        "CURRENTTIME" | "PRINT_TIME" => Some(format_time(SystemTime::now()).1),
        _ => None,
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn file_modified(path: &Path) -> Option<(String, String)> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    Some(format_time(modified))
}

/// Date and time as `(YYYY-MM-DD, HH:MM:SS)`, in the time zone of the computer.
fn format_time(time: SystemTime) -> (String, String) {
    let time = DateTime::<Local>::from(time);
    let of = |format: &str| time.format(format).to_string();
    (of("%Y-%m-%d"), of("%H:%M:%S"))
}

pub(crate) fn same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (a.canonicalize().ok(), b.canonicalize().ok()) {
        (Some(ca), Some(cb)) => ca == cb,
        _ => false,
    }
}

// ---------------------------------------------------------------------------
// Schematic formula & concatenation expression evaluator
// ---------------------------------------------------------------------------

fn looks_like_expression(expr: &str) -> bool {
    expr.contains(['\'', '"', '+', '-', '*', '/', '(', ')', '=', '<', '>'])
}

#[derive(Debug, Clone)]
enum Val {
    Number(f64),
    Bool(bool),
    /// `quoted` is true for string literals (`'...'`) and concatenated strings.
    Text(String, bool),
}

impl Val {
    fn into_string(self) -> String {
        match self {
            Self::Number(n) => format_number(n),
            Self::Bool(b) => if b { "TRUE" } else { "FALSE" }.to_owned(),
            Self::Text(s, _) => s,
        }
    }

    fn as_number(&self) -> Option<f64> {
        match self {
            Self::Number(n) => n.is_finite().then_some(*n),
            Self::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
            Self::Text(s, _) => {
                let n = s.trim().parse::<f64>().ok()?;
                n.is_finite().then_some(n)
            }
        }
    }

    /// True when the value is numeric and was not explicitly quoted as text.
    fn as_unquoted_number(&self) -> Option<f64> {
        match self {
            Self::Text(_, true) => None,
            other => other.as_number(),
        }
    }

    fn is_truthy(&self) -> bool {
        match self {
            Self::Bool(b) => *b,
            Self::Number(n) => *n != 0.0,
            Self::Text(s, _) => {
                let t = s.trim();
                !t.is_empty() && !t.eq_ignore_ascii_case("false") && t != "0"
            }
        }
    }
}

fn format_number(n: f64) -> String {
    if !n.is_finite() {
        return String::new();
    }
    let rounded = n.round();
    if (n - rounded).abs() < 1e-12 && rounded.abs() < (i64::MAX as f64) {
        return (rounded as i64).to_string();
    }
    let s = format!("{n:.10}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".to_owned()
    } else {
        s.to_owned()
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Number(f64),
    String(String),
    Ident(String),
    /// The name of a parameter in double quotes. It can have spaces, and is never a function.
    Name(String),
    Plus,
    Minus,
    Star,
    Slash,
    LParen,
    RParen,
    Comma,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

fn tokenize(input: &str) -> Option<Vec<Token>> {
    let bytes = input.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        match b {
            b'\'' | b'"' => {
                let quote = b;
                i += 1;
                let mut s = String::new();
                let mut closed = false;
                while i < bytes.len() {
                    if bytes[i] == quote {
                        if i + 1 < bytes.len() && bytes[i + 1] == quote {
                            s.push(quote as char);
                            i += 2;
                        } else {
                            i += 1;
                            closed = true;
                            break;
                        }
                    } else {
                        let ch = input[i..].chars().next()?;
                        s.push(ch);
                        i += ch.len_utf8();
                    }
                }
                if !closed {
                    return None;
                }
                // Single quotes are for text, double quotes for the name of a parameter.
                tokens.push(match quote {
                    b'"' => Token::Name(s),
                    _ => Token::String(s),
                });
            }
            b'+' => {
                tokens.push(Token::Plus);
                i += 1;
            }
            b'-' => {
                tokens.push(Token::Minus);
                i += 1;
            }
            b'*' => {
                tokens.push(Token::Star);
                i += 1;
            }
            b'/' => {
                tokens.push(Token::Slash);
                i += 1;
            }
            b'(' => {
                tokens.push(Token::LParen);
                i += 1;
            }
            b')' => {
                tokens.push(Token::RParen);
                i += 1;
            }
            b',' => {
                tokens.push(Token::Comma);
                i += 1;
            }
            b'=' => {
                if bytes.get(i + 1) == Some(&b'=') {
                    i += 2;
                } else {
                    i += 1;
                }
                tokens.push(Token::Eq);
            }
            b'!' if bytes.get(i + 1) == Some(&b'=') => {
                tokens.push(Token::Ne);
                i += 2;
            }
            b'<' => match bytes.get(i + 1) {
                Some(b'=') => {
                    tokens.push(Token::Le);
                    i += 2;
                }
                Some(b'>') => {
                    tokens.push(Token::Ne);
                    i += 2;
                }
                _ => {
                    tokens.push(Token::Lt);
                    i += 1;
                }
            },
            b'>' => match bytes.get(i + 1) {
                Some(b'=') => {
                    tokens.push(Token::Ge);
                    i += 2;
                }
                _ => {
                    tokens.push(Token::Gt);
                    i += 1;
                }
            },
            b'0'..=b'9' => {
                let start = i;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                if i < bytes.len() && bytes[i] == b'.' {
                    i += 1;
                    while i < bytes.len() && bytes[i].is_ascii_digit() {
                        i += 1;
                    }
                }
                if i < bytes.len() && matches!(bytes[i], b'e' | b'E') {
                    let exp = i;
                    i += 1;
                    if i < bytes.len() && matches!(bytes[i], b'+' | b'-') {
                        i += 1;
                    }
                    let digits = i;
                    while i < bytes.len() && bytes[i].is_ascii_digit() {
                        i += 1;
                    }
                    if i == digits {
                        i = exp;
                    }
                }
                // Trailing letters mean something like `3.3V` or `10k`, not a valid formula token.
                if i < bytes.len() && (bytes[i].is_ascii_alphabetic() || bytes[i] == b'_') {
                    return None;
                }
                let n = input[start..i].parse::<f64>().ok()?;
                tokens.push(Token::Number(n));
            }
            b'{' => {
                let end = input[i + 1..].find('}')?;
                let name = input[i + 1..i + 1 + end].trim().to_owned();
                if name.is_empty() {
                    return None;
                }
                tokens.push(Token::Ident(name));
                i += end + 2;
            }
            _ if b.is_ascii_alphabetic() || b == b'_' => {
                let start = i;
                while i < bytes.len()
                    && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'_' | b'.'))
                {
                    i += 1;
                }
                tokens.push(Token::Ident(input[start..i].to_owned()));
            }
            _ => return None,
        }
    }
    Some(tokens)
}

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
    scope: &'a Scope,
    progress: &'a mut Progress,
    depth: usize,
}

fn eval_expression(
    expr: &str,
    scope: &Scope,
    progress: &mut Progress,
    depth: usize,
) -> Option<Val> {
    let tokens = tokenize(expr)?;
    match &tokens[..] {
        [] => return None,
        // Without such a parameter, the text stays as it is, just like a name without quotes.
        [Token::Name(name)] if scope.lookup(name, &progress.visited).is_none() => return None,
        _ => {}
    }
    let mut parser = Parser {
        tokens: &tokens,
        pos: 0,
        scope,
        progress,
        depth,
    };
    let val = parser.parse_comparison()?;
    if parser.pos != parser.tokens.len() {
        return None;
    }
    Some(val)
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<&Token> {
        let tok = self.tokens.get(self.pos)?;
        self.pos += 1;
        Some(tok)
    }

    fn parse_comparison(&mut self) -> Option<Val> {
        let mut left = self.parse_additive()?;
        while let Some(op) = self.peek().cloned() {
            if !matches!(
                op,
                Token::Eq | Token::Ne | Token::Lt | Token::Le | Token::Gt | Token::Ge
            ) {
                break;
            }
            self.next();
            let right = self.parse_additive()?;
            let cmp = match (left.as_number(), right.as_number()) {
                (Some(a), Some(b)) => a.partial_cmp(&b)?,
                _ => left
                    .into_string()
                    .to_ascii_lowercase()
                    .cmp(&right.into_string().to_ascii_lowercase()),
            };
            let result = match op {
                Token::Eq => cmp.is_eq(),
                Token::Ne => cmp.is_ne(),
                Token::Lt => cmp.is_lt(),
                Token::Le => cmp.is_le(),
                Token::Gt => cmp.is_gt(),
                Token::Ge => cmp.is_ge(),
                _ => unreachable!(),
            };
            left = Val::Bool(result);
        }
        Some(left)
    }

    fn parse_additive(&mut self) -> Option<Val> {
        let mut left = self.parse_multiplicative()?;
        while let Some(op) = self.peek().cloned() {
            match op {
                Token::Plus => {
                    self.next();
                    let right = self.parse_multiplicative()?;
                    left = match (left.as_unquoted_number(), right.as_unquoted_number()) {
                        (Some(a), Some(b)) => Val::Number(a + b),
                        _ => Val::Text(left.into_string() + &right.into_string(), true),
                    };
                }
                Token::Minus => {
                    self.next();
                    let right = self.parse_multiplicative()?;
                    left = Val::Number(left.as_number()? - right.as_number()?);
                }
                _ => break,
            }
        }
        Some(left)
    }

    fn parse_multiplicative(&mut self) -> Option<Val> {
        let mut left = self.parse_unary()?;
        while let Some(op) = self.peek().cloned() {
            match op {
                Token::Star => {
                    self.next();
                    let right = self.parse_unary()?;
                    left = Val::Number(left.as_number()? * right.as_number()?);
                }
                Token::Slash => {
                    self.next();
                    let right = self.parse_unary()?;
                    let denom = right.as_number()?;
                    if denom == 0.0 {
                        return None;
                    }
                    left = Val::Number(left.as_number()? / denom);
                }
                _ => break,
            }
        }
        Some(left)
    }

    /// Everything that can be inside itself comes through here.
    fn parse_unary(&mut self) -> Option<Val> {
        if self.progress.nesting >= MAX_NESTING {
            return None;
        }
        self.progress.nesting += 1;
        let value = self.parse_signed();
        self.progress.nesting -= 1;
        value
    }

    fn parse_signed(&mut self) -> Option<Val> {
        match self.peek() {
            Some(Token::Plus) => {
                self.next();
                Some(Val::Number(self.parse_unary()?.as_number()?))
            }
            Some(Token::Minus) => {
                self.next();
                Some(Val::Number(-self.parse_unary()?.as_number()?))
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Option<Val> {
        match self.next()?.clone() {
            Token::Number(n) => Some(Val::Number(n)),
            Token::String(s) => Some(Val::Text(s, true)),
            Token::LParen => {
                let inner = self.parse_comparison()?;
                if self.next() != Some(&Token::RParen) {
                    return None;
                }
                Some(inner)
            }
            Token::Ident(name) => {
                if self.peek() == Some(&Token::LParen) {
                    self.next();
                    let mut args = Vec::new();
                    if self.peek() != Some(&Token::RParen) {
                        loop {
                            args.push(self.parse_comparison()?);
                            match self.peek() {
                                Some(Token::Comma) => {
                                    self.next();
                                }
                                Some(Token::RParen) => break,
                                _ => return None,
                            }
                        }
                    }
                    if self.next() != Some(&Token::RParen) {
                        return None;
                    }
                    eval_function(&name, args)
                } else if let Some(value) = self.parameter(&name)? {
                    Some(value)
                } else if name.eq_ignore_ascii_case("TRUE") {
                    Some(Val::Bool(true))
                } else if name.eq_ignore_ascii_case("FALSE") {
                    Some(Val::Bool(false))
                } else {
                    Some(Val::Text(String::new(), false))
                }
            }
            Token::Name(name) => {
                let value = self.parameter(&name)?;
                Some(value.unwrap_or_else(|| Val::Text(String::new(), false)))
            }
            _ => None,
        }
    }

    /// The value of a parameter if there is one. The outer `None` ends the evaluation, because it is too much work.
    fn parameter(&mut self, name: &str) -> Option<Option<Val>> {
        let value = self.scope.eval_parameter(name, self.progress, self.depth);
        (!self.progress.is_too_much()).then(|| value.map(|v| Val::Text(v, false)))
    }
}

fn eval_function(name: &str, args: Vec<Val>) -> Option<Val> {
    match name.to_ascii_uppercase().as_str() {
        "UPPER" => {
            let [s] = <[Val; 1]>::try_from(args).ok()?;
            Some(Val::Text(s.into_string().to_uppercase(), true))
        }
        "LOWER" => {
            let [s] = <[Val; 1]>::try_from(args).ok()?;
            Some(Val::Text(s.into_string().to_lowercase(), true))
        }
        "TRIM" => {
            let [s] = <[Val; 1]>::try_from(args).ok()?;
            Some(Val::Text(s.into_string().trim().to_owned(), true))
        }
        // Altium's documentation calls it Length.
        "LEN" | "LENGTH" => {
            let [s] = <[Val; 1]>::try_from(args).ok()?;
            Some(Val::Number(s.into_string().chars().count() as f64))
        }
        "LEFT" => {
            let [s, n] = <[Val; 2]>::try_from(args).ok()?;
            let n = n.as_number()?.max(0.0).round() as usize;
            let text: String = s.into_string().chars().take(n).collect();
            Some(Val::Text(text, true))
        }
        "RIGHT" => {
            let [s, n] = <[Val; 2]>::try_from(args).ok()?;
            let n = n.as_number()?.max(0.0).round() as usize;
            let chars: Vec<char> = s.into_string().chars().collect();
            let start = chars.len().saturating_sub(n);
            Some(Val::Text(chars[start..].iter().collect(), true))
        }
        "MID" | "COPY" => {
            let [s, start, len] = <[Val; 3]>::try_from(args).ok()?;
            // 1-based start index, matching Excel and Delphi.
            let start = (start.as_number()?.round() as isize - 1).max(0) as usize;
            let len = len.as_number()?.max(0.0).round() as usize;
            let text: String = s.into_string().chars().skip(start).take(len).collect();
            Some(Val::Text(text, true))
        }
        "CONCAT" => {
            let out: String = args.into_iter().map(Val::into_string).collect();
            Some(Val::Text(out, true))
        }
        "ABS" => {
            let [x] = <[Val; 1]>::try_from(args).ok()?;
            Some(Val::Number(x.as_number()?.abs()))
        }
        "FLOOR" => {
            let [x] = <[Val; 1]>::try_from(args).ok()?;
            Some(Val::Number(x.as_number()?.floor()))
        }
        "CEIL" => {
            let [x] = <[Val; 1]>::try_from(args).ok()?;
            Some(Val::Number(x.as_number()?.ceil()))
        }
        "ROUND" => match args.len() {
            1 => Some(Val::Number(args[0].as_number()?.round())),
            2 => {
                let x = args[0].as_number()?;
                let digits = args[1].as_number()?.round().clamp(-10.0, 10.0) as i32;
                let factor = 10f64.powi(digits);
                Some(Val::Number((x * factor).round() / factor))
            }
            _ => None,
        },
        "MIN" if !args.is_empty() => {
            let mut best = f64::INFINITY;
            for arg in args {
                best = best.min(arg.as_number()?);
            }
            Some(Val::Number(best))
        }
        "MAX" if !args.is_empty() => {
            let mut best = f64::NEG_INFINITY;
            for arg in args {
                best = best.max(arg.as_number()?);
            }
            Some(Val::Number(best))
        }
        "IF" => {
            let [cond, then_val, else_val] = <[Val; 3]>::try_from(args).ok()?;
            Some(if cond.is_truthy() { then_val } else { else_val })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context() -> Context {
        Context {
            document_path: Some(PathBuf::from("/proj/Board.PcbDoc")),
            document_name: "Board.PcbDoc".to_owned(),
            project_path: Some(PathBuf::from("/proj/Controller.PrjPcb")),
            parameters: vec![
                ("BoardName".to_owned(), "Controller".to_owned()),
                ("ProjectRev".to_owned(), "rev2".to_owned()),
                ("Major".to_owned(), "2".to_owned()),
                ("Minor".to_owned(), "5".to_owned()),
                ("Part Number".to_owned(), "PN-123".to_owned()),
                (
                    "Derived".to_owned(),
                    "=BoardName + '-' + ProjectRev".to_owned(),
                ),
            ],
            sheet_number: Some(2),
            sheet_total: Some(5),
            above: Above::default(),
            variant: None,
            modified: Some(("2026-12-30".to_owned(), "12:00:00".to_owned())),
            display: crate::SheetDisplay::default(),
        }
    }

    #[test]
    fn evaluates_schematic_expressions_and_formulas() {
        let scope = Scope::new(&context());
        assert_eq!(scope.resolve_schematic("=ProjectRev", None), "rev2");
        assert_eq!(scope.resolve_schematic("=projectrev", None), "rev2");
        assert_eq!(scope.resolve_schematic("=Part Number", None), "PN-123");
        assert_eq!(scope.resolve_schematic("=Derived", None), "Controller-rev2");
        assert_eq!(
            scope.resolve_schematic("=BoardName + ' - ' + ProjectRev", None),
            "Controller - rev2"
        );
        assert_eq!(
            scope.resolve_schematic("='Sheet ' + SheetNumber + ' of ' + SheetTotal", None),
            "Sheet 2 of 5"
        );
        assert_eq!(scope.resolve_schematic("=Major + 1", None), "3");
        assert_eq!(scope.resolve_schematic("=(Major + Minor) * 2", None), "14");
        assert_eq!(
            scope.resolve_schematic("='v' + (Major + 1) + '.' + Minor", None),
            "v3.5"
        );
        assert_eq!(
            scope.resolve_schematic("=UPPER(BoardName) + '_' + RIGHT(ProjectRev, 1)", None),
            "CONTROLLER_2"
        );
        assert_eq!(
            scope.resolve_schematic("=IF(SheetNumber = 2, 'Power', 'Other')", None),
            "Power"
        );
        assert_eq!(
            scope.resolve_schematic("=ProjectName", None),
            "Controller.PrjPcb"
        );
        assert_eq!(
            scope.resolve_schematic("=DocumentName", None),
            "Board.PcbDoc"
        );
        assert_eq!(scope.resolve_schematic("=ModifiedDate", None), "2026-12-30");
        // Double quotes hold the name of a parameter, single quotes hold text.
        assert_eq!(scope.resolve_schematic("=\"Part Number\"", None), "PN-123");
        assert_eq!(
            scope.resolve_schematic("=ProjectRev +'/'+ \"part number\"", None),
            "rev2/PN-123"
        );
        assert_eq!(scope.resolve_schematic("=\"Major\" + 1", None), "3");
        assert_eq!(
            scope.resolve_schematic("='Part Number'", None),
            "Part Number"
        );
        // A missing one is treated like a missing name without quotes.
        for name in ["No_Such", "\"No_Such\""] {
            let alone = format!("={name}");
            assert_eq!(scope.resolve_schematic(&alone, None), alone);
            let joined = format!("=ProjectRev + '/' + {name}");
            assert_eq!(scope.resolve_schematic(&joined, None), "rev2/");
        }
        // Missing single reference and non-formula text stay untouched.
        assert_eq!(
            scope.resolve_schematic("=NoSuchParam", None),
            "=NoSuchParam"
        );
        assert_eq!(scope.resolve_schematic("=> OUT", None), "=> OUT");
        assert_eq!(scope.resolve_schematic("=3.3V", None), "=3.3V");
        assert_eq!(scope.resolve_schematic("Plain", None), "Plain");
    }

    #[test]
    fn evaluates_pcb_special_strings_and_custom_parameters() {
        let ctx = context();
        let board = BoardInfo {
            layer_name: "Top Overlay",
            designator: Some("U1"),
            comment: Some("STM32"),
            layer_count: 4,
            component_count: 42,
            track_count: 100,
            ..BoardInfo::default()
        };
        assert_eq!(resolve_pcb(&ctx, &board, ".ProjectRev"), "rev2");
        assert_eq!(resolve_pcb(&ctx, &board, ".BoardName"), "Controller");
        assert_eq!(resolve_pcb(&ctx, &board, ".Derived"), "Controller-rev2");
        assert_eq!(resolve_pcb(&ctx, &board, "=ProjectRev"), "rev2");
        assert_eq!(
            resolve_pcb(&ctx, &board, "=BoardName + ' ' + ProjectRev"),
            "Controller rev2"
        );
        assert_eq!(
            resolve_pcb(&ctx, &board, ".Pcb_File_Name_No_Path"),
            "Board.PcbDoc"
        );
        assert_eq!(resolve_pcb(&ctx, &board, ".Pcb_File_Name_No_Ext"), "Board");
        assert_eq!(
            resolve_pcb(&ctx, &board, ".Pcb_File_Name"),
            "/proj/Board.PcbDoc"
        );
        assert_eq!(resolve_pcb(&ctx, &board, ".Layer_Name"), "Top Overlay");
        assert_eq!(resolve_pcb(&ctx, &board, ".Layer_Count"), "4");
        assert_eq!(resolve_pcb(&ctx, &board, ".Component_Count"), "42");
        assert_eq!(
            resolve_pcb(
                &ctx,
                &board,
                "'.BoardName' '.ProjectRev' ('.Pcb_File_Name_No_Path')"
            ),
            "Controller rev2 (Board.PcbDoc)"
        );
        // Unknown dotted tokens and plain punctuation stay untouched.
        assert_eq!(resolve_pcb(&ctx, &board, ".5MM"), ".5MM");
        assert_eq!(resolve_pcb(&ctx, &board, "Don't touch"), "Don't touch");
    }

    #[test]
    fn self_reference_inherits_outer_scope_and_stops_cycles() {
        let mut scope = Scope::new(&context());
        scope.push_pairs(&[("C_BST".to_owned(), "220nF".to_owned())]);
        scope.push_pairs(&[
            ("C_BST".to_owned(), "=C_BST".to_owned()),
            ("LoopA".to_owned(), "=LoopB".to_owned()),
            ("LoopB".to_owned(), "=LoopA".to_owned()),
        ]);
        assert_eq!(
            scope.resolve_schematic("=C_BST", Some((0, "C_BST"))),
            "220nF"
        );
        // In quotes as well.
        let mut quoted = Scope::new(&context());
        quoted.push_pairs(&[("Part Number".to_owned(), "=\"Part Number\"".to_owned())]);
        assert_eq!(
            quoted.resolve_schematic("=\"Part Number\"", Some((0, "Part Number"))),
            "PN-123"
        );
        // Cycles terminate cleanly without panicking.
        let _ = scope.resolve_schematic("=LoopA", Some((0, "LoopA")));
    }

    /// Such texts come from a crafted file. They used to end the program, or keep it busy for hours.
    #[test]
    fn expressions_that_are_too_much_work_stay_as_they_are() {
        let scope = Scope::new(&context());
        let nested = |depth: usize| format!("={}Major{}", "(".repeat(depth), ")".repeat(depth));
        assert_eq!(scope.resolve_schematic(&nested(30), None), "2");
        for raw in [
            nested(100_000),
            format!("={}1", "-".repeat(100_000)),
            format!("={}'a'{}", "UPPER(".repeat(100_000), ")".repeat(100_000)),
        ] {
            assert!(scope.resolve_schematic(&raw, None) == raw);
        }
        // Long but not nested.
        let sum = format!("=1{}", "+1".repeat(5_000));
        assert_eq!(scope.resolve_schematic(&sum, None), "5001");

        // Each parameter uses the next one ten times, and then nests as far as it can.
        for value in ["+P", ")+(P"] {
            let mut doubling = Scope::new(&context());
            let pairs = (0..20).map(|i| {
                let next = format!("{value}{}", i + 1).repeat(10);
                let (open, close) = if value.starts_with(')') {
                    ("(1", ")")
                } else {
                    ("1", "")
                };
                (format!("P{i}"), format!("={open}{next}{close}"))
            });
            doubling.push_pairs(&pairs.collect::<Vec<_>>());
            assert_eq!(doubling.resolve_schematic("=P0 + 1", None), "=P0 + 1");
        }
        // Long values that are repeated would fill the memory.
        let long = ("Long".to_owned(), "x".repeat(100_000));
        let mut scope = Scope::new(&context());
        scope.push_pairs(&[long]);
        assert_eq!(scope.resolve_schematic("=Long", None).len(), 100_000);
        let raw = format!("=Long{}", "+Long".repeat(100));
        assert_eq!(scope.resolve_schematic(&raw, None), raw);

        let mut context = context();
        let long = "x".repeat(100_000);
        context.parameters.push(("Long".to_owned(), long.clone()));
        let shown = resolve_pcb(&context, &BoardInfo::default(), &"'.Long'".repeat(100));
        assert_eq!(shown.matches(&long).count(), 2);
    }

    #[test]
    fn length_is_known_by_the_name_in_altiums_documentation() {
        let scope = Scope::new(&context());
        for raw in [
            "=Copy(DocumentName,1,length(DocumentName)-7)",
            "=Copy(DocumentName,1,Len(DocumentName)-7)",
        ] {
            assert_eq!(scope.resolve_schematic(raw, None), "Board");
        }
    }

    /// Altium saves the parameters that it works out itself with a star.
    #[test]
    fn a_star_stands_for_what_is_worked_out() {
        let star = |name: &str| (name.to_owned(), "*".to_owned());
        let own = [
            "DocumentName",
            "ProjectName",
            "CurrentDate",
            "SheetNumber",
            "Title",
        ]
        .map(star);
        let mut scope = Scope::new(&context());
        scope.push_pairs(&own);
        for (raw, shown) in [
            ("=DocumentName", "Board.PcbDoc"),
            ("=ProjectName", "Controller.PrjPcb"),
            ("=SheetNumber", "2"),
            // Nobody can work this out, so it was left empty by the user.
            ("=Title", "*"),
        ] {
            assert_eq!(scope.resolve_schematic(raw, None), shown);
        }
        assert_eq!(scope.resolve_schematic("=CurrentDate", None).len(), 10);
        // On its own, a sheet has no number and no project.
        let mut alone = Scope::new(&Context::default());
        alone.push_pairs(&own);
        assert_eq!(alone.resolve_schematic("=SheetNumber", None), "");
        assert_eq!(alone.resolve_schematic("=ProjectName", None), "");
    }

    /// The zone is set for a process of its own, because others run tests at the same time.
    #[test]
    #[cfg(unix)]
    fn times_are_those_of_the_time_zone() {
        const ASKED: &str = "ALTIDUMB_TEST_TIME";
        if std::env::var_os(ASKED).is_some() {
            let summer = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_782_860_400);
            let (date, time) = format_time(summer);
            println!("it is {date} {time}.");
            return;
        }
        let name = "special::tests::times_are_those_of_the_time_zone";
        for (zone, expected) in [
            ("UTC0", "2026-06-30 23:00:00"),
            ("IST-5:30", "2026-07-01 04:30:00"),
            ("CET-1CEST,M3.5.0,M10.5.0/3", "2026-07-01 01:00:00"),
            ("PST8PDT,M3.2.0,M11.1.0", "2026-06-30 16:00:00"),
        ] {
            let mut run = std::process::Command::new(std::env::current_exe().unwrap());
            let run = run.args(["--exact", name, "--nocapture"]);
            let done = run.env("TZ", zone).env(ASKED, "1").output().unwrap();
            let said = String::from_utf8_lossy(&done.stdout).into_owned();
            assert!(
                said.contains(&format!("it is {expected}.")),
                "{zone}: {said}"
            );
        }
    }
}
