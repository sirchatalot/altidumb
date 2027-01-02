#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
#[global_allocator]
static MEMORY: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    // For AI agents, without a window: see `docs/MCP.md`.
    if arguments.first().is_some_and(|a| a == "mcp") {
        let access = match altidumb::mcp::Access::of(&arguments[1..]) {
            Ok(access) => access,
            Err(problem) => {
                eprintln!("{problem}");
                std::process::exit(2);
            }
        };
        let (input, output) = (std::io::stdin().lock(), std::io::stdout().lock());
        // The other side is gone if this fails, so there is nobody to tell.
        let _ = altidumb::mcp::serve(input, output, access);
        return;
    }
    altidumb::run();
}
