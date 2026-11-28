#[tokio::main]
async fn main() {
    if let Err(error) = nova_agent::run().await {
        eprintln!("NOVA agent failed: {error}");
        std::process::exit(1);
    }
}
