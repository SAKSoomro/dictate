use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream, StreamConfig};
use std::sync::mpsc::Sender;
use tinyasr::SAMPLE_RATE as TARGET_SR;

/// Events streamed from the live microphone capture to the ASR worker.
pub enum AudioChunk {
    Samples(Vec<f32>),
}

/// Active microphone recording handle (`Send + Sync`). Dropping cleanly stops capture on the
/// dedicated audio host thread.
pub struct MicCapture {
    stop_tx: Option<std::sync::mpsc::Sender<()>>,
}

impl Drop for MicCapture {
    fn drop(&mut self) {
        self.stop_tx.take();
    }
}

/// Simple stateful linear resampler from an arbitrary input sample rate to 16 kHz mono f32.
struct LinearResampler {
    ratio: f64,
    pos: f64,
    prev: f32,
    has_prev: bool,
}

impl LinearResampler {
    fn new(in_rate: u32, out_rate: u32) -> Self {
        Self {
            ratio: f64::from(in_rate) / f64::from(out_rate),
            pos: 0.0,
            prev: 0.0,
            has_prev: false,
        }
    }

    fn push(&mut self, mono: &[f32], out: &mut Vec<f32>) {
        if mono.is_empty() {
            return;
        }
        if (self.ratio - 1.0).abs() < 1e-6 {
            out.extend_from_slice(mono);
            return;
        }
        let len = mono.len() as f64;
        while self.pos < len {
            let idx = self.pos.floor() as isize;
            let frac = (self.pos - idx as f64) as f32;
            let a = if idx < 0 {
                self.prev
            } else {
                mono[idx as usize]
            };
            let b = if idx + 1 < mono.len() as isize {
                mono[(idx + 1) as usize]
            } else {
                a
            };
            out.push(a + (b - a) * frac);
            self.pos += self.ratio;
        }
        self.pos -= len;
        self.prev = *mono.last().unwrap();
        self.has_prev = true;
    }
}

impl MicCapture {
    /// Starts capturing mono 16 kHz audio from the default input microphone on a dedicated thread.
    /// `on_level` receives a normalized `0.0..=1.0` microphone RMS level on each audio callback.
    pub fn start(
        tx: Sender<AudioChunk>,
        on_level: impl FnMut(f32) + Send + 'static,
    ) -> Result<Self, String> {
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<Result<(), String>>(1);
        let (stop_tx, stop_rx) = std::sync::mpsc::channel::<()>();

        std::thread::Builder::new()
            .name("mic-capture".into())
            .spawn(move || {
                match open_mic_stream(tx, on_level) {
                    Ok(stream) => {
                        let _ = ready_tx.send(Ok(()));
                        // Keep `stream` alive until `MicCapture` is dropped.
                        let _ = stop_rx.recv();
                        drop(stream);
                    }
                    Err(err) => {
                        let _ = ready_tx.send(Err(err));
                    }
                }
            })
            .map_err(|e| format!("Failed to spawn microphone thread: {e}"))?;

        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                stop_tx: Some(stop_tx),
            }),
            Ok(Err(err)) => Err(err),
            Err(_) => Err("Microphone thread exited unexpectedly.".into()),
        }
    }
}

fn open_mic_stream(
    tx: Sender<AudioChunk>,
    mut on_level: impl FnMut(f32) + Send + 'static,
) -> Result<Stream, String> {
        let host = cpal::default_host();
        let device = host
            .default_input_device()
            .ok_or_else(|| "No microphone found. Connect a microphone and try again.".to_string())?;

        let supported = device
            .default_input_config()
            .map_err(|e| format!("Microphone config error: {e}"))?;

        let sample_format = supported.sample_format();
        let channels = supported.channels() as usize;
        let in_rate = supported.sample_rate().0;
        let config: StreamConfig = supported.into();

        let mut resampler = LinearResampler::new(in_rate, TARGET_SR);
        let mut mono_buf = Vec::with_capacity(2048);
        let mut out_buf = Vec::with_capacity(1024);

        let err_fn = |err| {
            eprintln!("audio input stream error: {err}");
        };

        let mut process_mono = move |mono: &[f32]| {
            if mono.is_empty() {
                return;
            }
            let sum_sq: f32 = mono.iter().map(|s| s * s).sum();
            let rms = (sum_sq / mono.len() as f32).sqrt();
            // Perceptual boost so normal speech fills ~0.25..0.9 cleanly.
            let level = (rms * 5.5).clamp(0.0, 1.0);
            on_level(level);

            out_buf.clear();
            resampler.push(mono, &mut out_buf);
            if !out_buf.is_empty() {
                let _ = tx.send(AudioChunk::Samples(out_buf.clone()));
            }
        };

        let stream = match sample_format {
            SampleFormat::F32 => device.build_input_stream(
                &config,
                move |data: &[f32], _| {
                    mono_buf.clear();
                    for frame in data.chunks_exact(channels.max(1)) {
                        let sum: f32 = frame.iter().copied().sum();
                        mono_buf.push((sum / frame.len() as f32).clamp(-1.0, 1.0));
                    }
                    process_mono(&mono_buf);
                },
                err_fn,
                None,
            ),
            SampleFormat::I16 => device.build_input_stream(
                &config,
                move |data: &[i16], _| {
                    mono_buf.clear();
                    for frame in data.chunks_exact(channels.max(1)) {
                        let sum: f32 = frame.iter().map(|&s| f32::from(s) / 32768.0).sum();
                        mono_buf.push((sum / frame.len() as f32).clamp(-1.0, 1.0));
                    }
                    process_mono(&mono_buf);
                },
                err_fn,
                None,
            ),
            SampleFormat::U16 => device.build_input_stream(
                &config,
                move |data: &[u16], _| {
                    mono_buf.clear();
                    for frame in data.chunks_exact(channels.max(1)) {
                        let sum: f32 = frame
                            .iter()
                            .map(|&s| (f32::from(s) - 32768.0) / 32768.0)
                            .sum();
                        mono_buf.push((sum / frame.len() as f32).clamp(-1.0, 1.0));
                    }
                    process_mono(&mono_buf);
                },
                err_fn,
                None,
            ),
            other => {
                return Err(format!("Unsupported microphone format: {other:?}"));
            }
        }
        .map_err(|e| format!("Failed to open microphone: {e}"))?;

        stream
            .play()
            .map_err(|e| format!("Failed to start microphone capture: {e}"))?;

        Ok(stream)
}
