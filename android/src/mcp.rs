use crate::control::{Control, FOREGROUND};
use serde_json::json;
use std::sync::{Arc, atomic::Ordering};

pub const PORT: u16 = 9620;

pub fn extension(control: Arc<Control>) -> nightshade_viewer_core::McpExtension {
    nightshade_viewer_core::McpExtension {
        tools: vec![
            json!({"name":"rustel_android_status","description":"Read native prototype audio, foreground, startup and error status.",
                "inputSchema":{"type":"object","properties":{},"additionalProperties":false}}),
            json!({"name":"rustel_android_transport","description":"Play or pause the native Rustel score loop. Audio stays silent in the background.",
                "inputSchema":{"type":"object","properties":{"action":{"enum":["play","pause"]}},"required":["action"],"additionalProperties":false}}),
        ],
        call: Arc::new(move |name, args| {
            match name {
                "rustel_android_transport" => {
                    let playing = match args.get("action").and_then(|v| v.as_str()) {
                        Some("play") => true,
                        Some("pause") => false,
                        _ => return Err("action must be play or pause".into()),
                    };
                    control.playing.store(playing, Ordering::Release);
                    log::info!(
                        "MCP play_requested={playing} clock_seconds={:.3}",
                        control.seconds()
                    );
                }
                "rustel_android_status" => {}
                _ => return Err(format!("Unknown Android prototype tool: {name}")),
            }
            Ok(json!({
                "playing":control.playing.load(Ordering::Acquire),
                "foreground":FOREGROUND.load(Ordering::Acquire),"audioActive":control.active(),
                "clockSeconds":control.seconds(),"uptimeMs":control.started.elapsed().as_millis(),
                "status":control.status.lock().unwrap().clone(),"error":control.error.lock().unwrap().clone(),
                "score":crate::audio::SCORE,
            }))
        }),
    }
}
