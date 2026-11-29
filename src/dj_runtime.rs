//! Two independent score producers feeding a single native output stream.
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use music_link::{Command, Response, Snapshot, TransportCommand, TransportState};
use rustel_audio::{LiveOutputOptions, LiveScalarDevice, TakeoverCut};
use rustel_runtime::{Session, SessionConfig};
use rustel_ui_adapter::{Adapter, Output};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    mpsc,
};
use std::time::Duration;

const CPS: f64 = crate::dj::BPM / 240.;
pub const CLOCK_SOURCE: &str = "// DJ transport: independent A/B Rustel sessions";
#[derive(Clone, serde::Deserialize)]
pub struct Song {
    pub track: usize,
    pub title: String,
    pub source: String,
    pub start: f64,
    pub bars: u32,
}
#[derive(Clone, serde::Deserialize)]
pub struct Set {
    pub songs: Vec<Song>,
    pub total: f64,
    #[serde(default)]
    pub launch_track: Option<usize>,
}
impl Set {
    fn validate(&self) -> Result<(), String> {
        if self.songs.is_empty()
            || self.songs.len() > 32
            || !self.total.is_finite()
            || self.total <= 0.
        {
            return Err("Invalid deck plan".into());
        }
        for (i, s) in self.songs.iter().enumerate() {
            if s.source.len() > 256 * 1024
                || s.title.len() > 256
                || !s.start.is_finite()
                || s.start < 0.
                || s.bars == 0
                || s.bars > 4096
                || (i > 0 && s.start <= self.songs[i - 1].start)
            {
                return Err("Invalid deck song".into());
            }
        }
        Ok(())
    }
}
enum DeckCommand {
    Load(Song),
    Control(Command),
    Retime,
    Stop,
}
struct Shared {
    peak: AtomicU32,
    frames: AtomicU64,
    offset: AtomicU64,
    gains: [AtomicU32; 2],
    master: AtomicU32,
    stopped: AtomicBool,
    closed: AtomicBool,
    ready: [AtomicBool; 2],
    failed: AtomicBool,
    windows: [(AtomicU64, AtomicU64); 2],
}
impl Shared {
    fn cycle(&self, rate: u32) -> f64 {
        self.frames.load(Ordering::Acquire) as f64 / rate as f64 * CPS
            + f64::from_bits(self.offset.load(Ordering::Acquire))
    }
}
pub struct Host {
    tx: mpsc::SyncSender<Command>,
    pub events: mpsc::Receiver<Output>,
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Host {
    pub fn spawn(plan: serde_json::Value, request: String) -> Result<Self, String> {
        let set: Set = serde_json::from_value(plan).map_err(|e| e.to_string())?;
        set.validate()?;
        let (tx, rx) = mpsc::sync_channel(64);
        let (out, events) = mpsc::channel();
        let shared = Arc::new(Shared {
            peak: AtomicU32::new(0),
            frames: AtomicU64::new(0),
            offset: AtomicU64::new(0f64.to_bits()),
            gains: [AtomicU32::new(1f32.to_bits()), AtomicU32::new(0)],
            master: AtomicU32::new(1f32.to_bits()),
            stopped: AtomicBool::new(true),
            closed: AtomicBool::new(false),
            ready: [AtomicBool::new(false), AtomicBool::new(false)],
            failed: AtomicBool::new(false),
            windows: std::array::from_fn(|_| {
                (AtomicU64::new(f64::INFINITY.to_bits()), AtomicU64::new(0))
            }),
        });
        let state = shared.clone();
        let thread = std::thread::Builder::new()
            .name("rustel-dj-output".into())
            .stack_size(16 * 1024 * 1024)
            .spawn(move || {
                if let Err(e) = run(set, rx, out.clone(), state.clone(), request.clone()) {
                    let _ = out.send(Output::Response(Response {
                        request,
                        accepted: false,
                        message: e.clone(),
                    }));
                    let _ = out.send(Output::Status(format!("DJ output failed: {e}")));
                    state.stopped.store(true, Ordering::Release);
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            tx,
            events,
            shared,
            thread: Some(thread),
        })
    }
    pub fn send(&self, c: Command) -> Result<(), String> {
        self.tx
            .try_send(c)
            .map_err(|_| "DJ control queue full or closed".into())
    }
}
impl Drop for Host {
    fn drop(&mut self) {
        self.shared.closed.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn run(
    mut set: Set,
    rx: mpsc::Receiver<Command>,
    out: mpsc::Sender<Output>,
    shared: Arc<Shared>,
    initial_request: String,
) -> Result<(), String> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or("No default audio output")?;
    let supported = device.default_output_config().map_err(|e| e.to_string())?;
    let rate = supported.sample_rate();
    let config: cpal::StreamConfig = supported.clone().into();
    let (a, ra) = LiveScalarDevice::hosted_renderer(rate, 0, &[], LiveOutputOptions::default())
        .map_err(|e| e.to_string())?;
    let (b, rb) = LiveScalarDevice::hosted_renderer(rate, 0, &[], LiveOutputOptions::default())
        .map_err(|e| e.to_string())?;
    let stream = match supported.sample_format() {
        cpal::SampleFormat::F32 => output::<f32>(&device, &config, [ra, rb], shared.clone()),
        cpal::SampleFormat::I16 => output::<i16>(&device, &config, [ra, rb], shared.clone()),
        cpal::SampleFormat::U16 => output::<u16>(&device, &config, [ra, rb], shared.clone()),
        _ => return Err("Unsupported DJ output sample format".into()),
    }?;
    let mut senders = Vec::new();
    let mut workers = Vec::new();
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    for (deck, endpoint) in [a, b].into_iter().enumerate() {
        let (tx, rx) = mpsc::sync_channel(16);
        senders.push(tx);
        let out = out.clone();
        let state = shared.clone();
        workers.push(
            std::thread::Builder::new()
                .name(format!("rustel-deck-{deck}"))
                .stack_size(16 * 1024 * 1024)
                .spawn(move || {
                    if let Err(e) =
                        deck_worker(deck, id, endpoint, rx, out.clone(), state.clone(), rate)
                    {
                        state.failed.store(true, Ordering::Release);
                        let _ = out.send(Output::Status(format!("Deck {}: {e}", deck + 1)));
                    }
                })
                .map_err(|e| e.to_string())?,
        );
    }
    let result = (|| {
        stream.play().map_err(|e| e.to_string())?;
        let mut initial_request = Some(initial_request);
        let mut loaded: [Option<(usize, usize, f64)>; 2] = [None, None];
        let mut clock = Snapshot {
            version: 1,
            session: format!("dj-clock-{id}"),
            generation: 1,
            source: CLOCK_SOURCE.into(),
            cps: CPS,
            transport: Some(TransportState {
                paused: false,
                view_cycle: None,
            }),
            ..Default::default()
        };
        while !shared.closed.load(Ordering::Acquire) {
            let cycle = shared.cycle(rate);
            let current = set
                .songs
                .iter()
                .position(|s| cycle < s.start + s.bars as f64)
                .unwrap_or(set.songs.len() - 1);
            for index in current..=(current + 1).min(set.songs.len() - 1) {
                let deck = index % 2;
                shared.windows[deck]
                    .0
                    .store(set.songs[index].start.to_bits(), Ordering::Release);
                shared.windows[deck].1.store(
                    (set.songs[index].start + set.songs[index].bars as f64).to_bits(),
                    Ordering::Release,
                );
                if loaded[deck].as_ref().is_none_or(|(i, track, start)| {
                    *i != index
                        || *track != set.songs[index].track
                        || *start != set.songs[index].start
                }) {
                    shared.windows[deck]
                        .0
                        .store(set.songs[index].start.to_bits(), Ordering::Release);
                    shared.windows[deck].1.store(
                        (set.songs[index].start + set.songs[index].bars as f64).to_bits(),
                        Ordering::Release,
                    );
                    senders[deck]
                        .try_send(DeckCommand::Load(set.songs[index].clone()))
                        .map_err(|_| "Deck loader busy")?;
                    loaded[deck] = Some((index, set.songs[index].track, set.songs[index].start));
                }
            }
            if initial_request.is_some() {
                if shared.failed.load(Ordering::Acquire) {
                    return Err("A deck failed to load; see runtime messages".into());
                }
                let ready = shared.ready[0].load(Ordering::Acquire)
                    && (set.songs.len() == 1 || shared.ready[1].load(Ordering::Acquire));
                if ready {
                    for tx in &senders {
                        let _ = tx.try_send(DeckCommand::Retime);
                    }
                    shared.stopped.store(false, Ordering::Release);
                }
            }
            for c in rx.try_iter().take(64) {
                let result = (|| -> Result<(), String> {
                    if let Some(value) = c.deck_plan.clone() {
                        let next: Set = serde_json::from_value(value).map_err(|e| e.to_string())?;
                        next.validate()?;
                        if let Some(track) = next.launch_track {
                            for item in &mut loaded {
                                if item
                                    .as_ref()
                                    .is_some_and(|(i, _, _)| set.songs[*i].track == track)
                                {
                                    *item = None;
                                }
                            }
                        }
                        set = next;
                        if shared.stopped.load(Ordering::Acquire) {
                            shared.offset.store(
                                (-(shared.frames.load(Ordering::Acquire) as f64) / rate as f64
                                    * CPS)
                                    .to_bits(),
                                Ordering::Release,
                            );
                            loaded = [None, None];
                            for ready in &shared.ready {
                                ready.store(false, Ordering::Release);
                            }
                            shared.failed.store(false, Ordering::Release);
                            initial_request = Some(c.request.clone());
                        }
                        return Ok(());
                    }
                    if let Some(gains) = c.dj_mix {
                        for i in 0..2 {
                            shared.gains[i].store(gains[i].to_bits(), Ordering::Release);
                        }
                        return Ok(());
                    }
                    if let Some(gain) = c.master_gain {
                        shared.master.store(gain.to_bits(), Ordering::Release);
                        return Ok(());
                    }
                    if let Some(target) = c.dj_seek {
                        shared.offset.store(
                            (target
                                - shared.frames.load(Ordering::Acquire) as f64 / rate as f64 * CPS)
                                .to_bits(),
                            Ordering::Release,
                        );
                        for tx in &senders {
                            let _ = tx.try_send(DeckCommand::Retime);
                        }
                        return Ok(());
                    }
                    if c.session.starts_with("dj-deck-") {
                        let deck = if c.session.ends_with("-A") {
                            0
                        } else if c.session.ends_with("-B") {
                            1
                        } else {
                            return Err("Unknown deck".into());
                        };
                        senders[deck]
                            .try_send(DeckCommand::Control(c.clone()))
                            .map_err(|_| "Deck edit queue full")?;
                        return Ok(());
                    }
                    if let Some(t) = &c.transport {
                        match t {
                            TransportCommand::Stop | TransportCommand::Pause => {
                                shared.stopped.store(true, Ordering::Release);
                                for tx in &senders {
                                    let _ = tx.try_send(DeckCommand::Stop);
                                }
                            }
                            TransportCommand::Play => {
                                shared.stopped.store(false, Ordering::Release);
                                for tx in &senders {
                                    let _ = tx.try_send(DeckCommand::Retime);
                                }
                            }
                            _ => return Err("Use DJ cue to seek".into()),
                        }
                        return Ok(());
                    }
                    Err("Select an A/B deck to edit its score".into())
                })();
                // Score execution is acknowledged by the deck after publication.
                if initial_request.as_deref() != Some(c.request.as_str())
                    && (!c.session.starts_with("dj-deck-")
                        || c.deck_plan.is_some()
                        || c.dj_mix.is_some()
                        || c.master_gain.is_some()
                        || result.is_err())
                {
                    let _ = out.send(Output::Response(Response {
                        request: c.request,
                        accepted: result.is_ok(),
                        message: result
                            .err()
                            .unwrap_or_else(|| "Applied to DJ sessions".into()),
                    }));
                }
            }
            clock.output_peak = Some(f32::from_bits(shared.peak.swap(0, Ordering::AcqRel)));
            clock.cycle = shared.cycle(rate);
            clock.transport.as_mut().unwrap().paused = shared.stopped.load(Ordering::Acquire);
            let _ = out.send(Output::Snapshot(Box::new(clock.clone())));
            if !shared.stopped.load(Ordering::Acquire)
                && let Some(request) = initial_request.take()
            {
                let _ = out.send(Output::Response(Response {
                    request,
                    accepted: true,
                    message: "Independent A/B sessions opened on one output".into(),
                }));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(())
    })();
    shared.closed.store(true, Ordering::Release);
    drop(stream);
    drop(senders);
    for worker in workers {
        let _ = worker.join();
    }
    result
}

fn output<T: cpal::SizedSample + cpal::FromSample<f32>>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    mut decks: [rustel_audio::device::HostedLiveRenderer; 2],
    shared: Arc<Shared>,
) -> Result<cpal::Stream, String> {
    let rate = config.sample_rate;
    let channels = config.channels as usize;
    let mut a = [0f32; 512];
    let mut b = [0f32; 512];
    let mut gains = [0f32; 2];
    let failure = shared.clone();
    device
        .build_output_stream(
            *config,
            move |out: &mut [T], _| {
                for block in out.chunks_mut(256 * channels) {
                    let frames = block.len() / channels;
                    decks[0].render(&mut a[..frames * 2]);
                    decks[1].render(&mut b[..frames * 2]);
                    let cycle = shared.cycle(rate);
                    let mut target = if shared.stopped.load(Ordering::Acquire) {
                        [0.; 2]
                    } else {
                        shared
                            .gains
                            .each_ref()
                            .map(|g| f32::from_bits(g.load(Ordering::Acquire)))
                    };
                    for d in 0..2 {
                        if cycle < f64::from_bits(shared.windows[d].0.load(Ordering::Acquire))
                            || cycle >= f64::from_bits(shared.windows[d].1.load(Ordering::Acquire))
                        {
                            target[d] = 0.;
                        }
                    }
                    let master = f32::from_bits(shared.master.load(Ordering::Acquire));
                    for (frame, samples) in block.chunks_exact_mut(channels).enumerate() {
                        for d in 0..2 {
                            gains[d] += (target[d] - gains[d]) * 0.002;
                        }
                        let l = (a[frame * 2] * gains[0] + b[frame * 2] * gains[1]) * master;
                        let r =
                            (a[frame * 2 + 1] * gains[0] + b[frame * 2 + 1] * gains[1]) * master;
                        shared
                            .peak
                            .fetch_max(l.abs().max(r.abs()).to_bits(), Ordering::Relaxed);
                        for (channel, sample) in samples.iter_mut().enumerate() {
                            let v = if channels == 1 {
                                (l + r) * 0.5
                            } else if channel == 0 {
                                l
                            } else if channel == 1 {
                                r
                            } else {
                                0.
                            };
                            *sample = T::from_sample(v.clamp(-1., 1.));
                        }
                    }
                    if !shared.stopped.load(Ordering::Acquire) {
                        shared.frames.fetch_add(frames as u64, Ordering::Release);
                    }
                }
            },
            move |e| {
                eprintln!("DJ audio output: {e}");
                failure.stopped.store(true, Ordering::Release);
            },
            None,
        )
        .map_err(|e| e.to_string())
}

fn deck_worker(
    deck: usize,
    id: u64,
    device: LiveScalarDevice,
    rx: mpsc::Receiver<DeckCommand>,
    out: mpsc::Sender<Output>,
    shared: Arc<Shared>,
    rate: u32,
) -> Result<(), String> {
    let mut access = rustel_runtime::samples::ScoreSampleAccess::denied();
    access.permit_builtin_sources();
    access.permit_local_root(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("demos"))?;
    let mut session = Session::with_config(
        SessionConfig::default()
            .with_sample_rate(rate)
            .with_score_sample_access(access),
    )
    .map_err(|e| e.to_string())?;
    session.set_lane_tracking_enabled(true);
    session.set_schedule_trace_enabled(true);
    session
        .enable_default_samples()
        .map_err(|e| e.to_string())?;
    let mut adapter = Adapter::new(
        format!("dj-deck-{id}-{}", if deck == 0 { "A" } else { "B" }),
        String::new(),
        0,
    );
    let mut song: Option<Song> = None;
    let mut published = 0;
    let mut last_ui = std::time::Instant::now();
    device.set_analysis_enabled(true);
    let mut analyzer = rustel_runtime::ui_analysis::UiAudioAnalyzer::new();
    let mut analysis = [0.; rustel_audio::LIVE_ANALYSIS_WINDOW_SAMPLES];
    let mut sequence = 0;
    while !shared.closed.load(Ordering::Acquire) {
        for action in rx.try_iter().take(8) {
            let now = device.clock_seconds();
            let (request, result) = match action {
                DeckCommand::Load(next) => {
                    let result = session
                        .reload_at(&next.source, false, now)
                        .map(|_| {
                            session.kick_sample_loads(4.);
                            session.wait_for_sample_loads(Duration::from_secs(5));
                            song = Some(next);
                            shared.ready[deck].store(true, Ordering::Release);
                        })
                        .map_err(|e| e.to_string());
                    (None, result)
                }
                DeckCommand::Retime => (None, Ok(())),
                DeckCommand::Stop => {
                    device.stop();
                    continue;
                }
                DeckCommand::Control(c) => {
                    let result = if c.generation != adapter.snapshot.generation {
                        Err("Stale deck generation".into())
                    } else if let Some(source) = c.source_update.as_ref() {
                        session
                            .reload_at(source, false, now)
                            .map(|_| {
                                if let Some(song) = &mut song {
                                    song.source = source.clone();
                                }
                            })
                            .map_err(|e| e.to_string())
                    } else if let Some(t) = &c.transport {
                        match t {
                            TransportCommand::Stop | TransportCommand::Pause => {
                                device.stop();
                                let _ = out.send(Output::Response(Response {
                                    request: c.request,
                                    accepted: true,
                                    message: "Deck paused; other deck continues".into(),
                                }));
                                continue;
                            }
                            TransportCommand::Play => {
                                device.resume();
                                Ok(())
                            }
                            _ => Err("Deck seek is controlled by the DJ transport".into()),
                        }
                    } else {
                        Err("Deck command is not supported".into())
                    };
                    (Some(c.request), result)
                }
            };
            let now = device.clock_seconds();
            if result.is_ok() {
                if let Some(song) = &song {
                    session.set_pattern_tempo(false);
                    session.retime(now, CPS, shared.cycle(rate) - song.start);
                    session.requery_active_at(now).map_err(|e| e.to_string())?;
                    let (takeover, cut) = session
                        .take_requery_takeover()
                        .unwrap_or((now, TakeoverCut::None));
                    device.set_generation(
                        session.generation(),
                        (takeover * rate as f64).ceil() as u64,
                        cut,
                    );
                    device.resume();
                    adapter.set_source(song.source.clone());
                    published = 0;
                }
            }
            if let Some(request) = request {
                publish(&mut session, &mut adapter, &song, &out, now, rate)?;
                let _ = out.send(Output::Response(Response {
                    request,
                    accepted: result.is_ok(),
                    message: result
                        .err()
                        .unwrap_or_else(|| "Deck score installed; other deck unchanged".into()),
                }));
            } else if let Err(e) = result {
                shared.failed.store(true, Ordering::Release);
                let _ = out.send(Output::Status(format!(
                    "Deck {} load failed: {e}",
                    deck + 1
                )));
            }
            publish(
                &mut session,
                &mut adapter,
                &song,
                &out,
                device.clock_seconds(),
                rate,
            )?;
        }
        if song.is_some() && !shared.stopped.load(Ordering::Acquire) && !device.stop_pending() {
            let now = device.clock_seconds();
            if let Some(library) = session.sample_library() {
                let mut retry = Vec::new();
                for (id, sample) in library.take_ready() {
                    if let Err(sample) = device.install_sample(id, sample) {
                        retry.push((id, sample));
                    }
                }
                library.requeue_ready_batch_before_newer(retry);
            }
            match session.schedule_audio_at(now, rate) {
                Ok(events) => {
                    let mut reverbs = rustel_audio::LiveReverbBatch::default();
                    for event in events {
                        if let Err(e) = reverbs.observe(&device, &event) {
                            let _ = out.send(Output::Status(e));
                            continue;
                        }
                        if !device.push(event) {
                            let _ = out.send(Output::Status("DJ deck audio ring full".into()));
                            break;
                        }
                    }
                    reverbs.flush(&device);
                }
                Err(e) => {
                    let _ = out.send(Output::Status(format!("Deck scheduling: {e}")));
                }
            }
            if last_ui.elapsed() > Duration::from_millis(80)
                && let Some(metadata) = device.copy_analysis_window(&mut analysis)
            {
                let reduced = analyzer.analyze(&analysis);
                sequence += 1;
                let _ = out.send(Output::Audio(music_link::AudioFrame {
                    version: 1,
                    session: adapter.snapshot.session.clone(),
                    generation: session.generation(),
                    sequence,
                    stream_id: metadata.stream_id,
                    epoch: metadata.epoch,
                    end_frame: metadata.end_frame,
                    sample_rate: rate,
                    device_time: now,
                    scope: reduced.scope.to_vec(),
                    spectrum: reduced.spectrum.to_vec(),
                    sides: Vec::new(),
                    visuals: Vec::new(),
                }));
            }
            if session.generation() != published || last_ui.elapsed() > Duration::from_millis(80) {
                publish(&mut session, &mut adapter, &song, &out, now, rate)?;
                published = session.generation();
                last_ui = std::time::Instant::now();
            }
        }
        if song.is_some() && last_ui.elapsed() > Duration::from_millis(80) {
            publish(
                &mut session,
                &mut adapter,
                &song,
                &out,
                device.clock_seconds(),
                rate,
            )?;
            last_ui = std::time::Instant::now();
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}
fn publish(
    session: &mut Session,
    adapter: &mut Adapter,
    song: &Option<Song>,
    out: &mpsc::Sender<Output>,
    now: f64,
    _rate: u32,
) -> Result<(), String> {
    let Some(song) = song else { return Ok(()) };
    let generation = session.generation();
    if adapter.snapshot.generation != generation || adapter.snapshot.source != song.source {
        let layout = rustel_runtime::ui_events::visual_layout_with_lanes(
            &song.source,
            generation,
            session.active_ui_lanes(),
        )
        .map_err(|e| e.to_string())?;
        adapter.ingest(&serde_json::to_string(&layout).unwrap())?;
    }
    let cycle = session.cycle_at_time(now);
    let traces = session.take_schedule_trace_events();
    let batch = rustel_runtime::ui_events::UiEventBatch::from_traces(
        now,
        cycle,
        CPS,
        generation,
        adapter.revision.clone(),
        traces.iter().take(256),
        0,
    )
    .map_err(|e| e.to_string())?;
    adapter.ingest(&serde_json::json!({"ui_events":batch}).to_string())?;
    adapter.snapshot.session_file = format!("dj-track:{}", song.track);
    adapter.snapshot.demo = song.title.clone();
    adapter.snapshot.transport = Some(TransportState {
        paused: false,
        view_cycle: None,
    });
    let _ = out.send(Output::Snapshot(Box::new(adapter.snapshot.clone())));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reused_session_requeries_after_a_song_clock_change() {
        std::thread::Builder::new().stack_size(16*1024*1024).spawn(|| {
            let mut session=Session::new().unwrap();
            session.evaluate("note('c4').s('sine')").unwrap();
            session.retime(0.,CPS,20.);session.requery_active_at(0.).unwrap();
            assert!(!session.schedule_audio_at(0.,48_000).unwrap().is_empty());
            session.reload_at("note('g4').s('triangle')",false,1.).unwrap();
            session.retime(1.,CPS,-4.);
            session.requery_active_at(1.).unwrap();
            assert!(!session.schedule_audio_at(1.,48_000).unwrap().is_empty(),"a reused deck must schedule its new score immediately, including its cued negative-cycle window");
        }).unwrap().join().unwrap();
    }
    #[test]
    fn independent_sessions_keep_playing_when_an_edit_fails() {
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(|| {
                let mut a = Session::new().unwrap();
                let mut b = Session::new().unwrap();
                let original = "voice: note('c4').s('sine').gain(.15).sustain(1).release(.1)";
                a.evaluate(original).unwrap();
                b.evaluate(original).unwrap();
                a.retime(0., CPS, 0.);
                b.retime(0., CPS, 0.);
                let (da, mut ra) = LiveScalarDevice::hosted_renderer(
                    48_000,
                    a.generation(),
                    &[],
                    LiveOutputOptions::default(),
                )
                .unwrap();
                let (db, mut rb) = LiveScalarDevice::hosted_renderer(
                    48_000,
                    b.generation(),
                    &[],
                    LiveOutputOptions::default(),
                )
                .unwrap();
                for e in a.schedule_audio_at(0., 48_000).unwrap() {
                    assert!(da.push(e));
                }
                for e in b.schedule_audio_at(0., 48_000).unwrap() {
                    assert!(db.push(e));
                }
                let mut left = [0.; 512];
                let mut right = [0.; 512];
                for _ in 0..4 {
                    ra.render(&mut left);
                    rb.render(&mut right);
                }
                assert!(left.iter().any(|v| v.abs() > 0.001));
                assert_eq!(left, right);
                let b_generation = b.generation();
                let a_generation = a.generation();
                assert!(
                    a.reload_at("const = broken", false, da.clock_seconds())
                        .is_err()
                );
                assert_eq!(a.generation(), a_generation);
                assert_eq!(b.generation(), b_generation);
                assert_eq!(b.active_source(), Some(original));
                for _ in 0..4 {
                    ra.render(&mut left);
                    rb.render(&mut right);
                    assert_eq!(left, right);
                }
                a.reload_at(
                    "voice: note('g4').s('triangle').gain(.1)",
                    false,
                    da.clock_seconds(),
                )
                .unwrap();
                assert_eq!(b.generation(), b_generation);
                assert_eq!(b.active_source(), Some(original));
                rb.render(&mut right);
                assert!(right.iter().any(|v| v.abs() > 0.001));
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
