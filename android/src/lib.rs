use gpui::{prelude::*, *};
use std::sync::{Arc, Mutex, atomic::Ordering};
mod audio;
mod control;
mod fox_draw;
mod mcp;
mod scene;

struct Prototype {
    control: Arc<control::Control>,
    image: Option<Arc<RenderImage>>,
    _poll: Task<()>,
}
impl Prototype {
    fn new(cx: &mut Context<Self>) -> Self {
        let control = control::Control::new();
        let frames: scene::Frames = Arc::new(Mutex::new(None));
        let scene_control = control.clone();
        let scene_frames = frames.clone();
        std::thread::spawn(move || {
            let errors = scene_control.clone();
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                scene::run(scene_control, scene_frames)
            }))
            .is_err()
            {
                errors.report("Scene error: renderer panicked; see adb logcat");
            }
        });
        let audio_control = control.clone();
        std::thread::spawn(move || {
            let errors = audio_control.clone();
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| audio::run(audio_control)))
                .is_err()
            {
                errors.report("Audio error: engine panicked; see adb logcat");
            }
        });
        let poll = cx.spawn(async move |view, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(33))
                    .await;
                let frame = frames.lock().unwrap().take();
                if view
                    .update(cx, |view, cx| {
                        if let Some((width, height, mut rgba)) = frame {
                            // GPUI's CPU image upload expects BGRA bytes.
                            for pixel in rgba.chunks_exact_mut(4) {
                                pixel.swap(0, 2);
                            }
                            if let Some(image) = image::RgbaImage::from_raw(width, height, rgba) {
                                let image =
                                    Arc::new(RenderImage::new(vec![image::Frame::new(image)]));
                                if let Some(old) = view.image.replace(image) {
                                    cx.drop_image(old, None);
                                }
                            }
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        Self {
            control,
            image: None,
            _poll: poll,
        }
    }
}
impl Drop for Prototype {
    fn drop(&mut self) {
        self.control.stop.store(true, Ordering::Release);
    }
}
impl Render for Prototype {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        static FIRST_UI: std::sync::Once = std::sync::Once::new();
        FIRST_UI.call_once(|| {
            log::info!(
                "startup_ms={} first_gpui_layout",
                self.control.started.elapsed().as_millis()
            )
        });
        let playing = self.control.playing.load(Ordering::Acquire);
        let status = self
            .control
            .error
            .lock()
            .unwrap()
            .clone()
            .unwrap_or_else(|| self.control.status.lock().unwrap().clone());
        div()
            .size_full()
            .bg(rgb(0x08111c))
            .text_color(rgb(0xffffff))
            .flex()
            .flex_col()
            .p_6()
            .gap_4()
            .pt(px(48.))
            .child(div().text_xl().child("GPUI Rustel"))
            .child("Native Android • Vulkan • compact materials")
            .child(
                div()
                    .h(px(240.))
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .when_some(self.image.clone(), |el, image| {
                        el.child(img(image).size_full().object_fit(ObjectFit::Contain))
                    }),
            )
            .child(
                div()
                    .id("play")
                    .px_6()
                    .py_4()
                    .rounded_lg()
                    .bg(rgb(0x12685e))
                    .cursor_pointer()
                    .on_click(cx.listener(|view, _, _, cx| {
                        let was_playing = view.control.playing.fetch_xor(true, Ordering::AcqRel);
                        log::info!(
                            "play_requested={} clock_seconds={:.3}",
                            !was_playing,
                            view.control.seconds()
                        );
                        cx.notify();
                    }))
                    .child(if playing { "Pause" } else { "Play" }),
            )
            .child(div().text_sm().child(audio::SCORE))
            .child(div().text_sm().child(status))
    }
}

#[unsafe(no_mangle)]
fn android_main(app: android_activity::AndroidApp) {
    control::NATIVE_START.get_or_init(std::time::Instant::now);
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("RustelAndroid")
            .with_filter(
                android_logger::FilterBuilder::new()
                    .parse("info,android_activity=off")
                    .build(),
            ),
    );
    gpui_mobile::android::jni::install_panic_hook();
    log::info!("native_entry");
    if let Some(path) = app.internal_data_path() {
        if let Err(error) = std::env::set_current_dir(path) {
            log::error!("App storage: {error}");
        }
    }
    let _platform = gpui_mobile::android::jni::init_platform(&app);
    let shared = gpui_mobile::android::jni::shared_platform().expect("Android platform");
    Application::with_platform(shared.into_rc()).run(|cx| {
        cx.open_window(WindowOptions::default(), |_, cx| cx.new(Prototype::new))
            .expect("open native Rustel window");
    });
}
