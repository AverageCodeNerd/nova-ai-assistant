#![cfg_attr(windows, windows_subsystem = "windows")]

#[tokio::main]
async fn main() {
    if let Err(error) = nova_agent::run().await {
        // Headless mode has no console on Windows; stderr is still useful when
        // launched from a terminal or captured by a launcher.
        eprintln!("NOVA headless agent failed: {error}");
        std::process::exit(1);
    }
}
