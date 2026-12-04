//! Checagem local e opt-in de entrada e saída, sem rede nem gravação.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{SampleFormat, Stream};

use crate::{pick_48k, selected_device, AudioDevice, SAMPLE_RATE};

const TONE_FRAMES: usize = SAMPLE_RATE as usize / 4;
const TONE_DRAIN_FRAMES: usize = SAMPLE_RATE as usize / 10;
const TONE_FADE_FRAMES: usize = SAMPLE_RATE as usize / 200;
const TONE_AMPLITUDE: f32 = 0.025;
const TONE_HZ: f32 = 440.0;
const PREVIEW_LIMIT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Default)]
pub struct PreviewSnapshot {
    pub starting: bool,
    pub stopped: bool,
    pub input_error: Option<String>,
    pub output_error: Option<String>,
    pub input_level_dbfs: Option<f32>,
}

struct Shared {
    snapshot: Mutex<PreviewSnapshot>,
    level: AtomicU32,
    output_frames: AtomicUsize,
    input_stream_error: AtomicBool,
    output_stream_error: AtomicBool,
    cancelled: AtomicBool,
    output_done: AtomicBool,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            snapshot: Mutex::new(PreviewSnapshot::default()),
            level: AtomicU32::new(f32::NAN.to_bits()),
            output_frames: AtomicUsize::new(0),
            input_stream_error: AtomicBool::new(false),
            output_stream_error: AtomicBool::new(false),
            cancelled: AtomicBool::new(false),
            output_done: AtomicBool::new(false),
        }
    }
}

/// Handle seguro para a GUI; os streams permanecem na thread proprietária.
#[derive(Clone)]
pub struct PreviewHandle {
    inner: Arc<HandleInner>,
}

struct HandleInner {
    stop: mpsc::Sender<()>,
    shared: Arc<Shared>,
}

impl std::fmt::Debug for PreviewHandle {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PreviewHandle")
            .finish_non_exhaustive()
    }
}

impl PreviewHandle {
    /// Inicia o worker; a abertura dos dispositivos acontece em outra thread.
    /// A ausência de um lado não impede a checagem independente do outro.
    pub fn start(input: Option<AudioDevice>, output: Option<AudioDevice>) -> Result<Self, String> {
        let shared = Arc::new(Shared::default());
        shared.snapshot.lock().unwrap().starting = true;
        let thread_shared = shared.clone();
        let (stop, stop_rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("audiolan-audio-check".into())
            .spawn(move || run_worker(thread_shared, stop_rx, input.as_ref(), output.as_ref()))
            .map_err(|error| format!("iniciar checagem de áudio: {error}"))?;
        Ok(Self {
            inner: Arc::new(HandleInner { stop, shared }),
        })
    }

    pub fn snapshot(&self) -> PreviewSnapshot {
        let mut snapshot = self
            .inner
            .shared
            .snapshot
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let input_failed = self.inner.shared.input_stream_error.load(Relaxed);
        if input_failed {
            self.inner.shared.level.store(f32::NAN.to_bits(), Relaxed);
        }
        let level = f32::from_bits(self.inner.shared.level.load(Relaxed));
        snapshot.input_level_dbfs =
            (level.is_finite() && !snapshot.starting && !snapshot.stopped).then_some(level);
        if input_failed {
            snapshot
                .input_error
                .get_or_insert_with(|| "O stream do microfone foi interrompido.".into());
        }
        if self.inner.shared.output_stream_error.load(Relaxed) {
            snapshot
                .output_error
                .get_or_insert_with(|| "O stream de saída foi interrompido.".into());
        }
        snapshot
    }

    /// Solicita parada. `snapshot().stopped` só fica verdadeiro após soltar os streams.
    pub fn stop(&self) {
        self.inner.shared.cancelled.store(true, Relaxed);
        let _ = self.inner.stop.send(());
    }
}

impl Drop for HandleInner {
    fn drop(&mut self) {
        self.shared.cancelled.store(true, Relaxed);
        let _ = self.stop.send(());
    }
}

struct WorkerCompletion(Arc<Shared>);

impl Drop for WorkerCompletion {
    fn drop(&mut self) {
        let mut snapshot = self.0.snapshot.lock().unwrap_or_else(|e| e.into_inner());
        snapshot.starting = false;
        snapshot.stopped = true;
        snapshot.input_level_dbfs = None;
    }
}

fn run_worker(
    shared: Arc<Shared>,
    stop_rx: mpsc::Receiver<()>,
    input_selection: Option<&AudioDevice>,
    output_selection: Option<&AudioDevice>,
) {
    let _completion = WorkerCompletion(shared.clone());
    let host = cpal::default_host();
    let input_stream = if shared.cancelled.load(Relaxed) {
        None
    } else {
        match open_input(&host, input_selection, shared.clone()) {
            Ok(stream) => Some(stream),
            Err(error) => {
                shared
                    .snapshot
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .input_error = Some(error);
                None
            }
        }
    };
    let mut output_stream = if shared.cancelled.load(Relaxed) {
        None
    } else {
        match open_output(&host, output_selection, shared.clone()) {
            Ok(stream) => Some(stream),
            Err(error) => {
                shared
                    .snapshot
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .output_error = Some(error);
                None
            }
        }
    };
    {
        let mut snapshot = shared.snapshot.lock().unwrap_or_else(|e| e.into_inner());
        snapshot.starting = false;
    }
    // Stream drops happen on this thread, before WorkerCompletion marks stopped.
    let deadline = Instant::now() + PREVIEW_LIMIT;
    while !shared.cancelled.load(Relaxed) && Instant::now() < deadline {
        if shared.output_done.load(Relaxed) {
            output_stream = None;
        }
        if input_stream.is_none() && output_stream.is_none() {
            break;
        }
        match stop_rx.recv_timeout(Duration::from_millis(50)) {
            Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                shared.cancelled.store(true, Relaxed);
                break;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
    drop(input_stream);
    drop(output_stream);
}

fn open_input(
    host: &cpal::Host,
    selection: Option<&AudioDevice>,
    shared: Arc<Shared>,
) -> Result<Stream, String> {
    let device = selected_device(host, selection, true)?
        .ok_or_else(|| "Nenhum microfone encontrado.".to_string())?;
    let (config, format) = pick_48k(device.supported_input_configs(), "entrada")?;
    let on_error = {
        let shared = shared.clone();
        move |_| shared.input_stream_error.store(true, Relaxed)
    };
    let stream = match format {
        SampleFormat::F32 => device.build_input_stream(
            config,
            move |samples: &[f32], _| update_input_level(&shared, samples.iter().copied()),
            on_error,
            None,
        ),
        SampleFormat::I16 => device.build_input_stream(
            config,
            move |samples: &[i16], _| {
                update_input_level(&shared, samples.iter().map(|s| *s as f32 / i16::MAX as f32))
            },
            on_error,
            None,
        ),
        SampleFormat::U16 => device.build_input_stream(
            config,
            move |samples: &[u16], _| {
                update_input_level(
                    &shared,
                    samples.iter().map(|s| (*s as f32 - 32768.0) / 32768.0),
                )
            },
            on_error,
            None,
        ),
        other => return Err(format!("formato de entrada não suportado: {other:?}")),
    }
    .map_err(|error| format!("abrir microfone: {error}"))?;
    stream
        .play()
        .map_err(|error| format!("iniciar microfone: {error}"))?;
    Ok(stream)
}

fn update_input_level(shared: &Shared, samples: impl Iterator<Item = f32>) {
    let (sum, count) = samples.fold((0.0_f32, 0_usize), |(sum, count), sample| {
        (sum + sample * sample, count + 1)
    });
    let rms = (sum / count.max(1) as f32).sqrt();
    let dbfs = if !rms.is_finite() || rms <= 1.0e-6 {
        -120.0
    } else {
        (20.0 * rms.log10()).clamp(-120.0, 0.0)
    };
    shared.level.store(dbfs.to_bits(), Relaxed);
}

fn open_output(
    host: &cpal::Host,
    selection: Option<&AudioDevice>,
    shared: Arc<Shared>,
) -> Result<Stream, String> {
    let device = selected_device(host, selection, false)?
        .ok_or_else(|| "Nenhum dispositivo de saída encontrado.".to_string())?;
    let (config, format) = pick_48k(device.supported_output_configs(), "saída")?;
    let channels = config.channels as usize;
    let on_error = {
        let shared = shared.clone();
        move |_| shared.output_stream_error.store(true, Relaxed)
    };
    let stream = match format {
        SampleFormat::F32 => device.build_output_stream(
            config,
            move |data: &mut [f32], _| fill_tone_as(data, channels, &shared, |sample| sample),
            on_error,
            None,
        ),
        SampleFormat::I16 => device.build_output_stream(
            config,
            move |data: &mut [i16], _| {
                fill_tone_as(data, channels, &shared, |sample| {
                    (sample * i16::MAX as f32) as i16
                })
            },
            on_error,
            None,
        ),
        SampleFormat::U16 => device.build_output_stream(
            config,
            move |data: &mut [u16], _| {
                fill_tone_as(data, channels, &shared, |sample| {
                    ((sample + 1.0) * 0.5 * u16::MAX as f32) as u16
                })
            },
            on_error,
            None,
        ),
        other => return Err(format!("formato de saída não suportado: {other:?}")),
    }
    .map_err(|error| format!("abrir alto-falante: {error}"))?;
    stream
        .play()
        .map_err(|error| format!("iniciar reprodução: {error}"))?;
    Ok(stream)
}

fn fill_tone_as<T: Copy>(
    data: &mut [T],
    channels: usize,
    shared: &Shared,
    encode: impl Fn(f32) -> T,
) {
    for frame in data.chunks_mut(channels.max(1)) {
        let index = shared.output_frames.fetch_add(1, Relaxed);
        let sample = if index < TONE_FRAMES {
            let edge = index.min(TONE_FRAMES - index).min(TONE_FADE_FRAMES) as f32
                / TONE_FADE_FRAMES as f32;
            tone_sample(index) * edge.clamp(0.0, 1.0)
        } else if index < TONE_FRAMES + TONE_DRAIN_FRAMES {
            0.0
        } else {
            shared.output_done.store(true, Relaxed);
            0.0
        };
        frame.fill(encode(sample));
    }
}

fn tone_sample(index: usize) -> f32 {
    (std::f32::consts::TAU * TONE_HZ * index as f32 / SAMPLE_RATE as f32).sin() * TONE_AMPLITUDE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_level_is_unavailable_until_capture_produces_samples() {
        let shared = Shared::default();
        assert_eq!(
            f32::from_bits(shared.level.load(Relaxed)).is_finite(),
            false
        );

        update_input_level(&shared, [0.5_f32].into_iter());

        let measured = f32::from_bits(shared.level.load(Relaxed));
        assert!((measured - -6.0206).abs() < 0.01);
    }

    #[test]
    fn output_check_tone_is_bounded_to_a_short_low_volume_signal() {
        let first = tone_sample(0);
        let peak = (0..TONE_FRAMES)
            .map(|index| tone_sample(index).abs())
            .fold(0.0, f32::max);
        assert_eq!(first, 0.0);
        assert!(peak <= TONE_AMPLITUDE);
        assert!(TONE_FRAMES <= SAMPLE_RATE as usize / 2);
    }
}
