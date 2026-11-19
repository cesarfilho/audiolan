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
use cpal::traits::{DeviceTrait, HostTrait};
use cpal::{SampleFormat, Stream, StreamConfig, SupportedStreamConfigRange};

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

/// Engine de áudio completo (captura + reprodução). Some da GUI ao conectar.
pub struct AudioEngine {
    _input: Stream,
    _output: Stream,
    decoder: opus::Decoder,
    buffer: Arc<Mutex<VecDeque<f32>>>,
    primed: Arc<AtomicBool>,
    muted: Arc<AtomicBool>,
    mic_gain: Arc<AtomicU32>,
    out_gain: Arc<AtomicU32>,
    level: Arc<AtomicU32>,
}

impl AudioEngine {
    /// Abre microfone e alto-falante a 48 kHz e começa a capturar.
    /// `sink` é o lado de envio do worker de rede (frames Opus vão para lá).
    pub fn start(sink: CmdSender) -> Result<Self, String> {
        let host = cpal::default_host();
        let input = host
            .default_input_device()
            .ok_or_else(|| "nenhum microfone encontrado".to_string())?;
        let output = host
            .default_output_device()
            .ok_or_else(|| "nenhum dispositivo de saída encontrado".to_string())?;

        let (icfg, ifmt) = pick_48k(input.supported_input_configs(), "entrada")?;
        let (ocfg, ofmt) = pick_48k(output.supported_output_configs(), "saída")?;

        let muted = Arc::new(AtomicBool::new(false));
        let mic_gain = Arc::new(AtomicU32::new(0.7f32.to_bits()));
        let out_gain = Arc::new(AtomicU32::new(0.55f32.to_bits()));
        let level = Arc::new(AtomicU32::new(0f32.to_bits()));
        let buffer = Arc::new(Mutex::new(VecDeque::with_capacity(TARGET_BUFFER * 2)));
        let primed = Arc::new(AtomicBool::new(false));

        let encoder = opus::Encoder::new(SAMPLE_RATE, opus::Channels::Mono, opus::Application::Voip)
            .map_err(|e| format!("encoder opus: {e}"))?;

        let capture = CaptureState {
            pending: Vec::with_capacity(FRAME * 4),
            encoder,
            sink,
            muted: muted.clone(),
            gain: mic_gain.clone(),
            level: level.clone(),
        };
        let input_stream = build_input(&input, &icfg, ifmt, capture)?;
        let output_stream = build_output(&output, &ocfg, ofmt, buffer.clone(), primed.clone(), out_gain.clone())?;

        let decoder =
            opus::Decoder::new(SAMPLE_RATE, opus::Channels::Mono).map_err(|e| format!("decoder opus: {e}"))?;

        Ok(Self {
            _input: input_stream,
            _output: output_stream,
            decoder,
            buffer,
            primed,
            muted,
            mic_gain,
            out_gain,
            level,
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
        f32::from_bits(self.level.load(Relaxed))
    }

    pub fn set_muted(&self, muted: bool) {
        self.muted.store(muted, Relaxed);
    }

    pub fn set_mic_gain(&self, gain: f32) {
        self.mic_gain.store(gain.to_bits(), Relaxed);
    }

    pub fn set_out_gain(&self, gain: f32) {
        self.out_gain.store(gain.to_bits(), Relaxed);
    }
}

// ── captura ───────────────────────────────────────────────────────────

/// Estado movido para dentro do callback de captura do cpal.
struct CaptureState {
    pending: Vec<f32>,
    encoder: opus::Encoder,
    sink: CmdSender,
    muted: Arc<AtomicBool>,
    gain: Arc<AtomicU32>,
    level: Arc<AtomicU32>,
}

impl CaptureState {
    fn drain_frames(&mut self) {
        while self.pending.len() >= FRAME {
            let mut frame: Vec<f32> = self.pending.drain(..FRAME).collect();

            let gain = f32::from_bits(self.gain.load(Relaxed));
            if gain != 1.0 {
                for s in &mut frame {
                    *s *= gain;
                }
            }

            // Medidor: RMS com ganho aplicado, amplificado p/ leitura e limitado.
            let rms = (frame.iter().map(|s| s * s).sum::<f32>() / FRAME as f32).sqrt();
            self.level
                .store((rms * 4.0).clamp(0.0, 1.0).to_bits(), Relaxed);

            if self.muted.load(Relaxed) {
                continue; // mudo: não manda nada (o par toca silêncio)
            }

            // O crate `opus` codifica PCM i16.
            let ints: Vec<i16> = frame
                .iter()
                .map(|&s| (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16)
                .collect();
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
        extend_mono(&mut self.pending, &to_f32_i16(data), channels);
        self.drain_frames();
    }

    fn push_u16(&mut self, data: &[u16], channels: usize) {
        extend_mono(&mut self.pending, &to_f32_u16(data), channels);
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

fn to_f32_i16(data: &[i16]) -> Vec<f32> {
    data.iter().map(|&s| s as f32 / i16::MAX as f32).collect()
}

fn to_f32_u16(data: &[u16]) -> Vec<f32> {
    data.iter().map(|&s| (s as f32 - 32768.0) / 32768.0).collect()
}

fn build_input(
    device: &cpal::Device,
    cfg: &StreamConfig,
    fmt: SampleFormat,
    mut state: CaptureState,
) -> Result<Stream, String> {
    let channels = cfg.channels as usize;
    let on_error = |e| eprintln!("audiolan: stream de entrada: {e}");
    match fmt {
        SampleFormat::F32 => device
            .build_input_stream(cfg, move |d: &[f32], _| state.push_f32(d, channels), on_error, None),
        SampleFormat::I16 => device
            .build_input_stream(cfg, move |d: &[i16], _| state.push_i16(d, channels), on_error, None),
        SampleFormat::U16 => device
            .build_input_stream(cfg, move |d: &[u16], _| state.push_u16(d, channels), on_error, None),
        other => return Err(format!("formato de amostra de entrada não suportado: {other:?}")),
    }
    .map_err(|e| format!("abrir microfone: {e}"))
}

// ── reprodução ────────────────────────────────────────────────────────

fn build_output(
    device: &cpal::Device,
    cfg: &StreamConfig,
    fmt: SampleFormat,
    buffer: Arc<Mutex<VecDeque<f32>>>,
    primed: Arc<AtomicBool>,
    gain: Arc<AtomicU32>,
) -> Result<Stream, String> {
    let channels = cfg.channels as usize;
    let on_error = |e| eprintln!("audiolan: stream de saída: {e}");

    // Jitter buffer: segura frames até atingir o pré-buffer; depois drena
    // em tempo real, aplicando o ganho de saída. (`move`: só um arm roda.)
    let fill_f32 = move |data: &mut [f32]| {
        if !primed.load(Relaxed) {
            data.fill(0.0);
            return;
        }
        let g = f32::from_bits(gain.load(Relaxed));
        let mut buf = buffer.lock().unwrap_or_else(|e| e.into_inner());
        for frame in data.chunks_mut(channels) {
            let s = buf.pop_front().unwrap_or(0.0) * g;
            for v in frame {
                *v = s;
            }
        }
    };

    match fmt {
        SampleFormat::F32 => device.build_output_stream(cfg, move |d: &mut [f32], _| fill_f32(d), on_error, None),
        SampleFormat::I16 => device.build_output_stream(
            cfg,
            move |d: &mut [i16], _| {
                let mut tmp = vec![0f32; d.len()];
                fill_f32(&mut tmp);
                for (o, s) in d.iter_mut().zip(&tmp) {
                    *o = (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
                }
            },
            on_error,
            None,
        ),
        SampleFormat::U16 => device.build_output_stream(
            cfg,
            move |d: &mut [u16], _| {
                let mut tmp = vec![0f32; d.len()];
                fill_f32(&mut tmp);
                for (o, s) in d.iter_mut().zip(&tmp) {
                    *o = ((s.clamp(-1.0, 1.0) * 0.5 + 0.5) * u16::MAX as f32) as u16;
                }
            },
            on_error,
            None,
        ),
        other => return Err(format!("formato de amostra de saída não suportado: {other:?}")),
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
        if r.min_sample_rate().0 > SAMPLE_RATE || r.max_sample_rate().0 < SAMPLE_RATE {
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
    let (_, _, r) = best.ok_or_else(|| format!("dispositivo ({lado}) não suporta {SAMPLE_RATE} Hz"))?;
    let fmt = r.sample_format();
    if !supported_fmt(fmt) {
        return Err(format!("formato de amostra ({lado}) não suportado: {fmt:?}"));
    }
    let cfg: StreamConfig = r.with_sample_rate(cpal::SampleRate(SAMPLE_RATE)).into();
    Ok((cfg, fmt))
}

fn supported_fmt(fmt: SampleFormat) -> bool {
    matches!(fmt, SampleFormat::F32 | SampleFormat::I16 | SampleFormat::U16)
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
}
