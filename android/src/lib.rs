use gpui::Application;
#[cfg(feature = "renderer-probe")]
mod audio;
mod control;
#[cfg(feature = "renderer-probe")]
mod mcp;
#[cfg(feature = "renderer-probe")]
mod renderer_probe;
#[cfg(feature = "renderer-probe")]
mod scene;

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
    Application::with_platform(shared.into_rc())
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            #[cfg(feature = "renderer-probe")]
            renderer_probe::open(cx);
            #[cfg(not(feature = "renderer-probe"))]
            gpui_rustel_app::android::open(cx, || {
                std::array::from_fn(|i| f32::from_bits(control::SAFE_AREA[i].load(std::sync::atomic::Ordering::Acquire)))
            }).expect("open Android Rustel app");
        });
}
