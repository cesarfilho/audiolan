//! Pipeline de áudio do audiolan: captura (cpal) → Opus → rede, e rede → Opus → saída.
//!
//! Tudo roda fora da GUI: os callbacks do `cpal` executam numa thread própria
//! de áudio. A GUI (thread do iced) só:
//! - entrega frames recebidos com [`AudioEngine::play`];
//! - lê o nível do microfone com [`AudioEngine::level`];
//! - ajusta mudo/ganho com os setters (atómicos, nunca bloqueiam).
//!
//! Codec Opus @ 48 kHz mono, frames de 20 ms (960 samples). A saída usa um
//! jitter buffer de ~100 ms contra a variação de chegada dos pacotes UDP.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

use audiolan_net::{CmdSender, Command};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream, StreamConfig, SupportedStreamConfigRange};
use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};

pub mod call;
pub mod preview;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioDevice {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

impl std::fmt::Display for AudioDevice {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.is_default
            && matches!(
                self.name.as_str(),
                "default_input" | "default_output" | "default"
            )
        {
            formatter.write_str("Dispositivo do sistema")
        } else if self.is_default {
            write!(formatter, "{} · padrão", self.name)
        } else {
            formatter.write_str(&self.name)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AudioDeviceList {
    pub inputs: Vec<AudioDevice>,
    pub outputs: Vec<AudioDevice>,
}

/// Taxa do pipeline — Opus fala 8/12/16/24/48 kHz; usamos 48 kHz.
pub const SAMPLE_RATE: u32 = 48_000;

/// Frame de 20 ms @ 48 kHz (padrão de VoIP).
const FRAME: usize = 960;
/// Pré-buffer de saída (100 ms) antes de começar a tocar.
const TARGET_BUFFER: usize = SAMPLE_RATE as usize / 10;
/// Acima de 0,5 s acumulado o atraso não compensa: reseta o buffer.
const MAX_BUFFER: usize = SAMPLE_RATE as usize / 2;
/// Tamanho máximo de pacote Opus (1275 bytes).
const MAX_PACKET: usize = 1275;
const FFT_SIZE: usize = 1024;
const SPECTRUM_BANDS: usize = 64;
const FFT_FLOOR_DBFS: f32 = -120.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnalysisSnapshot {
    pub input_rms_dbfs: f32,
    pub output_rms_dbfs: f32,
    pub input_spectrum_db: [f32; SPECTRUM_BANDS],
    pub output_spectrum_db: [f32; SPECTRUM_BANDS],
    pub phase_difference_deg: Option<f32>,
}

impl Default for AnalysisSnapshot {
    fn default() -> Self {
        Self {
            input_rms_dbfs: FFT_FLOOR_DBFS,
            output_rms_dbfs: FFT_FLOOR_DBFS,
            input_spectrum_db: [FFT_FLOOR_DBFS; SPECTRUM_BANDS],
            output_spectrum_db: [FFT_FLOOR_DBFS; SPECTRUM_BANDS],
            phase_difference_deg: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VoiceControls {
    pub eq_gain_db: [f32; 5],
    pub noise_gate: bool,
    pub noise_gate_threshold_dbfs: f32,
    pub compressor: bool,
    pub compressor_threshold_dbfs: f32,
    pub compressor_ratio: f32,
    pub presence: bool,
    pub presence_gain_db: f32,
}

impl Default for VoiceControls {
    fn default() -> Self {
        Self {
            eq_gain_db: [0.0; 5],
            noise_gate: false,
            noise_gate_threshold_dbfs: -55.0,
            compressor: false,
            compressor_threshold_dbfs: -18.0,
            compressor_ratio: 3.0,
            presence: false,
            presence_gain_db: 3.0,
        }
    }
}

impl VoiceControls {
    fn bounded(self) -> Self {
        Self {
            eq_gain_db: self.eq_gain_db.map(|gain| finite_clamp(gain, -12.0, 12.0)),
            noise_gate_threshold_dbfs: finite_clamp(self.noise_gate_threshold_dbfs, -80.0, -20.0),
            compressor_threshold_dbfs: finite_clamp(self.compressor_threshold_dbfs, -40.0, 0.0),
            compressor_ratio: finite_clamp(self.compressor_ratio, 1.0, 12.0),
            presence_gain_db: finite_clamp(self.presence_gain_db, 0.0, 12.0),
            ..self
        }
    }
}

fn finite_clamp(value: f32, min: f32, max: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        min
    }
}

struct AtomicVoiceControls {
    eq_gain_db: [AtomicU32; 5],
    noise_gate: AtomicBool,
    noise_gate_threshold_dbfs: AtomicU32,
    compressor: AtomicBool,
    compressor_threshold_dbfs: AtomicU32,
    compressor_ratio: AtomicU32,
    presence: AtomicBool,
    presence_gain_db: AtomicU32,
}

impl Default for AtomicVoiceControls {
    fn default() -> Self {
        let controls = VoiceControls::default();
        Self {
            eq_gain_db: std::array::from_fn(|index| {
                AtomicU32::new(controls.eq_gain_db[index].to_bits())
            }),
            noise_gate: AtomicBool::new(controls.noise_gate),
            noise_gate_threshold_dbfs: AtomicU32::new(controls.noise_gate_threshold_dbfs.to_bits()),
            compressor: AtomicBool::new(controls.compressor),
            compressor_threshold_dbfs: AtomicU32::new(controls.compressor_threshold_dbfs.to_bits()),
            compressor_ratio: AtomicU32::new(controls.compressor_ratio.to_bits()),
            presence: AtomicBool::new(controls.presence),
            presence_gain_db: AtomicU32::new(controls.presence_gain_db.to_bits()),
        }
    }
}

impl AtomicVoiceControls {
    fn store(&self, controls: VoiceControls) {
        let controls = controls.bounded();
        for (target, value) in self.eq_gain_db.iter().zip(controls.eq_gain_db) {
            target.store(value.to_bits(), Relaxed);
        }
        self.noise_gate.store(controls.noise_gate, Relaxed);
        self.noise_gate_threshold_dbfs
            .store(controls.noise_gate_threshold_dbfs.to_bits(), Relaxed);
        self.compressor.store(controls.compressor, Relaxed);
        self.compressor_threshold_dbfs
            .store(controls.compressor_threshold_dbfs.to_bits(), Relaxed);
        self.compressor_ratio
            .store(controls.compressor_ratio.to_bits(), Relaxed);
        self.presence.store(controls.presence, Relaxed);
        self.presence_gain_db
            .store(controls.presence_gain_db.to_bits(), Relaxed);
    }

    fn load(&self) -> VoiceControls {
        VoiceControls {
            eq_gain_db: std::array::from_fn(|index| {
                f32::from_bits(self.eq_gain_db[index].load(Relaxed))
            }),
            noise_gate: self.noise_gate.load(Relaxed),
            noise_gate_threshold_dbfs: f32::from_bits(self.noise_gate_threshold_dbfs.load(Relaxed)),
            compressor: self.compressor.load(Relaxed),
            compressor_threshold_dbfs: f32::from_bits(self.compressor_threshold_dbfs.load(Relaxed)),
            compressor_ratio: f32::from_bits(self.compressor_ratio.load(Relaxed)),
            presence: self.presence.load(Relaxed),
            presence_gain_db: f32::from_bits(self.presence_gain_db.load(Relaxed)),
        }
    }
}

struct AtomicAnalysisSnapshot {
    input_rms_dbfs: AtomicU32,
    output_rms_dbfs: AtomicU32,
    input_spectrum_db: [AtomicU32; SPECTRUM_BANDS],
    output_spectrum_db: [AtomicU32; SPECTRUM_BANDS],
    /// NaN encodes `None`; mono capture has no second signal to compare.
    phase_difference_deg: AtomicU32,
}

impl Default for AtomicAnalysisSnapshot {
    fn default() -> Self {
        Self {
            input_rms_dbfs: AtomicU32::new(FFT_FLOOR_DBFS.to_bits()),
            output_rms_dbfs: AtomicU32::new(FFT_FLOOR_DBFS.to_bits()),
            input_spectrum_db: std::array::from_fn(|_| AtomicU32::new(FFT_FLOOR_DBFS.to_bits())),
            output_spectrum_db: std::array::from_fn(|_| AtomicU32::new(FFT_FLOOR_DBFS.to_bits())),
            phase_difference_deg: AtomicU32::new(f32::NAN.to_bits()),
        }
    }
}

impl AtomicAnalysisSnapshot {
    fn store_input(&self, analysis: AnalysisSnapshot) {
        self.input_rms_dbfs
            .store(analysis.input_rms_dbfs.to_bits(), Relaxed);
        for (target, value) in self
            .input_spectrum_db
            .iter()
            .zip(analysis.input_spectrum_db)
        {
            target.store(value.to_bits(), Relaxed);
        }
        self.phase_difference_deg.store(
            analysis.phase_difference_deg.unwrap_or(f32::NAN).to_bits(),
            Relaxed,
        );
    }

    fn store_output(&self, analysis: AnalysisSnapshot) {
        self.output_rms_dbfs
            .store(analysis.output_rms_dbfs.to_bits(), Relaxed);
        for (target, value) in self
            .output_spectrum_db
            .iter()
            .zip(analysis.output_spectrum_db)
        {
            target.store(value.to_bits(), Relaxed);
        }
    }

    fn load(&self) -> AnalysisSnapshot {
        AnalysisSnapshot {
            input_rms_dbfs: f32::from_bits(self.input_rms_dbfs.load(Relaxed)),
            output_rms_dbfs: f32::from_bits(self.output_rms_dbfs.load(Relaxed)),
            input_spectrum_db: std::array::from_fn(|index| {
                f32::from_bits(self.input_spectrum_db[index].load(Relaxed))
            }),
            output_spectrum_db: std::array::from_fn(|index| {
                f32::from_bits(self.output_spectrum_db[index].load(Relaxed))
            }),
            phase_difference_deg: {
                let phase = f32::from_bits(self.phase_difference_deg.load(Relaxed));
                phase.is_finite().then_some(phase)
            },
        }
    }
}

struct SpectrumAnalyzer {
    fft: Arc<dyn Fft<f32>>,
    ring: [f32; FFT_SIZE],
    fft_buffer: [Complex<f32>; FFT_SIZE],
    fft_scratch: Vec<Complex<f32>>,
    hann: [f32; FFT_SIZE],
    hann_sum: f32,
    write_index: usize,
}

impl SpectrumAnalyzer {
    fn new() -> Self {
        let mut planner = FftPlanner::new();
        let hann = std::array::from_fn(|index| {
            0.5 - 0.5 * (std::f32::consts::TAU * index as f32 / (FFT_SIZE - 1) as f32).cos()
        });
        let hann_sum = hann.iter().sum();
        let fft = planner.plan_fft_forward(FFT_SIZE);
        let fft_scratch = vec![Complex::new(0.0, 0.0); fft.get_inplace_scratch_len()];
        Self {
            fft,
            ring: [0.0; FFT_SIZE],
            fft_buffer: [Complex::new(0.0, 0.0); FFT_SIZE],
            fft_scratch,
            hann,
            hann_sum,
            write_index: 0,
        }
    }

    fn analyze(&mut self, samples: &[f32]) -> AnalysisSnapshot {
        if samples.len() == FFT_SIZE {
            self.ring.copy_from_slice(samples);
            self.write_index = 0;
        } else {
            for &sample in samples {
                self.push_sample(sample);
            }
        }
        self.calculate()
    }

    fn analyze_interleaved(&mut self, samples: &[f32], channels: usize) -> AnalysisSnapshot {
        if channels <= 1 {
            return self.analyze(samples);
        }
        for frame in samples.chunks_exact(channels) {
            self.push_sample(frame.iter().sum::<f32>() / channels as f32);
        }
        self.calculate()
    }

    fn push_sample(&mut self, sample: f32) {
        self.ring[self.write_index] = sample;
        self.write_index = (self.write_index + 1) % FFT_SIZE;
    }

    fn calculate(&mut self) -> AnalysisSnapshot {
        for index in 0..FFT_SIZE {
            let sample = self.ring[(self.write_index + index) % FFT_SIZE] * self.hann[index];
            self.fft_buffer[index] = Complex::new(sample, 0.0);
        }
        self.fft
            .process_with_scratch(&mut self.fft_buffer, &mut self.fft_scratch);

        let mut spectrum = [FFT_FLOOR_DBFS; SPECTRUM_BANDS];
        for bin in 1..FFT_SIZE / 2 {
            let magnitude = self.fft_buffer[bin].norm();
            let frequency = bin as f32 * SAMPLE_RATE as f32 / FFT_SIZE as f32;
            let band = frequency_band(frequency);
            let amplitude = (2.0 * magnitude / self.hann_sum).max(1.0e-6);
            let db = (20.0 * amplitude.log10()).clamp(FFT_FLOOR_DBFS, 0.0);
            spectrum[band] = spectrum[band].max(db);
        }

        AnalysisSnapshot {
            input_rms_dbfs: rms_dbfs(&self.ring),
            input_spectrum_db: spectrum,
            ..AnalysisSnapshot::default()
        }
    }
}

#[cfg(test)]
fn analyze_window(samples: &[f32; FFT_SIZE]) -> AnalysisSnapshot {
    SpectrumAnalyzer::new().analyze(samples)
}

fn frequency_band(frequency: f32) -> usize {
    if frequency <= 20.0 {
        return 0;
    }
    let octave_span = (20_000.0_f32 / 20.0).log2();
    (((frequency / 20.0).log2() / octave_span * SPECTRUM_BANDS as f32).floor() as usize)
        .min(SPECTRUM_BANDS - 1)
}

fn rms_dbfs(samples: &[f32]) -> f32 {
    let rms = (samples.iter().map(|sample| sample * sample).sum::<f32>()
        / samples.len().max(1) as f32)
        .sqrt();
    if !rms.is_finite() || rms <= 1.0e-6 {
        FFT_FLOOR_DBFS
    } else {
        (20.0 * rms.log10()).clamp(FFT_FLOOR_DBFS, 0.0)
    }
}

#[derive(Clone, Copy)]
struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
    gain_db: f32,
}

impl Default for Biquad {
    fn default() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            z1: 0.0,
            z2: 0.0,
            gain_db: 0.0,
        }
    }
}

impl Biquad {
    fn configure_peaking(&mut self, frequency: f32, q: f32, gain_db: f32) {
        if (gain_db - self.gain_db).abs() < 0.01 {
            return;
        }
        self.gain_db = gain_db;
        if gain_db.abs() < 0.01 {
            self.b0 = 1.0;
            self.b1 = 0.0;
            self.b2 = 0.0;
            self.a1 = 0.0;
            self.a2 = 0.0;
            return;
        }
        let a = 10.0_f32.powf(gain_db / 40.0);
        let omega = std::f32::consts::TAU * frequency / SAMPLE_RATE as f32;
        let alpha = omega.sin() / (2.0 * q);
        let cos = omega.cos();
        let a0 = 1.0 + alpha / a;
        self.b0 = (1.0 + alpha * a) / a0;
        self.b1 = (-2.0 * cos) / a0;
        self.b2 = (1.0 - alpha * a) / a0;
        self.a1 = (-2.0 * cos) / a0;
        self.a2 = (1.0 - alpha / a) / a0;
    }

    fn process(&mut self, sample: f32) -> f32 {
        let output = self.b0 * sample + self.z1;
        self.z1 = self.b1 * sample - self.a1 * output + self.z2;
        self.z2 = self.b2 * sample - self.a2 * output;
        output
    }
}

struct VoiceProcessor {
    bands: [Biquad; 5],
    presence: Biquad,
    gate_gain: f32,
    compression_gain: f32,
}

impl Default for VoiceProcessor {
    fn default() -> Self {
        Self {
            bands: [Biquad::default(); 5],
            presence: Biquad::default(),
            gate_gain: 1.0,
            compression_gain: 1.0,
        }
    }
}

impl VoiceProcessor {
    fn process(&mut self, samples: &mut [f32], controls: VoiceControls) {
        let controls = controls.bounded();
        const FREQUENCIES: [f32; 5] = [80.0, 250.0, 1_000.0, 4_000.0, 12_000.0];
        for (band, (&frequency, &gain)) in self
            .bands
            .iter_mut()
            .zip(FREQUENCIES.iter().zip(&controls.eq_gain_db))
        {
            band.configure_peaking(frequency, 1.0, gain);
        }
        self.presence.configure_peaking(
            3_200.0,
            0.7,
            if controls.presence {
                controls.presence_gain_db
            } else {
                0.0
            },
        );

        let level_dbfs = rms_dbfs(samples);
        let target_gate_gain =
            if controls.noise_gate && level_dbfs < controls.noise_gate_threshold_dbfs {
                0.0
            } else {
                1.0
            };
        let target_compression_gain =
            if controls.compressor && level_dbfs > controls.compressor_threshold_dbfs {
                let compressed = controls.compressor_threshold_dbfs
                    + (level_dbfs - controls.compressor_threshold_dbfs) / controls.compressor_ratio;
                10.0_f32.powf((compressed - level_dbfs) / 20.0)
            } else {
                1.0
            };
        for sample in samples {
            self.gate_gain += (target_gate_gain - self.gate_gain) * 0.0042;
            self.compression_gain += (target_compression_gain - self.compression_gain) * 0.0042;
            let mut output = *sample;
            for band in &mut self.bands {
                output = band.process(output);
            }
            output = self.presence.process(output) * self.gate_gain * self.compression_gain;
            *sample = if output.is_finite() {
                output.clamp(-1.0, 1.0)
            } else {
                0.0
            };
        }
    }
}

struct AudioState {
    cancelled: AtomicBool,
    muted: AtomicBool,
    mic_gain: AtomicU32,
    out_gain: AtomicU32,
    level: AtomicU32,
    voice_controls: AtomicVoiceControls,
    analysis: AtomicAnalysisSnapshot,
}

impl Default for AudioState {
    fn default() -> Self {
        Self {
            cancelled: AtomicBool::new(false),
            muted: AtomicBool::new(true),
            mic_gain: AtomicU32::new(0.7f32.to_bits()),
            out_gain: AtomicU32::new(0.55f32.to_bits()),
            level: AtomicU32::new(0f32.to_bits()),
            voice_controls: AtomicVoiceControls::default(),
            analysis: AtomicAnalysisSnapshot::default(),
        }
    }
}

/// Engine de áudio completo (captura + reprodução).
pub struct AudioEngine {
    _input: Stream,
    _output: Stream,
    decoder: opus::Decoder,
    buffer: Arc<Mutex<VecDeque<f32>>>,
    primed: Arc<AtomicBool>,
    state: Arc<AudioState>,
}

fn selected_device(
    host: &cpal::Host,
    selection: Option<&AudioDevice>,
    input: bool,
) -> Result<Option<cpal::Device>, String> {
    let Some(selection) = selection else {
        return Ok(if input {
            host.default_input_device()
        } else {
            host.default_output_device()
        });
    };
    let id = selection
        .id
        .parse::<cpal::DeviceId>()
        .map_err(|_| "a seleção do dispositivo de áudio é inválida".to_string())?;
    host.device_by_id(&id).map(Some).ok_or_else(|| {
        format!(
            "O dispositivo {} não está mais disponível. Atualize a lista.",
            selection.name
        )
    })
}

fn describe_devices(
    devices: impl Iterator<Item = cpal::Device>,
    default: Option<cpal::Device>,
) -> Vec<AudioDevice> {
    let default_id = default.as_ref().and_then(|device| device.id().ok());
    devices
        .filter_map(|device| {
            let id = device.id().ok()?;
            #[cfg(target_os = "linux")]
            if id.host() == cpal::HostId::Alsa
                && (id.id() == "null" || id.id().starts_with("surround"))
            {
                // PCM virtuais de descarte e roteamento multicanal não são
                // úteis para chamadas. A saída física continua selecionável.
                return None;
            }
            let is_default = default_id.as_ref() == Some(&id);
            let name = device.description().map_or_else(
                |_| id.to_string(),
                |description| description.name().to_owned(),
            );
            Some(AudioDevice {
                id: id.to_string(),
                name,
                is_default,
            })
        })
        .collect()
}

impl AudioEngine {
    /// Lista os dispositivos de entrada e saída disponíveis no host padrão.
    pub fn devices() -> Result<AudioDeviceList, String> {
        let host = cpal::default_host();
        let inputs = host
            .input_devices()
            .map_err(|e| format!("listar microfones: {e}"))?;
        let outputs = host
            .output_devices()
            .map_err(|e| format!("listar saídas de áudio: {e}"))?;
        Ok(AudioDeviceList {
            inputs: describe_devices(inputs, host.default_input_device()),
            outputs: describe_devices(outputs, host.default_output_device()),
        })
    }

    /// Abre microfone e alto-falante a 48 kHz e começa a capturar.
    /// `sink` é o lado de envio do worker de rede (frames Opus vão para lá).
    pub fn start(sink: CmdSender) -> Result<Self, String> {
        Self::start_with_devices(sink, None, None)
    }

    /// Abre dispositivos explicitamente escolhidos; `None` usa o padrão do sistema.
    pub fn start_with_devices(
        sink: CmdSender,
        input_device: Option<&AudioDevice>,
        output_device: Option<&AudioDevice>,
    ) -> Result<Self, String> {
        Self::start_with_state(sink, input_device, output_device, Arc::default())
    }

    fn start_with_state(
        sink: CmdSender,
        input_device: Option<&AudioDevice>,
        output_device: Option<&AudioDevice>,
        state: Arc<AudioState>,
    ) -> Result<Self, String> {
        let host = cpal::default_host();
        let input = selected_device(&host, input_device, true)?
            .ok_or_else(|| "nenhum microfone encontrado".to_string())?;
        let output = selected_device(&host, output_device, false)?
            .ok_or_else(|| "nenhum dispositivo de saída encontrado".to_string())?;

        let (icfg, ifmt) = pick_48k(input.supported_input_configs(), "entrada")?;
        let (ocfg, ofmt) = pick_48k(output.supported_output_configs(), "saída")?;

        check_open_cancelled(&state)?;
        let buffer = Arc::new(Mutex::new(VecDeque::with_capacity(TARGET_BUFFER * 2)));
        let primed = Arc::new(AtomicBool::new(false));

        let encoder =
            opus::Encoder::new(SAMPLE_RATE, opus::Channels::Mono, opus::Application::Voip)
                .map_err(|e| format!("encoder opus: {e}"))?;

        let capture = CaptureState {
            pending: Vec::with_capacity(FRAME * 4),
            encoder,
            sink,
            state: state.clone(),
            processor: VoiceProcessor::default(),
            analyzer: SpectrumAnalyzer::new(),
        };
        let input_stream = build_input(&input, icfg, ifmt, capture)?;
        check_open_cancelled(&state)?;
        let output_stream = build_output(
            &output,
            ocfg,
            ofmt,
            buffer.clone(),
            primed.clone(),
            state.clone(),
        )?;

        let decoder = opus::Decoder::new(SAMPLE_RATE, opus::Channels::Mono)
            .map_err(|e| format!("decoder opus: {e}"))?;
        check_open_cancelled(&state)?;
        output_stream
            .play()
            .map_err(|e| format!("iniciar reprodução: {e}"))?;
        check_open_cancelled(&state)?;
        input_stream
            .play()
            .map_err(|e| format!("iniciar captura: {e}"))?;

        Ok(Self {
            _input: input_stream,
            _output: output_stream,
            decoder,
            buffer,
            primed,
            state,
        })
    }

    /// Entrega um frame Opus recebido da rede (joga fora se estiver corrompido).
    pub fn play(&mut self, frame: &[u8]) {
        // O crate `opus` fala PCM i16; convertemos p/ f32 p/ o buffer de saída.
        let mut pcm = [0i16; FRAME];
        let Ok(n) = self.decoder.decode(frame, &mut pcm, false) else {
            return; // UDP: frame perdido/corrompido é tolerado em silêncio
        };
        let mut buf = self.buffer.lock().unwrap_or_else(|e| e.into_inner());
        if buf.len() >= MAX_BUFFER {
            buf.clear(); // atraso explodiu (ex.: rede congelou e destravou)
        }
        buf.extend(pcm[..n].iter().map(|&s| s as f32 / i16::MAX as f32));
        if buf.len() >= TARGET_BUFFER {
            self.primed.store(true, Relaxed);
        }
    }

    /// Nível do microfone (0.0..=1.0, RMS com ganho aplicado e limitado).
    pub fn level(&self) -> f32 {
        f32::from_bits(self.state.level.load(Relaxed))
    }

    pub fn set_muted(&self, muted: bool) {
        self.state.muted.store(muted, Relaxed);
    }

    pub fn set_mic_gain(&self, gain: f32) {
        self.state.mic_gain.store(gain.to_bits(), Relaxed);
    }

    pub fn set_out_gain(&self, gain: f32) {
        self.state.out_gain.store(gain.to_bits(), Relaxed);
    }

    pub fn set_voice_controls(&self, controls: VoiceControls) {
        self.state.voice_controls.store(controls);
    }

    pub fn analysis(&self) -> AnalysisSnapshot {
        self.state.analysis.load()
    }
}

fn check_open_cancelled(state: &AudioState) -> Result<(), String> {
    if state.cancelled.load(Relaxed) {
        return Err("abertura de áudio cancelada".into());
    }
    Ok(())
}

// ── captura ───────────────────────────────────────────────────────────

/// Estado movido para dentro do callback de captura do cpal.
struct CaptureState {
    pending: Vec<f32>,
    encoder: opus::Encoder,
    sink: CmdSender,
    state: Arc<AudioState>,
    processor: VoiceProcessor,
    analyzer: SpectrumAnalyzer,
}

impl CaptureState {
    fn drain_frames(&mut self) {
        while self.pending.len() >= FRAME {
            let mut frame = [0.0_f32; FRAME];
            frame.copy_from_slice(&self.pending[..FRAME]);
            self.pending.drain(..FRAME);

            let gain = f32::from_bits(self.state.mic_gain.load(Relaxed));
            if gain != 1.0 {
                for s in &mut frame {
                    *s *= gain;
                }
            }

            self.processor
                .process(&mut frame, self.state.voice_controls.load());
            let analyzed = self.analyzer.analyze(&frame);
            self.state.analysis.store_input(analyzed);

            // Medidor: RMS com ganho/processamento aplicado e limitado.
            let rms = (frame.iter().map(|s| s * s).sum::<f32>() / FRAME as f32).sqrt();
            self.state
                .level
                .store((rms * 4.0).clamp(0.0, 1.0).to_bits(), Relaxed);

            if self.state.muted.load(Relaxed) || self.state.cancelled.load(Relaxed) {
                continue; // mudo: não manda nada (o par toca silêncio)
            }

            // O crate `opus` codifica PCM i16.
            let ints: [i16; FRAME] = frame.map(|s| (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16);
            let mut out = [0u8; MAX_PACKET];
            if let Ok(n) = self.encoder.encode(&ints, &mut out) {
                self.sink.send(Command::SendAudio(out[..n].to_vec()));
            }
        }
    }

    fn push_f32(&mut self, data: &[f32], channels: usize) {
        extend_mono(&mut self.pending, data, channels);
        self.drain_frames();
    }

    fn push_i16(&mut self, data: &[i16], channels: usize) {
        extend_mono_from(&mut self.pending, data, channels, |sample| {
            *sample as f32 / i16::MAX as f32
        });
        self.drain_frames();
    }

    fn push_u16(&mut self, data: &[u16], channels: usize) {
        extend_mono_from(&mut self.pending, data, channels, |sample| {
            (*sample as f32 - 32768.0) / 32768.0
        });
        self.drain_frames();
    }
}

/// Junta (e faz downmix p/ mono se o dispositivo só tiver estéreo).
fn extend_mono(pending: &mut Vec<f32>, data: &[f32], channels: usize) {
    if channels <= 1 {
        pending.extend_from_slice(data);
        return;
    }
    for frame in data.chunks_exact(channels) {
        pending.push(frame.iter().sum::<f32>() / channels as f32);
    }
}

fn extend_mono_from<T>(
    pending: &mut Vec<f32>,
    data: &[T],
    channels: usize,
    convert: impl Fn(&T) -> f32,
) {
    if channels <= 1 {
        pending.extend(data.iter().map(convert));
        return;
    }
    for frame in data.chunks_exact(channels) {
        pending.push(frame.iter().map(&convert).sum::<f32>() / channels as f32);
    }
}

fn build_input(
    device: &cpal::Device,
    cfg: StreamConfig,
    fmt: SampleFormat,
    mut state: CaptureState,
) -> Result<Stream, String> {
    let channels = cfg.channels as usize;
    let on_error = |e| eprintln!("audiolan: stream de entrada: {e}");
    match fmt {
        SampleFormat::F32 => device.build_input_stream(
            cfg,
            move |d: &[f32], _| state.push_f32(d, channels),
            on_error,
            None,
        ),
        SampleFormat::I16 => device.build_input_stream(
            cfg,
            move |d: &[i16], _| state.push_i16(d, channels),
            on_error,
            None,
        ),
        SampleFormat::U16 => device.build_input_stream(
            cfg,
            move |d: &[u16], _| state.push_u16(d, channels),
            on_error,
            None,
        ),
        other => {
            return Err(format!(
                "formato de amostra de entrada não suportado: {other:?}"
            ))
        }
    }
    .map_err(|e| format!("abrir microfone: {e}"))
}

// ── reprodução ────────────────────────────────────────────────────────

fn build_output(
    device: &cpal::Device,
    cfg: StreamConfig,
    fmt: SampleFormat,
    buffer: Arc<Mutex<VecDeque<f32>>>,
    primed: Arc<AtomicBool>,
    state: Arc<AudioState>,
) -> Result<Stream, String> {
    const MAX_OUTPUT_BUFFER_FRAMES: usize = 8_192;
    let channels = cfg.channels as usize;
    let on_error = |e| eprintln!("audiolan: stream de saída: {e}");

    // Jitter buffer: segura frames até atingir o pré-buffer; depois drena
    // em tempo real, aplicando o ganho de saída. (`move`: só um arm roda.)
    let mut analyzer = SpectrumAnalyzer::new();
    let mut fill_f32 = move |data: &mut [f32]| {
        if !primed.load(Relaxed) {
            data.fill(0.0);
        } else {
            let g = f32::from_bits(state.out_gain.load(Relaxed));
            let mut buf = buffer.lock().unwrap_or_else(|e| e.into_inner());
            for frame in data.chunks_mut(channels) {
                let sample = buf.pop_front().unwrap_or(0.0) * g;
                frame.fill(sample);
            }
        }
        let measured = analyzer.analyze_interleaved(data, channels);
        state.analysis.store_output(AnalysisSnapshot {
            output_rms_dbfs: measured.input_rms_dbfs,
            output_spectrum_db: measured.input_spectrum_db,
            ..AnalysisSnapshot::default()
        });
    };

    match fmt {
        SampleFormat::F32 => {
            device.build_output_stream(cfg, move |d: &mut [f32], _| fill_f32(d), on_error, None)
        }
        SampleFormat::I16 => device.build_output_stream(
            cfg,
            {
                let mut tmp = vec![0.0_f32; MAX_OUTPUT_BUFFER_FRAMES * channels];
                move |d: &mut [i16], _| {
                    let mut offset = 0;
                    while offset < d.len() {
                        let length = (d.len() - offset).min(tmp.len());
                        let output = &mut d[offset..offset + length];
                        let scratch = &mut tmp[..length];
                        fill_f32(scratch);
                        for (out, sample) in output.iter_mut().zip(scratch) {
                            *out = (sample.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
                        }
                        offset += length;
                    }
                }
            },
            on_error,
            None,
        ),
        SampleFormat::U16 => device.build_output_stream(
            cfg,
            {
                let mut tmp = vec![0.0_f32; MAX_OUTPUT_BUFFER_FRAMES * channels];
                move |d: &mut [u16], _| {
                    let mut offset = 0;
                    while offset < d.len() {
                        let length = (d.len() - offset).min(tmp.len());
                        let output = &mut d[offset..offset + length];
                        let scratch = &mut tmp[..length];
                        fill_f32(scratch);
                        for (out, sample) in output.iter_mut().zip(scratch) {
                            *out = ((sample.clamp(-1.0, 1.0) * 0.5 + 0.5) * u16::MAX as f32) as u16;
                        }
                        offset += length;
                    }
                }
            },
            on_error,
            None,
        ),
        other => {
            return Err(format!(
                "formato de amostra de saída não suportado: {other:?}"
            ))
        }
    }
    .map_err(|e| format!("abrir alto-falante: {e}"))
}

// ── negociação de configuração ────────────────────────────────────────

/// Escolhe uma configuração que suporte 48 kHz (prefere mono e formato
/// conhecido) e fixa a taxa.
fn pick_48k(
    ranges: Result<impl Iterator<Item = SupportedStreamConfigRange>, impl std::fmt::Display>,
    lado: &str,
) -> Result<(StreamConfig, SampleFormat), String> {
    let ranges = ranges.map_err(|e| format!("configurações de áudio ({lado}): {e}"))?;
    // Escolha em ordem de preferência: (mono?, formato suportado?)
    let mut best: Option<(bool, bool, SupportedStreamConfigRange)> = None;
    for r in ranges {
        if r.min_sample_rate() > SAMPLE_RATE || r.max_sample_rate() < SAMPLE_RATE {
            continue;
        }
        let key = (r.channels() == 1, supported_fmt(r.sample_format()));
        let better = match &best {
            None => true,
            Some((pm, pf, _)) => (key.0, key.1) > (*pm, *pf),
        };
        if better {
            best = Some((key.0, key.1, r));
        }
        if key == (true, true) {
            break; // perfeito: mono + formato suportado
        }
    }
    let (_, _, r) =
        best.ok_or_else(|| format!("dispositivo ({lado}) não suporta {SAMPLE_RATE} Hz"))?;
    let fmt = r.sample_format();
    if !supported_fmt(fmt) {
        return Err(format!(
            "formato de amostra ({lado}) não suportado: {fmt:?}"
        ));
    }
    let cfg: StreamConfig = r.with_sample_rate(SAMPLE_RATE).into();
    Ok((cfg, fmt))
}

fn supported_fmt(fmt: SampleFormat) -> bool {
    matches!(
        fmt,
        SampleFormat::F32 | SampleFormat::I16 | SampleFormat::U16
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Roundtrip Opus puro (sem dispositivo de áudio): codifica um seno de
    /// 20 ms e garante que o decodificado preserva o sinal.
    #[test]
    fn opus_roundtrip_preserves_signal() {
        let mut enc =
            opus::Encoder::new(SAMPLE_RATE, opus::Channels::Mono, opus::Application::Voip).unwrap();
        let mut dec = opus::Decoder::new(SAMPLE_RATE, opus::Channels::Mono).unwrap();

        let pcm: Vec<i16> = (0..FRAME)
            .map(|i| ((i as f32 * 0.1).sin() * 0.5 * i16::MAX as f32) as i16)
            .collect();
        let mut out = [0u8; MAX_PACKET];
        let n = enc.encode(&pcm, &mut out).unwrap();

        let mut decoded = [0i16; FRAME];
        let m = dec.decode(&out[..n], &mut decoded, false).unwrap();
        assert_eq!(m, FRAME);

        // Correlação interna deve ser positiva e forte (sinal preservado).
        let dot: i64 = pcm
            .iter()
            .zip(&decoded)
            .map(|(a, b)| *a as i64 * *b as i64)
            .sum();
        assert!(dot > 0, "sinal preservado após roundtrip");
    }

    #[test]
    fn analysis_silence_has_a_finite_floor_in_the_analyzer() {
        let silence = [0.0; 1024];
        let analysis = analyze_window(&silence);

        assert_eq!(analysis.input_rms_dbfs, -120.0);
        assert!(analysis
            .input_spectrum_db
            .iter()
            .all(|value| *value == -120.0));
        assert_eq!(analysis.phase_difference_deg, None);
    }

    #[test]
    fn mono_fft_does_not_claim_relative_phase_without_a_reference_signal() {
        let tone: [f32; 1024] = std::array::from_fn(|index| {
            (std::f32::consts::TAU * 21.0 * index as f32 / 1024.0).cos() * 0.5
        });

        assert_eq!(analyze_window(&tone).phase_difference_deg, None);
    }

    #[test]
    fn analysis_snapshot_publishes_both_audio_directions() {
        let shared = AtomicAnalysisSnapshot::default();
        let input = AnalysisSnapshot {
            input_rms_dbfs: -18.0,
            input_spectrum_db: [-30.0; SPECTRUM_BANDS],
            phase_difference_deg: Some(45.0),
            ..AnalysisSnapshot::default()
        };
        let output = AnalysisSnapshot {
            output_rms_dbfs: -24.0,
            output_spectrum_db: [-36.0; SPECTRUM_BANDS],
            ..AnalysisSnapshot::default()
        };
        shared.store_input(input);
        shared.store_output(output);

        let snapshot = shared.load();
        assert_eq!(snapshot.input_rms_dbfs, -18.0);
        assert_eq!(snapshot.output_rms_dbfs, -24.0);
        assert_eq!(snapshot.input_spectrum_db[12], -30.0);
        assert_eq!(snapshot.output_spectrum_db[48], -36.0);
        assert_eq!(snapshot.phase_difference_deg, Some(45.0));
    }

    #[test]
    fn analysis_one_kilohertz_tone_peaks_in_the_matching_spectrum_band() {
        let tone: [f32; 1024] = std::array::from_fn(|index| {
            (std::f32::consts::TAU * 21.0 * index as f32 / 1024.0).cos() * 0.5
        });
        let analysis = analyze_window(&tone);
        let peak = analysis
            .input_spectrum_db
            .iter()
            .enumerate()
            .max_by(|left, right| left.1.total_cmp(right.1))
            .map(|(index, _)| index)
            .unwrap();
        let expected = frequency_band(21.0 * SAMPLE_RATE as f32 / 1024.0);

        assert!(
            peak.abs_diff(expected) <= 1,
            "peak band {peak}, expected {expected}"
        );
        assert!(analysis.input_rms_dbfs < 0.0);
        assert_eq!(analysis.phase_difference_deg, None);
    }

    #[test]
    fn analysis_downmixes_stereo_output_before_fft() {
        let stereo: Vec<f32> = (0..FFT_SIZE)
            .flat_map(|index| {
                let sample = (std::f32::consts::TAU * 21.0 * index as f32 / FFT_SIZE as f32).sin();
                [sample * 0.5, sample * 0.5]
            })
            .collect();
        let mut analyzer = SpectrumAnalyzer::new();
        let analysis = analyzer.analyze_interleaved(&stereo, 2);
        let peak = analysis
            .input_spectrum_db
            .iter()
            .copied()
            .fold(FFT_FLOOR_DBFS, f32::max);

        assert!(
            peak > -12.0,
            "duplicated mono remains visible in the spectrum"
        );
        assert_eq!(analysis.phase_difference_deg, None);
    }

    #[test]
    fn voice_processing_is_unity_when_all_controls_are_bypassed() {
        let original: [f32; FRAME] = std::array::from_fn(|index| {
            (std::f32::consts::TAU * 440.0 * index as f32 / SAMPLE_RATE as f32).sin() * 0.4
        });
        let mut processed = original;
        VoiceProcessor::default().process(&mut processed, VoiceControls::default());

        assert_eq!(processed, original);
    }

    #[test]
    fn enabled_voice_processing_keeps_output_in_a_safe_range() {
        let mut processor = VoiceProcessor::default();
        let controls = VoiceControls {
            eq_gain_db: [12.0; 5],
            noise_gate: true,
            compressor: true,
            presence: true,
            ..VoiceControls::default()
        };
        let mut signal = [1.5_f32; FRAME];
        processor.process(&mut signal, controls);

        assert!(signal
            .iter()
            .all(|sample| sample.is_finite() && sample.abs() <= 1.0));
    }

    #[test]
    fn live_voice_controls_are_clamped_before_the_audio_callback_reads_them() {
        let shared = AtomicVoiceControls::default();
        shared.store(VoiceControls {
            eq_gain_db: [20.0, -20.0, f32::NAN, 0.0, 6.0],
            compressor_ratio: 30.0,
            presence_gain_db: 15.0,
            ..VoiceControls::default()
        });
        let read = shared.load();

        assert_eq!(read.eq_gain_db, [12.0, -12.0, -12.0, 0.0, 6.0]);
        assert_eq!(read.compressor_ratio, 12.0);
        assert_eq!(read.presence_gain_db, 12.0);
    }

    #[test]
    fn noise_gate_reduces_a_quiet_frame_without_an_instant_click() {
        let mut processor = VoiceProcessor::default();
        let controls = VoiceControls {
            noise_gate: true,
            noise_gate_threshold_dbfs: -30.0,
            ..VoiceControls::default()
        };
        let mut signal = [0.01_f32; FRAME];
        processor.process(&mut signal, controls);

        assert!(
            signal[0] > 0.005,
            "gate should ramp instead of cutting the first sample"
        );
        assert!(
            signal[FRAME - 1] < 0.002,
            "gate output was {}",
            signal[FRAME - 1]
        );
    }
}
