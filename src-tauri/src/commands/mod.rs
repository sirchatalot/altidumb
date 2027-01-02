//! What the interface can ask for. Positions are in mils, relative to the page's origin.

pub mod boards;
pub mod documents;
pub mod output;
pub mod pages;
pub mod projects;
pub mod versions;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine;
use engine::copper::{Copper, Outline};
use engine::wizard::Design;
use engine::wizard::ipc::Goals;
use engine::wizard::package::Package;
use engine::wizard::symbol::SymbolPlan;
use engine::{
    Annotation, BackChange, BoardRegion, BomLine, BorderChange, Change, Checks, Clipboard, Colored,
    Condition, Copied, DesignRule, Document, DrawingStart, Edit, Editor, Fact, Failed, FontSource,
    FootprintLibraries, Group, ItemKind, Kind, LayerInfo, ListedComponent, ListedPart, NetColor,
    NetLength, Netlist, NewItem, ObjectClass, ObjectTable, Outcome, OutputKind, Page, Pair,
    PairRequest, PairRoute, PartRow, PdfOptions, Personal, Picture, PinEntry, PlanePart,
    PolygonEntry, Preview, Printed, Privacy, Project, ProjectSettings, Readiness, Replaced,
    Replacement, Request, Rgb, Route, RuleKind, RuleSet, Section, SheetDisplay, SheetPort,
    SheetSymbol, Shown, Sizes, Solid, StackLayer, StepModel, StepOptions, TeardropOptions,
    TuneRequest, Tuned, Value, Variant, Violation, back_changes, check, compile, counterpart,
    print, relative_name, rule_kinds, wanted,
};
use serde::{Deserialize, Serialize};
use tauri::ipc::Response;
use tauri::{AppHandle, Manager, Runtime, State};

use crate::workspace::Workspace;

use documents::{Changed, READ_ONLY, changed};
use projects::variant_of;

pub(crate) type Result<T> = std::result::Result<T, String>;

/// A page of an open file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Place {
    path: PathBuf,
    page: usize,
}

impl Place {
    fn open(&self, workspace: &Workspace) -> Result<Arc<Document>> {
        let document = open(workspace, &self.path)?;
        if self.page < document.pages.len() {
            Ok(document)
        } else {
            Err(format!("{} has no page {}", self.path.display(), self.page))
        }
    }
}

fn open(workspace: &Workspace, path: &Path) -> Result<Arc<Document>> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    workspace
        .open(path)
        .map_err(|e| format!("Can't open {name}: {e}"))
}

/// Compiles a project from its sheets as they are now, saved or not. The project can also be a
/// sheet that is in none.
pub(crate) fn compiled(workspace: &Workspace, path: &Path) -> Result<(Project, Netlist)> {
    compiled_from(workspace, path, |_| true)
}

/// The same without the sheets that may not be read.
pub(crate) fn compiled_from(
    workspace: &Workspace,
    path: &Path,
    may_read: impl Fn(&Path) -> bool,
) -> Result<(Project, Netlist)> {
    let project = match Kind::of(path) {
        Some(Kind::Schematic) => Project::of_sheet(path),
        _ => Project::open(path).map_err(|e| format!("Can't open the project: {e}"))?,
    };
    let netlist = compile(&project, |sheet| {
        may_read(sheet).then(|| workspace.open(sheet).ok())?
    });
    Ok((project, netlist))
}

/// The same for what would be wrong without all sheets, such as a bill of materials.
pub(crate) fn complete(workspace: &Workspace, path: &Path) -> Result<(Project, Netlist)> {
    let (project, netlist) = compiled(workspace, path)?;
    engine::incomplete(&netlist).map_or(Ok((project, netlist)), Err)
}

fn text(error: impl std::fmt::Display) -> String {
    let error = error.to_string();
    let mut letters = error.chars();
    let first = letters.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + letters.as_str()
}

#[derive(Serialize)]
pub struct Startup {
    /// Files given on the command line.
    paths: Vec<PathBuf>,
    /// Measure drawing speed and quit, instead of waiting for the user.
    benchmark: bool,
}

/// Translated labels for the native macOS menu bar and window title.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MenuLabels {
    pub app: String,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub about: String,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub comments: String,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub hide: String,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub hide_others: String,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub quit: String,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub edit: String,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub cut: String,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub copy: String,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub paste: String,
}

#[tauri::command]
pub fn startup<R: Runtime>(
    app: AppHandle<R>,
    language: Option<String>,
    menu: Option<MenuLabels>,
) -> Startup {
    engine::set_prefer_korean(language.as_deref() == Some("ko"));
    if let Some(labels) = menu.as_ref() {
        if labels.app != "Altidumb"
            && let Some(window) = app.get_webview_window("main")
        {
            let _ = window.set_title(&labels.app);
        }
        #[cfg(target_os = "macos")]
        let _ = crate::menu::set_labels(&app, labels);
    } else if language.as_deref() == Some("en-AU")
        && let Some(window) = app.get_webview_window("main")
    {
        let _ = window.set_title("Altidum");
    }
    let paths = std::env::args_os().skip(1).map(PathBuf::from);
    Startup {
        paths: paths
            .filter(|p| p.is_file())
            .filter_map(|p| p.canonicalize().ok())
            .collect(),
        benchmark: benchmarking(),
    }
}

fn benchmarking() -> bool {
    std::env::var_os("ALTIDUMB_BENCH").is_some()
}

#[tauri::command]
pub fn finish_benchmark<R: Runtime>(app: AppHandle<R>, report: serde_json::Value) {
    if benchmarking() {
        println!("{report:#}");
        app.exit(0);
    }
}
