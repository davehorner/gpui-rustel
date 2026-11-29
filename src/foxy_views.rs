//! Independent logical cameras, scheduled through one scene/device/readback ring.
use crate::{
    bridge::Shared,
    model::{Frame, Settings, Visual},
    stage::Stage,
};
use gpui_nightshade::{
    host::{CameraPose, ViewportHost},
    presentation::{AlphaMode, readback::ReadbackRing},
    wgpu,
};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};
use web_time::{Duration, Instant};

pub const WIDTH: u32 = 640;
pub const HEIGHT: u32 = 360;
fn default_width() -> u32 { WIDTH }
fn default_height() -> u32 { HEIGHT }
fn default_pixel_ratio() -> f32 { 1. }
/// Preserve the widget aspect ratio while bounding a single shared GPU target.
pub fn render_size(width: u32, height: u32) -> (u32, u32) {
    let w = width.max(1) as f64;
    let h = height.max(1) as f64;
    let scale = (4096. / w.max(h)).min((4_194_304. / (w * h)).sqrt()).min(1.);
    ((w * scale).floor().max(1.) as u32, (h * scale).floor().max(1.) as u32)
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct Camera {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub target: [f32; 3],
}
impl Default for Camera {
    fn default() -> Self {
        Self {
            yaw: 0.6,
            pitch: 0.35,
            distance: 4.,
            target: [0.; 3],
        }
    }
}
impl Camera {
    pub fn orbit(&mut self, dx: f32, dy: f32) {
        self.yaw += dx * 0.008;
        self.pitch = (self.pitch + dy * 0.008).clamp(-0.24, 1.);
    }
    pub fn pan(&mut self, dx: f32, dy: f32, width: f32, height: f32, fit: f32) {
        let span = self.distance * fit * (std::f32::consts::FRAC_PI_4 * 0.5).tan() * 2.;
        let x = -dx / width.max(1.) * span * (width / height.max(1.));
        let y = dy / height.max(1.) * span;
        let p = self.pitch + 0.4;
        let right = [self.yaw.cos(), 0., -self.yaw.sin()];
        let up = [
            -self.yaw.sin() * p.sin(),
            p.cos(),
            -self.yaw.cos() * p.sin(),
        ];
        for i in 0..3 {
            self.target[i] += right[i] * x + up[i] * y;
        }
    }
    pub fn zoom(&mut self, factor: f32) {
        self.distance = (self.distance * factor).clamp(0.03, 128.);
    }
    pub fn zoom_at(&mut self, factor: f32, anchor: [f32; 3], fit: f32) {
        let old = self.distance;
        self.zoom(factor);
        let shift = gpui_nightshade::input::zoom_anchor_shift(
            old * fit,
            self.distance * fit,
            self.yaw,
            self.pitch + 0.4,
            std::f32::consts::FRAC_PI_4,
            anchor,
        );
        for i in 0..3 {
            self.target[i] += shift[i];
        }
    }
    fn valid(&self) -> bool {
        self.yaw.is_finite()
            && self.pitch.is_finite()
            && self.distance.is_finite()
            && (0.03..=128.).contains(&self.distance)
            && self
                .target
                .iter()
                .all(|v| v.is_finite() && v.abs() < 1_000_000.)
    }
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct View {
    pub id: String,
    #[serde(default = "default_width")]
    pub width: u32,
    #[serde(default = "default_height")]
    pub height: u32,
    #[serde(default = "default_pixel_ratio")]
    pub pixel_ratio: f32,
    #[serde(default)]
    pub slot: Option<u8>,
    #[serde(default)]
    pub all: bool,
    #[serde(default)]
    pub camera: Camera,
}
impl View {
    pub fn valid(&self) -> bool {
        !self.id.is_empty()
            && self.id.len() <= 256
            && self.slot.is_none_or(|s| s < 64)
            && self.camera.valid()
            && self.width > 0 && self.height > 0 && self.width <= 32768 && self.height <= 32768
            && self.pixel_ratio.is_finite() && (0.01..=8.).contains(&self.pixel_ratio)
    }
}
pub struct Rendered {
    pub id: String,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub fit: f32,
}

pub struct Renderer {
    stage: Box<dyn ViewportHost>,
    shared: Shared,
    settings: Settings,
    ring: ReadbackRing,
    size: (u32, u32),
    sequence: u64,
    pending: Option<(String, f32, Instant)>,
}
impl Renderer {
    pub async fn new(shared: Shared, base: Visual) -> Result<Self, String> {
        let mut base = base;
        base.foxy_active = true;
        #[cfg(not(target_arch = "wasm32"))]
        {
            base.agent_port = None;
            base.music_mcp = None;
        }
        let settings = Arc::new(Mutex::new(base));
        #[cfg(target_arch = "wasm32")]
        let backends = wgpu::Backends::BROWSER_WEBGPU;
        #[cfg(not(target_arch = "wasm32"))]
        let backends = wgpu::Backends::PRIMARY;
        let stage = Stage::open_async(shared.clone(), settings.clone(), backends, WIDTH, HEIGHT)
            .await
            .map_err(|e| e.to_string())?;
        let renderer = stage.renderer();
        let ring = ReadbackRing::new(
            &renderer.device,
            WIDTH,
            HEIGHT,
            0,
            renderer.surface_format,
            AlphaMode::Opaque,
            2,
        )?;
        Ok(Self {
            stage,
            shared,
            settings,
            ring,
            size: (WIDTH, HEIGHT),
            sequence: 0,
            pending: None,
        })
    }
    pub fn base(&mut self, base: &Visual) {
        let mut value = base.clone();
        value.foxy_active = true;
        #[cfg(not(target_arch = "wasm32"))]
        {
            value.agent_port = None;
            value.music_mcp = None;
        }
        *self.settings.lock().unwrap() = value;
    }
    pub fn snapshot(&mut self, json: &str) -> Result<(), String> {
        if json.len() > 2 * 1024 * 1024 {
            return Err("Snapshot exceeds 2 MiB".into());
        }
        let snapshot: music_link::Snapshot =
            serde_json::from_str(json).map_err(|e| e.to_string())?;
        let session = snapshot.session.clone();
        self.shared.lock().unwrap().receive_snapshot(snapshot);
        if self.shared.lock().unwrap().sessions.contains_key(&session) {
            self.settings.lock().unwrap().session = session;
        }
        Ok(())
    }
    pub fn start(&mut self, view: View) -> Result<(), String> {
        if !view.valid() {
            return Err("Invalid Foxy view or camera".into());
        }
        if self.pending.is_some() {
            return Err("A Foxy frame is already in flight".into());
        }
        let size = render_size(view.width, view.height);
        self.settings.lock().unwrap().label_pixel_ratio = view.pixel_ratio * size.1 as f32 / view.height as f32;
        if size != self.size {
            // start is refused until the preceding frame has completed: old
            // targets and staging buffers are never kept per logical view.
            self.stage.resize(size.0, size.1).map_err(|e| e.to_string())?;
            let r = self.stage.renderer();
            self.ring = ReadbackRing::new(&r.device, size.0, size.1, 0, r.surface_format, AlphaMode::Opaque, 2)?;
            self.size = size;
        }
        self.settings.lock().unwrap().foxy_slot = if view.all { None } else { view.slot };
        let fit = Frame::read(&self.shared, &self.settings)
            .projected()
            .map_or(4.8, |(s, _)| {
                let depth = s.lanes.len().saturating_sub(1) as f32 * 1.6;
                (depth * 1.2 + 15.).max(19.2) / 4.
            });
        self.stage.set_camera(CameraPose {
            yaw: view.camera.yaw,
            pitch: view.camera.pitch,
            distance: view.camera.distance,
            target: view.camera.target,
        });
        self.stage.render().map_err(|e| e.to_string())?;
        let r = self.stage.renderer();
        self.sequence += 1;
        self.ring.enqueue(
            &r.device,
            &r.queue,
            r.external_output
                .as_ref()
                .ok_or("Foxy output texture is missing")?,
            self.sequence,
        )?;
        self.pending = Some((view.id, fit, Instant::now()));
        Ok(())
    }
    pub fn take(&mut self) -> Result<Option<Rendered>, String> {
        #[cfg(not(target_arch = "wasm32"))]
        self.stage
            .renderer()
            .device
            .poll(wgpu::PollType::Poll)
            .map_err(|e| e.to_string())?;
        if let Some(frame) = self.ring.take_latest() {
            let (id, fit, _) = self.pending.take().ok_or("Unexpected Foxy frame")?;
            return Ok(Some(Rendered {
                id,
                width: frame.width,
                height: frame.height,
                rgba: frame.rgba,
                fit,
            }));
        }
        if self
            .pending
            .as_ref()
            .is_some_and(|p| p.2.elapsed() > Duration::from_secs(15))
        {
            return Err("Foxy GPU frame timed out".into());
        }
        Ok(None)
    }
    #[cfg(target_arch = "wasm32")]
    pub fn isolated_state() -> Shared {
        Arc::new(Mutex::new(crate::bridge::State::default()))
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub mod native {
    use super::*;
    use gpui_kit::RenderImage;
    use std::{collections::BTreeMap, sync::Condvar};
    #[derive(Clone)]
    pub struct Image {
        pub image: Arc<RenderImage>,
        pub fit: f32,
    }
    #[derive(Default)]
    struct Mailbox {
        quit: bool,
        views: Vec<View>,
        base: Option<Visual>,
        images: BTreeMap<String, Image>,
        error: Option<String>,
    }
    pub struct Pool {
        mailbox: Arc<(Mutex<Mailbox>, Condvar)>,
    }
    impl Pool {
        pub fn new(shared: Shared) -> Self {
            let mailbox = Arc::new((Mutex::new(Mailbox::default()), Condvar::new()));
            let worker = mailbox.clone();
            std::thread::Builder::new()
                .name("foxy-views".into())
                .spawn(move || {
                    let run = || -> Result<(), String> {
                        let mut renderer = None;
                        let mut cursor = 0;
                        loop {
                            let (view, base) = {
                                let mut m = worker.0.lock().unwrap();
                                while !m.quit && m.views.is_empty() {
                                    m = worker.1.wait(m).unwrap();
                                }
                                if m.quit {
                                    return Ok(());
                                }
                                let view = m.views[cursor % m.views.len()].clone();
                                cursor = cursor.wrapping_add(1);
                                (view, m.base.clone().unwrap_or_default())
                            };
                            if renderer.is_none() {
                                renderer = Some(pollster::block_on(Renderer::new(
                                    shared.clone(),
                                    base.clone(),
                                ))?);
                            }
                            let renderer = renderer.as_mut().unwrap();
                            renderer.base(&base);
                            renderer.start(view)?;
                            let frame = loop {
                                if worker.0.lock().unwrap().quit {
                                    return Ok(());
                                }
                                if let Some(frame) = renderer.take()? {
                                    break frame;
                                }
                                std::thread::sleep(Duration::from_millis(2));
                            };
                            let mut rgba = frame.rgba;
                            // GPUI's CPU image upload consumes BGRA bytes.
                            for p in rgba.as_chunks_mut::<4>().0 {
                                p.swap(0, 2);
                            }
                            let pixels = image::RgbaImage::from_raw(frame.width, frame.height, rgba)
                                .ok_or("Invalid Foxy frame size")?;
                            let image = Image {
                                image: Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])),
                                fit: frame.fit,
                            };
                            let mut m = worker.0.lock().unwrap();
                            if m.views.iter().any(|v| v.id == frame.id) {
                                m.images.insert(frame.id, image);
                            }
                            let _ = worker.1.wait_timeout(m, Duration::from_millis(33)).unwrap();
                        }
                    };
                    if let Err(error) = run() {
                        worker.0.lock().unwrap().error = Some(error);
                    }
                })
                .expect("start shared Foxy renderer");
            Self { mailbox }
        }
        pub fn update(&self, views: Vec<View>, base: &Visual) {
            let mut m = self.mailbox.0.lock().unwrap();
            m.images.retain(|id, _| views.iter().any(|v| &v.id == id));
            m.views = views;
            m.base = Some(base.clone());
            self.mailbox.1.notify_one();
        }
        pub fn images(&self) -> BTreeMap<String, Image> {
            self.mailbox.0.lock().unwrap().images.clone()
        }
        pub fn error(&self) -> Option<String> {
            self.mailbox.0.lock().unwrap().error.clone()
        }
    }
    impl Drop for Pool {
        fn drop(&mut self) {
            self.mailbox.0.lock().unwrap().quit = true;
            self.mailbox.1.notify_one();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn widget_resolution_preserves_wide_aspect_and_caps_pixel_work() {
        assert_eq!(render_size(1600,240), (1600,240));
        assert_eq!(render_size(2560,504), (2560,504));
        let (w,h) = render_size(7680,4320);
        assert!(w <= 4096 && h <= 4096 && u64::from(w)*u64::from(h) <= 4_194_304);
        assert!((f64::from(w)/f64::from(h) - 16./9.).abs() < 0.002);
    }
    #[test]
    fn independent_cameras_do_not_mutate_siblings() {
        let mut a = Camera::default();
        let b = Camera::default();
        a.orbit(30., 10.);
        a.zoom(0.5);
        a.pan(10., 5., 640., 360., 4.8);
        assert_ne!(a.yaw, b.yaw);
        assert_eq!(b.yaw, 0.6);
        assert_eq!(b.distance, 4.);
        assert!(a.valid());
        a.distance = f32::NAN;
        assert!(!a.valid());
    }
    #[test]
    #[ignore = "requires a native GPU adapter"]
    fn shared_scene_renders_independent_views_on_one_device() {
        let shared = Arc::new(Mutex::new(crate::bridge::State::default()));
        let mut renderer = pollster::block_on(Renderer::new(shared, Visual::default())).unwrap();
        let device = std::ptr::from_ref(&renderer.stage.renderer().device);
        let bytes = renderer.ring.allocated_bytes();
        let mut event = crate::model::test_event();
        event.id = 1;
        event.lane = "#0".into();
        event.duration = 1.;
        event.pitch = Some(60.);
        event.part = "bass".into();
        event.part_color = [64, 180, 244];
        let snapshot = music_link::Snapshot {
            version: 1,
            session: "pool-test".into(),
            generation: 1,
            cycle: 0.25,
            cps: 0.5,
            lanes: vec![music_link::Lane {
                id: "#0".into(),
                label: "bass".into(),
                ..Default::default()
            }],
            events: vec![event],
            transport: Some(music_link::TransportState {
                paused: true,
                view_cycle: Some(0.25),
            }),
            ..Default::default()
        };
        let json = serde_json::to_string(&snapshot).unwrap();
        let mut capture = |id: &str, camera: Camera, width: u32, height: u32| {
            renderer.snapshot(&json).unwrap();
            renderer
                .start(View {
                    id: id.into(),
                    width,
                    height,
                    pixel_ratio: 1.,
                    slot: None,
                    all: true,
                    camera,
                })
                .unwrap();
            loop {
                if let Some(frame) = renderer.take().unwrap() {
                    assert_eq!(frame.id, id);
                    assert_eq!((frame.width,frame.height), (width,height));
                    break frame.rgba;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        let a = capture("a", Camera::default(), WIDTH, HEIGHT);
        let mut other = Camera::default();
        other.yaw += 1.2;
        other.distance = 3.;
        let b = capture("b", other, WIDTH, HEIGHT);
        let restored = capture("a", Camera::default(), WIDTH, HEIGHT);
        let wide = capture("wide", Camera::default(), 1600,240);
        assert_eq!(wide.len(),1600*240*4);
        let portrait = capture("portrait", Camera::default(), 480,640);
        assert_eq!(portrait.len(),480*640*4);
        let _ = capture("return", Camera::default(), WIDTH,HEIGHT);
        let difference = |a: &[u8], b: &[u8]| {
            a.iter()
                .zip(b)
                .map(|(a, b)| f64::from(a.abs_diff(*b)))
                .sum::<f64>()
                / a.len() as f64
        };
        let changed = difference(&a, &b);
        let returned = difference(&a, &restored);
        assert!(
            changed > 1.,
            "independent cameras produced the same picture"
        );
        assert!(
            returned < changed * 0.5,
            "camera state leaked between views: changed={changed}, restored={returned}"
        );
        assert_eq!(
            std::ptr::from_ref(&renderer.stage.renderer().device),
            device
        );
        assert_eq!(renderer.ring.allocated_bytes(), bytes);
        std::fs::create_dir_all("target").unwrap();
        image::save_buffer("target/foxy-wide.png", &wide, 1600,240,image::ColorType::Rgba8).unwrap();
        image::save_buffer(
            "target/foxy-pool-a.png",
            &a,
            WIDTH,
            HEIGHT,
            image::ColorType::Rgba8,
        )
        .unwrap();
        image::save_buffer(
            "target/foxy-pool-b.png",
            &b,
            WIDTH,
            HEIGHT,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
}
