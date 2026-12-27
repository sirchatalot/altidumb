//! Serves the app's commands over HTTP, so that the interface can run in a browser while working
//! on it: `npm run dev:browser`, then open http://localhost:1420.
//!
//! It answers only this computer, and only pages from the development server.

use tauri::ipc::{CallbackFn, InvokeBody, InvokeResponseBody};
use tauri::test::{INVOKE_KEY, get_ipc_response, mock_builder, mock_context, noop_assets};
use tauri::webview::InvokeRequest;
use tiny_http::{Header, Response, Server};

fn main() {
    let app = altidumb::builder(mock_builder())
        .build(mock_context(noop_assets()))
        .expect("could not start the app");
    let window = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .expect("could not make a window");
    let server = Server::http("127.0.0.1:1421").expect("port 1421 is in use");
    println!("Commands are at http://127.0.0.1:1421");

    for mut request in server.incoming_requests() {
        let origin = request.headers().iter().find(|h| h.field.equiv("Origin"));
        if origin.is_some_and(|o| o.value != "http://localhost:1420") {
            let _ = request.respond(Response::empty(403));
            continue;
        }
        let mut body = String::new();
        let _ = request.as_reader().read_to_string(&mut body);
        let command = request.url().trim_start_matches("/bridge/").to_owned();
        let message = InvokeRequest {
            cmd: command,
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: "tauri://localhost".parse().unwrap(),
            body: InvokeBody::Json(serde_json::from_str(&body).unwrap_or_default()),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.to_owned(),
        };
        let (status, kind, data) = match get_ipc_response(&window, message) {
            Ok(InvokeResponseBody::Json(json)) => (200, "application/json", json.into_bytes()),
            Ok(InvokeResponseBody::Raw(bytes)) => (200, "application/octet-stream", bytes),
            Err(error) => (500, "application/json", error.to_string().into_bytes()),
        };
        let header = Header::from_bytes("Content-Type", kind).unwrap();
        let response = Response::from_data(data)
            .with_status_code(status)
            .with_header(header);
        let _ = request.respond(response);
    }
}
