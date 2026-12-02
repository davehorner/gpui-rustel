//! Music hub client and dedicated worker for a GPUI-owned upstream runtime.
use music_link::{AudioFrame, Command, Response, Snapshot};
use std::{
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};
use web_time::Instant;

pub use crate::state::*;
use crate::owned_runtime::{HostMode, OwnedRuntime};
pub struct Bridge {
    pub shared: Shared,
    commands: mpsc::SyncSender<Command>,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    serial: u64,
    worker: Option<std::thread::JoinHandle<()>>,
    restart: Option<mpsc::SyncSender<()>>,
    hub_link: Option<crate::hub_link::Link>,
}
impl Bridge {
    pub fn connect(address: String) -> std::io::Result<Self> {
        let shared = Arc::new(Mutex::new(State {
            status: format!("Connecting to {address}"),
            ..Default::default()
        }));
        let state = shared.clone();
        let (commands, receiver) = mpsc::sync_channel::<Command>(64);
        let (stop, mut stopped) = tokio::sync::oneshot::channel();
        let worker = std::thread::Builder::new().name("gpui-rustel-hub".into()).spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            runtime.block_on(async move {
                loop {
                    let client = hearsay::Client::new("gpui-rustel", hearsay::ClientSettings {
                        max_connection_attempts: Some(1), autoreconnect: false, ..Default::default()
                    });
                    let connected = tokio::select! {
                        _ = &mut stopped => return,
                        result = client.connect(&address) => result,
                    };
                    let subscribed = if connected.is_ok() {
                        client.subscribe(&[music_link::SNAPSHOT_TOPIC, music_link::AUDIO_TOPIC, music_link::RESPONSE_TOPIC]).await
                    } else { connected };
                    if let Err(error) = subscribed {
                        state.lock().unwrap().status = format!("Reconnecting to {address}: {error}");
                        tokio::select! {_ = &mut stopped => return, _ = tokio::time::sleep(Duration::from_secs(1)) => {}}
                        continue;
                    }
                    state.lock().unwrap().status = "Connected  -  waiting for Rustel".into();
                    let mut timer = tokio::time::interval(Duration::from_millis(20));
                    loop { tokio::select! {
                        _ = &mut stopped => return,
                        _ = timer.tick() => {
                            state.lock().unwrap().prune();
                            for command in receiver.try_iter().take(64) {
                                let fresh = state.lock().unwrap().sessions.get(&command.session)
                                    .is_some_and(|s| s.at.elapsed() < Duration::from_secs(3) && s.value.generation == command.generation);
                                if !fresh {state.lock().unwrap().pending.remove(&command.request); continue;}
                                let result = tokio::select! {
                                    _ = &mut stopped => return,
                                    result = tokio::time::timeout(Duration::from_secs(2),client.publish_json(music_link::COMMAND_TOPIC, &command, hearsay::Route::Global)) => result,
                                };
                                if !matches!(result, Ok(Ok(()))) {
                                    let mut state = state.lock().unwrap();
                                    state.pending.remove(&command.request); state.feedback = "Command could not reach hub".into();
                                }
                            }
                        },
                        message = client.next_message() => {
                            let Some(message) = message else {break};
                            let mut state = state.lock().unwrap();
                            if message.topic() == music_link::SNAPSHOT_TOPIC {
                                if let Ok(value) = message.read_json::<serde_json::Value>()
                                    && let Ok(snapshot) = serde_json::from_value::<Snapshot>(value.clone()) {
                                    let id = snapshot.session.clone();
                                    let capabilities = value.get("capabilities").cloned().and_then(|v| serde_json::from_value(v).ok());
                                    state.receive_snapshot(snapshot);
                                    if state.sessions.contains_key(&id) {
                                        if let Some(caps) = capabilities { state.capabilities.insert(id, caps); }
                                        else { state.capabilities.remove(&id); }
                                    }
                                }
                            } else if message.topic() == music_link::AUDIO_TOPIC {
                                if let Ok(audio) = message.read_json::<AudioFrame>() { state.receive_audio(audio); }
                            } else if let Ok(response) = message.read_json::<Response>()
                                && state.pending.remove(&response.request).is_some() {
                                    state.reply(&response);
                                    state.feedback = if response.accepted { "Applied".into() } else { response.message };
                            }
                        }
                    }}
                    {
                        let mut state=state.lock().unwrap();state.sessions.clear();state.audio.clear();state.pending.clear();
                        state.status="Hub disconnected  -  reconnecting".into();
                    }
                    while receiver.try_recv().is_ok() {}
                    tokio::select! {_ = &mut stopped => return, _ = tokio::time::sleep(Duration::from_secs(1)) => {}}
                }
            });
        })?;
        Ok(Self {
            shared,
            commands,
            stop: Some(stop),
            serial: 0,
            worker: Some(worker),
            restart: None,
            hub_link: None,
        })
    }
    pub fn hosted(config: rustel_ui_adapter::Config) -> std::io::Result<Self> {
        Self::hosted_with_mode(config, if cfg!(target_os = "android") { HostMode::Embedded } else { HostMode::Process })
    }
    pub fn hosted_with_mode(config: rustel_ui_adapter::Config, mode: HostMode) -> std::io::Result<Self> {
        let shared = Arc::new(Mutex::new(State {
            status: "Starting owned upstream Rustel".into(),
            ..Default::default()
        }));
        let state = shared.clone();
        let (commands, receiver) = mpsc::sync_channel::<Command>(64);
        let (restart, restarts) = mpsc::sync_channel(1);
        let (stop, mut stopped) = tokio::sync::oneshot::channel();
        let worker = std::thread::Builder::new()
            .name("gpui-rustel-runtime".into())
            .spawn(move || {
                let hosted = match OwnedRuntime::spawn(config.clone(), mode) {
                    Ok(hosted) => hosted,
                    Err(error) => {
                        state.lock().unwrap().status = format!("Rustel could not start: {error}");
                        return;
                    }
                };
                state.lock().unwrap().studio_validator = Some(hosted.validator());
                let mut hosted = Some(hosted);
                let mut decks: Option<crate::dj_runtime::Host> = None;
                let mut direct_apply: Option<Command> = None;
                #[cfg(not(target_os = "android"))]
                let mut embedded_source: Option<String> = None;
                #[cfg(target_os = "android")]
                let mut preparing_audio = false;
                loop {
                    if !matches!(
                        stopped.try_recv(),
                        Err(tokio::sync::oneshot::error::TryRecvError::Empty)
                    ) {
                        break;
                    }
                    #[cfg(target_os="android")]
                    if crate::android::take_audio_stop() {
                        preparing_audio = false;
                        let target={let state=state.lock().unwrap();state.sessions.values()
                            .find(|s|s.value.session.starts_with("dj-clock-") || s.value.session.starts_with("android-score-"))
                            .map(|s|s.value.clone())};
                        if let Some(snapshot)=target {
                            let mut stop=command();stop.request="android-media-stop".into();
                            stop.session=snapshot.session.clone();stop.generation=snapshot.generation;
                            stop.transport=Some(music_link::TransportCommand::Stop);
                            if let Some(decks)=&decks {let _=decks.send(stop);}
                            else if let Some(hosted)=&hosted {let _=hosted.send(stop);}
                        }
                    }
                    for () in restarts.try_iter() {
                        drop(decks.take());
                        direct_apply = None;
                        #[cfg(not(target_os = "android"))]
                        let restart_source = if mode == HostMode::Embedded { embedded_source.clone() } else { None };
                        if mode == HostMode::Embedded && (cfg!(target_os = "android") || hosted.as_ref().is_none_or(|h|!h.is_healthy())) {
                            drop(hosted.take());
                            #[cfg(target_os = "android")]
                            crate::android::release_unused_memory("runtime retired");
                        }
                        if hosted.is_none() {
                            hosted=OwnedRuntime::spawn(config.clone(), mode).ok();
                            #[cfg(not(target_os = "android"))]
                            if hosted.is_some() && let Some(source) = restart_source {
                                let mut restore = command(); restore.request = "restore-embedded-score".into(); restore.source_update = Some(source);
                                direct_apply = Some(restore);
                            }
                        }
                        let result = hosted.as_ref().ok_or_else(||"Runtime restart failed".to_owned()).and_then(|h|if direct_apply.is_some(){Ok(())}else{h.restart()});
                        let mut state = state.lock().unwrap();
                        state.sessions.clear();
                        state.audio.clear();
                        state.pending.clear();
                        state.status = "Restarting owned upstream Rustel".into();
                        state.feedback = result.err().unwrap_or_default();
                    }
                    for command in receiver.try_iter().take(64) {
                        let request = command.request.clone();
                        #[cfg(target_os = "android")]
                        let starting_audio = (command.deck_plan.is_some() || command.source_update.is_some()
                            || command.source_refresh.is_some() || command.demo.is_some()
                            || matches!(command.transport.as_ref(), Some(music_link::TransportCommand::Play)))
                            && !crate::android::playback_wanted();
                        #[cfg(target_os = "android")]
                        if starting_audio {
                            // Protect expensive deck/score preparation too, before
                            // the first playing snapshot reaches the Activity.
                            crate::android::set_playback_active(true);
                            preparing_audio = true;
                        }
                        #[cfg(target_os = "android")]
                        if matches!(command.transport.as_ref(), Some(music_link::TransportCommand::Stop | music_link::TransportCommand::Pause)) {
                            preparing_audio = false;
                        }
                        let reopen = mode == HostMode::Embedded && decks.is_none()
                            && hosted.as_ref().is_none_or(|h| !h.is_healthy()) && command.deck_plan.is_none();
                        let return_to_studio = decks.is_some() && (command.studio_direct
                            || (command.session.starts_with("embedded-score-")
                                && (command.source_update.is_some() || matches!(command.transport,Some(music_link::TransportCommand::Play)))));
                        let result = if return_to_studio || reopen {
                            drop(decks.take());
                            if cfg!(target_os="android") || hosted.as_ref().is_none_or(|h|!h.is_healthy()) {drop(hosted.take());}
                            #[cfg(target_os = "android")]
                            crate::android::release_unused_memory("studio output retired");
                            {let mut state=state.lock().unwrap();state.sessions.retain(|id,_|!id.starts_with("dj-"));state.audio.retain(|id,_|!id.starts_with("dj-"));state.dj_stage=None;}
                            if hosted.is_none() {
                                match OwnedRuntime::spawn(config.clone(), mode) {
                                    Ok(runtime)=>{hosted=Some(runtime);direct_apply=Some(command);Ok(())},
                                    Err(error)=>Err(error.to_string()),
                                }
                            } else {
                                direct_apply=Some(command);Ok(())
                            }
                        } else if let Some(plan)=command.deck_plan.clone() {
                            if decks.as_ref().is_some_and(|h| !h.is_healthy()) { drop(decks.take()); }
                            if let Some(decks)=&decks { decks.send(command) } else {
                                // Retire the old stream before opening the shared A/B output.
                                if !cfg!(target_os="android") && mode==HostMode::Embedded {
                                    if let Some(runtime)=&hosted {
                                        let target=state.lock().unwrap().sessions.values().find(|s|s.value.session.starts_with("embedded-score-")).map(|s|s.value.clone());
                                        if let Some(target)=target {
                                            let mut stop=crate::bridge::command();stop.session=target.session.clone();stop.generation=target.generation;
                                            stop.transport=Some(music_link::TransportCommand::Stop);let _=runtime.send(stop);
                                        }
                                    }
                                } else {drop(hosted.take());}
                                #[cfg(target_os = "android")]
                                crate::android::release_unused_memory("output retired for DJ");
                                state.lock().unwrap().sessions.retain(|id,_|!cfg!(target_os="android") && id.starts_with("embedded-score-"));
                                match crate::dj_runtime::Host::spawn(plan,command.request.clone()) {
                                    Ok(host)=>{decks=Some(host);Ok(())}, Err(e)=>Err(e),
                                }
                            }
                        } else if let Some(decks)=&decks {
                            if command.session.starts_with("embedded-score-") {
                                hosted.as_ref().ok_or_else(||"Embedded runtime unavailable".to_owned()).and_then(|h|h.send(command))
                            }else{decks.send(command)}
                        } else {
                            hosted.as_ref().ok_or_else(||"Runtime unavailable; restart audio".to_owned()).and_then(|h|h.send(command))
                        };
                        if let Err(error) = result {
                            #[cfg(target_os = "android")]
                            if starting_audio { preparing_audio = false; crate::android::set_playback_active(false); }
                            let mut state = state.lock().unwrap();
                            state.pending.remove(&request);
                            state.reply(&Response {
                                request,
                                accepted: false,
                                message: error.clone(),
                            });
                            state.feedback = error;
                        }
                    }
                    let mut events=hosted.as_ref().map(|h|h.events().try_iter().take(64).collect::<Vec<_>>()).unwrap_or_default();
                    if let Some(decks)=&decks {events.extend(decks.events.try_iter().take(64));}
                    for event in events {
                        use rustel_ui_adapter::Output;
                        let mut state = state.lock().unwrap();
                        match event {
                            Output::Snapshot(mut s) => {
                                #[cfg(not(target_os = "android"))]
                                if s.session.starts_with("embedded-score-") && embedded_source.as_deref() != Some(s.source.as_str()) {
                                    embedded_source = Some(s.source.clone());
                                }
                                #[cfg(target_os="android")]
                                if s.session.starts_with("dj-clock-") || s.session.starts_with("android-score-") {
                                    let playing = s.transport.as_ref().is_some_and(|t|!t.paused);
                                    if playing || s.file_error.is_some() { preparing_audio = false; }
                                    if !preparing_audio { crate::android::set_playback_active(playing); }
                                    if s.file_error.is_none() {s.file_error=crate::android::audio_error();}
                                }
                                if hosted.is_some() && !s.session.starts_with("dj-") && let Some(mut apply)=direct_apply.take() {
                                    apply.session=s.session.clone();apply.generation=s.generation;apply.studio_direct=false;
                                    if let Some(runtime)=&hosted {
                                        if let Err(error)=runtime.send(apply.clone()) {
                                            state.reply(&Response{request:apply.request,accepted:false,message:error});
                                        }
                                    }
                                }
                                let id = s.session.clone();
                                state.receive_snapshot(*s);
                                if state.sessions.contains_key(&id) {
                                    let capabilities = if id.starts_with("android-score-") || id.starts_with("embedded-score-") {
                                        rustel_ui_adapter::Capabilities { backend: if cfg!(target_os="android") {"android-native"} else {"embedded-native"}.into(), pause: true, seek: true, stereo: true, restart: false, ..Default::default() }
                                    } else { Default::default() };
                                    state.capabilities.insert(id, capabilities);
                                }
                                state.status = if let Some(error) = state.sessions.values().find_map(|s| s.value.file_error.clone()) {
                                    error
                                } else {
                                    let paused=state.sessions.values().find(|s|s.value.session.starts_with("dj-clock-"))
                                        .map(|s|s.value.transport.as_ref().is_some_and(|t|t.paused))
                                        .unwrap_or_else(||state.sessions.values().any(|s|s.value.transport.as_ref().is_some_and(|t|t.paused)));
                                    if paused {
                                        "Hosted upstream Rustel · stopped"
                                    } else {
                                        "Hosted upstream Rustel · live"
                                    }
                                    .into()
                                };
                            }
                            Output::Audio(a) => state.receive_audio(a),
                            Output::Response(r) => {
                                if state.pending.remove(&r.request).is_some() {
                                    state.reply(&r);
                                    state.feedback = if r.accepted {
                                        "Applied".into()
                                    } else {
                                        r.message
                                    };
                                }
                            }
                            Output::Status(message) => {
                                #[cfg(target_os="android")]
                                if message.starts_with("Native runtime:") || message.starts_with("Native scheduling:") || message.starts_with("DJ output failed:") || message.starts_with("Rustel stopped") {
                                    preparing_audio = false;
                                    crate::android::set_playback_active(false);
                                }
                                state.log(message.clone());
                                if message.starts_with("Rustel stopped") {
                                    state.sessions.clear();
                                    state.audio.clear();
                                    state.feedback.clear();
                                } else {
                                    state.feedback = message.clone();
                                }
                                state.status = message;
                            }
                        }
                    }
                    state.lock().unwrap().prune();
                    std::thread::sleep(Duration::from_millis(10));
                }
                #[cfg(target_os="android")]
                crate::android::set_playback_active(false);
                // Hosted drops here, killing and waiting for its child before this worker joins.
                drop(hosted);
            })?;
        Ok(Self {
            shared,
            commands,
            stop: Some(stop),
            serial: 0,
            worker: Some(worker),
            restart: Some(restart),
            hub_link: None,
        })
    }
    pub fn publish_to(&mut self, address: String) -> std::io::Result<()> {
        if !self.is_hosted() { return Err(std::io::Error::other("Only an owned runtime can publish to a hub")); }
        self.hub_link = Some(crate::hub_link::Link::connect(address, self.shared.clone(), self.commands.clone())?);
        Ok(())
    }
    pub fn music_mcp(&self) -> nightshade_viewer_core::McpExtension {
        crate::music_mcp::extension(self.shared.clone(), self.commands.clone(), self.is_hosted())
    }
    pub fn is_hosted(&self) -> bool {
        self.restart.is_some()
    }
    pub fn restart_runtime(&self) {
        if let Some(restart) = &self.restart {
            self.shared.lock().unwrap().feedback = match restart.try_send(()) {
                Ok(()) => "Restarting runtime…".into(),
                Err(_) => "Runtime restart queue unavailable".into(),
            };
        }
    }
    pub fn shutdown(&mut self) -> Option<std::thread::JoinHandle<()>> {
        self.hub_link.take();
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        self.worker.take()
    }
    pub fn tick(&mut self) {}
    pub fn send(&mut self, snapshot: &Snapshot, command: Command) {
        self.send_inner(snapshot, command, None);
    }
    pub fn send_with_reply(
        &mut self,
        snapshot: &Snapshot,
        command: Command,
    ) -> Option<mpsc::Receiver<Response>> {
        let (tx, rx) = mpsc::sync_channel(1);
        self.send_inner(snapshot, command, Some(tx)).then_some(rx)
    }
    fn send_inner(
        &mut self,
        snapshot: &Snapshot,
        mut command: Command,
        reply: Option<mpsc::SyncSender<Response>>,
    ) -> bool {
        self.serial += 1;
        command.request = format!("gpui-{}-{}", std::process::id(), self.serial);
        command.session = snapshot.session.clone();
        command.generation = snapshot.generation;
        let mut state = self.shared.lock().unwrap();
        let error = if state.sessions.get(&snapshot.session).is_none_or(|s| {
            s.value.generation != snapshot.generation || s.at.elapsed() >= Duration::from_secs(3)
        }) {
            Some("Session is stale".to_owned())
        } else {
            command.validate(snapshot).err().map(str::to_owned)
        };
        if let Some(error) = error {
            state.feedback = error;
            return false;
        }
        if state.pending.len() >= 64 {
            state.feedback = "Too many pending commands".into();
            return false;
        }
        let request = command.request.clone();
        let acknowledgement_timeout = Duration::from_secs(15);
        #[cfg(target_os = "android")]
        let acknowledgement_timeout = if command.deck_plan.is_some() || command.source_update.is_some()
            || command.source_refresh.is_some() || command.demo.is_some() {
            Duration::from_secs(90)
        } else { acknowledgement_timeout };
        if self.commands.try_send(command).is_ok() {
            if let Some(reply) = reply {
                state.control_replies.insert(request.clone(), reply);
            }
            state
                .pending
                .insert(request, Instant::now() + acknowledgement_timeout);
            state.feedback = "Applying…".into();
            true
        } else {
            state.feedback = "Command queue unavailable".into();
            false
        }
    }
}
impl Drop for Bridge {
    fn drop(&mut self) {
        self.shutdown();
    }
}
pub fn command() -> Command {
    Command {
        studio_direct: false,
        dj_seek: None,
        dj_mix: None,
        master_gain: None,
        demo: None,
        tempo: None,
        deck_plan: None, source_refresh: None,
        source_update: None,
        transport: None,
        request: String::new(),
        session: String::new(),
        generation: 0,
        lane: String::new(),
        semitones: 0,
        solo: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(not(target_os="android"))]
    #[test]
    #[ignore = "opens native DJ audio output"]
    fn embedded_session_survives_dj_stop_and_returns_to_studio() {
        let directory=std::env::temp_dir().join(format!("rustel-persistent-dj-{}",std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let score=directory.join("original.strudel");let original="note('e4').s('sine').gain(.001)";
        std::fs::write(&score,original).unwrap();
        let mut bridge=Bridge::hosted_with_mode(rustel_ui_adapter::Config{executable:Default::default(),score:score.clone(),silent:true,demo_dir:None},HostMode::Embedded).unwrap();
        let wait=|predicate:&dyn Fn()->bool|{let end=std::time::Instant::now()+Duration::from_secs(20);while !predicate(){assert!(std::time::Instant::now()<end,"persistent session condition timed out");std::thread::sleep(Duration::from_millis(20));}};
        wait(&||bridge.shared.lock().unwrap().sessions.len()==1);
        let initial=bridge.shared.lock().unwrap().sessions.values().next().unwrap().value.clone();
        let mut start=command();start.deck_plan=Some(serde_json::json!({"songs":[
            {"track":0,"title":"Distinct A","source":"note('c2*4').s('sine').gain(.001)","start":0.,"bars":16},
            {"track":1,"title":"Distinct B","source":"note('g5*4').s('triangle').gain(.001)","start":0.25,"bars":16}
        ],"total":16.25}));
        let reply=bridge.send_with_reply(&initial,start).unwrap();
        assert!(reply.recv_timeout(Duration::from_secs(20)).unwrap().accepted);
        wait(&||{let state=bridge.shared.lock().unwrap();state.sessions.keys().any(|id|id.ends_with("-A"))&&state.sessions.keys().any(|id|id.ends_with("-B"))});
        std::thread::sleep(Duration::from_secs(4));
        {let state=bridge.shared.lock().unwrap();let embedded=&state.sessions[&initial.session];assert!(embedded.at.elapsed()<Duration::from_secs(1));assert!(embedded.value.transport.as_ref().unwrap().paused);assert!(state.status.contains("live"));
            for (suffix,pitch) in [("-A",36.),("-B",79.)] {let deck=state.sessions.values().find(|s|s.value.session.ends_with(suffix)).unwrap();assert!(!deck.value.events.is_empty());assert!(deck.value.events.iter().filter_map(|e|e.pitch).all(|p|(p-pitch).abs()<0.01),"deck {suffix} contains sibling events");}}
        let clock=bridge.shared.lock().unwrap().sessions.values().find(|s|s.value.session.starts_with("dj-clock-")).unwrap().value.clone();
        let mut stop=command();stop.transport=Some(music_link::TransportCommand::Stop);
        assert!(bridge.send_with_reply(&clock,stop).unwrap().recv_timeout(Duration::from_secs(5)).unwrap().accepted);
        let embedded=bridge.shared.lock().unwrap().sessions[&initial.session].value.clone();
        let mut apply=command();apply.studio_direct=true;apply.source_update=Some("note('d4').s('sine').gain(.001)".into());
        assert!(bridge.send_with_reply(&embedded,apply).unwrap().recv_timeout(Duration::from_secs(10)).unwrap().accepted);
        wait(&||{let state=bridge.shared.lock().unwrap();state.sessions.get(&initial.session).is_some_and(|s|s.value.source.contains("d4"))&&!state.sessions.keys().any(|id|id.starts_with("dj-"))});
        assert_eq!(std::fs::read_to_string(&score).unwrap(),original);
        if let Some(worker)=bridge.shutdown(){worker.join().unwrap();}
        std::fs::remove_file(score).unwrap();std::fs::remove_dir(directory).unwrap();
    }
    #[test]
    fn studio_commands_receive_only_their_correlated_acknowledgement() {
        let shared = Arc::new(Mutex::new(State::default()));
        let s = snapshot();
        shared.lock().unwrap().receive_snapshot(s.clone());
        let (commands, queue) = mpsc::sync_channel(4);
        let mut bridge = Bridge {
            shared: shared.clone(),
            commands,
            stop: None,
            serial: 0,
            worker: None,
            restart: None,
            hub_link: None,
        };
        let mut c = command();
        c.transport = Some(music_link::TransportCommand::Stop);
        let reply = bridge.send_with_reply(&s, c).unwrap();
        let sent = queue.try_recv().unwrap();
        assert_eq!(sent.session, s.session);
        assert_eq!(sent.generation, s.generation);
        shared.lock().unwrap().reply(&Response {
            request: "unrelated".into(),
            accepted: true,
            message: String::new(),
        });
        assert!(reply.try_recv().is_err());
        shared.lock().unwrap().reply(&Response {
            request: sent.request,
            accepted: false,
            message: "rejected".into(),
        });
        let result = reply.try_recv().unwrap();
        assert!(!result.accepted);
        assert_eq!(result.message, "rejected");
    }
    fn snapshot() -> Snapshot {
        Snapshot {
            version: 1,
            session: "native-test".into(),
            generation: 4,
            cps: 0.5,
            transport: Some(music_link::TransportState {
                paused: false,
                view_cycle: None,
            }),
            lanes: vec![music_link::Lane {
                id: "#0".into(),
                ..Default::default()
            }],
            ..Default::default()
        }
    }
    #[test]
    fn rejects_invalid_snapshots_and_expires_replaced_audio() {
        let mut state = State::default();
        let mut s = snapshot();
        s.cps = f64::NAN;
        state.receive_snapshot(s);
        assert!(state.sessions.is_empty());
        state.receive_snapshot(snapshot());
        let audio = AudioFrame {
            version: 1,
            session: "native-test".into(),
            generation: 4,
            sample_rate: 48000,
            sequence: 2,
            scope: vec![0.; 512],
            spectrum: vec![-100.; 512],
            ..Default::default()
        };
        state.receive_audio(audio.clone());
        assert_eq!(state.audio.len(), 1);
        state.receive_audio(AudioFrame {
            sequence: 1,
            ..audio.clone()
        });
        assert_eq!(state.audio["native-test"].value.sequence, 2);
        let mut s = snapshot();
        s.generation = 5;
        state.receive_snapshot(s);
        state.prune();
        assert!(state.audio.is_empty());
        state.sessions.get_mut("native-test").unwrap().at = Instant::now() - Duration::from_secs(4);
        state.prune();
        assert!(state.sessions.is_empty());
        let mut invalid = audio;
        invalid.scope[0] = f32::INFINITY;
        state.receive_audio(invalid);
        assert!(state.audio.is_empty());
    }
    #[test]
    #[ignore = "requires RUSTEL_UPSTREAM_EXE; launches the real owned runtime"]
    fn hosted_runtime_stop_restart_and_shutdown() {
        fn wait_until(mut condition: impl FnMut() -> bool) {
            let deadline = Instant::now() + Duration::from_secs(15);
            while !condition() {
                assert!(Instant::now() < deadline, "runtime condition timed out");
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        let executable = std::env::var_os("RUSTEL_UPSTREAM_EXE")
            .expect("RUSTEL_UPSTREAM_EXE")
            .into();
        let root = std::env::temp_dir().join(format!("gpui-rustel-test-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let score = root.join("test.strudel");
        std::fs::write(
            &score,
            "bass: note(\"c3 e3 g3 b3\").s(\"sine\").gain(0.1).scope()\n",
        )
        .unwrap();
        let mut bridge = Bridge::hosted(rustel_ui_adapter::Config {
            executable,
            score,
            silent: true,
            demo_dir: None,
        })
        .unwrap();
        wait_until(|| {
            let state = bridge.shared.lock().unwrap();
            state.sessions.values().any(|s| !s.value.events.is_empty()) && !state.audio.is_empty()
        });
        let snapshot = bridge
            .shared
            .lock()
            .unwrap()
            .sessions
            .values()
            .next()
            .unwrap()
            .value
            .clone();
        assert!(!bridge.shared.lock().unwrap().capabilities[&snapshot.session].pause);
        let mut c = command();
        c.transport = Some(music_link::TransportCommand::Stop);
        bridge.send(&snapshot, c);
        wait_until(|| {
            let state = bridge.shared.lock().unwrap();
            state
                .sessions
                .values()
                .any(|s| s.value.transport.as_ref().is_some_and(|t| t.paused))
                && state.pending.is_empty()
        });
        bridge.restart_runtime();
        wait_until(|| {
            let state = bridge.shared.lock().unwrap();
            state
                .sessions
                .values()
                .any(|s| s.value.generation > snapshot.generation && !s.value.events.is_empty())
                && !state.audio.is_empty()
        });
        let worker = bridge.shutdown().unwrap();
        worker.join().unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }
    #[tokio::test(flavor = "current_thread")]
    async fn native_hub_snapshot_command_and_acknowledgement() {
        let reservation = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = reservation.local_addr().unwrap().to_string();
        drop(reservation);
        let mut bridge = Bridge::connect(address.clone()).unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _broker = hearsay::Broker::start(&address).await.unwrap();
        let producer = hearsay::Client::new("native-test-producer", Default::default());
        producer.connect(&address).await.unwrap();
        producer
            .subscribe(&[music_link::COMMAND_TOPIC])
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                producer
                    .publish_json(
                        music_link::SNAPSHOT_TOPIC,
                        &snapshot(),
                        hearsay::Route::Global,
                    )
                    .await
                    .unwrap();
                tokio::time::sleep(Duration::from_millis(25)).await;
                if bridge
                    .shared
                    .lock()
                    .unwrap()
                    .sessions
                    .contains_key("native-test")
                {
                    break;
                }
            }
        })
        .await
        .unwrap();
        let mut c = command();
        c.transport = Some(music_link::TransportCommand::Pause);
        bridge.send(&snapshot(), c);
        let message = tokio::time::timeout(Duration::from_secs(3), producer.next_message())
            .await
            .unwrap()
            .unwrap();
        let c = message.read_json::<Command>().unwrap();
        assert_eq!(c.generation, 4);
        assert_eq!(c.session, "native-test");
        assert!(matches!(
            c.transport,
            Some(music_link::TransportCommand::Pause)
        ));
        producer
            .publish_json(
                music_link::RESPONSE_TOPIC,
                &Response {
                    request: c.request,
                    accepted: true,
                    message: String::new(),
                },
                hearsay::Route::Global,
            )
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(3), async {
            while !bridge.shared.lock().unwrap().pending.is_empty() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(bridge.shared.lock().unwrap().feedback, "Applied");
        let mut replaced = snapshot();
        replaced.generation = 3;
        bridge.send(&replaced, command());
        assert_eq!(bridge.shared.lock().unwrap().feedback, "Session is stale");
        _broker.stop();
        tokio::time::timeout(Duration::from_secs(3), async {
            while !bridge.shared.lock().unwrap().sessions.is_empty() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        let _replacement = hearsay::Broker::start(&address).await.unwrap();
        let producer = hearsay::Client::new("replacement-producer", Default::default());
        producer.connect(&address).await.unwrap();
        let mut replacement = snapshot();
        replacement.generation = 5;
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                producer
                    .publish_json(
                        music_link::SNAPSHOT_TOPIC,
                        &replacement,
                        hearsay::Route::Global,
                    )
                    .await
                    .unwrap();
                tokio::time::sleep(Duration::from_millis(25)).await;
                if bridge
                    .shared
                    .lock()
                    .unwrap()
                    .sessions
                    .get("native-test")
                    .is_some_and(|s| s.value.generation == 5)
                {
                    break;
                }
            }
        })
        .await
        .unwrap();
    }
}
