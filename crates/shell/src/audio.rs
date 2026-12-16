//! The audio device clocks both review panes. Decode off-thread into a bounded
//! SPSC buffer, and keep allocation, locks and filesystem IO out of the callback.
use crate::worker::{Bus, Message};
use anyhow::{Context, Result, bail, ensure};
use cpal::{
    Device, FromSample, SampleFormat, SizedSample, Stream, StreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use rtrb::{Consumer, Producer, RingBuffer};
use std::{
    io::Read,
    path::PathBuf,
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Default)]
struct Clock {
    played_us: AtomicU64,
    stop: AtomicBool,
    silent: AtomicBool,
}

pub struct Playback {
    clock: Arc<Clock>,
    pub source: PathBuf,
    from: f64,
}
impl Playback {
    pub fn start(source: PathBuf, from: f64, bus: Bus) -> Self {
        let state = Self {
            clock: Arc::default(),
            source: source.clone(),
            from,
        };
        let clock = state.clock.clone();
        thread::spawn(move || {
            let failed = output(source, from, clock.clone()).is_err();
            clock.silent.store(true, Ordering::Release);
            if failed && !clock.stop.load(Ordering::Acquire) {
                bus.send(Message::Info(
                    "Playing without sound. Check your output device, then pause and play again."
                        .into(),
                ));
            }
        });
        state
    }
    pub fn position(&self) -> Option<f64> {
        (!self.clock.silent.load(Ordering::Acquire))
            .then(|| self.from + self.clock.played_us.load(Ordering::Acquire) as f64 / 1e6)
    }
}
impl Drop for Playback {
    fn drop(&mut self) {
        self.clock.stop.store(true, Ordering::Release);
    }
}

fn pull<T: SizedSample + FromSample<f32>>(
    dst: &mut [T],
    channels: usize,
    data: &mut Consumer<f32>,
) -> u64 {
    let mut played = 0;
    for frame in dst.chunks_exact_mut(channels) {
        if data.slots() < channels {
            frame.fill(T::EQUILIBRIUM);
            continue;
        }
        for sample in frame {
            *sample = T::from_sample(data.pop().unwrap_or_default());
        }
        played += 1;
    }
    played
}
fn device_stream<T: SizedSample + FromSample<f32>>(
    device: &Device,
    config: StreamConfig,
    mut data: Consumer<f32>,
    clock: Arc<Clock>,
) -> Result<Stream> {
    let channels = usize::from(config.channels);
    let rate = u64::from(config.sample_rate);
    let failed = clock.clone();
    let mut count = 0;
    let stream = device.build_output_stream(
        config,
        move |dst: &mut [T], info| {
            if clock.stop.load(Ordering::Acquire) {
                dst.fill(T::EQUILIBRIUM);
                return;
            }
            let ts = info.timestamp();
            let latency = ts.playback.duration_since(ts.callback).as_micros() as u64;
            let time = (count * 1_000_000 / rate).saturating_sub(latency);
            clock.played_us.fetch_max(time, Ordering::Release);
            count += pull(dst, channels, &mut data);
        },
        move |_| failed.silent.store(true, Ordering::Release),
        None,
    )?;
    Ok(stream)
}

fn output(path: PathBuf, start: f64, clock: Arc<Clock>) -> Result<()> {
    let device = cpal::default_host()
        .default_output_device()
        .context("Output device unavailable")?;
    let cfg = device.default_output_config()?;
    let rate = cfg.sample_rate();
    let channels = cfg.channels();
    ensure!(
        channels > 0 && channels <= 32 && (8_000..=384_000).contains(&rate),
        "Check the audio device format."
    );
    let (producer, consumer) = RingBuffer::new(rate as usize * channels as usize / 2);
    let stream = match cfg.sample_format() {
        SampleFormat::F32 => device_stream::<f32>(&device, cfg.into(), consumer, clock.clone())?,
        SampleFormat::I16 => device_stream::<i16>(&device, cfg.into(), consumer, clock.clone())?,
        SampleFormat::U16 => device_stream::<u16>(&device, cfg.into(), consumer, clock.clone())?,
        SampleFormat::I32 => device_stream::<i32>(&device, cfg.into(), consumer, clock.clone())?,
        SampleFormat::F64 => device_stream::<f64>(&device, cfg.into(), consumer, clock.clone())?,
        _ => bail!("Select stereo or mono output."),
    };
    if clock.stop.load(Ordering::Acquire) {
        return Ok(());
    }
    let mut decoder = project::ffmpeg()
        .args([
            "-v",
            "error",
            "-nostdin",
            "-protocol_whitelist",
            "file,pipe",
            "-ss",
            &format!("{start:.6}"),
            "-i",
        ])
        .arg(path)
        .args([
            "-vn",
            "-map",
            "0:a:0",
            "-ac",
            &channels.to_string(),
            "-ar",
            &rate.to_string(),
            "-f",
            "f32le",
            "-",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let result = feed(decoder.stdout.take().unwrap(), producer, &clock, || {
        Ok(stream.play()?)
    });
    let _ = decoder.kill();
    let _ = decoder.wait();
    result
}
fn feed(
    mut reader: impl Read,
    mut producer: Producer<f32>,
    clock: &Clock,
    play: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let capacity = producer.slots();
    let mut data = [0u8; 8192];
    let mut buffered = 0;
    let mut start = Some(play);
    let mut last_progress = Instant::now();
    loop {
        if clock.stop.load(Ordering::Acquire) {
            return Ok(());
        }
        ensure!(!clock.silent.load(Ordering::Acquire), "Device stopped.");
        let n = reader.read(&mut data[buffered..])?;
        if n == 0 {
            break;
        }
        let size = buffered + n;
        for bytes in data[..size].as_chunks::<4>().0 {
            let value = f32::from_le_bytes(*bytes).clamp(-1., 1.);
            while producer.push(value).is_err() {
                if clock.stop.load(Ordering::Acquire) {
                    return Ok(());
                }
                ensure!(
                    !clock.silent.load(Ordering::Acquire)
                        && last_progress.elapsed() < Duration::from_secs(2),
                    "Audio output stalled."
                );
                thread::sleep(Duration::from_millis(3));
            }
            if start.is_some() && producer.slots() <= capacity * 3 / 4 {
                start.take().unwrap()()?;
            }
        }
        last_progress = Instant::now();
        buffered = size % 4;
        data.copy_within(size - buffered..size, 0);
    }
    if let Some(start) = start {
        ensure!(producer.slots() < capacity, "This preview has no audio.");
        start()?;
    }
    // Drain the end of the mix and account for the device's output buffer.
    while producer.slots() < capacity
        && last_progress.elapsed() < Duration::from_secs(2)
        && !clock.stop.load(Ordering::Acquire)
        && !clock.silent.load(Ordering::Acquire)
    {
        thread::sleep(Duration::from_millis(3));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stereo_callback_is_frame_aligned_and_does_not_advance_on_underrun() {
        let (mut tx, mut rx) = RingBuffer::new(8);
        for val in [0.2, -0.25, 0.375] {
            tx.push(val).unwrap();
        }
        let mut output = [0_f32; 4];
        assert_eq!(pull(&mut output, 2, &mut rx), 1);
        assert_eq!(output, [0.2, -0.25, 0., 0.]);
        tx.push(-0.375).unwrap();
        assert_eq!(pull(&mut output, 2, &mut rx), 1);
        assert_eq!(output, [0.375, -0.375, 0., 0.]);
    }
    #[test]
    fn wider_device_samples_keep_the_exact_decoded_value() {
        let (mut tx, mut rx) = RingBuffer::new(4);
        for f in [0.2_f32, 0.8_f32] {
            tx.push(f).unwrap();
        }
        let mut wide = [0_f64; 2];
        assert_eq!(pull(&mut wide, 2, &mut rx), 1);
        assert_eq!(wide, [f64::from(0.2_f32), f64::from(0.8_f32)]);
    }
    #[test]
    fn little_endian_audio_is_bounded_and_clipped_without_a_device() -> Result<()> {
        let (tx, mut rx) = RingBuffer::new(16);
        let bytes = [-1.4_f32, 0.25, 0.8, 1.2]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect::<Vec<_>>();
        let mut samples = [0_f32; 4];
        feed(&bytes[..], tx, &Clock::default(), || {
            assert_eq!(pull(&mut samples, 2, &mut rx), 2);
            Ok(())
        })?;
        assert_eq!(samples, [-1., 0.25, 0.8, 1.]);
        Ok(())
    }
}
