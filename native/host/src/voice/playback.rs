use anyhow::{Context, Result, bail, ensure};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

pub fn play(wave: Vec<u8>, stop: Arc<AtomicBool>) -> Result<()> {
    let wave = Zeroizing::new(wave);
    ensure!(wave.len() > 44, "This recording has no audio");
    let source_rate = u32::from_le_bytes(wave[24..28].try_into()?);
    let expected =
        Duration::from_secs_f64((wave.len() - 44) as f64 / (2.0 * f64::from(source_rate)));
    let device = cpal::default_host()
        .default_output_device()
        .context("No audio output is available")?;
    let format = device
        .default_output_config()
        .context("Could not open audio output")?;
    let config = format.config();
    ensure!(
        config.sample_rate > 0 && config.channels > 0,
        "The audio output format is unsupported"
    );
    let done = Arc::new(AtomicBool::new(false));
    let failed = Arc::new(AtomicBool::new(false));
    let output = match format.sample_format() {
        SampleFormat::F32 => stream::<f32>(
            &device,
            config,
            wave,
            source_rate,
            done.clone(),
            failed.clone(),
            stop.clone(),
        ),
        SampleFormat::I16 => stream::<i16>(
            &device,
            config,
            wave,
            source_rate,
            done.clone(),
            failed.clone(),
            stop.clone(),
        ),
        SampleFormat::U16 => stream::<u16>(
            &device,
            config,
            wave,
            source_rate,
            done.clone(),
            failed.clone(),
            stop.clone(),
        ),
        _ => bail!("The audio output format is unsupported"),
    }?;
    if stop.load(Ordering::Acquire) {
        return Ok(());
    }
    output.play()?;
    let started = Instant::now();
    while !done.load(Ordering::Acquire) && !stop.load(Ordering::Acquire) {
        ensure!(
            !failed.load(Ordering::Acquire)
                && started.elapsed() <= expected + Duration::from_secs(5),
            "Audio playback was interrupted"
        );
        std::thread::sleep(Duration::from_millis(40));
    }
    Ok(())
}

fn stream<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    wave: Zeroizing<Vec<u8>>,
    source_rate: u32,
    done: Arc<AtomicBool>,
    failed: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
) -> Result<cpal::Stream> {
    let channels = usize::from(config.channels);
    let rate = u64::from(config.sample_rate);
    let mut position = 0_u64;
    let frames = (wave.len() - 44) / 2;
    Ok(device.build_output_stream(
        &config,
        move |buffer: &mut [T], _| {
            if stop.load(Ordering::Acquire) {
                buffer.fill(T::from_sample(0.0));
                return;
            }
            let sample = |index: usize| {
                let offset = 44 + index * 2;
                f32::from(i16::from_le_bytes([wave[offset], wave[offset + 1]])) / 32768.0
            };
            let mut played = false;
            for frame in buffer.chunks_mut(channels) {
                let index = (position / rate) as usize;
                let value = if index < frames {
                    played = true;
                    position += u64::from(source_rate);
                    sample(index)
                } else {
                    0.0
                };
                frame.fill(T::from_sample(value));
            }
            if !played {
                done.store(true, Ordering::Release);
            }
        },
        move |_| failed.store(true, Ordering::Release),
        None,
    )?)
}
