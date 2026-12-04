//! Teste de fumaça do pipeline de áudio real (requer microfone e saída).
//!
//! Roda manualmente: `cargo test -p audiolan-audio -- --ignored --nocapture`
//! (por isso é `#[ignore]`, como o teste e2e de rede — ver AGENTS.md).

use std::time::{Duration, Instant};

use audiolan_audio::AudioEngine;
use audiolan_net::{CmdSender, Command};

/// Drena o receiver tokio (não bloqueante).
fn drain(rx: &mut tokio::sync::mpsc::UnboundedReceiver<Command>) -> Vec<Command> {
    std::iter::from_fn(|| rx.try_recv().ok()).collect()
}

fn count_audio(cmds: &[Command]) -> u32 {
    cmds.iter()
        .filter(|c| matches!(c, Command::SendAudio(_)))
        .count() as u32
}

#[test]
#[ignore = "requer dispositivo de áudio (microfone/saída); rodar manualmente"]
fn capture_encodes_and_sends_frames() {
    let (sink, mut rx) = CmdSender::unbounded();
    let engine = AudioEngine::start(sink).expect("abrir dispositivos de áudio");

    engine.set_muted(false);

    // Áudio ambiente por janela fixa de 6 s → deve produzir frames Opus
    // e o medidor deve ver pelo menos uma amostra com energia.
    let deadline = Instant::now() + Duration::from_secs(6);
    let mut frames = 0u32;
    let mut peak = 0.0f32;
    while Instant::now() < deadline {
        frames += count_audio(&drain(&mut rx));
        peak = peak.max(engine.level());
        std::thread::sleep(Duration::from_millis(50));
    }
    frames += count_audio(&drain(&mut rx));

    println!("frames enviados: {frames}, pico de nível: {peak:.6}");
    assert!(
        frames >= 50,
        "captura deve gerar frames Opus (recebidos: {frames})"
    );
    assert!(
        peak > 0.0,
        "medidor deve reagir ao som ambiente (pico: {peak:.6})"
    );

    // Mudo: o envio deve parar.
    engine.set_muted(true);
    std::thread::sleep(Duration::from_millis(100));
    drain(&mut rx); // zera a fila
    std::thread::sleep(Duration::from_millis(400));
    let while_muted = count_audio(&drain(&mut rx));
    println!("frames com mudo ligado: {while_muted} (esperado 0)");
    assert_eq!(while_muted, 0, "mudo deve parar o envio de frames");

    // Desmuda: volta a enviar.
    engine.set_muted(false);
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut resumed = 0u32;
    while resumed == 0 && Instant::now() < deadline {
        resumed += count_audio(&drain(&mut rx));
        std::thread::sleep(Duration::from_millis(50));
    }
    println!("frames após desmudar: {resumed}");
    assert!(resumed > 0, "desmudar deve retomar o envio");
}
