//! Publish an owned runtime and route hub controls through its guarded worker.
use crate::bridge::Shared;
use hearsay::{Client, ClientSettings, Route};
use music_link::{Command, Response};
use std::{collections::BTreeSet, io, sync::mpsc, thread, time::Duration};
use web_time::Instant;

pub(crate) struct Link {
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    worker: Option<thread::JoinHandle<()>>,
}
struct Pending {
    internal: String,
    original: String,
    reply: mpsc::Receiver<Response>,
}
impl Link {
    pub fn connect(address: String, shared: Shared, commands: mpsc::SyncSender<Command>) -> io::Result<Self> {
        let (stop, mut stopped) = tokio::sync::oneshot::channel();
        let worker = thread::Builder::new().name("rustel-music-link".into()).spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            runtime.block_on(async move {
                static NEXT_LINK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
                let epoch = NEXT_LINK.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let mut serial = epoch << 32;
                loop {
                    let client = Client::new("gpui-rustel-host", ClientSettings {
                        max_connection_attempts: Some(1), autoreconnect: false, ..Default::default()
                    });
                    let connected = tokio::select! {
                        _ = &mut stopped => return,
                        result = client.connect(&address) => result,
                    };
                    let connected = if connected.is_ok() { client.subscribe(&[music_link::COMMAND_TOPIC]).await } else { connected };
                    if let Err(error) = connected {
                        shared.lock().unwrap().log(format!("Music-link reconnecting to {address}: {error}"));
                        tokio::select! { _ = &mut stopped => return, _ = tokio::time::sleep(Duration::from_secs(1)) => {} }
                        continue;
                    }
                    shared.lock().unwrap().log(format!("Music-link publishing to {address}"));
                    let mut known = BTreeSet::new();
                    let mut pending: Vec<Pending> = Vec::new();
                    let mut timer = tokio::time::interval(Duration::from_millis(80));
                    loop {
                        tokio::select! {
                            _ = &mut stopped => { cleanup(&shared, &pending); return; },
                            _ = timer.tick() => {
                                let result = tokio::select! {
                                    _ = &mut stopped => { cleanup(&shared, &pending); return; },
                                    result = tokio::time::timeout(Duration::from_secs(2), publish(&client, &shared, &mut known, &mut pending)) => result,
                                };
                                if !matches!(result, Ok(Ok(()))) { break; }
                            },
                            message = client.next_message() => {
                                let Some(message) = message else { break; };
                                if message.topic() != music_link::COMMAND_TOPIC { continue; }
                                let Ok(command) = message.read_json::<Command>() else { continue; };
                                if !known.contains(&command.session) { continue; }
                                serial += 1;
                                if let Err(response) = route(&shared, &commands, command, serial, &mut pending) {
                                    let result = tokio::select! {
                                        _ = &mut stopped => { cleanup(&shared, &pending); return; },
                                        result = tokio::time::timeout(Duration::from_secs(2), client.publish_json(music_link::RESPONSE_TOPIC, &response, Route::Global)) => result,
                                    };
                                    if !matches!(result, Ok(Ok(()))) { break; }
                                }
                            }
                        }
                    }
                    cleanup(&shared, &pending);
                    shared.lock().unwrap().log("Music-link disconnected; audio continues locally");
                    tokio::select! { _ = &mut stopped => return, _ = tokio::time::sleep(Duration::from_secs(1)) => {} }
                }
            });
        })?;
        Ok(Self { stop: Some(stop), worker: Some(worker) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::{State, command};
    use std::sync::{Arc, Mutex};
    fn state() -> Shared {
        let shared = Arc::new(Mutex::new(State::default()));
        shared.lock().unwrap().receive_snapshot(music_link::Snapshot {
            version: 1, session: "host-test".into(), generation: 4, cps: 0.5,
            transport: Some(music_link::TransportState { paused: true, view_cycle: Some(0.) }), ..Default::default()
        });
        shared
    }
    #[test]
    fn remote_requests_are_guarded_and_have_private_acknowledgement_ids() {
        let shared = state();
        let (sender, queue) = mpsc::sync_channel(2);
        let mut c = command();
        c.session = "host-test".into(); c.generation = 4; c.request = "remote-1".into();
        c.transport = Some(music_link::TransportCommand::Play);
        let mut pending = Vec::new();
        route(&shared, &sender, c.clone(), 1, &mut pending).unwrap();
        let sent = queue.try_recv().unwrap();
        assert_ne!(sent.request, c.request);
        assert_eq!(pending[0].original, "remote-1");
        shared.lock().unwrap().reply(&Response { request: sent.request, accepted: true, message: "Applied".into() });
        assert!(pending[0].reply.try_recv().unwrap().accepted);
        c.generation = 3;
        assert!(!route(&shared, &sender, c, 2, &mut pending).unwrap_err().accepted);
        assert!(queue.try_recv().is_err());
    }
    async fn wait<T>(mut ready: impl FnMut() -> Option<T>) -> T {
        tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                if let Some(value) = ready() { return value; }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }).await.expect("music-link condition timed out")
    }
    #[tokio::test(flavor = "current_thread")]
    async fn embedded_host_publishes_to_a_real_hub_and_accepts_remote_controls() {
        let endpoint = crate::local_hub::available_address();
        let address = endpoint.to_string();
        let broker = crate::local_hub::LocalHub::start(endpoint).unwrap();
        let directory = std::env::temp_dir().join(format!("rustel-hub-test-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let score = directory.join("hub-test.strudel");
        std::fs::write(&score, "setcps(0.5)\n$: note(\"c4\").s(\"sine\").gain(0.1)\n").unwrap();
        let mut host = crate::bridge::Bridge::hosted_with_mode(rustel_ui_adapter::Config {
            executable: directory.join("no-rustel-executable.exe"), score: score.clone(), silent: true, demo_dir: None,
        }, crate::owned_runtime::HostMode::Embedded).unwrap();
        host.publish_to(address.clone()).unwrap();
        let mut remote = crate::bridge::Bridge::connect(address.clone()).unwrap();
        let snapshot = wait(|| remote.shared.lock().unwrap().sessions.values().next().map(|s| (*s.value).clone())).await;
        assert!(snapshot.session.starts_with("embedded-score-"));
        assert_eq!(remote.shared.lock().unwrap().capabilities[&snapshot.session].backend, "embedded-native");
        let mut play = command(); play.transport = Some(music_link::TransportCommand::Play);
        let reply = remote.send_with_reply(&snapshot, play).unwrap();
        let response = wait(|| reply.try_recv().ok()).await;
        assert!(response.accepted, "{}", response.message);
        wait(|| remote.shared.lock().unwrap().sessions.get(&snapshot.session).filter(|s| s.value.cycle > 0.05).map(|_| ())).await;
        wait(|| remote.shared.lock().unwrap().audio.get(&snapshot.session).map(|_| ())).await;
        let current = remote.shared.lock().unwrap().sessions[&snapshot.session].value.clone();
        let mut transpose = command(); transpose.lane = current.lanes[0].id.clone(); transpose.semitones = 7;
        let reply = remote.send_with_reply(&current, transpose).unwrap();
        assert!(wait(|| reply.try_recv().ok()).await.accepted);
        wait(|| remote.shared.lock().unwrap().sessions.get(&snapshot.session).filter(|s|s.value.lanes[0].transpose==7).map(|_|())).await;
        let current = remote.shared.lock().unwrap().sessions[&snapshot.session].value.clone();
        let mut solo = command(); solo.lane = current.lanes[0].id.clone(); solo.solo = Some(true);
        let reply = remote.send_with_reply(&current, solo).unwrap();
        assert!(wait(|| reply.try_recv().ok()).await.accepted);
        wait(|| remote.shared.lock().unwrap().sessions.get(&snapshot.session).filter(|s|s.value.solo_lane.as_deref()==Some("#0")).map(|_|())).await;
        let raw = Client::new("stale-control-test", ClientSettings::default());
        raw.connect(&address).await.unwrap();
        raw.subscribe(&[music_link::RESPONSE_TOPIC]).await.unwrap();
        let mut stale = command(); stale.session = snapshot.session.clone(); stale.generation = snapshot.generation + 10;
        stale.request = "stale-remote-request".into(); stale.transport = Some(music_link::TransportCommand::Stop);
        raw.publish_json(music_link::COMMAND_TOPIC, &stale, Route::Global).await.unwrap();
        let response = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let message = raw.next_message().await.unwrap();
                if let Ok(response) = message.read_json::<Response>() && response.request == stale.request { break response; }
            }
        }).await.unwrap();
        assert!(!response.accepted);
        assert!(response.message.contains("Stale"));
        let unused = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let before = host.shared.lock().unwrap().sessions[&snapshot.session].value.cycle;
        host.publish_to(format!("127.0.0.1:{unused}")).unwrap();
        wait(|| host.shared.lock().unwrap().sessions.get(&snapshot.session).filter(|s| s.value.cycle > before + 0.1).map(|_| ())).await;
        host.publish_to(address.clone()).unwrap();
        let current = wait(|| remote.shared.lock().unwrap().sessions.get(&snapshot.session).filter(|s| s.value.cycle > before + 0.2).map(|s| (*s.value).clone())).await;
        let replacement = "setcps(0.5)\n$: note(\"d4\").s(\"sine\").gain(0.1)\n";
        let mut edit = command(); edit.source_update = Some(replacement.into());
        // Source replacement is host-only and intentionally skipped by serde.
        // Apply locally, then verify remote observers see the edit and restart.
        let reply = host.send_with_reply(&current, edit).unwrap();
        let response = wait(|| reply.try_recv().ok()).await;
        assert!(response.accepted, "{}", response.message);
        let edited = wait(|| remote.shared.lock().unwrap().sessions.get(&snapshot.session).filter(|s| s.value.source == replacement).map(|s| (*s.value).clone())).await;
        assert!(std::fs::read_to_string(&score).unwrap().contains("c4"));
        host.restart_runtime();
        let current = wait(|| remote.shared.lock().unwrap().sessions.get(&snapshot.session).filter(|s| s.value.generation > edited.generation && s.value.source == replacement).map(|s| (*s.value).clone())).await;
        let mut stop = command(); stop.transport = Some(music_link::TransportCommand::Stop);
        let reply = remote.send_with_reply(&current, stop).unwrap();
        assert!(wait(|| reply.try_recv().ok()).await.accepted);
        wait(|| host.shared.lock().unwrap().sessions.get(&snapshot.session).filter(|s| s.value.transport.as_ref().is_some_and(|t| t.paused)).map(|_| ())).await;
        for bridge in [&mut remote, &mut host] { if let Some(worker) = bridge.shutdown() { worker.join().unwrap(); } }
        drop(broker);
        std::fs::remove_file(score).unwrap(); std::fs::remove_dir(directory).unwrap();
    }
}
impl Drop for Link {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() { let _ = stop.send(()); }
        if let Some(worker) = self.worker.take() { let _ = worker.join(); }
    }
}
fn cleanup(shared: &Shared, pending: &[Pending]) {
    let mut state = shared.lock().unwrap();
    for request in pending {
        state.pending.remove(&request.internal);
        state.control_replies.remove(&request.internal);
    }
}
fn route(shared: &Shared, commands: &mpsc::SyncSender<Command>, mut command: Command, serial: u64, pending: &mut Vec<Pending>) -> Result<(), Response> {
    let original = command.request.clone();
    let reject = |message: &str| Response { request: original.clone(), accepted: false, message: message.into() };
    let mut state = shared.lock().unwrap();
    let snapshot = state.sessions.get(&command.session).ok_or_else(|| reject("Session is stale"))?;
    if snapshot.at.elapsed() >= Duration::from_secs(3) || snapshot.value.generation != command.generation {
        return Err(reject("Stale session or generation"));
    }
    command.validate(&snapshot.value).map_err(reject)?;
    if pending.len() >= 64 || state.pending.len() >= 64 { return Err(reject("Too many pending commands")); }
    let timeout = if command.deck_plan.is_some() || command.source_update.is_some() || command.source_refresh.is_some() { 90 } else { 15 };
    let internal = format!("hub-{}-{serial}", std::process::id());
    command.request = internal.clone();
    let (reply, receiver) = mpsc::sync_channel(1);
    // Hold the state lock until registration is complete, so a fast acknowledgement
    // cannot arrive before its receiver exists.
    commands.try_send(command).map_err(|_| reject("Runtime command queue unavailable"))?;
    state.pending.insert(internal.clone(), Instant::now() + Duration::from_secs(timeout));
    state.control_replies.insert(internal.clone(), reply);
    pending.push(Pending { internal, original, reply: receiver });
    Ok(())
}
async fn publish(client: &Client, shared: &Shared, known: &mut BTreeSet<String>, pending: &mut Vec<Pending>) -> Result<(), String> {
    let (snapshots, audio) = {
        let state = shared.lock().unwrap();
        let snapshots = state.sessions.iter().filter(|(_, s)| s.at.elapsed() < Duration::from_secs(3))
            .map(|(id, s)| (s.value.clone(), state.capabilities.get(id).cloned().unwrap_or_default())).collect::<Vec<_>>();
        let audio = state.audio.values().filter(|a| a.at.elapsed() < Duration::from_secs(1)).map(|a| a.value.clone()).collect::<Vec<_>>();
        (snapshots, audio)
    };
    for (snapshot, capabilities) in snapshots {
        known.insert(snapshot.session.clone());
        // Session replacements must not grow the publisher's routing table forever.
        if known.len() > 64 { known.retain(|id| shared.lock().unwrap().sessions.contains_key(id)); }
        let mut value = serde_json::to_value(&*snapshot).map_err(|e| e.to_string())?;
        value["capabilities"] = serde_json::to_value(capabilities).map_err(|e| e.to_string())?;
        client.publish_json(music_link::SNAPSHOT_TOPIC, &value, Route::Global).await.map_err(|e| e.to_string())?;
    }
    for frame in audio {
        client.publish_json(music_link::AUDIO_TOPIC, &*frame, Route::Global).await.map_err(|e| e.to_string())?;
    }
    let mut index = 0;
    while index < pending.len() {
        let response = match pending[index].reply.try_recv() {
            Ok(mut response) => { response.request = pending[index].original.clone(); response },
            Err(mpsc::TryRecvError::Empty) => { index += 1; continue; },
            Err(mpsc::TryRecvError::Disconnected) => Response { request: pending[index].original.clone(), accepted: false, message: "Runtime acknowledgement timed out".into() },
        };
        client.publish_json(music_link::RESPONSE_TOPIC, &response, Route::Global).await.map_err(|e| e.to_string())?;
        pending.swap_remove(index);
    }
    Ok(())
}
