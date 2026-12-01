//! Android entry into the shared Stage, Studio and DJ application.
use crate::{app::MusicApp, bridge::Bridge, model::Visual, stage};
use gpui_kit::*;
use gpui_nightshade_components::NightshadeViewport;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

static FOREGROUND: AtomicBool = AtomicBool::new(true);
static PLAYBACK_ACTIVE: AtomicBool = AtomicBool::new(false);
static AUDIO_ALLOWED: AtomicBool = AtomicBool::new(true);
static AUDIO_STOP: AtomicBool = AtomicBool::new(false);
static AUDIO_ERROR: Mutex<Option<&'static str>> = Mutex::new(None);
// GPU shader compilation and QuickJS/deck construction both have transient
// allocation peaks. Keep those startup phases from overlapping on phones.
static INITIALIZATION: Mutex<()> = Mutex::new(());
pub(crate) fn initialization() -> std::sync::MutexGuard<'static, ()> {
    INITIALIZATION.lock().unwrap_or_else(|error| error.into_inner())
}
pub fn playback_wanted() -> bool { PLAYBACK_ACTIVE.load(Ordering::Acquire) }
pub(crate) fn set_playback_active(active: bool) { PLAYBACK_ACTIVE.store(active, Ordering::Release); }
pub(crate) fn audio_allowed() -> bool { AUDIO_ALLOWED.load(Ordering::Acquire) }
pub fn set_audio_focus(state: i32) {
    AUDIO_ALLOWED.store(state > 0, Ordering::Release);
    if state > 0 { *AUDIO_ERROR.lock().unwrap() = None; }
    else if state < 0 {
        *AUDIO_ERROR.lock().unwrap() = Some(if state == -1 {
            "Android audio focus was denied. Stop other audio, then start playback again."
        } else { "Android could not start the media playback service. Open Rustel and start playback again." });
    }
}
pub fn request_audio_stop() {
    AUDIO_ALLOWED.store(false, Ordering::Release);
    PLAYBACK_ACTIVE.store(false, Ordering::Release);
    AUDIO_STOP.store(true, Ordering::Release);
}
pub(crate) fn take_audio_stop() -> bool { AUDIO_STOP.swap(false, Ordering::AcqRel) }
pub(crate) fn audio_error() -> Option<String> { AUDIO_ERROR.lock().unwrap().map(str::to_owned) }

static INPUT_EPOCH: AtomicU64 = AtomicU64::new(0);
pub(crate) fn input_epoch() -> u64 { INPUT_EPOCH.load(Ordering::Acquire) }
pub fn set_foreground(value: bool) {
    if !value { INPUT_EPOCH.fetch_add(1, Ordering::AcqRel); }
    FOREGROUND.store(value, Ordering::Release);
}
pub(crate) fn foreground() -> bool {
    FOREGROUND.load(Ordering::Acquire)
}
// Bionic mallopt is available from API 26 (our minimum is 29). Unsupported
// options return zero on older devices; neither option touches live allocations.
unsafe extern "C" { fn mallopt(option: std::ffi::c_int, value: std::ffi::c_int) -> std::ffi::c_int; }
fn configure_memory() {
    // API 27: promptly release free pages. API 31: do not retain large freed
    // allocations in Scudo's secondary cache across renderer/audio replacement.
    let (decay, cache) = unsafe { (mallopt(-100, 0), mallopt(-200, 0)) };
    memory_log(&format!("Android allocator: immediate_decay={decay}; uncached_large_allocations={cache}"));
}
pub(crate) fn release_unused_memory(label: &str) {
    // API 28 M_PURGE, called on the bridge worker after the old device closes,
    // never from the real-time audio callback.
    unsafe { mallopt(-101, 0); }
    report_memory(label);
}
pub(crate) fn report_memory(label: &str) {
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        let usage = status.lines().filter(|line| line.starts_with("VmRSS:") || line.starts_with("VmSize:") || line.starts_with("RssAnon:")).collect::<Vec<_>>().join("; ");
        let message = format!("Android memory {label}: {usage}");
        memory_log(&message);
    }
}
fn memory_log(message: &str) {
    use std::io::Write;
    log::info!("{message}");
    let path = "android-memory.log";
    if std::fs::metadata(path).is_ok_and(|m| m.len() > 1024 * 1024) {
        let _ = std::fs::remove_file(path);
    }
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{message}");
    }
}
pub(crate) fn report_audio_memory(label: &str, device: &rustel_audio::LiveScalarDevice) {
    let report = device.report();
    let slot = std::mem::size_of::<rustel_audio::QueuedAudioEvent<rustel_audio::CompactKabelControls>>();
    memory_log(&format!("Audio {label}: memory={:?}; ring_slot_bytes={slot}; ring_capacity={}; ring_peak={}; ring_refusals={}", device.memory(), report.ring_capacity, report.ring_peak_depth, report.ring_refusals));
    report_memory(label);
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
    configure_memory();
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
