//! Native, in-process score host for the shared application bridge.
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use music_link::{Command, Response, TransportCommand, TransportState};
use rustel_audio::{LiveOutputOptions, LiveScalarDevice};
use rustel_runtime::{LiveFileProducer, Session, SessionConfig};
use rustel_ui_adapter::{Adapter, Config, Output, ScoreValidator};
use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc, Mutex,
    },
    time::{Duration, Instant},
};

enum Request {
    Control(Command),
    Restart,
}
struct Shared {
    closed: AtomicBool,
    paused: AtomicBool,
    fault: Mutex<Option<String>>,
}
pub struct Hosted {
    requests: mpsc::SyncSender<Request>,
    pub events: mpsc::Receiver<Output>,
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
    validator: ScoreValidator,
}
impl Hosted {
    pub fn spawn(config: Config) -> io::Result<Self> {
        let validation_root = config.demo_dir.clone();
        let validator = ScoreValidator::from_callback(config.clone(), move |source| {
            if source.len() > 512 * 1024 {
                return Err("Score exceeds 512 KiB".into());
            }
            let source = source.to_owned();
            let root = validation_root.clone();
            std::thread::Builder::new().name("android-score-check".into()).stack_size(16*1024*1024).spawn(move || {
                let mut session=new_session(48000,root.as_deref())?;
                match session.evaluate(&source) {
                    Ok(_) => Ok(serde_json::json!({"valid":true,"diagnostics":[],"message":"Score validated in the native Android runtime","generation":session.generation(),"lanes":session.active_ui_lanes()})),
                    Err(error) => Ok(serde_json::json!({"valid":false,"diagnostics":[],"message":error.to_string().chars().take(16384).collect::<String>()})),
                }
            }).map_err(|e|e.to_string())?.join().map_err(|_|"Score validation worker panicked".to_owned())?
        });
        let shared = Arc::new(Shared {
            closed: AtomicBool::new(false),
            paused: AtomicBool::new(true),
            fault: Mutex::new(None),
        });
        let (requests, rx) = mpsc::sync_channel(64);
        let (out, events) = mpsc::channel();
        let state = shared.clone();
        let thread = std::thread::Builder::new()
            .name("android-rustel-audio".into())
            .stack_size(16 * 1024 * 1024)
            .spawn(move || {
                if let Err(error) = run(config, rx, out.clone(), state) {
                    let _ = out.send(Output::Status(format!("Android runtime: {error}")));
                }
            })?;
        Ok(Self {
            requests,
            events,
            shared,
            thread: Some(thread),
            validator,
        })
    }
    pub fn is_healthy(&self) -> bool {
        self.shared.fault.lock().unwrap().is_none() && self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }
    pub fn send(&self, command: Command) -> Result<(), String> {
        self.requests
            .try_send(Request::Control(command))
            .map_err(|_| "Runtime command queue full or closed".into())
    }
    pub fn restart(&self) -> Result<(), String> {
        self.requests
            .try_send(Request::Restart)
            .map_err(|_| "Runtime restart queue full or closed".into())
    }
    pub fn validator(&self) -> ScoreValidator {
        self.validator.clone()
    }
}
impl Drop for Hosted {
    fn drop(&mut self) {
        self.shared.closed.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn new_session(rate: u32, root: Option<&std::path::Path>) -> Result<Session, String> {
    let mut access = rustel_runtime::samples::ScoreSampleAccess::denied();
    access.permit_builtin_sources();
    if let Some(root) = root {
        access.permit_local_root(root)?;
    }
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
    Ok(session)
}

fn output<T: cpal::SizedSample + cpal::FromSample<f32>>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    mut renderer: rustel_audio::device::HostedLiveRenderer,
    shared: Arc<Shared>,
) -> Result<cpal::Stream, String> {
    let channels = config.channels as usize;
    let failure = shared.clone();
    let mut stereo = [0f32; 512];
    device
        .build_output_stream(
            config,
            move |output: &mut [T], _| {
                if shared.paused.load(Ordering::Acquire) || !crate::android::audio_allowed() {
                    output.fill(T::from_sample(0.));
                    return;
                }
                for block in output.chunks_mut(256 * channels) {
                    let frames = block.len() / channels;
                    renderer.render(&mut stereo[..frames * 2]);
                    for (i, frame) in block.chunks_exact_mut(channels).enumerate() {
                        for (channel, sample) in frame.iter_mut().enumerate() {
                            let value = if channels == 1 {
                                (stereo[i * 2] + stereo[i * 2 + 1]) * 0.5
                            } else {
                                stereo[i * 2 + channel.min(1)]
                            };
                            *sample = T::from_sample(value.clamp(-1., 1.));
                        }
                    }
                }
            },
            move |error| {
                // CPAL reports recoverable AAudio xruns here; the stream remains open.
                if error.kind() == cpal::ErrorKind::Xrun {
                    log::warn!("Audio buffer underrun/overrun; continuing playback");
                    return;
                }
                let message = format!("Android audio output: {error}. Restart audio to reconnect.");
                log::error!("{message}");
                *failure.fault.lock().unwrap() = Some(message);
                failure.paused.store(true, Ordering::Release);
            },
            None,
        )
        .map_err(|e| e.to_string())
}

fn run(
    config: Config,
    rx: mpsc::Receiver<Request>,
    out: mpsc::Sender<Output>,
    shared: Arc<Shared>,
) -> Result<(), String> {
    let initialization = crate::android::initialization();
    let hardware = cpal::default_host()
        .default_output_device()
        .ok_or("No Android audio output")?;
    let supported = hardware
        .default_output_config()
        .map_err(|e| e.to_string())?;
    let rate = supported.sample_rate();
    let format = supported.sample_format();
    let stream_config = supported.into();
    let (device, renderer) =
        LiveScalarDevice::hosted_renderer(rate, 0, &[], LiveOutputOptions::default())
            .map_err(|e| e.to_string())?;
    device.set_analysis_enabled(true);
    log::info!("Android score output memory: {:?}", device.memory());
    crate::android::report_audio_memory("score output prepared", &device);
    let stream = match format {
        cpal::SampleFormat::F32 => {
            output::<f32>(&hardware, stream_config, renderer, shared.clone())
        }
        cpal::SampleFormat::I16 => {
            output::<i16>(&hardware, stream_config, renderer, shared.clone())
        }
        cpal::SampleFormat::U16 => {
            output::<u16>(&hardware, stream_config, renderer, shared.clone())
        }
        _ => return Err("Unsupported Android output sample format".into()),
    }?;
    let mut session = new_session(rate, config.demo_dir.as_deref())?;
    let mut source = std::fs::read_to_string(&config.score).map_err(|e| e.to_string())?;
    session.evaluate(&source).map_err(|e| e.to_string())?;
    device.set_generation(session.generation(), 0, rustel_audio::TakeoverCut::None);
    let mut producer =
        LiveFileProducer::unwatched(Duration::from_millis(20)).map_err(|e| e.to_string())?;
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let mut adapter = Adapter::new(
        format!("android-score-{}", NEXT.fetch_add(1, Ordering::Relaxed)),
        source.clone(),
        0,
    );
    let mut last_ui = Instant::now();
    let mut analyzer = rustel_runtime::ui_analysis::UiAudioAnalyzer::new();
    let mut analysis = [0f32; rustel_audio::LIVE_ANALYSIS_WINDOW_SAMPLES];
    let mut sequence = 0;
    let mut last_end = 0;
    let mut start_after_prefill = false;
    drop(initialization);
    let mut clock_progress = Instant::now();
    let mut last_clock = device.clock_seconds();
    stream.play().map_err(|e| e.to_string())?;
    publish(
        &mut session,
        &mut adapter,
        &source,
        &config,
        &device,
        &shared,
        &out,
    )?;
    while !shared.closed.load(Ordering::Acquire) {
        let now = device.clock_seconds();
        if now != last_clock || shared.paused.load(Ordering::Acquire) || !crate::android::audio_allowed() {
            last_clock = now;
            clock_progress = Instant::now();
        } else if clock_progress.elapsed() > Duration::from_secs(3) {
            let message = "Android audio callbacks stopped for 3 seconds. Restart audio to reconnect.".to_owned();
            log::error!("{message}");
            *shared.fault.lock().unwrap() = Some(message);
            shared.paused.store(true, Ordering::Release);
        }
        if let Some(error) = shared.fault.lock().unwrap().clone() {
            start_after_prefill = false;
            adapter.snapshot.file_error = Some(error);
        }
        for request in rx.try_iter().take(32) {
            let request_id = match &request {
                Request::Control(c) => Some(c.request.clone()),
                Request::Restart => None,
            };
            let result = (|| -> Result<(), String> {
                let now = device.clock_seconds();
                let before = session.generation();
                let mut requery = false;
                match request {
                    Request::Restart => {
                        session
                            .restart_at(&source, false, now)
                            .map_err(|e| e.to_string())?;
                        producer.arm_replacement(before, session.generation());
                        start_after_prefill = true;
                    }
                    Request::Control(command) => {
                        command.validate(&adapter.snapshot).map_err(str::to_owned)?;
                        if let Some(text) = command.source_update.or(command.source_refresh) {
                            if text.len() > 512 * 1024 {
                                return Err("Score exceeds 512 KiB".into());
                            }
                            session
                                .reload_at(&text, false, now)
                                .map_err(|e| e.to_string())?;
                            source = text;
                            adapter.snapshot.demo.clear();
                            if let Err(error) = std::fs::write(&config.score, &source) {
                                let _ = out.send(Output::Status(format!(
                                    "Score applied; saving failed: {error}"
                                )));
                            }
                            producer.arm_replacement(before, session.generation());
                            adapter.snapshot.file_error = None;
                            start_after_prefill = true;
                        } else if let Some(name) = command.demo {
                            let folder = config.demo_dir.as_ref().ok_or("No demo catalogue")?;
                            let path = std::fs::read_dir(folder)
                                .map_err(|e| e.to_string())?
                                .filter_map(Result::ok)
                                .map(|entry| entry.path())
                                .find(|path| {
                                    path.file_stem().and_then(|s| s.to_str()) == Some(name.as_str())
                                        && path.extension().and_then(|s| s.to_str())
                                            == Some("strudel")
                                })
                                .ok_or("Unknown demo")?;
                            let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
                            session
                                .reload_at(&text, false, now)
                                .map_err(|e| e.to_string())?;
                            source = text;
                            adapter.snapshot.demo = name;
                            producer.arm_replacement(before, session.generation());
                            adapter.snapshot.file_error = None;
                            start_after_prefill = true;
                        } else if let Some(transport) = command.transport {
                            match transport {
                                TransportCommand::Stop => {
                                    start_after_prefill = false;
                                    shared.paused.store(true, Ordering::Release);
                                    session.retime(now, session.cps(), 0.);
                                    requery = true;
                                }
                                TransportCommand::Pause => {
                                    start_after_prefill = false;
                                    shared.paused.store(true, Ordering::Release)
                                }
                                TransportCommand::Play => {
                                    start_after_prefill = true;
                                }
                                TransportCommand::Seek { cycle } => {
                                    session.retime(now, session.cps(), cycle);
                                    requery = true;
                                }
                            }
                        } else if let Some(gain) = command.master_gain {
                            device.set_master_gain(gain);
                        } else if let Some(tempo) = command.tempo {
                            let cycle = session.cycle_at_time(now);
                            session.set_pattern_tempo(false);
                            session.retime(now, tempo.cps(), cycle);
                            requery = true;
                        } else {
                            let changed = if command.solo == Some(false) {
                                session.set_lane_solo(None)
                            } else {
                                let lane = command
                                    .lane
                                    .trim_start_matches('#')
                                    .parse::<u32>()
                                    .map_err(|_| "Invalid lane")?;
                                if command.solo == Some(true) {
                                    session.set_lane_solo(Some(lane))
                                } else {
                                    session.set_lane_transpose(lane, command.semitones as i16)
                                }
                            };
                            requery = changed;
                        }
                    }
                }
                if requery {
                    session.requery_active_at(now).map_err(|e| e.to_string())?;
                    producer.arm_control_requery(before, session.generation());
                }
                publish(
                    &mut session,
                    &mut adapter,
                    &source,
                    &config,
                    &device,
                    &shared,
                    &out,
                )?;
                Ok(())
            })();
            if let Some(request) = request_id {
                let _ = out.send(Output::Response(Response {
                    request,
                    accepted: result.is_ok(),
                    message: result
                        .err()
                        .unwrap_or_else(|| "Applied in native Android runtime".into()),
                }));
            } else if let Err(error) = result {
                let _ = out.send(Output::Status(error));
            }
        }
        if (start_after_prefill || !shared.paused.load(Ordering::Acquire)) {
            if let Some(library) = session.sample_library() {
                let mut retry = Vec::new();
                for (id, sample) in library.take_ready() {
                    if let Err(sample) = device.install_sample(id, sample) {
                        retry.push((id, sample));
                    }
                }
                library.requeue_ready_batch_before_newer(retry);
            }
            let mut reverbs = rustel_audio::LiveReverbBatch::default();
            let scheduled = producer
                .step_unwatched_with_clock_and_cutover(
                    &mut session,
                    || device.clock_seconds(),
                    rate,
                    |generation, frame, cut| device.set_generation(generation, frame, cut),
                    |event| reverbs.observe(&device, &event).is_ok() && device.push(event),
                );
            reverbs.flush(&device);
            match scheduled {
                Ok(_) if start_after_prefill && producer.prefill_ready() => {
                    start_after_prefill = false;
                    shared.paused.store(false, Ordering::Release);
                }
                Ok(_) => {}
                Err(error) => {
                    start_after_prefill = false;
                    shared.paused.store(true, Ordering::Release);
                    let message = format!("Android scheduling: {error}");
                    adapter.snapshot.file_error = Some(message.clone());
                    let _ = out.send(Output::Status(message));
                }
            }
        }
        if last_ui.elapsed() > Duration::from_millis(80) {
            publish(
                &mut session,
                &mut adapter,
                &source,
                &config,
                &device,
                &shared,
                &out,
            )?;
            if let Some(metadata) = device.copy_analysis_window(&mut analysis)
                && metadata.end_frame != last_end
            {
                last_end = metadata.end_frame;
                sequence += 1;
                let reduced = analyzer.analyze(&analysis);
                let _ = out.send(Output::Audio(music_link::AudioFrame {
                    version: 1,
                    session: adapter.snapshot.session.clone(),
                    generation: session.generation(),
                    sequence,
                    stream_id: metadata.stream_id,
                    epoch: metadata.epoch,
                    end_frame: metadata.end_frame,
                    sample_rate: rate,
                    device_time: device.clock_seconds(),
                    scope: reduced.scope.to_vec(),
                    spectrum: reduced.spectrum.to_vec(),
                    sides: Vec::new(),
                    visuals: Vec::new(),
                }));
            }
            last_ui = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(stream);
    Ok(())
}

fn publish(
    session: &mut Session,
    adapter: &mut Adapter,
    source: &str,
    config: &Config,
    device: &LiveScalarDevice,
    shared: &Shared,
    out: &mpsc::Sender<Output>,
) -> Result<(), String> {
    if adapter.snapshot.source != source || adapter.snapshot.generation != session.generation() {
        adapter.set_source(source.into());
        let layout = rustel_runtime::ui_events::visual_layout_with_lanes(
            source,
            session.generation(),
            session.active_ui_lanes(),
        )
        .map_err(|e| e.to_string())?;
        adapter.ingest(&serde_json::to_string(&layout).unwrap())?;
    }
    let now = device.clock_seconds();
    let cycle = session.cycle_at_time(now);
    let traces = session.take_schedule_trace_events();
    let batch = rustel_runtime::ui_events::UiEventBatch::from_traces(
        now,
        cycle,
        session.cps(),
        session.generation(),
        adapter.revision.clone(),
        traces.iter().take(256),
        0,
    )
    .map_err(|e| e.to_string())?;
    adapter.ingest(&serde_json::json!({"ui_events":batch}).to_string())?;
    adapter.snapshot.session_file = config.score.to_string_lossy().into_owned();
    adapter.snapshot.output_peak = Some(device.take_levels().peak);
    adapter.snapshot.transport = Some(TransportState {
        paused: shared.paused.load(Ordering::Acquire),
        view_cycle: Some(cycle),
    });
    if let Some(folder) = &config.demo_dir {
        adapter.snapshot.demos = std::fs::read_dir(folder)
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .filter_map(|entry| {
                entry
                    .path()
                    .file_stem()
                    .and_then(|name| name.to_str())
                    .map(str::to_owned)
            })
            .collect();
    }
    let _ = out.send(Output::Snapshot(Box::new(adapter.snapshot.clone())));
    Ok(())
}
