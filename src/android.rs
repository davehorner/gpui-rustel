//! Android entry into the shared Stage, Studio and DJ application.
use crate::{app::MusicApp, bridge::Bridge, model::Visual, stage};
use gpui_kit::*;
use gpui_nightshade_components::NightshadeViewport;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

static FOREGROUND: AtomicBool = AtomicBool::new(true);
pub fn set_foreground(value: bool) {
    FOREGROUND.store(value, Ordering::Release);
}
pub(crate) fn foreground() -> bool {
    FOREGROUND.load(Ordering::Acquire)
}
pub(crate) fn report_memory(label: &str) {
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        let usage = status.lines().filter(|line| line.starts_with("VmRSS:") || line.starts_with("VmSize:") || line.starts_with("RssAnon:")).collect::<Vec<_>>().join("; ");
        log::info!("Android memory {label}: {usage}");
    }
}
pub(crate) fn demos() -> std::path::PathBuf {
    std::env::current_dir()
        .expect("Android app storage")
        .join("demos")
}

struct AndroidRoot {
    app: Entity<MusicApp>,
    safe_area: fn() -> [f32; 4],
    _insets: Task<()>,
}
impl Render for AndroidRoot {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let [top, bottom, left, right] = (self.safe_area)();
        div()
            .size_full()
            .bg(rgb(0x08111c))
            .pt(px(top))
            .pb(px(bottom))
            .pl(px(left))
            .pr(px(right))
            .child(div().size_full().child(self.app.clone()))
    }
}

pub fn open(cx: &mut App, safe_area: fn() -> [f32; 4]) -> Result<(), Box<dyn std::error::Error>> {
    gpui_kit::init(cx);
    gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    gpui_kit::component::Theme::update(cx, |theme| {
        theme.font_family = "Roboto".into();
        theme.mono_font_family = "Droid Sans Mono".into();
    });
    let demos = demos();
    std::fs::create_dir_all(&demos)?;
    for (name, source) in crate::dj_demos::DEMOS {
        let path = demos.join(format!("{name}.strudel"));
        if !path.exists() {
            std::fs::write(path, source)?;
        }
    }
    let score = demos.parent().unwrap().join("Android Session.strudel");
    if !score.exists() {
        std::fs::write(
            &score,
            "setcps(0.5)\n$: note(\"c4 e4 g4 c5\").s(\"sine\").gain(0.18)._pianoroll()\n",
        )?;
    }
    let bridge = Bridge::hosted(rustel_ui_adapter::Config {
        executable: Default::default(),
        score,
        silent: false,
        demo_dir: Some(demos),
    })?;
    let mut visual = Visual::default();
    visual.agent_port = Some(9620);
    visual.music_mcp = Some(bridge.music_mcp());
    let settings = Arc::new(Mutex::new(visual));
    let (_, root) = gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
        let shared = bridge.shared.clone();
        let visual = settings.clone();
        let factory: gpui_nightshade_components::SceneFactory =
            Arc::new(move |backends, width, height| {
                stage::Stage::open(shared.clone(), visual.clone(), backends, width, height)
            });
        let viewport = cx.new(|cx| {
            NightshadeViewport::from_factory(
                gpui_nightshade::presentation::BackendPreference::Readback,
                factory,
                cx,
            )
        });
        let app = cx.new(|cx| MusicApp::new(bridge, settings, viewport, window, cx));
        cx.new(|cx| {
            let mut previous = safe_area();
            let insets = cx.spawn(async move |root, cx| {
                loop {
                    cx.background_executor().timer(std::time::Duration::from_millis(100)).await;
                    let next = safe_area();
                    if next != previous {
                        previous = next;
                        if root.update(cx, |_, cx| cx.notify()).is_err() { break; }
                    }
                }
            });
            AndroidRoot { app, safe_area, _insets: insets }
        })
    })?;
    let app = root.read(cx).app.clone();
    cx.on_app_quit(move |cx| {
        let worker = app.update(cx, |app, _| app.bridge.shutdown());
        cx.background_executor().spawn(async move {
            if let Some(worker) = worker {
                let _ = worker.join();
            }
        })
    })
    .detach();
    Ok(())
}
