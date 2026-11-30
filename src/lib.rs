mod score_tempo;
mod source_identity;
mod app;
#[cfg(not(target_arch = "wasm32"))]
mod bridge;
#[cfg(target_arch = "wasm32")]
#[path = "web_bridge.rs"]
mod bridge;
mod charts;
#[cfg(not(target_arch = "wasm32"))]
mod dj;
#[cfg(not(target_arch = "wasm32"))]
mod dj_score;
#[cfg(not(target_arch = "wasm32"))]
mod dj_demos;
mod foxy_views;
#[cfg(not(target_arch = "wasm32"))]
mod desktop_studio;
mod model;
#[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
mod native;
mod provenance;
mod stage;
mod state;
mod session_history;
#[cfg(all(not(target_arch = "wasm32"), not(target_os = "android")))]
pub use native::run as run_native;
#[cfg(target_arch = "wasm32")]
mod web;

#[cfg(not(target_arch = "wasm32"))]
mod music_mcp;
#[cfg(not(target_arch = "wasm32"))]
mod studio_mcp;

#[cfg(not(target_arch = "wasm32"))]
mod dj_runtime;

mod dj_stage;

#[cfg(target_os = "android")]
pub mod android;
#[cfg(target_os = "android")]
mod android_runtime;
