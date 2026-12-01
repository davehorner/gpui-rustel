//! The real Studio UI, painted by GPUI and controlled by the existing runtime.
use crate::{
    bridge::{Bridge, command},
    model::Frame,
};
use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyModifiers, MouseButton as TerminalButton, MouseEvent,
    MouseEventKind,
};
use gpui_kit::*;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::prelude::FluentBuilder;
use ratatui::{
    buffer::Buffer,
    style::{Color, Modifier},
};
use rustel_studio::app::BrowserStudio as StudioUi;
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

// Deck sessions are reused for other songs; a named scene is an independent
// document, even when its source still equals the last runtime snapshot.
fn adopt_runtime_source(ui:&mut StudioUi,scene_mode:bool,previous:&str,source:&str,generation:u64)->Result<bool,String>{
    let replace=!scene_mode && (ui.source()==previous || ui.host_document().2.eq_ignore_ascii_case("live.strudel"));
    ui.host_source(source,generation,replace)?;
    Ok(replace)
}

pub struct SceneLaunch {
    pub name:String, pub request:u64, pub revision:u64, pub source:String,
    remote:Option<(crate::studio_mcp::Reply,u64)>,
}
impl SceneLaunch {pub fn from_score(name:String,source:String)->Self {Self{name,source,request:0,revision:0,remote:None}}}
struct Evaluation {
    accepted:bool,
    scene:Option<u64>,
    remote: Option<(crate::studio_mcp::Reply, u64)>,
    session: String,
    request: u64,
    revision: u64,
    source: String,
    reply: mpsc::Receiver<music_link::Response>,
    started: Instant,
}
pub struct DesktopStudio {
    pub scene_mode:bool,
    pub dj_active:bool,
    pub follow_playback:bool,
    audible_scene:String,
    scene_launch:Option<SceneLaunch>,
    draft_id: String,
    draft_revision: u64,
    observed_draft: Option<(u64, u64, String)>,
    ui: StudioUi,
    focus: FocusHandle,
    bounds: Bounds<Pixels>,
    cell_width: f32,
    pixel_ratio: f32,
    session: String,
    generation: u64,
    running_source: String,
    audio_sequence: Option<(u64, u64)>,
    sent_master_gain: Option<f32>,
    master_gain_reply: Option<mpsc::Receiver<music_link::Response>>,
    pending: Option<Evaluation>,
    marked: Option<std::ops::Range<usize>>,
    touch_keys: bool,
    navigation_repeat: Option<Task<()>>,
    navigation_touch: Option<(KeyCode, Point<Pixels>)>,
    selection_touch: Option<Point<Pixels>>,
    keypad_bottom: f32,
    navigation_bounds: std::collections::BTreeMap<&'static str, Bounds<Pixels>>,
    pub status: String,
    foxy_pool: Option<crate::foxy_views::native::Pool>,
    foxy_cameras: std::collections::BTreeMap<String, crate::foxy_views::Camera>,
    foxy_images: std::collections::BTreeMap<String, crate::foxy_views::native::Image>,
    foxy_drag: Option<(String, Point<Pixels>, bool)>,
    foxy_selected: Option<String>,
}
impl DesktopStudio {
    pub fn new(source: &str, cx: &mut App) -> Result<Self, String> {
        static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let draft_id = format!(
            "studio-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos(),
            SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        Ok(Self {
            scene_mode:false,
            dj_active:false,
            follow_playback:true,
            audible_scene:String::new(),
            scene_launch:None,
            draft_id,
            draft_revision: 0,
            observed_draft: None,
            ui: StudioUi::new(source, None)?,
            focus: cx.focus_handle(),
            bounds: Bounds::default(),
            cell_width: 8.4,
            pixel_ratio: 1.,
            session: String::new(),
            generation: 0,
            running_source: source.into(),
            audio_sequence: None,
            sent_master_gain: None,
            master_gain_reply: None,
            pending: None,
            marked: None,
            touch_keys: false,
            navigation_repeat: None,
            navigation_touch: None,
            selection_touch: None,
            keypad_bottom: 64.,
            navigation_bounds: Default::default(),
            status: "Studio · existing Rustel runtime".into(),
            foxy_pool: None,
            foxy_cameras: Default::default(),
            foxy_images: Default::default(),
            foxy_drag: None,
            foxy_selected: None,
        })
    }
    pub fn new_scenes(tracks:&[crate::dj_score::Track],cx:&mut App)->Result<Self,String>{
        if tracks.is_empty() || tracks.len()>crate::dj_score::MAX_SCENES{return Err(format!("A Studio set supports 1–{} scenes",crate::dj_score::MAX_SCENES));}
        let state=serde_json::json!({"current":0,"documents":tracks.iter().map(|t|serde_json::json!({"name":format!("{}.strudel",t.title),"source":t.source})).collect::<Vec<_>>()}).to_string();
        if state.len()>2*1024*1024{return Err("Scene set exceeds 2 MiB".into());}
        let mut studio=Self::new(&tracks[0].source,cx)?;studio.ui=StudioUi::new(&tracks[0].source,Some(&state))?;studio.scene_mode=true;Ok(studio)
    }
    pub fn scene_name(&self)->String{self.ui.host_document().2.strip_suffix(".strudel").unwrap_or(&self.ui.host_document().2).to_owned()}
    pub fn select_scene_named(&mut self,name:&str,cx:&mut Context<Self>)->Result<(),String>{self.ui.host_scene_named(name)?;self.marked=None;self.follow_playback=false;cx.notify();Ok(())}
    pub fn mark_audible_scene(&mut self,name:&str,cx:&mut Context<Self>) {
        if !self.scene_mode { return; }
        self.ui.host_scene_audible(name);
        if self.audible_scene != name {
            self.audible_scene = name.to_owned();
            if self.follow_playback {
                self.marked = None;
                if let Err(error) = self.ui.host_scene_named(name) { self.status = error; }
            }
            cx.notify();
        }
    }
    pub fn toggle_follow_playback(&mut self,cx:&mut Context<Self>) {
        self.follow_playback = !self.follow_playback;
        if self.follow_playback && !self.audible_scene.is_empty() {
            self.marked = None;
            if let Err(error) = self.ui.host_scene_named(&self.audible_scene) { self.status = error; }
        }
        cx.notify();
    }

    pub fn import_scenes(&mut self,tracks:&[crate::dj_score::Track])->Result<(),String>{for track in tracks{self.ui.host_scene_import(&track.title,&track.source)?;}Ok(())}
    pub fn take_scene_launch(&mut self)->Option<SceneLaunch>{self.scene_launch.take()}
    pub fn scene_submitted(&mut self,launch:SceneLaunch,result:Result<(mpsc::Receiver<music_link::Response>,usize),String>,cx:&mut Context<Self>){
        match result {
            Ok((reply,track))=>{self.pending=Some(Evaluation{accepted:false,scene:Some(track as u64+1),remote:launch.remote,session:String::new(),request:launch.request,revision:launch.revision,source:launch.source,reply,started:Instant::now()});self.status="Preparing scene · current music continues".into();},
            Err(e)=>{self.ui.evaluated(launch.request,launch.revision,&launch.source,self.generation,Some(e.clone()));if let Some((reply,_))=launch.remote{reply.send(Err(e.clone()));}self.status=e;}
        }
        cx.notify();
    }
    pub fn foxy_context(
        &mut self,
        shared: crate::bridge::Shared,
        base: &crate::model::Visual,
        visible: bool,
    ) {
        if !visible { self.navigation_repeat = None; }
        if !visible || !self.ui.host_foxy_interactive() {
            self.foxy_selected = None;
            self.foxy_drag = None;
        }
        let regions = if visible {
            self.ui.host_foxy_regions()
        } else {
            Vec::new()
        };
        let views = regions
            .into_iter()
            .filter(|r| r.width >= 10 && r.height >= 4)
            .map(|r| {
                let camera = self.foxy_cameras.entry(r.id.clone()).or_default().clone();
                crate::foxy_views::View {
                    width: (f32::from(r.width) * self.cell_width * self.pixel_ratio).round().max(1.) as u32,
                    height: (f32::from(r.height) * 18. * self.pixel_ratio).round().max(1.) as u32,
                    pixel_ratio: self.pixel_ratio,
                    id: r.id,
                    slot: r.slot,
                    all: r.all,
                    camera,
                }
            })
            .collect::<Vec<_>>();
        if self.foxy_pool.is_none() && !views.is_empty() {
            self.foxy_pool = Some(crate::foxy_views::native::Pool::new(shared));
        }
        if let Some(pool) = &self.foxy_pool {
            pool.update(views, base);
            if let Some(error) = pool.error() {
                self.status = format!("Foxy 3D unavailable: {error}");
            }
        }
    }
    fn foxy_rect(&self, r: &rustel_studio::visuals::FoxyRegion) -> Bounds<Pixels> {
        Bounds::new(
            self.bounds.origin
                + point(
                    px(f32::from(r.x) * self.cell_width),
                    px(f32::from(r.y) * 18.),
                ),
            size(
                px(f32::from(r.width) * self.cell_width),
                px(f32::from(r.height) * 18.),
            ),
        )
    }
    fn foxy_image_rect(&self, r: &rustel_studio::visuals::FoxyRegion) -> Bounds<Pixels> {
        self.foxy_rect(r)
    }
    fn foxy_clip(&self, r: &rustel_studio::visuals::FoxyRegion, clip: &[u16;4]) -> Bounds<Pixels> {
        Bounds::new(self.foxy_rect(r).origin + point(px(f32::from(clip[0])*self.cell_width),px(f32::from(clip[1])*18.)), size(px(f32::from(clip[2])*self.cell_width),px(f32::from(clip[3])*18.)))
    }
    fn foxy_hit(&self, r: &rustel_studio::visuals::FoxyRegion, p: Point<Pixels>) -> bool {
        r.clips.iter().any(|clip| self.foxy_clip(r,clip).contains(&p))
    }
    fn foxy_mouse(
        &mut self,
        position: Point<Pixels>,
        kind: MouseEventKind,
        modifiers: Modifiers,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.ui.host_foxy_interactive() {
            self.foxy_selected = None;
            self.foxy_drag = None;
            return false;
        }
        let regions = self.ui.host_foxy_regions();
        if matches!(kind, MouseEventKind::Up(_)) && self.foxy_drag.take().is_some() {
            return true;
        }
        if matches!(kind, MouseEventKind::Drag(_)) {
            if let Some((id, last, pan)) = self.foxy_drag.clone() {
                if let Some(region) = regions.iter().find(|r| r.id == id) {
                    let rect = self.foxy_image_rect(region);
                    let fit = self.foxy_images.get(&id).map_or(4.8, |f| f.fit);
                    let camera = self.foxy_cameras.entry(id.clone()).or_default();
                    let dx = f32::from(position.x - last.x);
                    let dy = f32::from(position.y - last.y);
                    if pan {
                        camera.pan(
                            dx,
                            dy,
                            f32::from(rect.size.width),
                            f32::from(rect.size.height),
                            fit,
                        );
                    } else {
                        camera.orbit(dx, dy);
                    }
                    self.foxy_drag = Some((id, position, pan));
                    cx.notify();
                    return true;
                }
            }
        }
        let Some(region) = regions
            .iter()
            .find(|r| r.width >= 10 && r.height >= 4 && self.foxy_hit(r, position))
        else {
            if matches!(kind, MouseEventKind::Down(_)) { self.foxy_selected = None; }
            return false;
        };
        match kind {
            MouseEventKind::Down(button) => {
                if self.foxy_selected.as_deref() != Some(region.id.as_str()) {
                    self.foxy_selected = Some(region.id.clone());
                    self.status = "3D camera selected · drag to orbit · Shift/right-drag to pan · scroll to zoom".into();
                    cx.notify();
                    return true;
                }
                self.foxy_drag = Some((
                    region.id.clone(),
                    position,
                    modifiers.shift || button == TerminalButton::Right,
                ));
                true
            }
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                if self.foxy_selected.as_deref() != Some(region.id.as_str()) { return false; }
                let rect = self.foxy_image_rect(region);
                let fit = self.foxy_images.get(&region.id).map_or(4.8, |f| f.fit);
                let x = f32::from(position.x - rect.origin.x) / f32::from(rect.size.width);
                let y = f32::from(position.y - rect.origin.y) / f32::from(rect.size.height);
                self.foxy_cameras
                    .entry(region.id.clone())
                    .or_default()
                    .zoom_at(
                        if kind == MouseEventKind::ScrollUp {
                            0.88
                        } else {
                            1.12
                        },
                        [x.clamp(0., 1.), y.clamp(0., 1.), f32::from(rect.size.width) / f32::from(rect.size.height).max(1.)],
                        fit,
                    );
                cx.notify();
                true
            }
            _ => false,
        }
    }
    fn foxy_paint_images(
        &self,
    ) -> Vec<(Bounds<Pixels>, Bounds<Pixels>, std::sync::Arc<RenderImage>)> {
        self.ui
            .host_foxy_regions()
            .into_iter()
            .flat_map(|region| {
                let image = self.foxy_image_rect(&region);
                region.clips.iter().filter_map(|clip| self.foxy_images.get(&region.id).map(|frame| (self.foxy_clip(&region,clip),image,frame.image.clone()))).collect::<Vec<_>>()
            })
            .collect()
    }
    pub fn draft_source(&self)->String {self.ui.source()}
    pub fn master_db(&self)->f32 {let gain=self.ui.gain();if gain<=0.{-60.}else{20.*gain.log10()}}
    pub fn set_master_db(&mut self,db:f32,cx:&mut Context<Self>){self.ui.host_master_gain_db(db.clamp(-60.,64.));cx.notify();}
    pub fn touch_keys_open(&self) -> bool { self.touch_keys }
    pub fn toggle_touch_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.navigation_repeat = None;
        self.touch_keys = !self.touch_keys;
        if self.touch_keys {
            window.focus(&self.focus, cx);
            window.request_virtual_keyboard();
        } else {
            window.dismiss_virtual_keyboard();
        }
        cx.notify();
    }
    fn start_navigation_repeat(&mut self, code: KeyCode, modifiers: KeyModifiers, window: &mut Window, cx: &mut Context<Self>) {
        self.navigation_repeat = None;
        window.focus(&self.focus, cx);
        self.event(Event::Key(KeyEvent::new(code, modifiers)), cx);
        #[cfg(target_os = "android")]
        let input_epoch = crate::android::input_epoch();
        self.navigation_repeat = Some(cx.spawn(async move |view, cx| {
            cx.background_executor().timer(Duration::from_millis(350)).await;
            loop {
                let keep_going = view.update(cx, |view,cx| {
                    #[cfg(target_os = "android")]
                    if !crate::android::foreground() || crate::android::input_epoch() != input_epoch { return false; }
                    if !view.touch_keys { return false; }
                    view.event(Event::Key(KeyEvent::new(code, modifiers)), cx);
                    true
                }).unwrap_or(false);
                if !keep_going { break; }
                cx.background_executor().timer(Duration::from_millis(75)).await;
            }
        }));
    }
    fn navigation_key(&self, id: &'static str, label: &'static str, code: KeyCode, modifiers: KeyModifiers, cx: &mut Context<Self>) -> AnyElement {
        let button = Button::new(id).label(label).ghost().text_color(rgb(0xffffff))
            .border_1().border_color(rgba(0x58718c55));
        let arrow = matches!(code, KeyCode::Up | KeyCode::Down | KeyCode::Left | KeyCode::Right);
        let button = if arrow {
            button.on_mouse_down(MouseButton::Left, cx.listener(move |view, _, window, cx| {
                cx.stop_propagation(); view.navigation_touch=None;
                view.start_navigation_repeat(code,modifiers,window,cx);
            }))
            .on_mouse_up(MouseButton::Left,cx.listener(|view,_,_,_|view.navigation_repeat=None))
            .on_mouse_up_out(MouseButton::Left,cx.listener(|view,_,_,_|view.navigation_repeat=None))
            .on_click(cx.listener(move |view,event:&ClickEvent,_,cx|{
                cx.stop_propagation();
                if event.is_keyboard(){view.event(Event::Key(KeyEvent::new(code,modifiers)),cx);}
            }))
        } else {
            button.on_click(cx.listener(move |view,_,window,cx|{
                cx.stop_propagation();view.navigation_repeat=None;view.navigation_touch=None;
                window.focus(&view.focus,cx);view.event(Event::Key(KeyEvent::new(code,modifiers)),cx);
            }))
        };
        let view = cx.entity().downgrade();
        let measure_view = view.clone();
        div().relative().h(px(48.))
            .when(code==KeyCode::Enter,|key|key.w_full())
            .when(code!=KeyCode::Enter,|key|key.w(px(52.)))
            .child(button.size_full())
            .child(canvas(move |bounds,_,cx| {
                let _=measure_view.update(cx,|view,_| {view.navigation_bounds.insert(id,bounds);});
            },move |bounds,_,window,_|{
                let view=view.clone();
                window.on_mouse_event(move |event:&TouchDragEvent,phase,window,cx|{
                    if phase!=DispatchPhase::Bubble{return;}
                    let _=view.update(cx,|view,cx|{
                        let active=view.navigation_touch==Some((code,event.start_position));
                        match event.phase {
                            TouchPhase::Started if bounds.contains(&event.start_position)=>{
                                window.prevent_default();cx.stop_propagation();
                                view.navigation_touch=Some((code,event.start_position));
                                if arrow{view.start_navigation_repeat(code,modifiers,window,cx);}
                            }
                            TouchPhase::Ended|TouchPhase::Cancelled if active=>{
                                view.navigation_repeat=None;view.navigation_touch=None;cx.stop_propagation();
                                if !arrow && event.phase==TouchPhase::Ended && bounds.contains(&event.position){
                                    window.focus(&view.focus,cx);view.event(Event::Key(KeyEvent::new(code,modifiers)),cx);
                                }
                            }
                            TouchPhase::Moved if active=>cx.stop_propagation(),
                            _=>{}
                        }
                    });
                });
            }).absolute().top_0().left_0().size_full()).into_any_element()
    }
    fn touch_keypad(&self, cx: &mut Context<Self>) -> AnyElement {
        div().absolute().right_2().bottom(px(self.keypad_bottom)).p_2().rounded_md()
            .border_1().border_color(rgba(0x58718c55))
            .flex().flex_col().gap_1()
            .child(canvas(|_,_,_|(),|bounds,_,window,_|{
                window.on_mouse_event(move |event:&TouchDragEvent,phase,window,cx|{
                    if phase==DispatchPhase::Bubble && bounds.contains(&event.start_position){
                        if event.phase==TouchPhase::Started{window.prevent_default();}
                        cx.stop_propagation();
                    }
                });
            }).absolute().top_0().left_0().size_full())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_move(|_, _, cx| cx.stop_propagation())
            .child(div().flex().gap_1()
                .child(self.navigation_key("studio-key-esc", "Esc", KeyCode::Esc, KeyModifiers::NONE, cx))
                .child(self.navigation_key("studio-key-up", "↑", KeyCode::Up, KeyModifiers::NONE, cx))
                .child(self.navigation_key("studio-key-tab", "Tab", KeyCode::Tab, KeyModifiers::NONE, cx)))
            .child(div().flex().gap_1()
                .child(self.navigation_key("studio-key-left", "←", KeyCode::Left, KeyModifiers::NONE, cx))
                .child(self.navigation_key("studio-key-down", "↓", KeyCode::Down, KeyModifiers::NONE, cx))
                .child(self.navigation_key("studio-key-right", "→", KeyCode::Right, KeyModifiers::NONE, cx)))
            .child(self.navigation_key("studio-key-evaluate", "Ctrl+Enter", KeyCode::Enter, KeyModifiers::CONTROL, cx))
            .into_any_element()
    }
    pub fn play(&mut self, cx: &mut Context<Self>) {
        let result = self.ui.play();
        self.event_result(result, cx);
    }
    pub fn goto_lane(&mut self, snapshot: &music_link::Snapshot, lane: &music_link::Lane, cx: &mut Context<Self>) {
        let source = self.ui.source();
        let range = crate::model::lane_target(snapshot, lane).and_then(|range| {
            if source == snapshot.source { return Some(range); }
            let target = &snapshot.source[range.0..range.1];
            let mut matches = source.match_indices(target);
            let (from, _) = matches.next()?;
            matches.next().is_none().then_some((from, from + target.len()))
        });
        if let Some(range) = range {
            if let Err(error) = self.ui.goto_source_range(range.1, range.0) {
                self.status = error;
            } else {
                self.status = "Selected definition".into();
            }
        } else {
            self.status = "Lane location changed in this draft; draft preserved".into();
        }
        cx.notify();
    }
    fn draft_id(&self) -> String {
        self.draft_id.clone()
    }
    fn capture_draft(&mut self, frame: &Frame, open: bool) -> serde_json::Value {
        let (scene, editor_revision, name) = self.ui.host_document();
        let source = self.ui.source();
        let observed = (scene, editor_revision, source.clone());
        if self.observed_draft.as_ref() != Some(&observed) {
            self.draft_revision = self.draft_revision.saturating_add(1);
            self.observed_draft = Some(observed);
        }
        let navigation_keys=if self.touch_keys {self.navigation_bounds.iter().map(|(id,b)|(*id,[f32::from(b.origin.x)*self.pixel_ratio,f32::from(b.origin.y)*self.pixel_ratio,f32::from(b.size.width)*self.pixel_ratio,f32::from(b.size.height)*self.pixel_ratio])).collect::<std::collections::BTreeMap<_,_>>()}else{Default::default()};
        serde_json::json!({"editor_grid":{"origin":[f32::from(self.bounds.origin.x)*self.pixel_ratio,f32::from(self.bounds.origin.y)*self.pixel_ratio],"cell":[self.cell_width*self.pixel_ratio,18.*self.pixel_ratio],"footer_top":(f32::from(self.bounds.origin.y)+f32::from(self.bounds.size.height)-self.keypad_bottom+8.)*self.pixel_ratio},"navigation_keys":navigation_keys,"selection":self.ui.host_selection(),"following_playback":self.follow_playback,"audible_scene":self.audible_scene,"draft_id":self.draft_id(),"revision":self.draft_revision,"source":source,"scene":name,"scene_id":scene,"editor_revision":editor_revision,"dirty":source!=self.running_source,"open":open,"execution_pending":self.pending.is_some(),"running_session":frame.snapshot.as_ref().map(|s|&s.value.session),"running_generation":frame.snapshot.as_ref().map(|s|s.value.generation)})
    }
    pub fn mcp_request(
        &mut self,
        request: crate::studio_mcp::Request,
        frame: &Frame,
        bridge: &mut Bridge,
        open: bool,
        cx: &mut Context<Self>,
    ) {
        let crate::studio_mcp::Request { name, args, reply } = request;
        if !reply.active() {
            return;
        }
        let draft = self.capture_draft(frame, open);
        if name != "get_studio_draft"
            && (args["draft_id"] != draft["draft_id"]
                || args["expected_revision"].as_u64() != Some(self.draft_revision))
        {
            reply.send(Err("Stale Studio draft; read get_studio_draft and review the current revision before editing or executing".into()));
            return;
        }
        match name.as_str() {
            "get_studio_draft" | "validate_studio_draft" => reply.send(Ok(draft)),
            "set_studio_draft" => {
                if self.marked.is_some() {
                    reply.send(Err(
                        "Finish text composition before remotely replacing the Studio draft".into(),
                    ));
                    return;
                }
                if self.pending.is_some() {
                    reply.send(Err("Studio execution is pending; wait for its result before replacing the draft".into()));
                    return;
                }
                let Some(source) = args["source"].as_str() else {
                    reply.send(Err("source must be a string".into()));
                    return;
                };
                if !reply.active() {
                    return;
                }
                match self.ui.host_set_draft(source) {
                    Ok(()) => {
                        self.follow_playback = false;
                        self.marked = None;
                        self.status = "Studio draft updated; playback unchanged".into();
                        let mut changed = self.capture_draft(frame, open);
                        changed["boundary"] = serde_json::json!("studio_draft_revision");
                        changed["playback_changed"] = serde_json::json!(false);
                        reply.send(Ok(changed));
                        cx.notify();
                    }
                    Err(error) => reply.send(Err(error)),
                }
            }
            "execute_studio_draft" => {
                if self.marked.is_some() {
                    reply.send(Err(
                        "Finish text composition before executing the Studio draft".into(),
                    ));
                    return;
                }
                if !bridge.is_hosted() {
                    reply.send(Err("Studio execution requires an owned runtime".into()));
                    return;
                }
                if self.pending.is_some() {
                    reply.send(Err("A Studio execution is already pending".into()));
                    return;
                }
                let Some(snapshot) = &frame.snapshot else {
                    reply.send(Err("No current Rustel session".into()));
                    return;
                };
                let s = &snapshot.value;
                if args["session"].as_str() != Some(s.session.as_str())
                    || args["generation"].as_u64() != Some(s.generation)
                    || snapshot.at.elapsed() > Duration::from_secs(3)
                {
                    reply.send(Err(
                        "Stale music session/generation; read get_music_state before executing"
                            .into(),
                    ));
                    return;
                }
                let source = self.ui.source();
                if let Err(error) = self.ui.host_set_draft(&source) {
                    reply.send(Err(error));
                    return;
                }
                if !reply.active() {
                    return;
                }
                if self.scene_mode && self.dj_active {
                    self.scene_launch=Some(SceneLaunch{name:self.scene_name(),request:0,revision:self.ui.host_document().1,source,remote:Some((reply,self.draft_revision))});
                    self.status="Preparing selected scene".into();cx.notify();return;
                }
                let mut c = command();
                c.source_update = Some(source.clone());
                c.studio_direct=!self.dj_active && s.session.starts_with("dj-");
                match bridge.send_with_reply(s, c) {
                    Some(receiver) => {
                        self.pending = Some(Evaluation {
                            accepted:false,scene:None,
                            remote: Some((reply, self.draft_revision)),
                            session: if !self.dj_active && s.session.starts_with("dj-"){String::new()}else{s.session.clone()},
                            request: 0,
                            revision: self.ui.host_document().1,
                            source,
                            reply: receiver,
                            started: Instant::now(),
                        });
                        self.status = "Executing the revision-checked Studio draft…".into();
                        cx.notify();
                    }
                    None => {
                        reply.send(Err("Runtime command was refused; playback unchanged".into()))
                    }
                }
            }
            _ => reply.send(Err("Unknown Studio tool".into())),
        }
    }
    pub fn stop(&mut self, cx: &mut Context<Self>) {
        let result = self.ui.stop();
        self.event_result(result, cx);
    }
    fn event_result(&mut self, result: Result<(), String>, cx: &mut Context<Self>) {
        if let Err(error) = result {
            self.status = error;
        }
        cx.notify();
    }
    fn event(&mut self, event: Event, cx: &mut Context<Self>) {
        if matches!(&event, Event::Key(_) | Event::Paste(_) | Event::Mouse(MouseEvent {kind: MouseEventKind::Down(_), ..})) {
            self.foxy_selected = None;
            self.foxy_drag = None;
        }
        let before = self.ui.host_document();
        let result = self.ui.event(event);
        // Browsing or editing a scene pins that document; playback keeps running.
        let after = self.ui.host_document();
        if after != before { self.follow_playback = false; }
        if after.0 != before.0 { self.marked = None; }
        self.event_result(result, cx);
    }
    pub fn tick(&mut self, frame: &Frame, bridge: &mut Bridge, cx: &mut Context<Self>) {
        let Some(received) = &frame.snapshot else {
            self.ui.transport(false, self.generation, 0., 0.5);
            self.status = "Waiting for a live Rustel session…".into();
                    let commands: Vec<serde_json::Value> =
                serde_json::from_str(&self.ui.commands()).unwrap_or_default();
            for c in commands {
                if c["type"] == "evaluate" {
                    self.ui.evaluated(
                        c["request"].as_u64().unwrap_or(0),
                        c["revision"].as_u64().unwrap_or(0),
                        c["source"].as_str().unwrap_or(""),
                        self.generation,
                        Some("No live Rustel session; reconnect before evaluating".into()),
                    );
                }
            }
            return;
        };
        let s = &received.value;
        if let Some(mut pending) = self.pending.take() {
            let result=match pending.reply.try_recv(){Ok(r)=>{if r.accepted{pending.accepted=true;None}else{Some(Err(r.message))}},Err(mpsc::TryRecvError::Empty)=>None,Err(_) if pending.accepted=>None,Err(_)=>Some(Err("Execution acknowledgement unavailable".into()))};
            let target=pending.scene.and_then(|id|bridge.shared.lock().unwrap().sessions.values().find(|r|r.value.session_file==format!("dj-track:{}",id-1)&&r.value.source==pending.source).map(|r|r.value.clone())).unwrap_or_else(||s.clone());
            let result=result.or_else(||(pending.accepted && target.source==pending.source && (pending.scene.is_some() || (pending.session.is_empty() || target.session==pending.session))).then_some(Ok(())));
            match result {
                Some(result)=>{let error=result.err();self.ui.evaluated(pending.request,pending.revision,&pending.source,target.generation,error.clone());self.status=error.clone().unwrap_or_else(||"Scene accepted · playback continues".into());
                    if let Some((remote,revision))=pending.remote{remote.send(match error{Some(e)=>Err(e),None=>Ok(serde_json::json!({"draft_id":self.draft_id(),"revision":revision,"session":target.session,"generation":target.generation,"acknowledged":true,"boundary":"runtime_score_snapshot"}))});}
                },
                None if pending.started.elapsed()<Duration::from_secs(if pending.scene.is_some(){60}else{16})=>self.pending=Some(pending),
                None=>{let error="Scene execution timed out; inspect playback before retrying".to_owned();self.ui.evaluated(pending.request,pending.revision,&pending.source,s.generation,Some(error.clone()));if let Some((r,_))=pending.remote{r.send(Err(error.clone()));}self.status=error;}
            }
        }
        if (!self.scene_mode || s.session.starts_with("dj-deck-")) && (self.session != s.session
            || self.generation != s.generation
            || self.running_source != s.source)
        {
            // Live follows the runtime; preserve independent unsent scene drafts.
            match adopt_runtime_source(&mut self.ui,self.scene_mode,&self.running_source,&s.source,s.generation) {
                Err(error)=>self.status=error,
                Ok(false) if self.ui.source()!=s.source=>self.status="Running score changed; Studio draft preserved".into(),
                Ok(_)=>{},
            }
            self.session = s.session.clone();
            self.generation = s.generation;
            self.running_source = s.source.clone();
            self.audio_sequence = None;
            self.sent_master_gain = None;
        }
        let cycle = s.display_cycle(received.at.elapsed().as_secs_f64());
        self.ui.transport(
            !s.transport.as_ref().is_some_and(|t| t.paused),
            s.generation,
            cycle,
            s.cps,
        );
        let events=s.events.iter().filter(|e|!e.rest).map(|e|serde_json::json!({"id":e.id,"cycle":e.cycle,"duration":e.duration,"pitch":e.pitch,"sound":e.sound,"gain":e.gain,"lane":e.lane,"context":e.context,"ui_visuals":e.ui_visuals,"label":e.part,"color":format!("#{:06x}",crate::model::event_color(e,0))})).collect::<Vec<_>>();
        if let Err(error) = self.ui.events(
            &serde_json::to_string(&events).unwrap(),
            s.generation,
            cycle / s.cps.max(0.0001),
            s.cps,
        ) {
            self.status = error;
        }
        if let Some(audio) = &frame.audio {
            let a = &audio.value;
            if self.audio_sequence != Some((a.generation, a.sequence)) {
                if let Err(error) = self
                    .ui
                    .host_audio(&serde_json::to_string(a.as_ref()).unwrap())
                {
                    self.status = error;
                }
                self.audio_sequence = Some((a.generation, a.sequence));
            }
        }
        if let Some(reply) = &self.master_gain_reply {
            match reply.try_recv() {
                Ok(response) => {
                    self.master_gain_reply = None;
                    if !response.accepted {
                        self.status = format!("Master gain refused: {}", response.message);
                        self.ui.clipboard_status(&self.status);
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.master_gain_reply = None;
                    self.status = "Master gain acknowledgement unavailable".into();
                    self.ui.clipboard_status(&self.status);
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        let gain = self.ui.gain().min(1584.8933);
        if self.sent_master_gain != Some(gain) && self.master_gain_reply.is_none() && bridge.is_hosted() {
            let mut c = command();
            c.master_gain = Some(gain);
            if let Some(reply) = bridge.send_with_reply(s, c) {
                self.master_gain_reply = Some(reply);
                self.sent_master_gain = Some(gain);
            }
        }
        let commands: Vec<serde_json::Value> =
            serde_json::from_str(&self.ui.commands()).unwrap_or_default();
        for value in commands {
            match value["type"].as_str().unwrap_or("") {
                #[cfg(target_os = "android")]
                "clipboard-read" => {
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        if let Err(error) = self.ui.event(Event::Paste(text)) {
                            self.status = error;
                        }
                    }
                }
                #[cfg(target_os = "android")]
                "clipboard-write" => {
                    if let Some(text) = value["text"].as_str() {
                        cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
                    }
                }
                "evaluate" => {
                    if self.scene_mode && self.dj_active {
                        if self.pending.is_some() || self.scene_launch.is_some(){self.status="A scene launch is still pending".into();continue;}
                        self.scene_launch=Some(SceneLaunch{name:self.scene_name(),request:value["request"].as_u64().unwrap_or(0),revision:value["revision"].as_u64().unwrap_or(0),source:value["source"].as_str().unwrap_or("").to_owned(),remote:None});
                        continue;
                    }
                    let request = value["request"].as_u64().unwrap_or(0);
                    let revision = value["revision"].as_u64().unwrap_or(0);
                    let source = value["source"].as_str().unwrap_or("").to_owned();
                    let refused = if self.pending.is_some() {
                        Some("An evaluation is still awaiting acknowledgement")
                    } else if !bridge.is_hosted() {
                        Some("Score execution requires an owned Rustel runtime")
                    } else if value["mini"].as_bool() == Some(true) {
                        Some("The current runtime accepts JavaScript scores; turn off mini mode")
                    } else {
                        None
                    };
                    if let Some(error) = refused {
                        self.ui.evaluated(
                            request,
                            revision,
                            &source,
                            s.generation,
                            Some(error.into()),
                        );
                        self.status = error.into();
                        continue;
                    }
                    let mut c = command();
                    c.source_update = Some(source.clone());
                    c.studio_direct=!self.dj_active && s.session.starts_with("dj-");
                    if let Some(reply) = bridge.send_with_reply(s, c) {
                        self.pending = Some(Evaluation {
                            accepted:false,scene:None,
                            remote: None,
                            session: if !self.dj_active && s.session.starts_with("dj-"){String::new()}else{s.session.clone()},
                            request,
                            revision,
                            source,
                            reply,
                            started: Instant::now(),
                        });
                        self.status = "Evaluating in the existing runtime…".into();
                    } else {
                        self.ui.evaluated(
                            request,
                            revision,
                            &source,
                            s.generation,
                            Some("Runtime command was refused".into()),
                        );
                    }
                }
                "stop" => {
                    let mut c = command();
                    c.transport = Some(music_link::TransportCommand::Stop);
                    bridge.send(s, c);
                }
                // These controls have no command in the current runtime protocol.
                kind => {
                    self.status = format!("{kind} is not supported by the connected runtime");
                    self.ui.clipboard_status(&self.status);
                }
            }
        }
        cx.notify();
    }
    fn mouse(
        &mut self,
        position: Point<Pixels>,
        kind: MouseEventKind,
        modifiers: Modifiers,
        cx: &mut Context<Self>,
    ) {
        if self.foxy_mouse(position, kind, modifiers, cx) {
            return;
        }
        let x = (f32::from(position.x - self.bounds.origin.x) / self.cell_width).max(0.) as u16;
        let y = (f32::from(position.y - self.bounds.origin.y) / 18.).max(0.) as u16;
        self.event(
            Event::Mouse(MouseEvent {
                kind,
                column: x,
                row: y,
                modifiers: mods(modifiers),
            }),
            cx,
        );
    }
    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        let code = match key.key.as_str() {
            "enter" => KeyCode::Enter,
            "escape" => KeyCode::Esc,
            "backspace" => KeyCode::Backspace,
            "delete" => KeyCode::Delete,
            "tab" if key.modifiers.shift => KeyCode::BackTab,
            "tab" => KeyCode::Tab,
            "insert" => KeyCode::Insert,
            "space" if key.modifiers.control || key.modifiers.platform || key.modifiers.alt => {
                KeyCode::Char(' ')
            }
            "left" => KeyCode::Left,
            "right" => KeyCode::Right,
            "up" => KeyCode::Up,
            "down" => KeyCode::Down,
            "home" => KeyCode::Home,
            "end" => KeyCode::End,
            "pageup" => KeyCode::PageUp,
            "pagedown" => KeyCode::PageDown,
            other if other.starts_with('f') && other[1..].parse::<u8>().is_ok() => {
                KeyCode::F(other[1..].parse().unwrap())
            }
            other
                if other.chars().count() == 1
                    && (key.modifiers.control || key.modifiers.platform || key.modifiers.alt || self.ui.log_focused()) =>
            {
                let Some(c) = other.chars().next() else {
                    return;
                };
                KeyCode::Char(c)
            }
            // Printable text is committed through GPUI's text-input/IME handler.
            _ => return,
        };
        self.event(Event::Key(KeyEvent::new(code, mods(key.modifiers))), cx);
        cx.stop_propagation();
    }
}
fn mods(m: Modifiers) -> KeyModifiers {
    let mut value = KeyModifiers::empty();
    if m.shift {
        value |= KeyModifiers::SHIFT
    }
    if m.control || m.platform {
        value |= KeyModifiers::CONTROL
    }
    if m.alt {
        value |= KeyModifiers::ALT
    }
    value
}
impl Focusable for DesktopStudio {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
fn byte_offset(text: &str, utf16: usize) -> usize {
    let mut count = 0;
    for (byte, c) in text.char_indices() {
        if count + c.len_utf16() > utf16 {
            return byte;
        }
        count += c.len_utf16();
    }
    text.len()
}
impl EntityInputHandler for DesktopStudio {
    fn text_for_range(
        &mut self,
        range: std::ops::Range<usize>,
        actual: &mut Option<std::ops::Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let source = self.ui.source();
        let a = byte_offset(&source, range.start);
        let b = byte_offset(&source, range.end);
        *actual = Some(source[..a].encode_utf16().count()..source[..b].encode_utf16().count());
        Some(source[a..b].into())
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let text = self.ui.source();
        let (a, b) = self.ui.host_selection();
        Some(UTF16Selection {
            range: text[..a.min(b)].encode_utf16().count()..text[..a.max(b)].encode_utf16().count(),
            reversed: a > b,
        })
    }
    fn set_selected_text_range(
        &mut self,
        range: std::ops::Range<usize>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let source = self.ui.source();
        let result = self.ui.host_select(
            byte_offset(&source, range.start),
            byte_offset(&source, range.end),
        );
        self.event_result(result, cx);
    }
    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.ui.source().encode_utf16().count())
    }
    fn marked_text_range(
        &self,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<std::ops::Range<usize>> {
        self.marked.clone()
    }
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }
    fn replace_text_in_range(
        &mut self,
        range: Option<std::ops::Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(range) = range.or(self.marked.take()) {
            self.set_selected_text_range(range, window, cx)
        }
        self.event(Event::Paste(text.into()), cx);
        window.notify_text_input_changed(&self.focus);
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<std::ops::Range<usize>>,
        text: &str,
        selected: Option<std::ops::Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let start = range
            .as_ref()
            .or(self.marked.as_ref())
            .map(|r| r.start)
            .unwrap_or_else(|| {
                self.selected_text_range(false, window, cx)
                    .unwrap()
                    .range
                    .start
            });
        self.replace_text_in_range(range, text, window, cx);
        self.marked = Some(start..start + text.encode_utf16().count());
        if let Some(selected) = selected {
            self.set_selected_text_range(start + selected.start..start + selected.end, window, cx)
        }
    }
    fn bounds_for_range(
        &mut self,
        _: std::ops::Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let (x, y) = self.ui.cursor()?;
        Some(Bounds::new(
            self.bounds.origin + point(px(f32::from(x) * self.cell_width), px(f32::from(y) * 18.)),
            size(px(self.cell_width), px(18.)),
        ))
    }
    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}
impl Render for DesktopStudio {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let images = self
            .foxy_pool
            .as_ref()
            .map(|p| p.images())
            .unwrap_or_default();
        for (id, old) in &self.foxy_images {
            if images
                .get(id)
                .is_none_or(|new| !std::sync::Arc::ptr_eq(&new.image, &old.image))
            {
                let _ = window.drop_image(old.image.clone());
            }
        }
        self.foxy_images = images;
        let entity = cx.entity();
        let paint_entity = entity.clone();
        div()
            .size_full()
            .relative()
            .track_focus(&self.focus)
            .key_context("RustelStudio")
            .overflow_hidden()
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, event: &MouseDownEvent, window, cx| {
                    window.focus(&view.focus, cx);
                    if event.click_count >= 2 {
                        if let Some(region) = view
                            .ui
                            .host_foxy_regions()
                            .into_iter()
                            .find(|r| view.ui.host_foxy_interactive() && view.foxy_hit(r,event.position))
                        {
                            view.foxy_cameras
                                .insert(region.id, crate::foxy_views::Camera::default());
                            view.foxy_drag = None;
                            cx.notify();
                            return;
                        }
                    }
                    view.mouse(
                        event.position,
                        MouseEventKind::Down(TerminalButton::Left),
                        event.modifiers,
                        cx,
                    )
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|view, event: &MouseUpEvent, _, cx| {
                    view.mouse(
                        event.position,
                        MouseEventKind::Up(TerminalButton::Left),
                        event.modifiers,
                        cx,
                    )
                }),
            )
            .on_mouse_move(cx.listener(|view, event: &MouseMoveEvent, _, cx| {
                view.mouse(
                    event.position,
                    if event.dragging() {
                        MouseEventKind::Drag(TerminalButton::Left)
                    } else {
                        MouseEventKind::Moved
                    },
                    event.modifiers,
                    cx,
                )
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|view, event: &MouseDownEvent, _, cx| {
                    view.mouse(
                        event.position,
                        MouseEventKind::Down(TerminalButton::Right),
                        event.modifiers,
                        cx,
                    );
                }),
            )
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(|view, event: &MouseUpEvent, _, cx| {
                    view.mouse(
                        event.position,
                        MouseEventKind::Up(TerminalButton::Right),
                        event.modifiers,
                        cx,
                    );
                }),
            )
            .on_scroll(cx.listener(|view, event: &ScrollEvent, _, cx| {
                let dy = event.delta.pixel_delta(px(18.)).y;
                view.mouse(
                    event.position,
                    if dy > px(0.) {
                        MouseEventKind::ScrollUp
                    } else {
                        MouseEventKind::ScrollDown
                    },
                    event.modifiers,
                    cx,
                )
            }))
            .child(
                canvas(
                    move |bounds, window, cx| {
                        entity.update(cx, |view, _cx| {
                            view.bounds = bounds;
                            view.pixel_ratio = window.scale_factor();
                            let measure = window.text_system().shape_line(
                                "M".into(),
                                px(14.),
                                &[TextRun {
                                    len: 1,
                                    font: font(if cfg!(target_os = "android") { "Droid Sans Mono" } else { "Consolas" }),
                                    color: rgb(0xabb2bf).into(),
                                    background_color: None,
                                    underline: None,
                                    strikethrough: None,
                                }],
                                None,
                            );
                            view.cell_width = f32::from(measure.width).max(1.);
                            let buffer = view.ui
                                .render(
                                    (f32::from(bounds.size.width) / view.cell_width)
                                        .clamp(20., 300.)
                                        as u16,
                                    (f32::from(bounds.size.height) / 18.).clamp(10., 120.) as u16,
                                )
                                .ok();
                            #[cfg(target_os="android")]
                            {
                                let bottom=view.ui.host_footer_top().map_or(8.,|y|(f32::from(bounds.size.height)-f32::from(y)*18.+8.).max(8.));
                                if view.keypad_bottom!=bottom{view.keypad_bottom=bottom;_cx.notify();}
                            }
                            buffer
                        })
                    },
                    move |bounds, buffer, window, cx| {
                        let touch_view=paint_entity.downgrade();
                        window.on_mouse_event(move |event:&TouchDragEvent,phase,window,cx|{
                            if phase!=DispatchPhase::Bubble{return;}
                            let _=touch_view.update(cx,|view,cx|{
                                let active=view.selection_touch==Some(event.start_position);
                                match event.phase {
                                    TouchPhase::Started if bounds.contains(&event.start_position)=>{
                                        window.prevent_default();cx.stop_propagation();
                                        view.selection_touch=Some(event.start_position);
                                        window.focus(&view.focus,cx);
                                        view.mouse(event.position,MouseEventKind::Down(TerminalButton::Left),Modifiers::default(),cx);
                                    }
                                    TouchPhase::Moved if active=>{
                                        cx.stop_propagation();
                                        view.mouse(event.position,MouseEventKind::Drag(TerminalButton::Left),Modifiers::default(),cx);
                                    }
                                    TouchPhase::Ended|TouchPhase::Cancelled if active=>{
                                        cx.stop_propagation();view.selection_touch=None;
                                        view.mouse(event.position,MouseEventKind::Up(TerminalButton::Left),Modifiers::default(),cx);
                                    }
                                    _=>{}
                                }
                            });
                        });
                        let view = paint_entity.read(cx);
                        let width = view.cell_width;
                        let focus = view.focus.clone();
                        let cursor = view.ui.cursor();
                        let foxy = view.foxy_paint_images();
                        window.handle_input(
                            &focus,
                            ElementInputHandler::new(bounds, paint_entity.clone()),
                            cx,
                        );
                        if let Some(buffer) = buffer {
                            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                                paint(&buffer, cursor, width, bounds, window, cx);
                                for (outer, image, frame) in foxy {
                                    window.with_content_mask(Some(ContentMask {bounds: outer}), |window| {
                                    window.paint_quad(fill(outer, rgb(0x08111c)));
                                    let _ = window.paint_image(
                                        outer,
                                        image,
                                        Corners::default(),
                                        frame,
                                        0,
                                        false,
                                    );
                                    });
                                }
                            });
                        }
                    },
                )
                .size_full(),
            )
            .when(self.touch_keys, |root| root.child(self.touch_keypad(cx)))
    }
}
fn color(c: Color, default: u32) -> Rgba {
    rgb(match c {
        Color::Rgb(r, g, b) => (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b),
        Color::Indexed(n) => {
            let palette = [
                0x101216, 0xe06c75, 0x98c379, 0xe5c07b, 0x61afef, 0xc678dd, 0x56b6c2, 0xabb2bf,
                0x5c6370, 0xe06c75, 0x98c379, 0xe5c07b, 0x61afef, 0xc678dd, 0x56b6c2, 0xffffff,
            ];
            if n < 16 {
                palette[n as usize]
            } else if n >= 232 {
                let g = 8 + 10 * u32::from(n - 232);
                g * 0x010101
            } else {
                let n = u32::from(n - 16);
                let cv = |v| if v == 0 { 0 } else { 55 + v * 40 };
                (cv(n / 36) << 16) | (cv(n / 6 % 6) << 8) | cv(n % 6)
            }
        }
        Color::Reset => default,
        Color::Black => 0x101216,
        Color::Red | Color::LightRed => 0xe06c75,
        Color::Green | Color::LightGreen => 0x98c379,
        Color::Yellow | Color::LightYellow => 0xe5c07b,
        Color::Blue | Color::LightBlue => 0x61afef,
        Color::Magenta | Color::LightMagenta => 0xc678dd,
        Color::Cyan | Color::LightCyan => 0x56b6c2,
        Color::DarkGray => 0x5c6370,
        _ => 0xabb2bf,
    })
}
fn paint(
    buffer: &Buffer,
    cursor: Option<(u16, u16)>,
    cw: f32,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    // Paint background runs first, then text runs. The usual score line needs
    // tens of shaped spans rather than a separate text operation per cell.
    for (y, row) in buffer
        .content
        .chunks(buffer.area.width as usize)
        .enumerate()
    {
        let background = |cell: &ratatui::buffer::Cell| {
            if cell.modifier.contains(Modifier::REVERSED) {
                color(cell.fg, 0xabb2bf)
            } else {
                color(cell.bg, 0x101216)
            }
        };
        let mut x = 0;
        while x < row.len() {
            let bg = background(&row[x]);
            let start = x;
            x += 1;
            while x < row.len() && background(&row[x]) == bg {
                x += 1;
            }
            window.paint_quad(fill(
                Bounds::new(
                    bounds.origin + point(px(start as f32 * cw), px(y as f32 * 18.)),
                    size(px((x - start) as f32 * cw), px(18.)),
                ),
                bg,
            ));
        }
    }
    for (y, row) in buffer
        .content
        .chunks(buffer.area.width as usize)
        .enumerate()
    {
        let mut x = 0;
        while x < row.len() {
            let cell = &row[x];
            let start = x;
            x += 1;
            let mut text = cell.symbol().to_owned();
            if text.is_ascii() && text.len() == 1 {
                while x < row.len()
                    && row[x].fg == cell.fg
                    && row[x].bg == cell.bg
                    && row[x].modifier == cell.modifier
                    && row[x].symbol().is_ascii()
                    && row[x].symbol().len() == 1
                {
                    text.push_str(row[x].symbol());
                    x += 1;
                }
            }
            if text.trim().is_empty() || cell.modifier.contains(Modifier::HIDDEN) {
                continue;
            }
            let mut f = font(if cfg!(target_os = "android") { "Droid Sans Mono" } else { "Consolas" });
            if cell.modifier.contains(Modifier::BOLD) {
                f.weight = FontWeight::BOLD
            }
            if cell.modifier.contains(Modifier::ITALIC) {
                f.style = FontStyle::Italic
            }
            let mut fg = if cell.modifier.contains(Modifier::REVERSED) {
                color(cell.bg, 0x101216)
            } else {
                color(cell.fg, 0xabb2bf)
            };
            if cell.modifier.contains(Modifier::DIM) {
                fg.a *= 0.65;
            }
            let text: SharedString = text.into();
            let run = TextRun {
                len: text.len(),
                font: f,
                color: fg.into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let line = window.text_system().shape_line(text, px(14.), &[run], None);
            let pos = bounds.origin + point(px(start as f32 * cw), px(y as f32 * 18. + 1.));
            let _ = line.paint(pos, px(18.), TextAlign::Left, None, window, cx);
            if cell.modifier.contains(Modifier::UNDERLINED) {
                window.paint_quad(fill(
                    Bounds::new(
                        pos + point(px(0.), px(16.)),
                        size(px((x - start) as f32 * cw), px(1.)),
                    ),
                    fg,
                ));
            }
            if cell.modifier.contains(Modifier::CROSSED_OUT) {
                window.paint_quad(fill(
                    Bounds::new(
                        pos + point(px(0.), px(8.)),
                        size(px((x - start) as f32 * cw), px(1.)),
                    ),
                    fg,
                ));
            }
        }
    }
    if let Some((x, y)) = cursor {
        window.paint_quad(fill(
            Bounds::new(
                bounds.origin + point(px(f32::from(x) * cw), px(f32::from(y) * 18.)),
                size(px(2.), px(18.)),
            ),
            rgb(0xe7eef9),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::{StudioUi, byte_offset};
    #[test]
    fn studio_log_owns_shortcuts_and_preserves_host_foxy_surfaces() {
        std::thread::Builder::new().stack_size(16 * 1024 * 1024).spawn(|| {
            use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
            let source = "$: note(\"c4\").s(\"sine\")._foxy({mode:\"3d\"})";
            let mut ui = StudioUi::new(source, None).unwrap();
            ui.play().unwrap();
                    let commands: Vec<serde_json::Value> = serde_json::from_str(&ui.commands()).unwrap();
            let e = commands.iter().find(|e| e["type"] == "evaluate").unwrap();
            ui.evaluated(e["request"].as_u64().unwrap(), e["revision"].as_u64().unwrap(), source, 1, None);
            ui.render(100,40).unwrap();
            assert!(!ui.host_foxy_regions().is_empty());
            ui.event(Event::Key(KeyEvent::new(KeyCode::F(9),KeyModifiers::NONE))).unwrap();
            ui.render(100,40).unwrap();
            assert!(ui.log_focused());
            assert!(!ui.host_foxy_regions().is_empty());
            assert!(ui.host_foxy_interactive(), "uncovered 3D area can still be selected");
            ui.event(Event::Key(KeyEvent::new(KeyCode::Char('v'),KeyModifiers::NONE))).unwrap();
            let frame=ui.render(100,40).unwrap();
            let text=frame.content.iter().map(|c|c.symbol()).collect::<String>();
            assert!(text.contains("log:"), "{text}");
            assert_eq!(ui.source(),source);
            ui.event(Event::Key(KeyEvent::new(KeyCode::F(9),KeyModifiers::NONE))).unwrap();
            ui.render(100,40).unwrap();
            assert!(!ui.host_foxy_regions().is_empty());
        }).unwrap().join().unwrap();
    }
    #[test]
    fn source_navigation_reveals_utf8_statement_without_editing_or_playing() {
        std::thread::Builder::new().stack_size(16 * 1024 * 1024).spawn(|| {
            let source = format!("{}$: note(\"c4\").s(\"sine\")", "// café\n".repeat(60));
            let mut ui = StudioUi::new(&source, None).unwrap();
            ui.render(80, 20).unwrap();
            let _ = ui.commands();
            let before = ui.host_document();
            let start = source.find("$:").unwrap();
            ui.goto_source_range(start, source.len()).unwrap();
            assert_eq!(ui.host_selection(), (start, source.len()));
            let frame = ui.render(80, 20).unwrap();
            let text = frame.content.iter().map(|c| c.symbol()).collect::<String>();
            assert!(text.contains("sine"));
            assert_eq!(ui.source(), source);
            assert_eq!(ui.host_document(), before);
            assert!(!ui.commands().contains("evaluate"));
            assert!(ui.goto_source_range(source.find('é').unwrap() + 1, source.len()).is_err());
        }).unwrap().join().unwrap();
    }
    #[test]
    fn foxes_run_on_bars_and_jump_to_the_next_highest_chord_note() {
        use rustel_studio::visuals::foxy_motion;
        let notes = [(0., 0.4, 48.), (0.8, 1.4, 60.), (0.8, 1.4, 72.)];
        let start = foxy_motion(&notes, 0.1);
        let run = foxy_motion(&notes, 0.3);
        assert!(start.running && run.running);
        assert!(run.time > start.time);
        assert_ne!(start.stride, run.stride);
        assert_eq!(run.pitch, 48.);
        assert_eq!(run.lift, 0.);
        let jump = foxy_motion(&notes, 0.6);
        assert!(!jump.running && jump.lift > 6.);
        assert!(jump.pitch > 48. && jump.pitch < 72.);
        let landed = foxy_motion(&notes, 0.8);
        assert_eq!(landed.pitch, 72.);
        assert_eq!(landed.lift, 0.);
        assert!(landed.running);
        let adjacent = [(0., 1., 60.), (1., 2., 67.)];
        assert!(foxy_motion(&adjacent, 0.9).lift > 0.);
        assert_eq!(foxy_motion(&adjacent, 1.).pitch, 67.);
        assert_eq!(foxy_motion(&adjacent, 1.).lift, 0.);
    }
    #[test]
    fn reused_dj_decks_never_overwrite_named_scene_documents() {
        std::thread::Builder::new().stack_size(16*1024*1024).spawn(|| {
            let medianoche=include_str!("../demos/Bachata seda de medianoche.strudel");
            let amatista=include_str!("../demos/Bachata marea de amatista.strudel");
            let azahar=include_str!("../demos/Bachata cartas de azahar.strudel");
            let state=serde_json::json!({"current":0,"documents":[
                {"name":"Medianoche.strudel","source":medianoche},
                {"name":"Amatista.strudel","source":amatista},
                {"name":"Azahar.strudel","source":azahar}
            ]}).to_string();
            let mut ui=StudioUi::new(medianoche,Some(&state)).unwrap();
            let identity=ui.host_document().0;
            let mut previous=medianoche;
            for (source,generation) in [(medianoche,6),(amatista,7),(azahar,7),(medianoche,8)] {
                assert!(!super::adopt_runtime_source(&mut ui,true,previous,source,generation).unwrap());
                ui.transport(true,generation,12.,128./240.);
                ui.render(100,35).unwrap();
                assert_eq!(ui.host_document().0,identity);
                assert_eq!(ui.source(),medianoche,"runtime reuse replaced Medianoche's editor");
                let documents:serde_json::Value=serde_json::from_str(&ui.state()).unwrap();
                assert_eq!(documents["documents"][0]["source"],medianoche);
                assert_eq!(documents["documents"][1]["source"],amatista);
                assert_eq!(documents["documents"][2]["source"],azahar);
                previous=source;
            }
            assert!(!ui.commands().contains("evaluate"));
            let mut live=StudioUi::new(medianoche,None).unwrap();
            assert!(super::adopt_runtime_source(&mut live,false,medianoche,amatista,9).unwrap());
            assert_eq!(live.source(),amatista,"Live still follows the running source");
        }).unwrap().join().unwrap();
    }
    #[test]
    fn remote_draft_edits_are_undoable_and_do_not_queue_playback() {
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(|| {
                let source = "$: note(\"c3\").s(\"sine\")";
                let mut ui = StudioUi::new(source, None).unwrap();
                ui.host_source(source, 1, false).unwrap();
                ui.transport(true, 1, 0., 0.5);
                let _ = ui.commands();
                let before = ui.host_document();
                ui.host_set_draft("const broken = (").unwrap();
                assert_ne!(ui.host_document().1, before.1);
                for _ in 0..3 {
                    ui.render(80, 25).unwrap();
                            let commands: Vec<serde_json::Value> =
                        serde_json::from_str(&ui.commands()).unwrap();
                    assert!(
                        !commands
                            .iter()
                            .any(|c| c["type"] == "evaluate" || c["type"] == "stop")
                    );
                }
                ui.event(crossterm::event::Event::Key(
                    crossterm::event::KeyEvent::new(
                        crossterm::event::KeyCode::Char('z'),
                        crossterm::event::KeyModifiers::CONTROL,
                    ),
                ))
                .unwrap();
                assert_eq!(ui.source(), source);
                assert_ne!(ui.host_document().1, before.1);
            })
            .unwrap()
            .join()
            .unwrap();
    }
    #[test]
    fn real_studio_renders_colors_and_queues_evaluation_for_the_host() {
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(|| {
                let source = "$: note(\"c4 e4 g4\").s(\"sine\")._pianoroll()";
                let mut studio = StudioUi::new(source, None).unwrap();
                studio.host_source(source, 7, false).unwrap();
                studio.transport(true, 7, 1., 0.5);
                let frame = studio.render(100, 35).unwrap();
                assert!(frame.content.iter().any(|c| c.symbol() == "$"));
                let colors = frame
                    .content
                    .iter()
                    .filter(|c| !c.symbol().trim().is_empty())
                    .map(|c| format!("{:?}", c.fg))
                    .collect::<std::collections::BTreeSet<_>>();
                assert!(
                    colors.len() >= 3,
                    "real syntax/menu colors must survive cell rendering"
                );
                // Clear construction-time settings requests; no engine is attached.
                let _ = studio.commands();
                let edited = source.replace("c4", "d4");
                studio.host_select(0, source.len()).unwrap();
                studio
                    .event(crossterm::event::Event::Paste(edited.clone()))
                    .unwrap();
                studio.play().unwrap();
                let mut commands = Vec::<serde_json::Value>::new();
                for _ in 0..40 {
                    studio.render(100, 35).unwrap();
                    commands.extend(
                        serde_json::from_str::<Vec<serde_json::Value>>(&studio.commands()).unwrap(),
                    );
                    if commands.iter().any(|c| c["type"] == "evaluate") {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
                assert!(
                    commands
                        .iter()
                        .any(|c| c["type"] == "evaluate" && c["source"] == edited),
                    "{commands:?}"
                );
                assert_eq!(studio.source(), edited);
            })
            .unwrap()
            .join()
            .unwrap();
    }
    #[test]
    fn native_text_offsets_handle_surrogate_pairs() {
        let text = "a🦊é";
        assert_eq!(byte_offset(text, 1), 1);
        assert_eq!(byte_offset(text, 2), 1);
        assert_eq!(byte_offset(text, 3), 5);
        assert_eq!(byte_offset(text, 4), 7);
    }
}
