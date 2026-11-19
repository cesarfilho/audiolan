//! Teste de integração: server e client no mesmo host.
//!
//! Nota: a descoberta mDNS usa multicast na rede real — em ambiente isolado
//! (CI sem rede) o teste pode falhar no passo de descoberta; por isso o
//! timeout é generoso e o teste é `#[ignore]` por padrão (ver AGENTS.md).

use std::time::{Duration, Instant};

use audiolan_net::{Event, NetHandle, Side};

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
fn server_and_client_connect_via_mdns() {
    let server = NetHandle::spawn(Side::Server);
    let client = NetHandle::spawn(Side::Client);

    let server_ok = wait_for(
        &server,
        |e| matches!(e, Event::Connected),
        Duration::from_secs(20),
    );
    let client_ok = wait_for(
        &client,
        |e| matches!(e, Event::Connected),
        Duration::from_secs(20),
    );

    assert!(server_ok.is_some(), "server deve conectar (status: drenar eventos)");
    assert!(client_ok.is_some(), "client deve conectar");

    // BYE ao derrubar o client → server vê a queda
    drop(client);
    let bye = wait_for(
        &server,
        |e| matches!(e, Event::Disconnected(_)),
        Duration::from_secs(10),
    );
    assert!(bye.is_some(), "server deve ver BYE quando o client cai");
}
