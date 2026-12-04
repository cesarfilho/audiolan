//! Chamada local com áudio real e um par que envia um tom baixo.
use std::time::{Duration, Instant};

use audiolan_audio::AudioEngine;
use audiolan_net::{Command, Event, NetHandle, Side};

fn wait_for(handle: &NetHandle, predicate: impl Fn(&Event) -> bool) -> Event {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if let Some(event) = handle.poll().into_iter().find(&predicate) {
            return event;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("evento de chamada não recebido");
}

#[test]
#[ignore = "requer microfone, saída de som e mDNS; usa o microfone por até 6 segundos"]
fn call_transmits_capture_and_plays_remote_audio() {
    let server = NetHandle::spawn(Side::Server);
    wait_for(&server, |event| matches!(event, Event::ServiceActive));
    let client = NetHandle::spawn(Side::Client);
    let Event::PeerFound(peer) = wait_for(&client, |event| matches!(event, Event::PeerFound(_)))
    else {
        unreachable!();
    };
    client.send(Command::Connect(peer.address));
    let Event::IncomingCall(address) =
        wait_for(&server, |event| matches!(event, Event::IncomingCall(_)))
    else {
        unreachable!();
    };
    server.send(Command::AcceptCall(address));
    wait_for(&server, |event| matches!(event, Event::Connected(_)));
    wait_for(&client, |event| matches!(event, Event::Connected(_)));

    let devices = AudioEngine::devices().expect("listar dispositivos");
    let pick = |devices: &[audiolan_audio::AudioDevice], variable| match std::env::var(variable) {
        Ok(id) => Some(
            devices
                .iter()
                .find(|device| device.id == id)
                .unwrap_or_else(|| panic!("dispositivo {id} ausente: {devices:?}"))
                .clone(),
        ),
        Err(_) => devices.iter().find(|device| device.is_default).cloned(),
    };
    let input = pick(&devices.inputs, "AUDIOLAN_TEST_INPUT");
    let output = pick(&devices.outputs, "AUDIOLAN_TEST_OUTPUT");
    println!("Dispositivos: {devices:?}");
    println!("Entrada: {input:?} · Saída: {output:?}");
    let mut audio =
        AudioEngine::start_with_devices(client.sender(), input.as_ref(), output.as_ref())
            .expect("iniciar captura e reprodução");
    std::thread::sleep(Duration::from_millis(350));
    assert!(
        !server
            .poll()
            .iter()
            .any(|event| matches!(event, Event::Audio(_))),
        "microfone deve iniciar mudo"
    );

    let mut encoder = opus::Encoder::new(48_000, opus::Channels::Mono, opus::Application::Voip)
        .expect("criar codificador");
    let mut decoder =
        opus::Decoder::new(48_000, opus::Channels::Mono).expect("criar decodificador");
    let tone: [i16; 960] = std::array::from_fn(|i| {
        (1500.0 * (i as f32 * std::f32::consts::TAU * 500.0 / 48_000.0).sin()) as i16
    });
    let mut encoded = [0; 1275];
    let mut capture_frames = 0;
    let mut remote_frames = 0;
    let mut peak = -120.0_f32;
    audio.set_muted(false);
    for tick in 0..300 {
        if tick < 100 {
            let len = encoder.encode(&tone, &mut encoded).expect("codificar tom");
            server.send(Command::SendAudio(encoded[..len].to_vec()));
        }
        std::thread::sleep(Duration::from_millis(20));
        for event in client.poll() {
            if let Event::Audio(frame) = event {
                audio.play(&frame);
                remote_frames += 1;
            }
        }
        for event in server.poll() {
            if let Event::Audio(frame) = event {
                let mut pcm = [0; 960];
                assert_eq!(
                    decoder
                        .decode(&frame, &mut pcm, false)
                        .expect("decodificar captura"),
                    960
                );
                capture_frames += 1;
            }
        }
        peak = peak.max(audio.analysis().output_rms_dbfs);
    }
    audio.set_muted(true);
    println!("Captura recebida: {capture_frames} quadros. Tom recebido: {remote_frames} quadros. Pico RMS de saída: {peak:.1} dBFS.");
    assert!(remote_frames >= 50, "o tom deve chegar pela rede");
    assert!(
        capture_frames >= 30,
        "a captura deve chegar pela rede após desmutar"
    );
    assert!(peak > -65.0, "o callback de saída deve reproduzir o tom");
}
