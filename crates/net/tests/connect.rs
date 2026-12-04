//! Teste de integração: server e client no mesmo host.
//!
//! Nota: a descoberta mDNS usa multicast na rede real — em ambiente isolado
//! (CI sem rede) o teste pode falhar no passo de descoberta; por isso o
//! timeout é generoso e o teste é `#[ignore]` por padrão (ver AGENTS.md).

use std::time::{Duration, Instant};

use audiolan_net::{Command, Event, NetHandle, Side};

fn encoded_test_frame(frequency: f32) -> Vec<u8> {
    let mut encoder = opus::Encoder::new(48_000, opus::Channels::Mono, opus::Application::Voip)
        .expect("criar encoder Opus para quadro sintético");
    let samples: Vec<i16> = (0..960)
        .map(|sample| {
            let phase = std::f32::consts::TAU * frequency * sample as f32 / 48_000.0;
            (phase.sin() * 4_000.0) as i16
        })
        .collect();
    let mut packet = vec![0; 1_275];
    let length = encoder
        .encode(&samples, &mut packet)
        .expect("codificar quadro sintético Opus");
    packet.truncate(length);
    packet
}

fn wait_for(handle: &NetHandle, pred: impl Fn(&Event) -> bool, timeout: Duration) -> Option<Event> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        for ev in handle.poll() {
            if pred(&ev) {
                return Some(ev);
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    None
}

#[test]
#[ignore = "requer mDNS multicast na rede local (rodar manualmente)"]
fn server_requires_acceptance_and_supports_accept_reject_and_end() {
    let server = NetHandle::spawn(Side::Server);
    assert!(wait_for(
        &server,
        |e| matches!(e, Event::ServiceActive),
        Duration::from_secs(10)
    )
    .is_some());
    let client = NetHandle::spawn(Side::Client);
    let peer = wait_for(
        &client,
        |e| matches!(e, Event::PeerFound(_)),
        Duration::from_secs(20),
    )
    .and_then(|event| match event {
        Event::PeerFound(peer) => Some(peer),
        _ => None,
    })
    .expect("cliente deve descobrir a sala via mDNS");
    client.send(Command::Connect(peer.address));

    let Some(Event::IncomingCall(address)) = wait_for(
        &server,
        |e| matches!(e, Event::IncomingCall(_)),
        Duration::from_secs(10),
    ) else {
        panic!("servidor deve pedir aceite antes do handshake");
    };
    std::thread::sleep(Duration::from_millis(700));
    assert!(
        !client
            .poll()
            .iter()
            .any(|event| matches!(event, Event::Connected(_))),
        "cliente não pode conectar antes do aceite"
    );

    server.send(Command::AcceptCall(address));
    let server_ok = wait_for(
        &server,
        |e| matches!(e, Event::Connected(_)),
        Duration::from_secs(5),
    );
    let client_ok = wait_for(
        &client,
        |e| matches!(e, Event::Connected(_)),
        Duration::from_secs(5),
    );
    assert!(server_ok.is_some(), "servidor deve conectar após o aceite");
    assert!(
        client_ok.is_some(),
        "cliente deve concluir o handshake após o aceite"
    );

    let client_frame = encoded_test_frame(440.0);
    client.send(Command::SendAudio(client_frame.clone()));
    let received_at_server = wait_for(
        &server,
        |e| matches!(e, Event::Audio(_)),
        Duration::from_secs(5),
    )
    .and_then(|event| match event {
        Event::Audio(frame) => Some(frame),
        _ => None,
    });
    assert_eq!(received_at_server, Some(client_frame));

    let server_frame = encoded_test_frame(660.0);
    server.send(Command::SendAudio(server_frame.clone()));
    let received_at_client = wait_for(
        &client,
        |e| matches!(e, Event::Audio(_)),
        Duration::from_secs(5),
    )
    .and_then(|event| match event {
        Event::Audio(frame) => Some(frame),
        _ => None,
    });
    assert_eq!(received_at_client, Some(server_frame));

    drop(client);
    let ended = wait_for(
        &server,
        |e| matches!(e, Event::CallEnded),
        Duration::from_secs(5),
    );
    assert!(
        ended.is_some(),
        "encerramento intencional deve ser terminal nos dois lados"
    );
    drop(server);

    std::thread::sleep(Duration::from_millis(500));
    let server = NetHandle::spawn(Side::Server);
    assert!(wait_for(
        &server,
        |e| matches!(e, Event::ServiceActive),
        Duration::from_secs(10)
    )
    .is_some());
    let client = NetHandle::spawn(Side::Client);
    let peer = wait_for(
        &client,
        |e| matches!(e, Event::PeerFound(_)),
        Duration::from_secs(20),
    )
    .and_then(|event| match event {
        Event::PeerFound(peer) => Some(peer),
        _ => None,
    })
    .expect("cliente deve descobrir novamente a sala via mDNS");
    client.send(Command::Connect(peer.address));
    let Some(Event::IncomingCall(address)) = wait_for(
        &server,
        |e| matches!(e, Event::IncomingCall(_)),
        Duration::from_secs(10),
    ) else {
        panic!("servidor deve pedir aceite antes do handshake");
    };
    server.send(Command::RejectCall(address));
    let rejected = wait_for(
        &client,
        |e| matches!(e, Event::CallRejected(_)),
        Duration::from_secs(5),
    );
    assert!(
        rejected.is_some(),
        "cliente deve receber uma recusa terminal"
    );
    assert!(
        !client
            .poll()
            .iter()
            .any(|event| matches!(event, Event::Connected(_))),
        "cliente recusado não pode completar o handshake"
    );
    drop(client);
    drop(server);
}
