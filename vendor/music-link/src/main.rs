//! Standalone entry point for the same hub used by the desktop application.
#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    music_link::hub::run("127.0.0.1:9612", "127.0.0.1:9613", "127.0.0.1:9614", || {
        println!("Music hub: TCP 9612, viewer WebSocket 9613, Bespoke HTTP 9614");
    }).await
}
