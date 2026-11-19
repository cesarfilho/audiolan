//! Worker de rede do audiolan: UDP + handshake + descoberta mDNS.
//!
//! Roda numa thread própria com runtime tokio (current-thread). A GUI
//! (thread principal do iced) se comunica por canais: envia [`Command`]
//! e drena [`Event`] com [`NetHandle::poll`] no tick do iced.
//!
//! Papéis:
//! - **Server**: bind na [`PORT`], anuncia `_audiolan._udp.local.` via mDNS,
//!   espera HELLO do par, responde HELLO (handshake feito), depois keepalive.
//! - **Client**: busca o serviço via mDNS (timeout 10 s), manda HELLO com
//!   retransmissão a cada 500 ms (timeout 15 s), após conectado keepalive.

use std::net::{IpAddr, SocketAddr};
use std::sync::mpsc as std_mpsc;
use std::time::{Duration, Instant};

use audiolan_proto::{kind, Packet, PORT, SERVICE_NAME, SERVICE_TYPE, VERSION};
use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use tokio::net::UdpSocket;
use tokio::sync::mpsc;
use tokio::time::interval;

const DISCOVERY_SECS: u64 = 10;
const HANDSHAKE_SECS: u64 = 15;
const PEER_SECS: u64 = 6;
const PING_SECS: u64 = 2;
const RETRY_MS: u64 = 500;

/// Papel do par (espelha `audiolan_app::Role` sem depender dele).
#[derive(Debug, Clone, Copy)]
pub enum Side {
    Server,
    Client,
}

#[derive(Debug)]
pub enum Command {
    /// Frame Opus codificado — vira packet AUDIO.
    SendAudio(Vec<u8>),
    /// Para tudo, manda BYE se conectado e encerra o worker.
    Stop,
}

#[derive(Debug)]
pub enum Event {
    /// Linha de status para a GUI ("procurando…", "anunciado…").
    Status(String),
    Connected,
    /// Queda com motivo (BYE, timeout, porta ocupada…).
    Disconnected(String),
    /// Frame Opus recebido do par.
    Audio(Vec<u8>),
}

/// Handle que a GUI guarda: envia comandos e drena eventos sem bloquear.
pub struct NetHandle {
    cmd_tx: mpsc::UnboundedSender<Command>,
    evt_rx: std_mpsc::Receiver<Event>,
}

impl NetHandle {
    pub fn spawn(side: Side) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let (evt_tx, evt_rx) = std_mpsc::channel();

        std::thread::Builder::new()
            .name("audiolan-net".into())
            .spawn(move || {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("runtime tokio");
                let evt = evt_tx.clone();
                rt.block_on(async move {
                    let result = match side {
                        Side::Server => run_server(cmd_rx, evt.clone()).await,
                        Side::Client => run_client(cmd_rx, evt.clone()).await,
                    };
                    // Ok(()) = Stop pedido pela GUI (ela já mudou de estado);
                    // Err = queda não initiada pela GUI → avisa.
                    if let Err(reason) = result {
                        let _ = evt.send(Event::Disconnected(reason));
                    }
                });
            })
            .expect("spawn thread de rede");

        Self { cmd_tx, evt_rx }
    }

    pub fn send(&self, cmd: Command) {
        let _ = self.cmd_tx.send(cmd);
    }

    /// Lado só-de-envio, clonável — o pipeline de áudio (callback cpal)
    /// usa isto para mandar frames sem depender do handle completo.
    pub fn sender(&self) -> CmdSender {
        CmdSender { tx: self.cmd_tx.clone() }
    }

    /// Drena todos os eventos pendentes (chamado no tick da GUI; nunca bloqueia).
    pub fn poll(&self) -> Vec<Event> {
        std::iter::from_fn(|| self.evt_rx.try_recv().ok()).collect()
    }
}

/// Sender clonável de [`Command`] (o `NetHandle` não é Clone por causa do Receiver).
#[derive(Clone)]
pub struct CmdSender {
    tx: mpsc::UnboundedSender<Command>,
}

impl CmdSender {
    pub fn send(&self, cmd: Command) {
        let _ = self.tx.send(cmd);
    }

    /// Sender avulso com o receiver correspondente (testes / uso sem `NetHandle`).
    pub fn unbounded() -> (Self, mpsc::UnboundedReceiver<Command>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (Self { tx }, rx)
    }
}

impl Drop for NetHandle {
    fn drop(&mut self) {
        // Stop é best-effort: se o worker já morreu, o canal está fechado.
        let _ = self.cmd_tx.send(Command::Stop);
    }
}

// ── server ────────────────────────────────────────────────────────────

async fn run_server(
    cmd_rx: mpsc::UnboundedReceiver<Command>,
    evt_tx: std_mpsc::Sender<Event>,
) -> Result<(), String> {
    let sock = UdpSocket::bind(("0.0.0.0", PORT))
        .await
        .map_err(|e| format!("não deu para escutar na porta {PORT}: {e}"))?;
    let _ = evt_tx.send(Event::Status(format!("escutando em udp/{PORT}")));

    let daemon = ServiceDaemon::new().map_err(|e| format!("mDNS: {e}"))?;
    let info = match service_info(PORT) {
        Ok(i) => i,
        Err(e) => {
            let _ = daemon.shutdown();
            return Err(e);
        }
    };
    let fullname = info.get_fullname().to_string();
    if let Err(e) = daemon.register(info) {
        let _ = daemon.shutdown();
        return Err(format!("anúncio mDNS: {e}"));
    }
    let _ = evt_tx.send(Event::Status(format!("anunciado {SERVICE_TYPE}")));

    let result = server_session(&sock, cmd_rx, &evt_tx).await;
    let _ = daemon.unregister(&fullname);
    let _ = daemon.shutdown();
    result
}

async fn server_session(
    sock: &UdpSocket,
    mut cmd_rx: mpsc::UnboundedReceiver<Command>,
    evt_tx: &std_mpsc::Sender<Event>,
) -> Result<(), String> {
    let mut peer: Option<SocketAddr> = None;
    let mut last_heard = Instant::now();
    let mut buf = [0u8; 2048];
    let mut keepalive = interval(Duration::from_secs(PING_SECS));
    let mut seq: u16 = 0;

    loop {
        tokio::select! {
            cmd = cmd_rx.recv() => match cmd {
                Some(Command::SendAudio(payload)) => {
                    if let Some(p) = peer {
                        let _ = sock.send_to(&Packet::audio(seq, payload).encode(), p).await;
                        seq = seq.wrapping_add(1);
                    }
                }
                Some(Command::Stop) | None => {
                    if let Some(p) = peer {
                        let _ = sock.send_to(&Packet::bye().encode(), p).await;
                    }
                    return Ok(());
                }
            },
            res = sock.recv_from(&mut buf) => {
                let (n, from) = res.map_err(|e| format!("udp: {e}"))?;
                let Ok(pkt) = Packet::decode(&buf[..n]) else { continue };
                match pkt.kind {
                    // HELLO com versão = handshake (ou retransmissão do cliente)
                    kind::HELLO if pkt.payload == [VERSION] => {
                        let first = peer.is_none();
                        if first || peer == Some(from) {
                            peer = Some(from);
                            last_heard = Instant::now();
                            let _ = sock.send_to(&Packet::hello().encode(), from).await;
                            if first {
                                let _ = evt_tx.send(Event::Connected);
                            }
                        }
                    }
                    // ping (HELLO sem payload) — só atualiza o liveness
                    kind::HELLO if peer == Some(from) => last_heard = Instant::now(),
                    kind::AUDIO if peer == Some(from) => {
                        last_heard = Instant::now();
                        let _ = evt_tx.send(Event::Audio(pkt.payload));
                    }
                    kind::BYE if peer == Some(from) => return Err("o outro lado saiu".into()),
                    _ => {}
                }
            }
            _ = keepalive.tick() => {
                if let Some(p) = peer {
                    if last_heard.elapsed() > Duration::from_secs(PEER_SECS) {
                        return Err("conexão perdida".into());
                    }
                    let _ = sock.send_to(&Packet::ping().encode(), p).await;
                }
            }
        }
    }
}

// ── client ────────────────────────────────────────────────────────────

async fn run_client(
    mut cmd_rx: mpsc::UnboundedReceiver<Command>,
    evt_tx: std_mpsc::Sender<Event>,
) -> Result<(), String> {
    let sock = UdpSocket::bind(("0.0.0.0", 0))
        .await
        .map_err(|e| format!("udp: {e}"))?;

    // ── descoberta mDNS ──
    let daemon = ServiceDaemon::new().map_err(|e| format!("mDNS: {e}"))?;
    let browse = daemon
        .browse(SERVICE_TYPE)
        .map_err(|e| format!("busca mDNS: {e}"))?;
    let _ = evt_tx.send(Event::Status(format!("procurando {SERVICE_TYPE}")));

    let deadline = tokio::time::Instant::now() + Duration::from_secs(DISCOVERY_SECS);
    let server_addr = loop {
        tokio::select! {
            cmd = cmd_rx.recv() => match cmd {
                Some(Command::SendAudio(_)) => {} // áudio antes de conectar: descarta
                Some(Command::Stop) | None => {
                    let _ = daemon.shutdown();
                    return Ok(());
                }
            },
            ev = browse.recv_async() => match ev {
                Ok(ServiceEvent::ServiceResolved(info)) if info.get_type() == SERVICE_TYPE => {
                    if let Some(addr) = pick_addr(&info) {
                        break addr;
                    }
                }
                Ok(_) => {}
                Err(_) => {
                    let _ = daemon.shutdown();
                    return Err("busca mDNS encerrada".into());
                }
            },
            _ = tokio::time::sleep_until(deadline) => {
                let _ = daemon.shutdown();
                return Err(format!("servidor não encontrado em {DISCOVERY_SECS} s"));
            }
        }
    };
    let _ = daemon.shutdown();
    let _ = evt_tx.send(Event::Status(format!("servidor em {server_addr}")));

    // ── handshake + sessão ──
    let mut buf = [0u8; 2048];
    let mut hello_retry = interval(Duration::from_millis(RETRY_MS));
    let mut keepalive = interval(Duration::from_secs(PING_SECS));
    let mut connected = false;
    let mut last_heard = Instant::now();
    let handshake_since = Instant::now();
    let mut seq: u16 = 0;

    loop {
        tokio::select! {
            cmd = cmd_rx.recv() => match cmd {
                Some(Command::SendAudio(payload)) => {
                    if connected {
                        let _ = sock.send_to(&Packet::audio(seq, payload).encode(), server_addr).await;
                        seq = seq.wrapping_add(1);
                    }
                }
                Some(Command::Stop) | None => {
                    if connected {
                        let _ = sock.send_to(&Packet::bye().encode(), server_addr).await;
                    }
                    return Ok(());
                }
            },
            res = sock.recv_from(&mut buf) => {
                let (n, from) = res.map_err(|e| format!("udp: {e}"))?;
                if from != server_addr { continue; }
                let Ok(pkt) = Packet::decode(&buf[..n]) else { continue };
                match pkt.kind {
                    kind::HELLO if pkt.payload == [VERSION] => {
                        last_heard = Instant::now();
                        if !connected {
                            connected = true;
                            let _ = evt_tx.send(Event::Connected);
                        }
                    }
                    kind::HELLO => last_heard = Instant::now(),
                    kind::AUDIO => {
                        last_heard = Instant::now();
                        let _ = evt_tx.send(Event::Audio(pkt.payload));
                    }
                    kind::BYE => return Err("o outro lado saiu".into()),
                    _ => {}
                }
            }
            _ = hello_retry.tick(), if !connected => {
                if handshake_since.elapsed() > Duration::from_secs(HANDSHAKE_SECS) {
                    return Err(format!("servidor não respondeu em {HANDSHAKE_SECS} s"));
                }
                let _ = sock.send_to(&Packet::hello().encode(), server_addr).await;
            }
            _ = keepalive.tick(), if connected => {
                if last_heard.elapsed() > Duration::from_secs(PEER_SECS) {
                    return Err("conexão perdida".into());
                }
                let _ = sock.send_to(&Packet::ping().encode(), server_addr).await;
            }
        }
    }
}

// ── helpers ───────────────────────────────────────────────────────────

/// Anuncia com o IP que a máquina usaria para sair na rede (truque do
/// connect UDP, que não manda pacote); cai para o primeiro IPv4 não-loopback.
fn local_ipv4() -> Option<IpAddr> {
    if let Ok(s) = std::net::UdpSocket::bind("0.0.0.0:0") {
        if s.connect(("8.8.8.8", 80)).is_ok() {
            if let IpAddr::V4(v4) = s.local_addr().ok()?.ip() {
                return Some(IpAddr::V4(v4));
            }
        }
    }
    if_addrs::get_if_addrs().ok()?.into_iter().find(|i| !i.is_loopback()).and_then(|i| {
        match i.addr {
            if_addrs::IfAddr::V4(v4) => Some(IpAddr::V4(v4.ip)),
            _ => None,
        }
    })
}

fn service_info(port: u16) -> Result<ServiceInfo, String> {
    let ip = local_ipv4().ok_or("sem IP IPv4 utilizável na rede")?;
    ServiceInfo::new(
        SERVICE_TYPE,
        SERVICE_NAME,
        "audiolan.local.",
        ip,
        port,
        None::<std::collections::HashMap<String, String>>,
    )
    .map_err(|e| format!("ServiceInfo: {e}"))
}

/// Endereço do servidor a partir do registro mDNS: prefere IPv4 não-loopback.
fn pick_addr(info: &ServiceInfo) -> Option<SocketAddr> {
    let port = info.get_port();
    let addrs = info.get_addresses();
    let ip = addrs
        .iter()
        .copied()
        .find(|a| a.is_ipv4() && !a.is_loopback())
        .or_else(|| addrs.iter().copied().find(|a| a.is_ipv4()))
        .or_else(|| addrs.iter().copied().next())?;
    Some(SocketAddr::new(ip, port))
}
