use crate::control::Control;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::{Arc, atomic::Ordering};

pub const SCORE: &str = "note(\"c4 e4 g4 c5\").s(\"sine\").gain(0.18)";

pub fn run(control: Arc<Control>) {
    if let Err(error) = output(control.clone()) {
        control.report(format!("Audio error: {error}"));
    }
}

fn output(control: Arc<Control>) -> Result<(), Box<dyn std::error::Error>> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or("No Android audio output")?;
    let supported = device.default_output_config()?;
    let config: cpal::StreamConfig = supported.clone().into();
    let rate = config.sample_rate;
    control.sample_rate.store(rate, Ordering::Relaxed);
    let mut session = rustel_runtime::Session::with_config(
        rustel_runtime::SessionConfig::default()
            .with_sample_rate(rate)
            .with_channels(2),
    )?;
    session.evaluate(SCORE)?;
    // Prototype: evaluate and synthesize two cycles with the real Rustel engine,
    // then loop that PCM. No score evaluation or allocation runs on the callback.
    let pcm = Arc::new(session.render_pcm(4.)?);
    if pcm.len() < 2 {
        return Err("Rustel produced no audio".into());
    }
    let peak = pcm.iter().fold(0f32, |peak, sample| peak.max(sample.abs()));
    if !pcm.iter().all(|sample| sample.is_finite()) || peak < 0.0001 {
        return Err("Rustel produced silent or invalid audio".into());
    }
    log::info!(
        "Rustel PCM ready: {} stereo frames, peak={peak:.4}",
        pcm.len() / 2
    );
    let stream = match supported.sample_format() {
        cpal::SampleFormat::F32 => stream::<f32>(&device, &config, pcm, control.clone())?,
        cpal::SampleFormat::I16 => stream::<i16>(&device, &config, pcm, control.clone())?,
        cpal::SampleFormat::U16 => stream::<u16>(&device, &config, pcm, control.clone())?,
        other => return Err(format!("Unsupported Android audio format: {other}").into()),
    };
    stream.play()?;
    control.report("Audio ready; tap Play");
    while !control.stop.load(Ordering::Acquire) {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    drop(stream);
    Ok(())
}

fn stream<T: cpal::SizedSample + cpal::FromSample<f32>>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    pcm: Arc<Vec<f32>>,
    control: Arc<Control>,
) -> Result<cpal::Stream, cpal::Error> {
    let channels = config.channels as usize;
    let mut cursor = 0usize;
    let mut first = true;
    let mut was_active = false;
    let errors = control.clone();
    device.build_output_stream(
        *config,
        move |out: &mut [T], _| {
            let active = control.active();
            if active != was_active {
                log::info!(
                    "audio_active={active} clock_seconds={:.3}",
                    control.seconds()
                );
                was_active = active;
            }
            if active && first {
                log::info!(
                    "startup_ms={} first_audio_callback",
                    control.started.elapsed().as_millis()
                );
                first = false;
            }
            for frame in out.chunks_mut(channels) {
                for (channel, value) in frame.iter_mut().enumerate() {
                    let sample = if active {
                        pcm[cursor * 2 + channel.min(1)]
                    } else {
                        0.
                    };
                    *value = T::from_sample(sample);
                }
                if active {
                    cursor = (cursor + 1) % (pcm.len() / 2);
                }
            }
            if active {
                control
                    .samples
                    .fetch_add((out.len() / channels) as u64, Ordering::Relaxed);
            }
        },
        move |error| errors.report(format!("Audio stream error: {error}")),
        None,
    )
}
