mod commands;
pub(crate) mod dj_view;
#[cfg(not(target_arch = "wasm32"))]
mod dj;
use crate::bridge::{Bridge, command};
use crate::model::{Frame, MODES, Settings};
use crate::{charts, model};
#[cfg(not(target_arch = "wasm32"))]
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::*;
use gpui_kit::{Animation, AnimationExt};
use gpui_kit::{
    base::Disableable,
    component::{
        Sizable,
        button::{Button, ButtonVariants},
        input::InputEvent,
        menu::{DropdownMenu, PopupMenuItem},
    },
    prelude::FluentBuilder,
};
use gpui_nightshade_components::NightshadeViewport;
use music_link::{Snapshot, TempoSettings, TransportCommand};
use std::{sync::Arc, time::Duration};

#[derive(Clone)]
enum Choice {
    Timeline(model::Timeline),
    Mode(usize),
    Session(String),
    Demo(String),
    Lane(String),
    Gain(f32),
    TempoBpm(f64),
    TempoTop(u32),
    TempoBottom(u32),
}
#[derive(Clone, Copy)]
enum CameraControl {
    Home,
    Top,
    Front,
    Side,
    Orbit(f32, f32),
    Pan(f32, f32),
    Zoom(f32),
    Fox,
}
pub(crate) struct MusicApp {
    pub(crate) bridge: Bridge,
    settings: Settings,
    viewport: Entity<NightshadeViewport>,
    focused: String,
    goto_studio: bool,
    source_reveal: u64,
    source_open: bool,
    camera_controls_open: bool,
    #[cfg(not(target_arch = "wasm32"))]
    console_open: bool,
    #[cfg(not(target_arch = "wasm32"))]
    editor_loaded: bool,
    #[cfg(not(target_arch = "wasm32"))]
    editor_source: Option<String>,
    #[cfg(not(target_arch = "wasm32"))]
    editor_draft: Option<String>,
    #[cfg(not(target_arch = "wasm32"))]
    editor: Entity<TextareaState>,
    #[cfg(not(target_arch = "wasm32"))]
    studio: Option<Entity<crate::desktop_studio::DesktopStudio>>,
    #[cfg(not(target_arch = "wasm32"))]
    studio_open: bool,
    #[cfg(not(target_arch = "wasm32"))]
    dj: dj::Workspace,
    #[cfg(not(target_arch = "wasm32"))]
    dj_open: bool,
    dj_slider: Entity<gpui_kit::component::slider::SliderState>,
    dj_master_slider: Entity<gpui_kit::component::slider::SliderState>,
    source_scroll: ScrollHandle,
    drag: Option<Point<Pixels>>,
    tempo_slider: Entity<gpui_kit::component::slider::SliderState>,
    tempo_value: TempoSettings,
    tempo_source: String,
    tempo_cps: f64,
    _subscriptions: Vec<Subscription>,
    _poll: Task<()>,
}
impl MusicApp {
    #[cfg(target_arch = "wasm32")]
    fn dj_button(&self,_:&mut Context<Self>)->AnyElement {Button::new("web-dj").label("DJ").on_click(|_,_,_|crate::web::open_dj()).into_any_element()}
    #[cfg(not(target_arch = "wasm32"))]
    fn service_studio(&mut self, cx: &mut Context<Self>) {
        let requests = self
            .bridge
            .shared
            .lock()
            .unwrap()
            .studio_requests
            .drain(..)
            .collect::<Vec<_>>();
        let (dj_requests,requests):(Vec<_>,Vec<_>)=requests.into_iter().partition(|r|r.name.starts_with("dj_"));
        for request in dj_requests {self.dj_request(request,cx);}
        if self.studio.is_none() && requests.iter().any(|r| r.reply.active()) {
            let source = self
                .snapshot()
                .map(|s| s.source.clone())
                .unwrap_or_default();
            match crate::desktop_studio::DesktopStudio::new(&source, cx) {
                Ok(studio) => self.studio = Some(cx.new(|_| studio)),
                Err(error) => {
                    for request in requests {
                        request.reply.send(Err(error.clone()));
                    }
                    return;
                }
            }
        }
        if let Some(studio) = self.studio.clone() {
            let frame = self.dj_studio_frame(cx);
            studio.update(cx, |studio, cx| {
                studio.foxy_context(self.bridge.shared.clone(), &frame.visual, self.studio_open);
                studio.dj_active=self.dj.active;
                if self.dj.active && let Some(plan)=&self.dj.plan {
                    let i=plan.visible_index(self.dj.cycle,self.dj.x);
                    if let Err(error)=studio.import_scenes(&self.dj.catalogue) { studio.status=error; }
                    studio.mark_audible_scene(&self.dj.catalogue[plan.queue[i].track].title,cx);
                }
                studio.tick(&frame, &mut self.bridge, cx);
                for request in requests {
                    studio.mcp_request(request, &frame, &mut self.bridge, self.studio_open, cx);
                }
            });
            if let Some(launch)=studio.update(cx,|studio,_|studio.take_scene_launch()){
                let result=self.dj_execute_scene(&launch,cx);
                studio.update(cx,|studio,cx|studio.scene_submitted(launch,result,cx));
            }
        }
    }
    fn open_studio(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(target_arch = "wasm32")]
        if let Some(browser) = web_sys::window() {
            crate::web::open_studio();
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if self.studio.is_none() {
                let source = self
                    .snapshot()
                    .map(|s| s.source.clone())
                    .unwrap_or_default();
                match crate::desktop_studio::DesktopStudio::new(&source, cx) {
                    Ok(studio) => self.studio = Some(cx.new(|_| studio)),
                    Err(error) => {
                        self.bridge.shared.lock().unwrap().feedback = error;
                        return;
                    }
                }
            }
            self.studio_open = true;
            window.focus(&self.studio.as_ref().unwrap().focus_handle(cx), cx);
            cx.notify();
        }
        let _ = (window, cx);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn load_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(snapshot) = self.snapshot() {
            let text = snapshot.source.clone();
            self.editor_source = Some(text.clone());
            self.editor
                .update(cx, |editor, cx| editor.set_value(text, window, cx));
            self.editor_loaded = true;
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn sync_editor(&mut self, source: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor_source.as_deref() == Some(source) {
            return;
        }
        let current = self.editor.read(cx).value().to_string();
        if self
            .editor_source
            .as_deref()
            .is_some_and(|previous| current != previous)
            && current != source
        {
            self.editor_draft = Some(current.clone());
        }
        if current != source {
            self.editor.update(cx, |editor, cx| {
                editor.set_value(source.to_owned(), window, cx)
            });
        }
        self.editor_source = Some(source.to_owned());
        self.editor_loaded = true;
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn run_editor(&mut self, cx: &mut Context<Self>) {
        let text = self.editor.read(cx).value().to_string();
        if text.len() > 512 * 1024 {
            self.bridge
                .shared
                .lock()
                .unwrap()
                .log("Score exceeds 512 KiB");
            return;
        }
        self.bridge
            .shared
            .lock()
            .unwrap()
            .log("Validating editor score…");
        self.send(|c| c.source_update = Some(text.clone()), cx);
    }
    fn console_toggle(&self, cx: &mut Context<Self>) -> AnyElement {
        #[cfg(not(target_arch = "wasm32"))]
        {
            Button::new("desktop-console-toggle")
                .label(if self.console_open {
                    "Hide code & console"
                } else {
                    "Code & Console"
                })
                .on_click(cx.listener(|app, _, window, cx| {
                    app.console_open = !app.console_open;
                    if app.console_open && !app.editor_loaded {
                        app.load_editor(window, cx);
                    }
                    cx.notify();
                }))
                .into_any_element()
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = cx;
            div().into_any_element()
        }
    }
    fn desktop_console(&self, cx: &mut Context<Self>) -> AnyElement {
        #[cfg(not(target_arch = "wasm32"))]
        {
            if !self.console_open {
                return div().into_any_element();
            }
            let state = self.bridge.shared.lock().unwrap();
            let messages = state.messages.clone();
            let status = state.status.clone();
            drop(state);
            let enabled = self.bridge.is_hosted() && self.snapshot().is_some();
            div()
                .h(px(360.))
                .flex_shrink_0()
                .p_2()
                .flex()
                .flex_col()
                .gap_2()
                .border_t_1()
                .border_color(rgb(0x48627c))
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            Button::new("editor-run")
                                .label("Run · Ctrl+Enter")
                                .primary()
                                .disabled(!enabled)
                                .on_click(cx.listener(|app, _, _, cx| app.run_editor(cx))),
                        )
                        .child(
                            Button::new("editor-stop")
                                .label("Stop")
                                .disabled(!enabled)
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.send(|c| c.transport = Some(TransportCommand::Stop), cx)
                                })),
                        )
                        .child(
                            Button::new("editor-load")
                                .label("Load current score")
                                .on_click(
                                    cx.listener(|app, _, window, cx| app.load_editor(window, cx)),
                                ),
                        )
                        .when(self.editor_draft.is_some(), |row| {
                            row.child(
                                Button::new("editor-restore-draft")
                                    .label("Restore previous draft")
                                    .on_click(cx.listener(|app, _, window, cx| {
                                        if let Some(draft) = app.editor_draft.take() {
                                            app.editor.update(cx, |editor, cx| {
                                                editor.set_value(draft, window, cx)
                                            });
                                        }
                                        cx.notify();
                                    })),
                            )
                        })
                        .child(
                            Button::new("console-clear")
                                .label("Clear messages")
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.bridge.shared.lock().unwrap().messages.clear();
                                    cx.notify();
                                })),
                        ),
                )
                .child(Textarea::new(&self.editor).w_full().h(px(170.)))
                .child(if enabled {
                    "Editor runs a private score copy; original files stay unchanged."
                } else {
                    "Score execution requires an owned Rustel runtime (--rustel and --score)."
                })
                .child(
                    div()
                        .id("desktop-console-messages")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .text_xs()
                        .child(status)
                        .children(messages.into_iter().rev().enumerate().map(
                            |(index, message)| {
                                gpui_kit::base::SelectableText::new(
                                    ("runtime-message", index),
                                    message,
                                )
                            },
                        )),
                )
                .into_any_element()
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = cx;
            div().into_any_element()
        }
    }
    fn camera_button(
        &self,
        id: &'static str,
        label: &'static str,
        action: CameraControl,
        cx: &mut Context<Self>,
    ) -> Button {
        Button::new(id)
            .label(label)
            .xsmall()
            .on_click(cx.listener(move |app, _, _, cx| app.adjust_camera(action, cx)))
    }
    fn adjust_camera(&mut self, action: CameraControl, cx: &mut Context<Self>) {
        self.settings.lock().unwrap().orbit = false;
        if matches!(action, CameraControl::Home | CameraControl::Fox) {
            let mut settings = self.settings.lock().unwrap();
            settings.camera_reframe = settings.camera_reframe.wrapping_add(1);
        }
        let frame = Frame::read(&self.bridge.shared, &self.settings);
        let projected = frame.projected();
        let fit = projected.as_ref().map_or(19.2, |(s, _)| {
            ((s.lanes.len().saturating_sub(1) as f32 * 1.6) * 1.2 + 15.).max(19.2)
        });
        self.viewport.update(cx, |viewport, cx| {
            let mut pose = viewport.camera_pose();
            match action {
                CameraControl::Home => {
                    pose = gpui_nightshade::host::CameraPose {
                        yaw: 0.6,
                        pitch: 0.35,
                        distance: 4.,
                        target: [0.; 3],
                    }
                }
                CameraControl::Top => {
                    pose.yaw = 0.;
                    pose.pitch = 1.08;
                }
                CameraControl::Front => {
                    pose.yaw = 0.;
                    pose.pitch = -0.25;
                }
                CameraControl::Side => {
                    pose.yaw = std::f32::consts::FRAC_PI_2;
                    pose.pitch = 0.;
                }
                CameraControl::Orbit(yaw, pitch) => {
                    pose.yaw += yaw;
                    pose.pitch = (pose.pitch + pitch).clamp(-0.25, 1.08);
                }
                CameraControl::Zoom(factor) => pose.distance *= factor,
                CameraControl::Pan(x, y) => {
                    let step = pose.distance * fit / 4. * 0.08;
                    let pitch = (pose.pitch + 0.4).clamp(0.15, 1.4);
                    pose.target[0] +=
                        step * (x * pose.yaw.cos() - y * pose.yaw.sin() * pitch.sin());
                    pose.target[1] += step * y * pitch.cos();
                    pose.target[2] +=
                        step * (-x * pose.yaw.sin() - y * pose.yaw.cos() * pitch.sin());
                }
                CameraControl::Fox => {
                    if let Some((s, cycle)) = &projected {
                        if let Some(mut target) = crate::stage::fox_focus_target(s, *cycle) {
                            if frame.visual.timeline != model::Timeline::Live {
                                let offset = frame.history.as_ref().map_or(0., |h| h.lock().unwrap().offset);
                                let now = offset + cycle;
                                let end = frame.history.as_ref().map_or(now, |h| h.lock().unwrap().end.max(now)).ceil().max(1.);
                                let (start, end) = frame.visual.timeline.range(end).unwrap();
                                target[0] = (((now + (target[0] as f64 + 6.) / 3.) - start) / (end - start) * 18. - 9.) as f32;
                            }
                            pose.target = target;
                            pose.distance = 3.5 / fit * 4.;
                        }
                    }
                }
            }
            viewport.set_camera_pose(pose, cx);
        });
        cx.notify();
    }
    fn camera_controls(&self, opacity: f32, cx: &mut Context<Self>) -> Stateful<Div> {
        div()
            .id("stage-camera-controls")
            .absolute()
            .left(px(8.))
            .top(px(8.))
            .w(px(176.))
            .p_2()
            .gap_1()
            .flex()
            .flex_col()
            .rounded_md()
            .bg(rgba(0x101c2ae8))
            .border_1()
            .border_color(rgb(0x294054))
            .text_xs()
            .child("CAMERA")
            .child(
                div()
                    .flex()
                    .gap_1()
                    .child(self.camera_button("camera-home", "Fit", CameraControl::Home, cx))
                    .child(self.camera_button("camera-top", "Top", CameraControl::Top, cx))
                    .child(self.camera_button("camera-front", "Front", CameraControl::Front, cx))
                    .child(self.camera_button("camera-side", "Side", CameraControl::Side, cx)),
            )
            .child(
                div()
                    .flex()
                    .gap_1()
                    .child(self.camera_button(
                        "camera-left",
                        "Left",
                        CameraControl::Orbit(-0.2, 0.),
                        cx,
                    ))
                    .child(self.camera_button(
                        "camera-right",
                        "Right",
                        CameraControl::Orbit(0.2, 0.),
                        cx,
                    ))
                    .child(self.camera_button(
                        "camera-up",
                        "Up",
                        CameraControl::Orbit(0., 0.15),
                        cx,
                    ))
                    .child(self.camera_button(
                        "camera-down",
                        "Down",
                        CameraControl::Orbit(0., -0.15),
                        cx,
                    )),
            )
            .child(
                div()
                    .flex()
                    .gap_1()
                    .child(self.camera_button(
                        "camera-pan-left",
                        "Pan <",
                        CameraControl::Pan(-1., 0.),
                        cx,
                    ))
                    .child(self.camera_button(
                        "camera-pan-right",
                        ">",
                        CameraControl::Pan(1., 0.),
                        cx,
                    ))
                    .child(self.camera_button("camera-pan-up", "^", CameraControl::Pan(0., 1.), cx))
                    .child(self.camera_button(
                        "camera-pan-down",
                        "v",
                        CameraControl::Pan(0., -1.),
                        cx,
                    )),
            )
            .child(
                div()
                    .flex()
                    .gap_1()
                    .child(self.camera_button("camera-zoom-in", "+", CameraControl::Zoom(0.7), cx))
                    .child(self.camera_button("camera-zoom-out", "-", CameraControl::Zoom(1.4), cx))
                    .child(self.camera_button("camera-focus-fox", "Fox", CameraControl::Fox, cx))
                    .child(
                        Button::new("fox-opacity")
                            .xsmall()
                            .label(format!("{}%", (opacity * 100.).round() as u32))
                            .on_click(cx.listener(|app, _, _, cx| {
                                let mut visual = app.settings.lock().unwrap();
                                visual.fox_opacity = if visual.fox_opacity > 0.9 {
                                    0.35
                                } else if visual.fox_opacity < 0.5 {
                                    0.65
                                } else {
                                    1.
                                };
                                cx.notify();
                            })),
                    ),
            )
    }
    fn goto_lane(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.snapshot() else { return; };
        let Some(lane) = model::source_labels(&s).into_iter().chain(model::const_lanes(&s)).find(|l| l.id == id) else { return; };
        self.focused = id.into();
        self.source_reveal = self.source_reveal.wrapping_add(1);
        if self.goto_studio {
            #[cfg(not(target_arch = "wasm32"))]
            {
                self.open_studio(window, cx);
                if let Some(studio) = &self.studio {
                    studio.update(cx, |studio, cx| studio.goto_lane(&s, &lane, cx));
                }
            }
            #[cfg(target_arch = "wasm32")]
            if let Some(range) = model::lane_target(&s, &lane)
                && let Some(browser) = web_sys::window()
            {
                let jump = serde_json::json!({"source":s.source,"from":range.1,"to":range.0,"name":if s.demo.is_empty(){"Stage source.strudel"}else{&s.demo}});
                if let Ok(Some(storage)) = browser.session_storage() {
                    if storage.set_item("rustel-studio-jump-v1", &jump.to_string()).is_ok() {
                        crate::web::open_studio();
                    }
                }
            }
        } else {
            self.source_open = true;

        }
        cx.notify();
    }
    fn snapshot(&self) -> Option<Arc<Snapshot>> {
        Frame::read(&self.bridge.shared, &self.settings)
            .snapshot
            .map(|s| s.value)
    }
    fn send(&mut self, mut edit: impl FnMut(&mut music_link::Command), cx: &mut Context<Self>) {
        if let Some(s) = self.snapshot() {
            let mut c = command();
            edit(&mut c);
            self.bridge.send(&s, c);
            cx.notify();
        }
    }
    fn apply_tempo(&mut self, cx: &mut Context<Self>) {
        let Some(snapshot)=self.snapshot() else {return};
        let tempo=self.tempo_value.clone();
        match crate::score_tempo::rewrite(&snapshot.source,&tempo) {
            Ok(source) => { self.send(|c| {c.tempo=Some(tempo.clone());c.source_update=Some(source.clone());},cx); }
            Err(error) => {self.bridge.shared.lock().unwrap().feedback=error;cx.notify();}
        }
    }
    fn choose(&mut self, choice: Choice, cx: &mut Context<Self>) {
        match choice {
            Choice::Timeline(timeline) => {
                let mut v = self.settings.lock().unwrap();
                v.timeline = timeline;
                v.camera_reframe = v.camera_reframe.wrapping_add(1);
            }
            Choice::Mode(mode) => self.settings.lock().unwrap().mode = mode,
            Choice::Gain(gain) => self.settings.lock().unwrap().gain = gain,
            Choice::TempoBpm(bpm) => { self.tempo_value.bpm=bpm;self.apply_tempo(cx); }
            Choice::TempoTop(top) => { self.tempo_value.top=top;self.apply_tempo(cx); }
            Choice::TempoBottom(bottom) => { self.tempo_value.bottom=bottom;self.apply_tempo(cx); }
            Choice::Session(session) => {
                if !self
                    .bridge
                    .shared
                    .lock()
                    .unwrap()
                    .sessions
                    .contains_key(&session)
                {
                    return;
                }
                let mut v = self.settings.lock().unwrap();
                v.session = session;
                v.lane.clear();
                v.expanded.clear();
                self.focused.clear();
            }
            Choice::Lane(lane) => {
                self.focused = lane.clone();
                self.settings.lock().unwrap().lane = lane;
            }
            Choice::Demo(demo) => {
                if self.snapshot().is_some_and(|s| s.demos.contains(&demo)) {
                    self.send(|c| c.demo = Some(demo.clone()), cx);
                }
            }
        }
        cx.notify();
    }
    fn menu(
        &self,
        id: &'static str,
        label: String,
        items: Vec<(String, Choice)>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let app = cx.entity().downgrade();
        Button::new(id)
            .label(label)
            .disabled(items.is_empty())
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu.scrollable(true);
                for (label, choice) in &items {
                    let app = app.clone();
                    let choice = choice.clone();
                    menu =
                        menu.item(PopupMenuItem::new(label.clone()).on_click(move |_, _, cx| {
                            let _ = app.update(cx, |app, cx| app.choose(choice.clone(), cx));
                        }));
                }
                menu
            })
            .into_any_element()
    }
    fn transport(
        &self,
        id: &'static str,
        label: &'static str,
        action: TransportCommand,
        ready: bool,
        cx: &mut Context<Self>,
    ) -> Button {
        Button::new(id)
            .label(label)
            .when(id == "play", |button| {
                button.primary().bg(rgb(0x2563eb)).text_color(rgb(0xffffff))
            })
            .disabled(!ready)
            .on_click(cx.listener(move |app, _, _, cx| {
                #[cfg(not(target_arch = "wasm32"))]
                if app.dj_clock().is_some() {
                    match &action {
                        TransportCommand::Play => app.dj_start(cx),
                        TransportCommand::Stop => app.dj_stop(cx),
                        _ => app.send(|c| c.transport = Some(action.clone()), cx),
                    }
                    return;
                }
                app.send(|c| c.transport = Some(action.clone()), cx)
            }))
    }
    pub(crate) fn new(
        bridge: Bridge,
        settings: Settings,
        viewport: Entity<NightshadeViewport>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        #[cfg(target_os = "macos")]
        let shortcut = "cmd-shift-p";
        #[cfg(not(target_os = "macos"))]
        let shortcut = "ctrl-shift-p";
        cx.bind_keys([KeyBinding::new(
            shortcut,
            commands::OpenCommands,
            Some("Rustel"),
        )]);
        let tempo_slider = cx.new(|_| gpui_kit::component::slider::SliderState::new().min(20.).max(300.).step(1.).default_value(120.));
        let subscription = cx.subscribe(&tempo_slider, |app, _, event: &gpui_kit::component::slider::SliderEvent, cx| {
            use gpui_kit::component::slider::{SliderEvent,SliderValue};
            match event {
                SliderEvent::Change(SliderValue::Single(value)) => {app.tempo_value.bpm=*value as f64;cx.notify();}
                SliderEvent::Release(SliderValue::Single(value)) => {app.tempo_value.bpm=*value as f64;app.apply_tempo(cx);}
                _ => {}
            }
        });
        #[cfg(not(target_arch = "wasm32"))]
        let editor = cx.new(|cx| TextareaState::new(window, cx));
        #[cfg(not(target_arch = "wasm32"))]
        let editor_subscription =
            cx.subscribe_in(&editor, window, |app, _, event: &InputEvent, _, cx| {
                if matches!(
                    event,
                    InputEvent::PressEnter {
                        secondary: true,
                        ..
                    }
                ) && app.bridge.is_hosted()
                {
                    app.run_editor(cx);
                }
            });
        let dj_master_slider=cx.new(|_|gpui_kit::component::slider::SliderState::new().min(-60.).max(64.).step(0.5).default_value(0.));
        let dj_master_subscription=cx.subscribe_in(&dj_master_slider,window,|app,_,event:&gpui_kit::component::slider::SliderEvent,window,cx|{
            if let gpui_kit::component::slider::SliderEvent::Change(gpui_kit::component::slider::SliderValue::Single(db))=event {app.dj_action(dj_view::Action::Master{db:*db},window,cx);}
        });
        let dj_slider = cx.new(|_| gpui_kit::component::slider::SliderState::new().min(0.).max(100.).step(0.1).default_value(0.));
        let dj_subscription = cx.subscribe(&dj_slider, |app, _, event: &gpui_kit::component::slider::SliderEvent, cx| {
            use gpui_kit::component::slider::{SliderEvent,SliderValue};
            if let SliderEvent::Change(SliderValue::Single(value))=event {
                #[cfg(not(target_arch="wasm32"))] {app.dj_cue_next(cx);app.dj.x=(*value/100.).clamp(0.,1.);app.dj.auto=false;}
                #[cfg(target_arch="wasm32")] crate::web::dj_action(&dj_view::Action::Mix{value:(*value/100.).clamp(0.,1.)});
                cx.notify();
            }
        });
        let poll = cx.spawn(async |app, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(33))
                    .await;
                if app
                    .update(cx, |app, cx| {
                        // The native window stops painting on pause, so Render cannot
                        // tell the independent Nightshade worker it is hidden.
                        #[cfg(target_os = "android")]
                        if !crate::android::foreground() {
                            app.viewport.update(cx, |viewport, cx| viewport.set_visible(false, cx));
                        }
                        app.bridge.tick();
                        let sessions: Vec<_> = app
                            .bridge
                            .shared
                            .lock()
                            .unwrap()
                            .sessions
                            .keys()
                            .filter(|id|!id.starts_with("dj-clock-"))
                            .cloned()
                            .collect();
                        let mut v = app.settings.lock().unwrap();
                        if !sessions.contains(&v.session)
                            && let Some(first) = sessions.first()
                        {
                            v.session = first.clone();
                            v.lane.clear();
                            v.expanded.clear();
                            app.focused.clear();
                        }
                        let snapshot = app
                            .bridge
                            .shared
                            .lock()
                            .unwrap()
                            .sessions
                            .get(&v.session)
                            .map(|s| s.value.clone());
                        if let Some(snapshot) = snapshot
                            && v.sync_score(&snapshot)
                        {
                            app.focused.clear();
                        }
                        drop(v);
                        #[cfg(not(target_arch = "wasm32"))]
                        { app.service_dj(cx); app.service_studio(cx); }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        window.focus(&viewport.focus_handle(cx), cx);
        Self {
            bridge,
            settings,
            viewport,
            focused: String::new(),
            goto_studio: false,
            source_reveal: 0,
            source_open: false,
            camera_controls_open: false,
            #[cfg(not(target_arch = "wasm32"))]
            console_open: false,
            #[cfg(not(target_arch = "wasm32"))]
            editor_loaded: false,
            #[cfg(not(target_arch = "wasm32"))]
            editor_source: None,
            #[cfg(not(target_arch = "wasm32"))]
            editor_draft: None,
            #[cfg(not(target_arch = "wasm32"))]
            editor,
            #[cfg(not(target_arch = "wasm32"))]
            studio: None,
            #[cfg(not(target_arch = "wasm32"))]
            studio_open: false,
            #[cfg(not(target_arch = "wasm32"))]
            dj: dj::Workspace::default(),
            #[cfg(not(target_arch = "wasm32"))]
            dj_open: false,
            dj_slider,
            dj_master_slider,
            source_scroll: ScrollHandle::new(),
            drag: None,
            tempo_slider,
            tempo_value: TempoSettings {bpm:120.,top:4,bottom:4},
            tempo_source: String::new(),
            tempo_cps: 0.,
            _subscriptions: {
                #[allow(unused_mut)]
                let mut subscriptions = vec![subscription];
                subscriptions.push(dj_subscription);
                subscriptions.push(dj_master_subscription);
                #[cfg(not(target_arch = "wasm32"))]
                subscriptions.push(editor_subscription);
                subscriptions
            },
            _poll: poll,
        }
    }
}
impl Render for MusicApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(target_arch = "wasm32")]
        if !self.settings.lock().unwrap().embedded_visible {
            self.viewport.update(cx,|viewport,cx|viewport.set_visible(false,cx));
            return div().size_full().into_any_element();
        }
        if self.settings.lock().unwrap().embedded {
            let visible = self.settings.lock().unwrap().embedded_visible;
            self.viewport
                .update(cx, |viewport, cx| viewport.set_visible(visible, cx));
            return div()
                .size_full()
                .child(self.viewport.clone())
                .into_any_element();
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.dj_open { return self.render_dj(window,cx); }
        #[cfg(target_arch="wasm32")]
        if self.dj_view_state(cx).open {return self.render_dj(window,cx);}
        let narrow = f32::from(window.viewport_size().width) < 760.;
        let frame = Frame::read(&self.bridge.shared, &self.settings);
        if let Some(snapshot)=frame.snapshot.as_ref().map(|s|&s.value)
            && (snapshot.source != self.tempo_source || (snapshot.cps-self.tempo_cps).abs()>1e-9) {
            self.tempo_value=snapshot.tempo.clone().unwrap_or_else(||crate::score_tempo::read(&snapshot.source,snapshot.cps));
            self.tempo_source=snapshot.source.clone();
            self.tempo_cps=snapshot.cps;
            let bpm=self.tempo_value.bpm as f32;
            self.tempo_slider.update(cx,|slider,cx|slider.set_value(bpm,window,cx));
        }

        #[cfg(not(target_arch = "wasm32"))]
        if self.studio_open {
            let studio = self.studio.as_ref().unwrap().clone();
            self.viewport
                .update(cx, |viewport, cx| viewport.set_visible(false, cx));
            let status = studio.read(cx).status.clone();
            let play = studio.clone();
            let stop = studio.clone();
            let keyboard = studio.clone();
            let follow = studio.clone();
            let following = studio.read(cx).follow_playback;
            let scene_mode = studio.read(cx).scene_mode;
            let dj_transport = self.dj_clock().is_some();
            let snapshot = self.snapshot();
            let playing = if dj_transport { self.dj.active } else {
                snapshot.as_ref().is_some_and(|s| s.transport.as_ref().is_some_and(|t| !t.paused))
            };
            let playing_title = if dj_transport {
                self.dj.plan.as_ref().map(|plan| {
                    let i=plan.visible_index(self.dj.cycle,self.dj.x);
                    self.dj.catalogue[plan.queue[i].track].title.clone()
                })
            } else {
                snapshot.as_ref().map(|s| if !s.demo.is_empty() { s.demo.clone() } else {
                    std::path::Path::new(&s.session_file).file_stem().and_then(|s|s.to_str()).unwrap_or("Live score").to_owned()
                })
            };
            let keyboard_open = studio.read(cx).touch_keys_open();
            return div()
                .size_full()
                .flex()
                .flex_col()
                .bg(rgb(0x101216))
                .text_color(rgb(0xdce9f7))
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .p_2()
                        .when(narrow, |row| row.flex_wrap())
                        .when(self.dj.active, |row| row
                            .child(div().child(format!("Scene set · {} · {}",if self.dj.auto{"Auto crossfade"}else{"Manual"},crate::dj::clock(self.dj.cycle*240./crate::dj::BPM)))))
                        .child(Button::new("studio-back").label("Stage").on_click(
                            cx.listener(|app, _, window, cx| {
                                app.studio_open = false;
                                app.settings.lock().unwrap().foxy_slot = None;
                                app.settings.lock().unwrap().foxy_active = false;
                                window.focus(&app.viewport.focus_handle(cx), cx);
                                cx.notify();
                            }),
                        ))
                        .child(
                            Button::new("studio-play")
                                .label(if self.dj.active{"Launch / apply scene"}else{"Play / Evaluate"})
                                .primary()
                                .bg(rgb(0x2563eb))
                                .text_color(rgb(0xffffff))
                                .on_click(move |_, _, cx| {
                                    play.update(cx, |studio, cx| studio.play(cx))
                                }),
                        )
                        .child(Button::new("studio-stop").label("Stop").on_click(
                            move |_, _, cx| stop.update(cx, |studio, cx| studio.stop(cx)),
                        ))
                        .child(self.dj_button(cx))
                        .child(Button::new("studio-keyboard").label(if keyboard_open { "Hide keyboard" } else { "Keyboard" }).on_click(move |_, window, cx| {
                            keyboard.update(cx, |studio, cx| studio.toggle_touch_keys(window, cx));
                        }))
                        .when(scene_mode, |row| row.child(
                            Button::new("studio-follow-playback")
                                .label(if following { "Follow playing: on" } else { "Follow playing: off" })
                                .on_click(move |_, _, cx| follow.update(cx, |studio,cx| studio.toggle_follow_playback(cx)))
                        ))
                        .child(playing_title.map(|title| format!("{}: {title}",if playing { "Playing" } else { "Stopped" })).unwrap_or_else(|| "Studio · native GPUI · shared runtime".into())),
                )
                .when(self.dj.active,|view|view.child(div().px_2().pb_1().text_xs().child(self.dj_scene_status())))
                .child(div().flex_1().min_h_0().overflow_hidden().child(studio))
                .child(div().p_2().text_xs().child(status))
                .into_any_element();
        }

        let v = frame.visual.clone();
        self.viewport
            .update(cx, |viewport, cx| viewport.set_visible(v.mode == 0, cx));
        let s = frame.snapshot.as_ref().map(|s| s.value.clone());
        let is_dj_scene=s.as_ref().is_some_and(|s|s.session.starts_with("dj-deck-"));
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(snapshot) = &s {
            self.sync_editor(&snapshot.source, window, cx);
        }
        let sessions = self
            .bridge
            .shared
            .lock()
            .unwrap()
            .sessions
            .iter()
            .filter(|(id,_)|!id.starts_with("dj-clock-"))
            .map(|(id,s)| (if id.starts_with("dj-deck-"){s.value.demo.clone()}else{id.clone()}, Choice::Session(id.clone())))
            .collect();
        let capabilities = frame.capabilities.as_ref();
        let can_pause = capabilities.is_none_or(|c| c.pause);
        let can_seek = capabilities.is_none_or(|c| c.seek);
        let native_restart = capabilities.is_some_and(|c| c.restart);
        let status = if s.is_some() {
            if self.bridge.is_hosted()
                || capabilities.is_some_and(|c| c.backend.starts_with("browser-"))
            {
                self.bridge.shared.lock().unwrap().status.clone()
            } else {
                "Connected · live Rustel session".to_owned()
            }
        } else {
            self.bridge.shared.lock().unwrap().status.clone()
        };
        let feedback = self.bridge.shared.lock().unwrap().feedback.clone();
        let ready = s.as_ref().is_some_and(|s| s.transport.is_some());
        let cycle = frame
            .snapshot
            .as_ref()
            .map_or(0., |s| s.value.display_cycle(s.at.elapsed().as_secs_f64()));
        let mut demos = s.as_ref().map_or(vec![], |s| {
            s.demos
                .iter()
                .map(|s| (s.clone(), Choice::Demo(s.clone())))
                .collect::<Vec<_>>()
        });
        demos.sort_by_cached_key(|(name, _)| name.to_lowercase());
        let mut lanes = vec![("All lanes".into(), Choice::Lane(String::new()))];
        if let Some(s) = &s {
            lanes.extend(
                model::const_lanes(s).into_iter()
                    .map(|l| (l.display_name(), Choice::Lane(l.id.clone()))),
            );
        }
        let toolbar = div()
            .child(
                Button::new("rustel-commands")
                    .label("Commands")
                    .on_click(cx.listener(|app, _, window, cx| app.open_commands(window, cx))),
            )
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .p_3()
            .child(
                Button::new("open-studio")
                    .label("Studio")
                    .on_click(cx.listener(|app, _, window, cx| app.open_studio(window, cx))),
            )
            .child(self.dj_button(cx))
            .child(self.console_toggle(cx))
            .when(!is_dj_scene, |toolbar| toolbar.child(self.menu(
                "session",
                if v.session.is_empty() {
                    "No live session".into()
                } else {
                    s.as_ref().filter(|s|s.session.starts_with("dj-deck-")).map_or_else(||v.session.clone(),|s|format!("Scene: {}",s.demo))
                },
                sessions,
                cx,
            )))
            .when(is_dj_scene, |toolbar|toolbar.child(div().px_2().child(format!("{}: {}",if s.as_ref().and_then(|s|s.transport.as_ref()).is_some_and(|t|t.paused){"Stopped"}else{"Playing"},s.as_ref().map_or("",|s|s.demo.as_str())))))
            .child(
                self.menu(
                    "demo",
                    s.as_ref()
                        .filter(|s| !s.demo.is_empty())
                        .map_or("Select demo".into(), |s| s.demo.clone()),
                    demos,
                    cx,
                ),
            )
            .child(
                self.menu(
                    "mode",
                    MODES[v.mode].into(),
                    MODES
                        .iter()
                        .enumerate()
                        .map(|(i, s)| (s.to_string(), Choice::Mode(i)))
                        .collect(),
                    cx,
                ),
            )
            .child(self.menu(
                "lane",
                if v.lane.is_empty() {
                    "All lanes".into()
                } else {
                    lanes.iter().find_map(|(name,choice)|match choice {Choice::Lane(id) if *id==v.lane=>Some(name.clone()),_=>None}).unwrap_or_else(||v.lane.clone())
                },
                lanes,
                cx,
            ))
            .child(self.transport(
                "play",
                if native_restart { "Restart" } else { "Play" },
                TransportCommand::Play,
                ready,
                cx,
            ))
            .child(self.transport(
                "pause",
                "Pause",
                TransportCommand::Pause,
                ready && can_pause,
                cx,
            ))
            .child(
                self.transport(
                    "stop",
                    "Stop",
                    TransportCommand::Stop,
                    ready
                        && (!native_restart
                            || s.as_ref()
                                .and_then(|s| s.transport.as_ref())
                                .is_some_and(|t| !t.paused)),
                    cx,
                ),
            )
            .child(self.transport(
                "back",
                "−4",
                TransportCommand::Seek {
                    cycle: (cycle - 4.).max(0.),
                },
                ready && can_seek,
                cx,
            ))
            .child(self.transport(
                "forward",
                "+4",
                TransportCommand::Seek {
                    cycle: (cycle + 4.).min(1_000_000.),
                },
                ready && can_seek,
                cx,
            ))
            .when(self.bridge.is_hosted(), |toolbar| {
                toolbar.child(
                    Button::new("restart-runtime")
                        .label("Restart runtime")
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.bridge.restart_runtime();
                            cx.notify();
                        })),
                )
            })
            .child(
                Button::new("rests")
                    .label(format!("Rests: {}", if v.rests { "on" } else { "off" }))
                    .on_click(cx.listener(|app, _, _, cx| {
                        let mut v = app.settings.lock().unwrap();
                        v.rests = !v.rests;
                        cx.notify();
                    })),
            )
            .when(v.mode == 0, |toolbar| toolbar.child(self.menu(
                "timeline-view", format!("Timeline: {}", v.timeline.label()),
                model::Timeline::ALL.into_iter().map(|t| (t.label().into(), Choice::Timeline(t))).collect(), cx,
            )))
            .child(
                Button::new("orbit")
                    .label(format!("Orbit: {}", if v.orbit { "on" } else { "off" }))
                    .on_click(cx.listener(|app, _, _, cx| {
                        let mut v = app.settings.lock().unwrap();
                        v.orbit = !v.orbit;
                        cx.notify();
                    })),
            )
            .when(v.mode == 0, |toolbar| {
                toolbar.child(
                    Button::new("camera-toggle")
                        .label(if self.camera_controls_open {
                            "Hide camera"
                        } else {
                            "Show camera"
                        })
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.camera_controls_open = !app.camera_controls_open;
                            cx.notify();
                        })),
                )
            })
            .child(
                Button::new("fullscreen")
                    .label(if window.is_fullscreen() {
                        "Exit fullscreen"
                    } else {
                        "Fullscreen"
                    })
                    .on_click(cx.listener(|_, _, window, cx| {
                        window.toggle_fullscreen();
                        cx.notify();
                    })),
            )
            .child(
                Button::new("reset-view")
                    .label("Reset flat view")
                    .on_click(cx.listener(|app, _, _, cx| {
                        let mut v = app.settings.lock().unwrap();
                        v.zoom = 1.;
                        v.pan = [0.; 2];
                        cx.notify();
                    })),
            )
            .when(matches!(v.mode, 5..=7), |toolbar| {
                toolbar.child(
                    self.menu(
                        "display-gain",
                        format!("Display gain {}×", v.gain),
                        [1., 2., 4., 8., 16.]
                            .into_iter()
                            .map(|g| (format!("{g}×"), Choice::Gain(g)))
                            .collect(),
                        cx,
                    ),
                )
            });
        let set_cycle=frame.dj_stage.as_ref().map(|stage|stage.lock().unwrap().cycle());
        let content = if v.mode == 0 {
            self.viewport.clone().into_any_element()
        } else {
            charts::view(frame)
        };
        let scene = div()
            .id("music-field")
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .relative()
            .child(content)
            .when(v.mode == 0 && self.camera_controls_open, |scene| {
                scene.child(self.camera_controls(v.fox_opacity, cx).with_animation(
                    "camera-reveal",
                    Animation::new(Duration::from_millis(180)).with_max_fps(30.),
                    |panel, progress| panel.opacity(progress),
                ))
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, event: &MouseDownEvent, _, _| {
                    if app.settings.lock().unwrap().mode != 0 {
                        app.drag = Some(event.position);
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|app, _, _, _| app.drag = None),
            )
            .on_mouse_move(cx.listener(|app, event: &MouseMoveEvent, _, cx| {
                if let Some(previous) = app.drag {
                    if !event.pressed_button.is_some_and(|b| b == MouseButton::Left) {
                        app.drag = None;
                        return;
                    }
                    let delta = event.position - previous;
                    app.drag = Some(event.position);
                    let mut v = app.settings.lock().unwrap();
                    v.pan[0] += f32::from(delta.x) / 800.;
                    v.pan[1] += f32::from(delta.y) / 500.;
                    cx.notify();
                }
            }))
            .on_scroll(cx.listener(|app, event: &ScrollEvent, _, cx| {
                let mut v = app.settings.lock().unwrap();
                if v.mode != 0 {
                    v.zoom = (v.zoom
                        * (1. + f32::from(event.delta.pixel_delta(px(16.)).y) * 0.001))
                        .clamp(0.1, 20.);
                    cx.notify();
                }
            }));
        let mut source = div()
            .id("source-lanes")
            .w(px(if narrow { f32::from(window.viewport_size().width).min(360.) } else { f32::from(window.viewport_size().width) * 0.48 }))
            .text_size(px(12.)).line_height(px(17.)).font_family(if cfg!(target_os = "android") { "Droid Sans Mono" } else { "monospace" })
            .flex_shrink_0()
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&self.source_scroll)
            .p_2()
            .gap_1()
            .flex()
            .flex_col()
            .bg(rgb(0x0c1622));
        if let Some(s) = &s {
            let mut labels = div().flex().flex_wrap().gap_1();
            let const_lanes = model::source_labels(s);
            for (index, lane) in const_lanes.iter().enumerate() {
                let id = lane.id.clone();
                let names: Vec<_> = lane.parts.iter().filter(|p| !p.helper).map(|p| p.name.as_str()).collect();
                let label = if names.is_empty() { lane.display_name() } else { names.join(", ") };
                let color = lane.parts.iter().find(|p| !p.helper).map_or(model::COLORS[index % 8], |p| model::rgb_color(p.color));
                let line = model::lane_target(s, lane).map_or(lane.line, |(from, _)| s.source[..from].bytes().filter(|b| *b == b'\n').count() + 1);
                labels = labels.child(
                    Button::new(("goto-lane", index)).small().ghost()
                        .label(format!("{} · line {}", label.chars().take(32).collect::<String>(), line))
                        .text_color(rgb(color))
                        .on_click(cx.listener(move |app, _, window, cx| app.goto_lane(&id, window, cx))),
                );
            }
            source = source.child(labels);
            let live_parts = model::const_lanes(s);
            let selected = const_lanes.iter().chain(live_parts.iter()).find(|l| l.id == self.focused).and_then(|lane| model::lane_target(s, lane));
            let mut code = gpui_kit::base::SelectableText::new(("score-source", self.source_reveal), s.source.clone())
                .highlights(model::selected_source_highlights(s, cycle, "", selected));
            if let Some((from,to)) = selected {
                let scroll = self.source_scroll.clone();
                code = code.reveal_range(from..to).on_reveal(move |line, window, _| {
                    // Use the laid-out, wrapped line rather than an estimated
                    // source-line height. Autoscroll does not reach this pane.
                    let viewport = scroll.bounds();
                    let offset = scroll.offset();
                    scroll.set_offset(point(offset.x, (offset.y + viewport.top() + px(24.) - line.top()).min(px(0.))));
                    window.refresh();
                });
            }
            source = source.child(code);
        } else {
            source = source.child(if self.bridge.is_hosted() {
                "Waiting for the owned runtime. Restart runtime after stopping playback."
            } else {
                "Waiting for live lanes. Start your existing music hub and Rustel producer."
            });
        }
        let clock = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .p_3()
            .child(format!(
                "{} · {}",
                set_cycle.map_or_else(||format!("CYCLE {cycle:.3}"),|set|format!("SET {set:.3} · SONG {cycle:.3}")),
                s.as_ref().and_then(|s| s.transport.as_ref()).map_or(
                    "TRANSPORT UNAVAILABLE",
                    |t| if t.paused { if is_dj_scene {"STOPPED"}else{"PAUSED"} } else { "PLAYING" }
                )
            ))
            .child(div().w(px(if narrow {140.}else{220.})).child(gpui_kit::component::slider::Slider::new(&self.tempo_slider).disabled(is_dj_scene)))
            .child(self.menu("tempo-bpm", format!("{:.0} BPM",self.tempo_value.bpm), (20..=300).step_by(5).filter(|_|!is_dj_scene).map(|b|(b.to_string(),Choice::TempoBpm(b as f64))).collect(),cx))
            .child(self.menu("tempo-beats", format!("{}",self.tempo_value.top), (1..=64).filter(|_|!is_dj_scene).map(|b|(b.to_string(),Choice::TempoTop(b))).collect(),cx))
            .child("/")
            .child(self.menu("tempo-unit", format!("{}",self.tempo_value.bottom), [1,2,4,8,16,32,64].into_iter().filter(|_|!is_dj_scene).map(|b|(b.to_string(),Choice::TempoBottom(b))).collect(),cx))
            .child(
                s.as_ref()
                    .and_then(|s| s.tempo.as_ref())
                    .map_or(String::new(), |t| {
                        format!("{:.1} BPM · {}/{}", t.bpm, t.top, t.bottom)
                    }),
            );
        div()
            .key_context("Rustel")
            .on_action(cx.listener(|app, _: &commands::OpenCommands, window, cx| {
                app.open_commands(window, cx)
            }))
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0x08111c))
            .text_color(rgb(0xdce9f7))
            .child(
                toolbar
                    .when(narrow, |toolbar| {
                        toolbar.child(
                            Button::new("mobile-source")
                                .label(if self.source_open {
                                    "Hide code"
                                } else {
                                    "Show code"
                                })
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.source_open = !app.source_open;
                                    cx.notify();
                                })),
                        )
                    })
                    .with_animation(
                        "toolbar-reveal",
                        Animation::new(Duration::from_millis(240)).with_max_fps(30.),
                        |toolbar, progress| toolbar.opacity(progress),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .when(narrow, |d| d.flex_col())
                    .child(scene)
                    .when(!narrow || self.source_open, |d| {
                        d.child(source.when(narrow, |s| s.w_full().h(px(220.))))
                    }),
            )
            .child(self.desktop_console(cx))
            .child(
                clock.child(
                    div()
                        .text_xs()
                        .text_color(rgb(0x91aac4))
                        .child(format!("{status} · {feedback}")),
                ),
            )
            .when_some(s.as_ref().and_then(|s| s.file_error.clone()), |d, error| {
                d.child(error)
            })
            .into_any_element()
    }
}

#[cfg(target_arch="wasm32")]
impl MusicApp {
 fn dj_view_state(&self,_:&App)->dj_view::ViewState {self.bridge.shared.lock().unwrap().dj_view.clone().unwrap_or_default()}
 fn dj_action(&mut self,action:dj_view::Action,_:&mut Window,_:&mut Context<Self>){crate::web::dj_action(&action);}
}
