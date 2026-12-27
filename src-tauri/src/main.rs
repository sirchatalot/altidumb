#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod prototype;

use prototype::Board;
use tauri::ipc::Response;
use tauri::{AppHandle, State};

/// The whole board, packed by [`scene::encode`].
#[tauri::command]
fn board_scene(board: State<Board>) -> Response {
    Response::new(scene::encode(board.layers()))
}

/// What to draw over the board while the pointer is at `x`, `y`.
#[tauri::command]
fn preview(board: State<Board>, x: f32, y: f32) -> Response {
    Response::new(scene::encode(&board.preview([x, y])))
}

/// Whether to measure drawing speed and quit, instead of waiting for the user.
#[tauri::command]
fn benchmarking() -> bool {
    std::env::var_os("ALTIDUMB_BENCH").is_some()
}

#[tauri::command]
fn finish_benchmark(app: AppHandle, report: serde_json::Value) {
    if benchmarking() {
        println!("{report:#}");
        app.exit(0);
    }
}

fn main() {
    tauri::Builder::default()
        .manage(Board::synthetic(200_000))
        .invoke_handler(tauri::generate_handler![
            board_scene,
            preview,
            benchmarking,
            finish_benchmark
        ])
        .run(tauri::generate_context!())
        .expect("could not start Altidumb");
}
