use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub static FOREGROUND: AtomicBool = AtomicBool::new(false);
pub static NATIVE_START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
pub static SAFE_AREA: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_rustel_android_RustelActivity_nativeInsets(
    _: *mut std::ffi::c_void, _: *mut std::ffi::c_void,
    top: f32, bottom: f32, left: f32, right: f32,
) {
    for (slot, value) in SAFE_AREA.iter().zip([top, bottom, left, right]) {
        slot.store(value.max(0.).to_bits(), Ordering::Release);
    }
}

pub struct Control {
    pub playing: AtomicBool,
    pub stop: AtomicBool,
    pub samples: AtomicU64,
    pub sample_rate: AtomicU32,
    pub status: Mutex<String>,
    pub error: Mutex<Option<String>>,
    pub started: Instant,
}

impl Control {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            playing: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            samples: AtomicU64::new(0),
            sample_rate: AtomicU32::new(48000),
            status: Mutex::new("Preparing native audio and scene".into()),
            error: Mutex::new(None),
            started: *NATIVE_START.get_or_init(Instant::now),
        })
    }
    pub fn active(&self) -> bool {
        FOREGROUND.load(Ordering::Acquire) && self.playing.load(Ordering::Acquire)
    }
    pub fn seconds(&self) -> f32 {
        self.samples.load(Ordering::Relaxed) as f32
            / self.sample_rate.load(Ordering::Relaxed).max(1) as f32
    }
    pub fn report(&self, message: impl Into<String>) {
        let message = message.into();
        log::info!(
            "startup_ms={} {message}",
            self.started.elapsed().as_millis()
        );
        if message.contains("error:") {
            self.error
                .lock()
                .unwrap()
                .get_or_insert_with(|| message.clone());
        }
        *self.status.lock().unwrap() = message;
    }
}

// Called by the Activity on the Android UI thread, independently of the render worker.
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_rustel_android_RustelActivity_nativeForeground(
    _: *mut std::ffi::c_void,
    _: *mut std::ffi::c_void,
    foreground: u8,
) {
    FOREGROUND.store(foreground != 0, Ordering::Release);
    gpui_rustel_app::android::set_foreground(foreground != 0);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_rustel_android_PlaybackService_nativePlaybackWanted(
    _: *mut std::ffi::c_void, _: *mut std::ffi::c_void,
) -> u8 { gpui_rustel_app::android::playback_wanted() as u8 }

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_rustel_android_PlaybackService_nativeAudioFocus(
    _: *mut std::ffi::c_void, _: *mut std::ffi::c_void, state: i32,
) { gpui_rustel_app::android::set_audio_focus(state); }

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_rustel_android_PlaybackService_nativeStopPlayback(
    _: *mut std::ffi::c_void, _: *mut std::ffi::c_void,
) { gpui_rustel_app::android::request_audio_stop(); }
