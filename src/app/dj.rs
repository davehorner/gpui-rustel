//! Native DJ workspace; the audio process owns both deck buses.
use super::*;
use crate::dj::{self as planner, Entry, Plan, clock};
use gpui_kit::component::slider::Slider;
use std::sync::mpsc;
use web_time::Instant;

struct QueueRefresh {
    plan: Plan,
    source: String,
    reply: mpsc::Receiver<music_link::Response>,
    started: Instant,
    accepted: bool,
}
pub(super) struct Workspace {
    pub revision: u64,
    pub catalogue: std::sync::Arc<Vec<crate::dj_score::Track>>,
    pub queue: Vec<Entry>,
    pub fade: u32,
    pub auto: bool,
    pub x: f32,
    pub active: bool,
    pub cycle: f64,
    pub plan: Option<Plan>,
    pub source: String,
    refresh: Option<QueueRefresh>,
    install: Option<(mpsc::Receiver<music_link::Response>, Instant)>,
    mix: Option<(mpsc::Receiver<music_link::Response>, Instant)>,
    cue: Option<(mpsc::Receiver<music_link::Response>, Instant)>,
    sent: Option<[f32; 2]>,
    pub status: String,
    scene_studio: Option<Entity<crate::desktop_studio::DesktopStudio>>,
}
impl Default for Workspace {
    fn default() -> Self {
        Self {
            revision: 1,
            scene_studio: None,
            catalogue: planner::default_tracks(),
            queue: (0..8).map(|track| Entry { track, bars: 96 }).collect(),
            fade: 8,
            auto: true,
            x: 0.,
            active: false,
            cycle: 0.,
            plan: None,
            source: String::new(),
            refresh: None,
            install: None,
            mix: None,
            cue: None,
            sent: None,
            status: "Arrange the queue, then Start DJ set. One runtime, two live deck buses."
                .into(),
        }
    }
}
impl MusicApp {
    fn dj_clock(&self) -> Option<std::sync::Arc<music_link::Snapshot>> {
        self.bridge
            .shared
            .lock()
            .unwrap()
            .sessions
            .values()
            .find(|s| s.value.session.starts_with("dj-clock-"))
            .map(|s| s.value.clone())
    }
    fn dj_scenes(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        if self.dj.scene_studio.is_none() {
            let studio = crate::desktop_studio::DesktopStudio::new_scenes(&self.dj.catalogue, cx)?;
            self.dj.scene_studio = Some(cx.new(|_| studio));
        }
        self.studio = self.dj.scene_studio.clone();
        Ok(())
    }
    fn dj_select_deck(&mut self, deck: usize, cx: &mut Context<Self>) -> Result<(), String> {
        let suffix = if deck == 0 { "-A" } else { "-B" };
        let snapshot = self
            .bridge
            .shared
            .lock()
            .unwrap()
            .sessions
            .values()
            .find(|s| s.value.session.starts_with("dj-deck-") && s.value.session.ends_with(suffix))
            .map(|s| s.value.clone())
            .ok_or("Scene is still loading")?;
        let track = snapshot
            .session_file
            .strip_prefix("dj-track:")
            .and_then(|s| s.parse::<usize>().ok())
            .ok_or("Scene identity unavailable")?;
        self.dj_select_scene(track, cx)
    }
    fn dj_select_scene(&mut self, track: usize, cx: &mut Context<Self>) -> Result<(), String> {
        if track >= self.dj.catalogue.len() {
            return Err("Unknown scene".into());
        }
        self.dj_scenes(cx)?;
        let name = self.dj.catalogue[track].title.clone();
        self.studio.as_ref().unwrap().update(cx, |studio, cx| {
            studio.import_scenes(&self.dj.catalogue)?;
            studio.select_scene_named(&name, cx)
        })?;
        Ok(())
    }
    pub(super) fn dj_studio_frame(&self, cx: &App) -> Frame {
        let Some(studio) = &self.studio else { return Frame::read(&self.bridge.shared,&self.settings) };
        if !studio.read(cx).scene_mode {
            return Frame::read(&self.bridge.shared,&self.settings);
        }
        let name = studio.read(cx).scene_name();
        let track = self.dj.catalogue.iter().position(|t| t.title == name);
        let state = self.bridge.shared.lock().unwrap();
        let session = track
            .and_then(|track| {
                state
                    .sessions
                    .values()
                    .find(|s| s.value.session_file == format!("dj-track:{track}"))
                    .map(|s| s.value.session.clone())
            })
            .or_else(|| {
                state
                    .sessions
                    .keys()
                    .find(|s| s.starts_with("dj-clock-"))
                    .cloned()
            });
        drop(state);
        let mut frame=Frame::read_session(&self.bridge.shared,&self.settings,session.as_deref());
        // Scene selection controls the document and local note clock, not the
        // set's transport. A retired/cued deck must not report global Stop.
        if let Some(received)=&mut frame.snapshot && received.value.session.starts_with("dj-") {
            let snapshot=std::sync::Arc::make_mut(&mut received.value);
            let frozen=if self.dj.active {None}else{
                self.dj.plan.as_ref().and_then(|plan|plan.queue.iter().enumerate().find(|(_,entry)|Some(entry.track)==track).map(|(i,entry)|(self.dj.cycle-plan.starts[i]).clamp(0.,entry.bars as f64)))
            };
            snapshot.transport=Some(music_link::TransportState{paused:!self.dj.active,view_cycle:frozen});
        }
        frame
    }
    fn dj_follow_stage(&mut self,cx:&mut Context<Self>) {
        let Some(plan)=&self.dj.plan else{return};
        let preferred=plan.visible_index(self.dj.cycle,self.dj.x);
        let current=plan.current(self.dj.cycle);
        let state=self.bridge.shared.lock().unwrap();
        let target=[preferred,current].into_iter().find_map(|i| {
            let suffix=if i%2==0{"-A"}else{"-B"};
            state.sessions.values().find(|s|s.at.elapsed()<Duration::from_secs(3) && s.value.session.starts_with("dj-deck-") && s.value.session.ends_with(suffix) && s.value.session_file==format!("dj-track:{}",plan.queue[i].track)).map(|s|s.value.clone())
        });
        drop(state);
        if let Some(snapshot)=target {
            let mut visual=self.settings.lock().unwrap();
            if visual.session!=snapshot.session {
                visual.session=snapshot.session.clone();visual.lane.clear();visual.expanded.clear();self.focused.clear();
            }
            if visual.sync_score(&snapshot){self.focused.clear();}
        }
        let _=cx;
    }
    pub(super) fn dj_execute_scene(
        &mut self,
        launch: &crate::desktop_studio::SceneLaunch,
        cx: &mut Context<Self>,
    ) -> Result<(mpsc::Receiver<music_link::Response>, usize), String> {
        if self.dj.refresh.is_some() || self.dj.install.is_some() {
            return Err("Wait for the pending set update".into());
        }
        let track = crate::dj_score::Track::parse(&launch.name, &launch.source)?;
        let id = self
            .dj
            .catalogue
            .iter()
            .position(|t| t.title == launch.name)
            .unwrap_or(self.dj.catalogue.len());
        if id >= 32 {
            return Err("A Studio set supports 32 scenes".into());
        }
        let on_air = self
            .bridge
            .shared
            .lock()
            .unwrap()
            .sessions
            .values()
            .find(|s| s.value.session_file == format!("dj-track:{id}") && s.value.cycle >= 0.)
            .map(|s| s.value.clone());
        let is_on_air=self.dj.active && self.dj.plan.as_ref().is_some_and(|plan|plan.queue.iter().enumerate().any(|(i,e)|e.track==id && self.dj.cycle>=plan.starts[i] && self.dj.cycle<plan.starts[i]+e.bars as f64));
        if let Some(snapshot) = on_air.filter(|_|is_on_air) {
            let mut c = command();
            c.source_update = Some(launch.source.clone());
            return self
                .bridge
                .send_with_reply(&snapshot, c)
                .map(|rx| (rx, id))
                .ok_or("Scene edit was not queued".into());
        }
        let validator = self
            .bridge
            .shared
            .lock()
            .unwrap()
            .studio_validator
            .clone()
            .ok_or("Scene validation unavailable")?;
        let name = launch.name.clone();
        let checked = launch.source.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        cx.spawn(async move |app, cx| {
            let report = cx
                .background_executor()
                .spawn(async move { validator.validate(&checked) })
                .await;
            let result = app
                .update(cx, |app, cx| {
                    let report = report?;
                    if report["valid"].as_bool() != Some(true) {
                        return Err(report["message"]
                            .as_str()
                            .unwrap_or("Scene validation failed")
                            .to_owned());
                    }
                    app.dj_launch_validated(id, track, name, cx)
                })
                .map_err(|e| e.to_string())
                .and_then(|r| r);
            let response = match result {
                Ok(reply) => {
                    cx.background_executor()
                        .spawn(async move {
                            reply.recv_timeout(Duration::from_secs(8)).unwrap_or(
                                music_link::Response {
                                    request: "scene-launch".into(),
                                    accepted: false,
                                    message: "Scene launch acknowledgement unavailable".into(),
                                },
                            )
                        })
                        .await
                }
                Err(e) => music_link::Response {
                    request: "scene-launch".into(),
                    accepted: false,
                    message: e,
                },
            };
            let _ = tx.send(response);
        })
        .detach();
        Ok((rx, id))
    }
    fn dj_launch_validated(
        &mut self,
        id: usize,
        mut track: crate::dj_score::Track,
        name: String,
        cx: &mut Context<Self>,
    ) -> Result<mpsc::Receiver<music_link::Response>, String> {
        if !self.dj.active || self.dj.refresh.is_some() {
            return Err("Set changed while preparing the scene; launch again".into());
        }
        let plan = self.dj.plan.as_ref().ok_or("No scene schedule")?;
        let current=plan.current(self.dj.cycle);
        // Keep both sounding songs intact. A launch during their overlap is
        // scheduled after the incoming song instead of interrupting the fade.
        let transitioning=current+1<plan.queue.len() && self.dj.cycle>=plan.starts[current+1];
        let i=if transitioning{current+1}else{current};        track.bars = track.bars.max(plan.fade * 2);
        let previous = self.dj.catalogue.clone();
        if id == self.dj.catalogue.len() {
            std::sync::Arc::make_mut(&mut self.dj.catalogue).push(track.clone());
        } else {
            std::sync::Arc::make_mut(&mut self.dj.catalogue)[id] = track.clone();
        }
        let mut queue = plan.queue[..=i].to_vec();
        queue[i].bars =
            ((self.dj.cycle - plan.starts[i]).ceil() as u32 + plan.fade).max(plan.fade * 2);
        queue.push(Entry {
            track: id,
            bars: track.bars,
        });
        queue.extend(
            plan.queue[i + 1..]
                .iter()
                .filter(|e| e.track != id)
                .cloned(),
        );
        queue.truncate(32);
        let next = match Plan::with_tracks(queue, self.dj.fade, self.dj.catalogue.clone()) {
            Ok(p) => p,
            Err(e) => {
                self.dj.catalogue = previous;
                return Err(e);
            }
        };
        let snapshot = self.dj_clock().ok_or("No DJ clock")?;
        let mut c = command();
        let mut data = next.deck_plan();
        data["launch_track"] = serde_json::json!(id);
        c.deck_plan = Some(data);
        let rx = self
            .bridge
            .send_with_reply(&snapshot, c)
            .ok_or("Scene launch was not queued")?;
        self.dj.queue = next.queue.clone();
        self.dj.plan = Some(next);
        self.dj.revision += 1;
        self.dj.auto = true;
        self.dj.sent = None;
        self.dj.status = format!(
            "Scheduled {} · {}-bar crossfade",
            name, self.dj.fade
        );
        cx.notify();
        Ok(rx)
    }
    pub(super) fn dj_open_deck(
        &mut self,
        deck: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.dj_select_deck(deck, cx) {
            Ok(()) => {
                self.dj_open = false;
                self.open_studio(window, cx);
            }
            Err(e) => self.dj.status = e,
        };
    }
    fn dj_state(&self) -> serde_json::Value {
        let plan = self.dj.plan.clone().or_else(|| {
            Plan::with_tracks(
                self.dj.queue.clone(),
                self.dj.fade,
                self.dj.catalogue.clone(),
            )
            .ok()
        });
        let current = plan.as_ref().map_or(0, |p| p.current(self.dj.cycle));
        let gains = plan
            .as_ref()
            .map_or([1., 0.], |p| p.gains(self.dj.cycle, self.dj.x));
        let sessions=self.bridge.shared.lock().unwrap().sessions.values().filter(|s|s.value.session.starts_with("dj-deck-")).map(|s|serde_json::json!({"deck":if s.value.session.ends_with("-A"){"A"}else{"B"},"session":s.value.session,"generation":s.value.generation,"title":s.value.demo,"source":s.value.source,"cycle":s.value.cycle})).collect::<Vec<_>>();
        let selected=self.settings.lock().unwrap().session.clone();
        let stage=self.bridge.shared.lock().unwrap().sessions.get(&selected).map(|s|serde_json::json!({"session":s.value.session,"generation":s.value.generation,"title":s.value.demo}));
        let stage_view=self.bridge.shared.lock().unwrap().dj_stage.as_ref().map(|stage|{let stage=stage.lock().unwrap();serde_json::json!({"cycle":stage.cycle(),"lanes":stage.history.lock().unwrap().lanes.len(),"songs":stage.groups.iter().map(|(index,g)|serde_json::json!({"index":index,"title":g.title,"gain":g.gain,"active":g.active})).collect::<Vec<_>>()})});
        serde_json::json!({"stage_view":stage_view,"stage":stage,"output_peak":self.dj_clock().and_then(|s|s.output_peak),"transport":self.dj_clock().map(|s|serde_json::json!({"session":s.session,"generation":s.generation})),"decks":sessions,"revision":self.dj.revision,"active":self.dj.active,"loading":self.dj.install.is_some(),"updating":self.dj.refresh.is_some(),"protected_count":if self.dj.active{plan.as_ref().map_or(0,|p|p.protected_len(self.dj.cycle))}else{0},"auto":self.dj.auto,"crossfader":self.dj.x,"gains":gains,"cycle":self.dj.cycle,"current":current,"next":(current+1<self.dj.queue.len()).then_some(current+1),"total_bars":plan.as_ref().map(|p|p.total),"overlap_bars":self.dj.fade,"queue":self.dj.queue.iter().map(|e|serde_json::json!({"track":e.track,"title":self.dj.catalogue[e.track].title,"bars":e.bars})).collect::<Vec<_>>(),"catalogue":self.dj.catalogue.iter().enumerate().map(|(i,t)|serde_json::json!({"track":i,"title":t.title,"suggested_bars":t.bars,"length_source":t.length_source,"source_bytes":t.source.len()})).collect::<Vec<_>>(),"status":self.dj.status})
    }
    pub(super) fn dj_request(&mut self, r: crate::studio_mcp::Request, cx: &mut Context<Self>) {
        if !r.reply.active() {
            return;
        }
        let result = (|| -> Result<serde_json::Value, String> {
            if r.name == "dj_state" {
                return Ok(self.dj_state());
            }
            if r.name == "dj_select_scene" {
                let track = usize::try_from(r.args["track"].as_u64().ok_or("Missing scene track")?)
                    .map_err(|_| "Invalid scene")?;
                self.dj_select_scene(track, cx)?;
                return Ok(self.dj_state());
            }
            if r.name == "dj_select_deck" {
                let deck = match r.args["deck"].as_str() {
                    Some("A") => 0,
                    Some("B") => 1,
                    _ => return Err("Deck must be A or B".into()),
                };
                self.dj_select_deck(deck, cx)?;
                return Ok(self.dj_state());
            }
            if r.name == "dj_validate_score" {
                let track = crate::dj_score::Track::parse(
                    r.args["title"].as_str().ok_or("Missing title")?,
                    r.args["source"].as_str().ok_or("Missing source")?,
                )?;
                return Ok(
                    serde_json::json!({"source":track.source,"detected_bars":track.bars,"length_source":track.length_source}),
                );
            }
            if r.name == "dj_import_score" {
                if r.args["expected_revision"].as_u64() != Some(self.dj.revision) {
                    return Err("Stale DJ queue revision".into());
                }
                let mut track = crate::dj_score::Track::parse(
                    r.args["title"].as_str().ok_or("Missing title")?,
                    r.args["source"].as_str().ok_or("Missing source")?,
                )?;
                if let Some(value) = r.args.get("bars") {
                    track.bars = u32::try_from(value.as_u64().ok_or("Invalid bars")?)
                        .map_err(|_| "Invalid bars")?;
                    track.length_source = "manual import length".into();
                }
                let id = self.dj.catalogue.len();
                self.dj_import_tracks(vec![track], cx)?;
                let mut state = self.dj_state();
                state["imported_track"] = serde_json::json!(id);
                return Ok(state);
            }
            if r.name == "dj_queue" {
                if r.args["expected_revision"].as_u64() != Some(self.dj.revision) {
                    return Err("Stale DJ queue revision".into());
                }
                let list = r.args["queue"].as_array().ok_or("Queue must be an array")?;
                let mut queue = Vec::new();
                for entry in list {
                    if entry.as_object().is_none_or(|o| {
                        o.len() != 2 || !o.contains_key("track") || !o.contains_key("bars")
                    }) {
                        return Err("Queue entries require only track and bars".into());
                    }
                    queue.push(Entry {
                        track: usize::try_from(entry["track"].as_u64().ok_or("Invalid track")?)
                            .map_err(|_| "Invalid track")?,
                        bars: u32::try_from(entry["bars"].as_u64().ok_or("Invalid bars")?)
                            .map_err(|_| "Invalid bars")?,
                    });
                }
                let fade = u32::try_from(r.args["overlap_bars"].as_u64().ok_or("Invalid overlap")?)
                    .map_err(|_| "Invalid overlap")?;
                self.dj_update_queue(queue, fade, cx)?;
                return Ok(self.dj_state());
            }
            let s = self
                .bridge
                .shared
                .lock()
                .unwrap()
                .sessions
                .get(r.args["session"].as_str().unwrap_or(""))
                .map(|s| s.value.clone())
                .ok_or("No audio session")?;
            if r.args["session"].as_str() != Some(&s.session)
                || r.args["generation"].as_u64() != Some(s.generation)
            {
                return Err("Stale audio session or generation".into());
            }
            match r.name.as_str() {
                "dj_start" => {
                    self.dj_start(cx);
                    self.dj_open = true;
                    self.studio_open = false;
                }
                "dj_stop" => self.dj_stop(cx),
                "dj_crossfader" => {
                    let x = r.args["position"]
                        .as_f64()
                        .filter(|x| x.is_finite() && (0.0..=1.0).contains(x))
                        .ok_or("Crossfader must be 0–1")?;
                    if !self.dj.active {
                        return Err("Start DJ playback first".into());
                    }
                    self.dj_cue_next(cx);
                    self.dj.x = x as f32;
                    self.dj.auto = false;
                }
                "dj_mix_next" => {
                    if !self.dj.active {
                        return Err("Start DJ playback first".into());
                    }
                    self.dj.auto = true;
                    self.dj_cue_next(cx);
                }
                _ => return Err("Unknown DJ action".into()),
            }
            Ok(self.dj_state())
        })();
        r.reply.send(result);
        cx.notify();
    }
    fn dj_update_queue(
        &mut self,
        queue: Vec<Entry>,
        fade: u32,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.dj.install.is_some() || self.dj.refresh.is_some() || self.dj.cue.is_some() {
            return Err("Wait for the pending DJ operation before editing the queue".into());
        }
        if queue == self.dj.queue && fade == self.dj.fade {
            return Ok(());
        }
        if self.dj.active {
            let plan = self
                .dj
                .plan
                .as_ref()
                .ok_or("No active DJ plan")?
                .revised_with_tracks(queue, fade, self.dj.cycle, self.dj.catalogue.clone())?;
            let source = crate::dj_runtime::CLOCK_SOURCE.to_owned();
            let snapshot = self.dj_clock().ok_or("No DJ transport")?;
            let mut c = command();
            c.deck_plan = Some(plan.deck_plan());
            let reply = self
                .bridge
                .send_with_reply(&snapshot, c)
                .ok_or("Live queue update was not queued")?;
            self.dj.refresh = Some(QueueRefresh {
                plan,
                source,
                reply,
                started: Instant::now(),
                accepted: false,
            });
            self.dj.status = "Updating upcoming songs · playback continues…".into();
        } else {
            if !queue.is_empty() {
                Plan::with_tracks(queue.clone(), fade, self.dj.catalogue.clone())?;
            } else if !(1..=32).contains(&fade) {
                return Err("Invalid overlap".into());
            }
            self.dj.queue = queue;
            self.dj.fade = fade;
            self.dj.plan = None;
            self.dj.cycle = 0.;
        }
        self.dj.revision += 1;
        cx.notify();
        Ok(())
    }
    fn dj_import_tracks(
        &mut self,
        tracks: Vec<crate::dj_score::Track>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if tracks.is_empty() {
            return Ok(());
        }
        if self.dj.catalogue.len() + tracks.len() > 32 {
            return Err("A Studio set is limited to 32 scenes".into());
        }
        let previous = self.dj.catalogue.clone();
        let mut queue = self.dj.queue.clone();
        for track in tracks {
            let id = self.dj.catalogue.len();
            queue.push(Entry {
                track: id,
                bars: track.bars,
            });
            std::sync::Arc::make_mut(&mut self.dj.catalogue).push(track);
        }
        if let Err(e) = self.dj_update_queue(queue, self.dj.fade, cx) {
            self.dj.catalogue = previous;
            return Err(e);
        }
        Ok(())
    }
    fn dj_open_scores(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Add Strudel scores to DJ queue".into()),
        });
        cx.spawn(async move |app, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let result = cx
                .background_executor()
                .spawn(async move {
                    use std::io::Read;
                    if paths.len() > 32 {
                        return Err("Choose at most 32 scores".to_owned());
                    }
                    let mut tracks = Vec::new();
                    for path in paths {
                        let mut source = String::new();
                        std::fs::File::open(&path)
                            .map_err(|e| e.to_string())?
                            .take(256 * 1024 + 1)
                            .read_to_string(&mut source)
                            .map_err(|e| e.to_string())?;
                        tracks.push(crate::dj_score::Track::parse(
                            &path.file_stem().unwrap_or_default().to_string_lossy(),
                            &source,
                        )?);
                    }
                    Ok(tracks)
                })
                .await;
            let _ = app.update(cx, |app, cx| {
                let result = result.and_then(|tracks| app.dj_import_tracks(tracks, cx));
                if let Err(e) = result {
                    app.dj.status = e;
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn dj_add_draft(&mut self, cx: &mut Context<Self>) {
        let source = self
            .studio
            .as_ref()
            .map(|s| s.read(cx).draft_source())
            .or_else(|| self.snapshot().map(|s| s.source.clone()));
        let result = source
            .ok_or("No Studio draft or running score".into())
            .and_then(|source| crate::dj_score::Track::parse("Studio draft", &source))
            .and_then(|track| self.dj_import_tracks(vec![track], cx));
        if let Err(e) = result {
            self.dj.status = e;
        }
        cx.notify();
    }
    fn dj_edit(&mut self, edit: impl FnOnce(&mut Vec<Entry>), cx: &mut Context<Self>) {
        let mut queue = self.dj.queue.clone();
        edit(&mut queue);
        if let Err(error) = self.dj_update_queue(queue, self.dj.fade, cx) {
            self.dj.status = error;
            cx.notify();
        }
    }
    pub(super) fn dj_button(&self, cx: &mut Context<Self>) -> AnyElement {
        Button::new("open-dj")
            .label("DJ")
            .on_click(cx.listener(|app, _, _, cx| {
                app.dj_open = true;
                app.studio_open = false;
                cx.notify();
            }))
            .into_any_element()
    }
    fn dj_start(&mut self, cx: &mut Context<Self>) {
        if self.dj.active || self.dj.install.is_some() || self.dj.refresh.is_some() {
            return;
        }
        if !self.bridge.is_hosted() {
            self.dj.status = "DJ mode requires the owned desktop audio runtime.".into();
            return;
        }
        let Some(s) = self.snapshot() else {
            self.dj.status = "Connect an audio runtime first.".into();
            return;
        };
        let plan = match Plan::with_tracks(
            self.dj.queue.clone(),
            self.dj.fade,
            self.dj.catalogue.clone(),
        ) {
            Ok(p) => p,
            Err(e) => {
                self.dj.status = e;
                return;
            }
        };
        let source = crate::dj_runtime::CLOCK_SOURCE.to_owned();
        let mut c = command();
        c.deck_plan = Some(plan.deck_plan());
        if let Some(reply) = self.bridge.send_with_reply(&s, c) {
            self.bridge.shared.lock().unwrap().dj_stage=Some(std::sync::Arc::new(std::sync::Mutex::new(crate::dj_stage::Stage::default())));
            self.dj.plan = Some(plan);
            self.dj.source = source;
            self.dj.cycle = 0.;
            self.dj.x = 0.;
            self.dj.auto = true;
            self.dj.sent = None;
            self.dj.install = Some((reply, Instant::now()));
            self.dj.status = "Loading independent A/B sessions into the shared output…".into();
        } else {
            self.dj.status = "DJ set was refused; see runtime messages.".into();
        }
        cx.notify();
    }
    pub(super) fn dj_cue_next(&mut self, cx: &mut Context<Self>) {
        if !self.dj.active || self.dj.cue.is_some() || self.dj.refresh.is_some() {
            return;
        }
        let Some(plan) = &self.dj.plan else {
            return;
        };
        let i = plan.current(self.dj.cycle);
        if i + 1 >= plan.queue.len() || self.dj.cycle >= plan.starts[i + 1] {
            return;
        }
        let target = plan.starts[i + 1];
        let Some(s) = self.dj_clock() else {
            return;
        };
        let mut c = command();
        c.dj_seek = Some(target);
        if let Some(reply) = self.bridge.send_with_reply(&s, c) {
            self.dj.cue = Some((reply, Instant::now()));
            self.dj.mix = None;
            self.dj.sent = None;
            self.dj.status = "Cueing the next intro and current outro…".into();
        }
        cx.notify();
    }
    fn dj_stop(&mut self, cx: &mut Context<Self>) {
        if self.dj.install.is_some() {
            return;
        }
        self.dj.active = false;
        if let Some(stage)=&self.bridge.shared.lock().unwrap().dj_stage{stage.lock().unwrap().stop();}
        self.dj.mix = None;
        self.dj.cue = None;
        if let Some(s) = self.dj_clock() {
            let mut c = command();
            c.transport = Some(TransportCommand::Stop);
            self.bridge.send(&s, c);
            let mut c = command();
            c.dj_mix = Some([1., 1.]);
            self.bridge.send(&s, c);
        }
        self.dj.status = "DJ stopped. Edit the queue or Start to play from the beginning.".into();
        cx.notify();
    }
    pub(super) fn service_dj(&mut self, cx: &mut Context<Self>) {
        let clock = self
            .bridge
            .shared
            .lock()
            .unwrap()
            .sessions
            .values()
            .find(|s| s.value.session.starts_with("dj-clock-"))
            .cloned();
        let Some(received) = clock else {
            if self
                .dj
                .install
                .as_ref()
                .is_some_and(|(_, at)| at.elapsed() > Duration::from_secs(12))
            {
                self.dj.install = None;
                self.dj.active = false;
                self.dj.status = format!(
                    "DJ load failed: {}",
                    self.bridge.shared.lock().unwrap().status
                );
            }
            return;
        };
        let s = &received.value;
        if let Some((reply, at)) = self.dj.install.take() {
            match reply.try_recv() {
                Ok(r) => {
                    self.dj.active = r.accepted && s.source == self.dj.source;
                    if self.dj.active {
                        if let Err(e) = self.dj_scenes(cx) {
                            self.dj.status = e;
                        } else {
                            self.dj_open = false;
                            self.studio_open = true;
                        }
                        if let Some(id) = self
                            .bridge
                            .shared
                            .lock()
                            .unwrap()
                            .sessions
                            .keys()
                            .find(|s| s.starts_with("dj-deck-") && s.ends_with("-A"))
                            .cloned()
                        {
                            self.settings.lock().unwrap().session = id;
                        }
                    }
                    self.dj.status = if self.dj.active {
                        "Playing · Auto crossfade".into()
                    } else {
                        format!("DJ load failed: {}", r.message)
                    };
                }
                Err(mpsc::TryRecvError::Empty) if at.elapsed() < Duration::from_secs(12) => {
                    self.dj.install = Some((reply, at))
                }
                _ => {
                    self.dj.status =
                        "DJ load outcome unknown; inspect the running score before restarting."
                            .into()
                }
            }
        }
        if let Some(mut refresh) = self.dj.refresh.take() {
            let outcome = if refresh.accepted {
                Some(Ok(()))
            } else {
                match refresh.reply.try_recv(){
                Ok(r)=>Some(if r.accepted{Ok(())}else{Err(r.message)}),
                Err(mpsc::TryRecvError::Empty)=>None,
                Err(_)=>Some(Err("Live queue acknowledgement unavailable; inspect the running score before retrying".into())),
            }
            };
            match outcome {
                Some(Ok(())) if s.source == refresh.source => {
                    self.dj.queue = refresh.plan.queue.clone();
                    self.dj.plan = Some(refresh.plan);
                    self.dj.source = refresh.source;
                    self.dj.sent = None;
                    self.dj.mix = None;
                    self.dj.status = "Upcoming queue updated · playback clock preserved".into();
                }
                Some(Err(error)) => {
                    self.dj.status = format!("Queue update refused; previous queue kept: {error}")
                }
                result if refresh.started.elapsed() < Duration::from_secs(16) => {
                    refresh.accepted = matches!(result, Some(Ok(())));
                    self.dj.refresh = Some(refresh);
                }
                _ => {
                    self.dj.auto = false;
                    self.dj.status="Live queue outcome unknown; Auto paused. Inspect the running score before retrying.".into();
                }
            }
        }
        if let Some((reply, at)) = self.dj.mix.take() {
            match reply.try_recv() {
                Ok(r) if r.accepted => {}
                Ok(r) if self.dj.refresh.is_some() && r.message.contains("stale") => {
                    self.dj.sent = None;
                }
                Ok(r) => {
                    self.dj.auto = false;
                    self.dj.status = format!("Deck mix refused: {}", r.message);
                }
                Err(mpsc::TryRecvError::Empty) if at.elapsed() < Duration::from_secs(5) => {
                    self.dj.mix = Some((reply, at))
                }
                _ => {
                    self.dj.auto = false;
                    self.dj.status = "Deck mix acknowledgement unavailable; Auto paused.".into();
                }
            }
        }
        if let Some((reply, at)) = self.dj.cue.take() {
            match reply.try_recv() {
                Ok(r) if r.accepted => {
                    self.dj.sent = None;
                    self.dj.status = "Transition cued in the existing runtime".into();
                }
                Ok(r) => {
                    self.dj.status = format!("Cue refused: {}", r.message);
                    self.dj.auto = false;
                }
                Err(mpsc::TryRecvError::Empty) if at.elapsed() < Duration::from_secs(6) => {
                    self.dj.cue = Some((reply, at));
                    return;
                }
                _ => {
                    self.dj.status =
                        "Cue acknowledgement unavailable; inspect playback before retrying.".into();
                    self.dj.auto = false;
                }
            }
        }
        if !self.dj.active {
            return;
        }
        if received.at.elapsed() > Duration::from_secs(2) {
            self.dj.status = "Audio runtime is stale; waiting for its clock.".into();
            return;
        }
        if self
            .dj
            .refresh
            .as_ref()
            .is_some_and(|r| s.source.is_empty() || s.source == r.source)
        {
            return;
        }
        if s.source != self.dj.source {
            self.dj.active = false;
            self.dj.status = "Running score changed; DJ control released.".into();
            let mut c = command();
            c.dj_mix = Some([1., 1.]);
            self.bridge.send(s, c);
            return;
        }
        if s.transport.as_ref().is_some_and(|t| t.paused) {
            if let Some(stage)=&self.bridge.shared.lock().unwrap().dj_stage{stage.lock().unwrap().stop();}
            self.dj.active = false;
            self.dj.mix = None;
            self.dj.cue = None;
            self.dj.status =
                "DJ playback stopped by the runtime. Edit the queue or Start again.".into();
            let mut c = command();
            c.dj_mix = Some([1., 1.]);
            self.bridge.send(s, c);
            return;
        }
        let plan = self.dj.plan.as_ref().unwrap();
        self.dj.cycle = s.display_cycle(received.at.elapsed().as_secs_f64());
        if self.dj.cycle >= plan.total {
            self.dj_stop(cx);
            self.dj.status = "Queue complete · playback stopped.".into();
            return;
        }
        if self.dj.auto {
            self.dj.x = plan.position(self.dj.cycle);
        }
        self.dj_follow_stage(cx);
        let plan=self.dj.plan.as_ref().unwrap();
        let state=self.bridge.shared.lock().unwrap();
        let layers=plan.queue.iter().enumerate().filter(|(i,e)|self.dj.cycle>=plan.starts[*i] && self.dj.cycle<plan.starts[*i]+e.bars as f64).filter_map(|(i,e)|{
            let suffix=if i%2==0{"-A"}else{"-B"};
            let snapshot=state.sessions.values().find(|s|s.value.session.starts_with("dj-deck-") && s.value.session.ends_with(suffix) && s.value.session_file==format!("dj-track:{}",e.track))?.value.clone();
            Some(crate::dj_stage::Layer{index:i,title:self.dj.catalogue[e.track].title.clone(),start:plan.starts[i],end:plan.starts[i]+e.bars as f64,gain:plan.gains(self.dj.cycle,self.dj.x)[i%2],snapshot})
        }).collect();
        if let Some(stage)=&state.dj_stage{stage.lock().unwrap().update(self.dj.cycle,planner::BPM/240.,layers);}
        drop(state);
        let gains = plan
            .gains(self.dj.cycle, self.dj.x)
            .map(|g| (g * 1000.).round() / 1000.);
        if self.dj.sent != Some(gains) && self.dj.mix.is_none() {
            let mut c = command();
            c.dj_mix = Some(gains);
            if let Some(reply) = self.bridge.send_with_reply(s, c) {
                self.dj.sent = Some(gains);
                self.dj.mix = Some((reply, Instant::now()));
            }
        }
    }
    pub(super) fn dj_scene_status(&self) -> String {
        let Some(p) = &self.dj.plan else {
            return "Select a scene to edit · launch explicitly to crossfade".into();
        };
        let i = p.current(self.dj.cycle);
        let title = &self.dj.catalogue[p.queue[i].track].title;
        if i + 1 < p.queue.len() {
            let next = &self.dj.catalogue[p.queue[i + 1].track].title;
            let left = p.starts[i + 1] - self.dj.cycle;
            if left > 0. {
                format!(
                    "Now: {title} · Next: {next} in {} · selecting a scene only edits",
                    clock(p.seconds(left))
                )
            } else {
                format!("Crossfading: {title} → {next}")
            }
        } else {
            format!(
                "Now: {title} · final scene · {} remaining",
                clock(p.seconds(p.total - self.dj.cycle))
            )
        }
    }
    pub(super) fn render_dj(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.viewport.update(cx, |v, cx| v.set_visible(false, cx));
        self.dj_slider.update(cx, |slider, cx| {
            slider.set_value(self.dj.x * 100., window, cx)
        });
        let plan = self.dj.plan.clone().or_else(|| {
            Plan::with_tracks(
                self.dj.queue.clone(),
                self.dj.fade,
                self.dj.catalogue.clone(),
            )
            .ok()
        });
        let locked = self.dj.active || self.dj.install.is_some();
        let editing_busy =
            self.dj.install.is_some() || self.dj.refresh.is_some() || self.dj.cue.is_some();
        let protected = if self.dj.active {
            plan.as_ref().map_or(0, |p| p.protected_len(self.dj.cycle))
        } else {
            0
        };
        let cycle = self.dj.cycle;
        let current = plan.as_ref().map_or(0, |p| p.current(cycle));
        let gains = plan
            .as_ref()
            .map_or([1., 0.], |p| p.gains(cycle, self.dj.x));
        let mut decks = div().flex().gap_4().w_full();
        for deck in 0..2 {
            let index = if current % 2 == deck {
                Some(current)
            } else if current + 1 < self.dj.queue.len() {
                Some(current + 1)
            } else {
                None
            };
            let (name, elapsed, length, state) = if let (Some(i), Some(p)) = (index, plan.as_ref())
            {
                let start = p.starts[i];
                let elapsed = (cycle - start).clamp(0., p.queue[i].bars as f64);
                (
                    p.tracks[p.queue[i].track].title.clone(),
                    p.seconds(elapsed),
                    p.seconds(p.queue[i].bars as f64),
                    if !self.dj.active {
                        "Ready"
                    } else if cycle < start {
                        "Cued · starts at transition"
                    } else if i == current {
                        "Playing"
                    } else {
                        "Mixing in"
                    },
                )
            } else {
                ("End of queue".into(), 0., 0., "Empty")
            };
            let tint = if deck == 0 { 0x38bdf8 } else { 0xf59e0b };
            decks = decks.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .p_4()
                    .rounded_lg()
                    .bg(rgb(0x162434))
                    .border_1()
                    .border_color(rgb(tint))
                    .child(div().text_xl().child(format!(
                        "DECK {} · {state}",
                        if deck == 0 { "A" } else { "B" }
                    )))
                    .child(div().mt_2().text_lg().child(name))
                    .child(
                        Button::new(("dj-edit-deck", deck))
                            .label("Edit score in Studio")
                            .disabled(!self.dj.active)
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.dj_open_deck(deck, window, cx)
                            })),
                    )
                    .child(div().mt_2().child(format!(
                        "{} / {} · remaining {}",
                        clock(elapsed),
                        clock(length),
                        clock(length - elapsed)
                    )))
                    .child(
                        div().mt_2().h(px(8.)).w_full().bg(rgb(0x08111c)).child(
                            div()
                                .h_full()
                                .w(relative(if length > 0. {
                                    (elapsed / length) as f32
                                } else {
                                    0.
                                }))
                                .bg(rgb(tint)),
                        ),
                    )
                    .child(
                        div()
                            .mt_2()
                            .child(format!("Output gain {:.0}%", gains[deck] * 100.)),
                    ),
            );
        }
        let countdown = if let Some(p) = &plan {
            let end = p.starts[current] + p.queue[current].bars as f64;
            if current + 1 < p.queue.len() {
                let start = end - p.fade as f64;
                if cycle < start {
                    format!(
                        "Transition in {} · next: {}",
                        clock(p.seconds(start - cycle)),
                        p.tracks[p.queue[current + 1].track].title.clone()
                    )
                } else {
                    format!("Crossfading · handoff in {}", clock(p.seconds(end - cycle)))
                }
            } else {
                format!(
                    "Final song · queue ends in {}",
                    clock(p.seconds(p.total - cycle))
                )
            }
        } else {
            "Add a song to the queue".into()
        };
        let mut queue = div().id("dj-queue").flex_1().min_h_0().overflow_y_scroll();
        for (i, e) in self.dj.queue.iter().enumerate() {
            let label = format!(
                "{} · {} · {} bars / {}",
                i + 1,
                self.dj.catalogue[e.track].title,
                e.bars,
                clock(e.bars as f64 * 240. / planner::BPM)
            );
            let label = if self.dj.active {
                format!(
                    "{label} · {}",
                    if i < current {
                        "played"
                    } else if i == current {
                        "on air"
                    } else if i < protected {
                        "committed"
                    } else {
                        "upcoming"
                    }
                )
            } else {
                label
            };
            queue = queue.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .py_1()
                    .px_2()
                    .bg(rgb(if i == current && self.dj.active {
                        0x18384b
                    } else {
                        0x101b28
                    }))
                    .child(
                        div().flex_1().min_w_0().child(label).child(
                            div()
                                .text_xs()
                                .text_color(rgb(0x9eafc2))
                                .child(self.dj.catalogue[e.track].length_source.clone()),
                        ),
                    )
                    .child(
                        Button::new(("dj-up", i))
                            .label("↑")
                            .disabled(editing_busy || i <= protected)
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.dj_edit(|q| q.swap(i, i - 1), cx);
                            })),
                    )
                    .child(
                        Button::new(("dj-down", i))
                            .label("↓")
                            .disabled(editing_busy || i < protected || i + 1 == self.dj.queue.len())
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.dj_edit(|q| q.swap(i, i + 1), cx);
                            })),
                    )
                    .child(
                        Button::new(("dj-short", i))
                            .label("−16 bars")
                            .disabled(editing_busy || i < protected || e.bars <= 32)
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.dj_edit(|q| q[i].bars -= 16, cx);
                            })),
                    )
                    .child(
                        Button::new(("dj-long", i))
                            .label("+16 bars")
                            .disabled(editing_busy || i < protected || e.bars >= 4096)
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.dj_edit(|q| q[i].bars = (q[i].bars + 16).min(4096), cx);
                            })),
                    )
                    .child(
                        Button::new(("dj-remove", i))
                            .label("Remove")
                            .disabled(editing_busy || i < protected)
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.dj_edit(
                                    |q| {
                                        q.remove(i);
                                    },
                                    cx,
                                );
                            })),
                    ),
            );
        }
        let weak = cx.entity().downgrade();
        let mut catalogue = self
            .dj
            .catalogue
            .iter()
            .enumerate()
            .map(|(i, t)| (i, t.title.clone(), t.bars))
            .collect::<Vec<_>>();
        catalogue.sort_by_cached_key(|(_, title, _)| title.to_lowercase());
        let add = Button::new("dj-add")
            .label("Add song")
            .disabled(editing_busy || self.dj.queue.len() >= 32)
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu.scrollable(true);
                for (i, title, bars) in &catalogue {
                    let i = *i;
                    let bars = *bars;
                    let app = weak.clone();
                    menu = menu.item(
                        PopupMenuItem::new(format!("{} · {} bars", title, bars)).on_click(
                            move |_, _, cx| {
                                let _ = app.update(cx, |app, cx| {
                                    if app.dj.queue.len() < 32 {
                                        app.dj_edit(|q| q.push(Entry { track: i, bars }), cx);
                                    }
                                });
                            },
                        ),
                    );
                }
                menu
            });
        div().size_full().flex().flex_col().gap_3().p_4().bg(rgb(0x0a1420)).text_color(rgb(0xe2edf8))
            .child(div().flex().gap_2().items_center()
                .child(Button::new("dj-back").label("Stage").on_click(cx.listener(|app,_,_,cx|{app.dj_open=false;cx.notify();})))
                .child(Button::new("dj-studio").label("Studio").on_click(cx.listener(|app,_,window,cx|{app.dj_open=false;app.open_studio(window,cx);})))
                .child(div().text_xl().child("DJ · A/B decks")))
            .child(decks)
            .child(div().p_3().bg(rgb(0x142537)).rounded_lg().child(countdown)
                .child(div().mt_2().flex().gap_3().items_center().child("A").child(div().flex_1().child(Slider::new(&self.dj_slider).disabled(editing_busy))).child("B"))
                .child(div().mt_2().flex().gap_2()
                    .child(Button::new("dj-auto").label(if self.dj.auto{"Auto crossfade: ON"}else{"Manual · resume Auto"}).on_click(cx.listener(|app,_,_,cx|{app.dj.auto=!app.dj.auto;cx.notify();})))
                    .child(Button::new("dj-mix-now").label("Mix next now").disabled(!self.dj.active||editing_busy||current+1>=self.dj.queue.len()).on_click(cx.listener(|app,_,_,cx|{app.dj.auto=true;app.dj_cue_next(cx);})))
                    .child(div().child("Moving the fader selects Manual and cues the next intro. Auto resumes the timed mix."))))
            .child(div().flex().flex_wrap().gap_2().items_center()
                .child(Button::new("dj-start").label("Start DJ set").primary().disabled(locked||self.dj.queue.is_empty()).on_click(cx.listener(|app,_,_,cx|app.dj_start(cx))))
                .child(Button::new("dj-stop").label("Stop / edit queue").disabled(!self.dj.active).on_click(cx.listener(|app,_,_,cx|app.dj_stop(cx))))
                .child(add)
                .child(Button::new("dj-add-files").label("Add score files…").disabled(editing_busy).on_click(cx.listener(|app,_,_,cx|app.dj_open_scores(cx))))
                .child(Button::new("dj-add-draft").label("Add Studio draft").disabled(editing_busy).on_click(cx.listener(|app,_,_,cx|app.dj_add_draft(cx))))
                .child(Button::new("dj-overlap").label(format!("Overlap: {} bars / {}",self.dj.fade,clock(self.dj.fade as f64*240./planner::BPM))).disabled(locked).on_click(cx.listener(|app,_,_,cx|{app.dj.fade=match app.dj.fade{4=>8,8=>16,_=>4};app.dj.plan=None;app.dj.revision+=1;cx.notify();})))
                .child(format!("128 BPM · {}",plan.as_ref().map_or("empty".into(),|p|format!("{} total",clock(p.seconds(p.total)))))))
            .child(div().text_sm().child(if locked{"Edit upcoming songs live · played/on-air and songs starting within 15 seconds are protected."}else{"Queue edits apply when you Start. Song lengths are explicit; looping scores have no inferred endpoint."}))
            .child(queue).child(div().text_sm().child(self.dj.status.clone())).into_any_element()
    }
}
