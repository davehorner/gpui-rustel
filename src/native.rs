use crate::{app::MusicApp, bridge::Bridge, model::Visual, stage};
use gpui_kit::*;
use gpui_nightshade_components::NightshadeViewport;
use std::sync::{Arc, Mutex};
pub fn run() {
    let mut hub = "127.0.0.1:9612".to_owned();
    let mut hub_requested = false;
    let mut executable = None;
    let mut embedded = false;
    let mut publish_hub = None;
    let mut serve_hub = None;
    let mut score = None;
    let mut demo_dir = Some(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("demos"));
    let mut silent = false;
    let mut agent_port = Some(9620u16);
    let mut no_agent = false;
    // Studio can render another Nightshade scene while the main stage is hidden.
    // Keep Windows presentation off the Vulkan/D3D11 external-memory path: a
    // shared-fence device reset otherwise leaves the retained stage unusable.
    // --presentation remains an explicit opt-in for testing shared textures.
    let mut backend = if cfg!(target_os = "windows") {
        gpui_nightshade::presentation::BackendPreference::Readback
    } else {
        gpui_nightshade::presentation::BackendPreference::Auto
    };
    for arg in std::env::args().skip(1) {
        if let Some(value) = arg.strip_prefix("--hub=") {
            hub = value.to_owned();
            hub_requested = true;
        } else if arg == "--embedded" {
            embedded = true;
        } else if arg == "--serve-hub" {
            serve_hub = Some("127.0.0.1:9612".to_owned());
        } else if let Some(value) = arg.strip_prefix("--serve-hub=") {
            serve_hub = Some(value.to_owned());
        } else if let Some(value) = arg.strip_prefix("--publish-hub=") {
            publish_hub = Some(value.to_owned());
        } else if let Some(value) = arg.strip_prefix("--presentation=") {
            backend = value.parse().expect("valid presentation backend");
        } else if let Some(value) = arg.strip_prefix("--rustel=") {
            executable = Some(std::path::PathBuf::from(value));
        } else if let Some(value) = arg.strip_prefix("--score=") {
            score = Some(std::path::PathBuf::from(value));
        } else if let Some(value) = arg.strip_prefix("--demos=") {
            demo_dir = Some(value.into());
        } else if let Some(value) = arg.strip_prefix("--agent-port=") {
            let port = value
                .parse::<u16>()
                .expect("agent port must be an integer from 1 to 65535");
            assert!(port != 0, "agent port must be from 1 to 65535");
            agent_port = Some(port);
        } else if arg == "--no-agent" {
            no_agent = true;
        } else if arg == "--silent" {
            silent = true;
        } else if arg == "--help" {
            println!(
                "gpui-rustel [--hub=127.0.0.1:9612 | (--embedded | --rustel=EXE) --score=FILE [--silent] [--publish-hub=127.0.0.1:9612]] [--serve-hub[=127.0.0.1:9612]] [--presentation=auto|vulkan-shared|readback] [--agent-port=9620 | --no-agent]"
            );
            return;
        } else {
            panic!("unknown argument: {arg}");
        }
    }
    assert!(!(embedded && executable.is_some()), "Choose --embedded or --rustel=EXE");
    assert!(serve_hub.is_none() || (!hub_requested && publish_hub.is_none()), "Choose --serve-hub or an existing --hub/--publish-hub");
    let _local_hub = serve_hub.as_ref().map(|address| {
        let address: std::net::SocketAddr = address.parse().expect("Hub address must be an IP address and TCP port");
        hub = address.to_string();
        if embedded || executable.is_some() { publish_hub = Some(hub.clone()); }
        crate::local_hub::LocalHub::start(address).expect("start desktop music hub")
    });
    assert!(!hub_requested || (!embedded && executable.is_none()), "--hub selects a remote client; use --publish-hub with --embedded or --rustel");
    let mut bridge = match (executable, score) {
        (None, Some(score)) if embedded => Bridge::hosted_with_mode(rustel_ui_adapter::Config {
            executable: Default::default(), score, silent, demo_dir,
        }, crate::owned_runtime::HostMode::Embedded).expect("start embedded runtime worker"),
        (Some(executable), Some(score)) => Bridge::hosted(rustel_ui_adapter::Config {
            executable,
            score,
            silent,
            demo_dir,
        })
        .expect("start owned runtime worker"),
        (None, None) if !silent && !embedded && publish_hub.is_none() => Bridge::connect(hub).expect("start music client"),
        _ => panic!(
            "owned mode requires (--embedded or --rustel=EXE) and --score=FILE; --silent and --publish-hub require owned mode"
        ),
    };
    if let Some(address) = publish_hub { bridge.publish_to(address).expect("start music-link publisher"); }
    let mut visual = Visual::default();
    visual.agent_port = if no_agent { None } else { agent_port };
    if !no_agent {
        visual.music_mcp = Some(bridge.music_mcp());
    }
    let settings = Arc::new(Mutex::new(visual));
    if !no_agent {
        eprintln!(
            "Nightshade scene MCP requested on http://127.0.0.1:{} (POST JSON-RPC)",
            agent_port.unwrap()
        );
    }
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
            let (_, app) = gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(70.), px(60.)),
                        size(px(1280.), px(740.)),
                    ))),
                    ..Default::default()
                },
                cx,
                move |window, cx| {
                    window.set_window_title(if embedded {
                        "GPUI Rustel — Embedded"
                    } else if bridge.is_hosted() {
                        "GPUI Rustel — Hosted Upstream"
                    } else {
                        "GPUI Rustel — Live Pattern Field"
                    });
                    let shared = bridge.shared.clone();
                    let visual = settings.clone();
                    let factory: gpui_nightshade_components::SceneFactory =
                        Arc::new(move |b, w, h| {
                            stage::Stage::open(shared.clone(), visual.clone(), b, w, h)
                        });
                    let viewport =
                        cx.new(|cx| NightshadeViewport::from_factory(backend, factory, cx));
                    cx.new(|cx| MusicApp::new(bridge, settings, viewport, window, cx))
                },
            )
            .expect("open native music app");
            // Retain the app through last-window removal so quit can await child cleanup.
            cx.on_app_quit(move |cx| {
                let worker = app.update(cx, |app, _| app.bridge.shutdown());
                cx.background_executor().spawn(async move {
                    if let Some(worker) = worker {
                        let _ = worker.join();
                    }
                })
            })
            .detach();
            cx.activate(true);
        });
}
