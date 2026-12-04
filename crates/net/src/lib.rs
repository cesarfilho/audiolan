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

use std::collections::{hash_map::RandomState, BTreeMap, VecDeque};
use std::hash::BuildHasher;
use std::net::{IpAddr, SocketAddr};
use std::sync::{mpsc as std_mpsc, OnceLock};
use std::time::{Duration, Instant};

use audiolan_proto::{kind, Packet, PORT, SERVICE_NAME, SERVICE_TYPE, VERSION};
use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use tokio::net::UdpSocket;
use tokio::sync::mpsc;
use tokio::time::interval;

const HANDSHAKE_SECS: u64 = 15;
const PEER_SECS: u64 = 6;
const PING_SECS: u64 = 2;
const QUALITY_SECS: u64 = 1;
const RETRY_MS: u64 = 500;
const AUDIO_FRAME_MS: u64 = 20;
const QUALITY_AUDIO_WINDOW: usize = 100;
const MIN_QUALITY_AUDIO_SAMPLES: usize = 20;
const RTT_WINDOW: usize = 5;
const JITTER_WINDOW: usize = 32;
const MIN_QUALITY_RTT_SAMPLES: usize = 2;
const COMPUTER_NAME_TXT: &str = "name";

/// Papel do par (espelha `audiolan_app::Role` sem depender dele).
#[derive(Debug, Clone, Copy)]
pub enum Side {
    DirectClient(SocketAddr),
    Server,
    Client,
}

#[derive(Debug)]
pub enum Command {
    /// Frame Opus codificado — vira packet AUDIO.
    SendAudio(Vec<u8>),
    /// Conecta o cliente ao serviço escolhido pelo usuário.
    Connect(SocketAddr),
    /// Autoriza a solicitação pendente do endereço exibido pelo servidor.
    AcceptCall(SocketAddr),
    /// Recusa e libera a solicitação pendente do endereço exibido pelo servidor.
    RejectCall(SocketAddr),
    /// Para tudo, manda BYE se conectado e encerra o worker.
    Stop,
}

#[derive(Debug)]
pub enum Event {
    /// Linha de status para a GUI ("procurando…", "anunciado…").
    Status(String),
    /// Resultado de uma verificação de rede local feita no worker.
    NetworkDiagnostic(NetworkDiagnostic),
    /// Chamada estabelecida com o endereço UDP do par.
    Connected(SocketAddr),
    /// Serviço mDNS resolvido e disponível na rede local.
    PeerFound(Peer),
    /// Serviço mDNS removido ou encerrado.
    PeerRemoved(String),
    /// Serviço local anunciado pelo servidor.
    ServiceActive,
    /// Um cliente está aguardando a decisão explícita do usuário.
    IncomingCall(SocketAddr),
    /// O cliente cancelou uma solicitação ainda pendente.
    IncomingCallCancelled(SocketAddr),
    /// Métricas da conexão observadas nesta instância.
    NetworkQuality(NetworkQuality),
    /// Queda com motivo (BYE, timeout, porta ocupada…).
    Disconnected(String),
    /// A sala já aceitou outro cliente antes deste handshake.
    CallRejected(String),
    /// O par encerrou uma chamada já estabelecida de forma intencional.
    CallEnded,
    /// Frame Opus recebido do par.
    Audio(Vec<u8>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkDiagnostic {
    /// `None` significa que não foi encontrado IPv4 não-loopback utilizável.
    LocalIpv4(Option<IpAddr>),
    /// O socket UDP local foi aberto e a busca mDNS começou.
    DiscoveryReady,
    /// UDP/47823 foi aberto e o serviço mDNS foi registrado.
    ServerReady,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peer {
    pub id: String,
    pub name: String,
    pub address: SocketAddr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QualityGrade {
    AwaitingData,
    VeryGood,
    Stable,
    Unstable,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NetworkQuality {
    pub audio_sent: u64,
    pub audio_received: u64,
    pub rtt_ms: Option<f32>,
    pub jitter_ms: Option<f32>,
    pub loss_percent: Option<f32>,
    pub sufficient_samples: bool,
    pub grade: QualityGrade,
}

#[derive(Debug, Default)]
pub struct PeerDirectory {
    peers: BTreeMap<String, Peer>,
}

impl PeerDirectory {
    pub fn upsert(&mut self, peer: Peer) {
        self.peers.insert(peer.id.clone(), peer);
    }

    pub fn remove(&mut self, id: &str) -> Option<Peer> {
        self.peers.remove(id)
    }

    pub fn get(&self, id: &str) -> Option<&Peer> {
        self.peers.get(id)
    }

    pub fn selected_address(&self, id: &str) -> Option<SocketAddr> {
        self.get(id).map(|peer| peer.address)
    }

    pub fn list(&self) -> Vec<Peer> {
        let mut peers = self.peers.values().cloned().collect::<Vec<_>>();
        peers.sort_by(|left, right| left.name.to_lowercase().cmp(&right.name.to_lowercase()));
        peers
    }

    pub fn len(&self) -> usize {
        self.peers.len()
    }

    pub fn is_empty(&self) -> bool {
        self.peers.is_empty()
    }

    pub fn clear(&mut self) {
        self.peers.clear();
    }
}

fn peer_from_service(info: &ServiceInfo) -> Option<Peer> {
    let address = pick_addr(info)?;
    let id = info.get_fullname().to_string();
    let instance = id.strip_suffix(info.get_type())?.strip_suffix('.')?;
    let name = computer_name(
        info.get_property_val_str(COMPUTER_NAME_TXT)
            .unwrap_or_default(),
    );
    let name = if !name.is_empty() {
        name
    } else if instance.is_empty() || instance.eq_ignore_ascii_case(SERVICE_NAME) {
        format!("Computador {}", address.ip())
    } else {
        instance.to_string()
    };
    Some(Peer { id, name, address })
}

#[derive(Default)]
struct NetworkQualityTracker {
    audio_sent: u64,
    audio_received: u64,
    outstanding_pings: VecDeque<(u32, Instant)>,
    rtt_samples_ms: VecDeque<f32>,
    audio_window: VecDeque<(u16, bool)>,
    highest_seq: Option<u16>,
    last_audio: Option<(u16, Instant)>,
    jitter_samples_ms: VecDeque<f32>,
}

impl NetworkQualityTracker {
    fn ping_sent(&mut self, nonce: u32, at: Instant) {
        if self
            .outstanding_pings
            .iter()
            .any(|(pending, _)| *pending == nonce)
        {
            self.outstanding_pings
                .retain(|(pending, _)| *pending != nonce);
        }
        self.outstanding_pings.push_back((nonce, at));
        while self.outstanding_pings.len() > 8 {
            self.outstanding_pings.pop_front();
        }
    }

    fn pong_received(&mut self, nonce: u32, at: Instant) {
        let Some(index) = self
            .outstanding_pings
            .iter()
            .position(|(pending, _)| *pending == nonce)
        else {
            return;
        };
        let (_, sent) = self
            .outstanding_pings
            .remove(index)
            .expect("located pending ping");
        let rtt_ms = at.saturating_duration_since(sent).as_secs_f32() * 1_000.0;
        self.rtt_samples_ms.push_back(rtt_ms);
        while self.rtt_samples_ms.len() > RTT_WINDOW {
            self.rtt_samples_ms.pop_front();
        }
    }

    fn audio_received(&mut self, seq: u16, at: Instant) {
        self.audio_received += 1;
        match self.highest_seq {
            None => {
                self.highest_seq = Some(seq);
                self.audio_window.push_back((seq, true));
                self.last_audio = Some((seq, at));
            }
            Some(highest) => {
                let delta = seq.wrapping_sub(highest);
                if delta == 0 {
                    return;
                }
                if delta < 0x8000 {
                    let missing = delta.saturating_sub(1).min(QUALITY_AUDIO_WINDOW as u16);
                    for offset in (1..=missing).rev() {
                        self.audio_window
                            .push_back((seq.wrapping_sub(offset), false));
                    }
                    self.audio_window.push_back((seq, true));
                    self.highest_seq = Some(seq);
                    if let Some((previous_seq, previous_at)) = self.last_audio {
                        let packet_delta = seq.wrapping_sub(previous_seq).max(1) as u64;
                        let expected = Duration::from_millis(AUDIO_FRAME_MS * packet_delta);
                        let actual = at.saturating_duration_since(previous_at);
                        let jitter = actual.abs_diff(expected).as_secs_f32() * 1_000.0;
                        self.jitter_samples_ms.push_back(jitter);
                        while self.jitter_samples_ms.len() > JITTER_WINDOW {
                            self.jitter_samples_ms.pop_front();
                        }
                    }
                    self.last_audio = Some((seq, at));
                } else if let Some((_, received)) = self
                    .audio_window
                    .iter_mut()
                    .find(|(sample, _)| *sample == seq)
                {
                    *received = true;
                }
            }
        }
        while self.audio_window.len() > QUALITY_AUDIO_WINDOW {
            self.audio_window.pop_front();
        }
    }

    fn snapshot(&self) -> NetworkQuality {
        let rtt_ms = average(&self.rtt_samples_ms);
        let jitter_ms = average(&self.jitter_samples_ms);
        let loss_percent = if self.audio_window.is_empty() {
            None
        } else {
            let lost = self
                .audio_window
                .iter()
                .filter(|(_, received)| !received)
                .count();
            Some(round_tenth(
                lost as f32 * 100.0 / self.audio_window.len() as f32,
            ))
        };
        let sufficient_samples = self.audio_window.len() >= MIN_QUALITY_AUDIO_SAMPLES
            && self.rtt_samples_ms.len() >= MIN_QUALITY_RTT_SAMPLES
            && jitter_ms.is_some();
        let grade = match (sufficient_samples, rtt_ms, jitter_ms, loss_percent) {
            (false, _, _, _) => QualityGrade::AwaitingData,
            (true, Some(rtt), Some(jitter), Some(loss))
                if rtt < 50.0 && jitter < 20.0 && loss < 1.0 =>
            {
                QualityGrade::VeryGood
            }
            (true, Some(rtt), Some(jitter), Some(loss))
                if rtt < 150.0 && jitter < 50.0 && loss < 3.0 =>
            {
                QualityGrade::Stable
            }
            _ => QualityGrade::Unstable,
        };
        NetworkQuality {
            audio_sent: self.audio_sent,
            audio_received: self.audio_received,
            rtt_ms,
            jitter_ms,
            loss_percent,
            sufficient_samples,
            grade,
        }
    }
}

fn average(samples: &VecDeque<f32>) -> Option<f32> {
    if samples.is_empty() {
        None
    } else {
        Some(round_tenth(
            samples.iter().sum::<f32>() / samples.len() as f32,
        ))
    }
}

fn round_tenth(value: f32) -> f32 {
    (value * 10.0).round() / 10.0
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
                        Side::Client => run_client(cmd_rx, evt.clone(), None).await,
                        Side::DirectClient(address) => {
                            run_client(cmd_rx, evt.clone(), Some(address)).await
                        }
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
        CmdSender {
            tx: self.cmd_tx.clone(),
        }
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
    let local_address = local_ipv4();
    let _ = evt_tx.send(Event::NetworkDiagnostic(NetworkDiagnostic::LocalIpv4(
        local_address,
    )));
    let sock = UdpSocket::bind(("0.0.0.0", PORT))
        .await
        .map_err(|e| format!("não deu para escutar na porta {PORT}: {e}"))?;
    let _ = evt_tx.send(Event::Status(format!("escutando em udp/{PORT}")));

    let daemon = ServiceDaemon::new().map_err(|e| format!("mDNS: {e}"))?;
    let info = match local_address
        .ok_or_else(|| "sem IP IPv4 utilizável na rede".to_string())
        .and_then(|ip| service_info(PORT, ip))
    {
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
    let _ = evt_tx.send(Event::NetworkDiagnostic(NetworkDiagnostic::ServerReady));
    let _ = evt_tx.send(Event::ServiceActive);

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
    let mut pending: Option<SocketAddr> = None;
    let mut pending_since: Option<Instant> = None;
    let mut last_heard = Instant::now();
    let mut buf = [0u8; 2048];
    let mut keepalive = interval(Duration::from_secs(PING_SECS));
    let mut quality_tick = interval(Duration::from_secs(QUALITY_SECS));
    let mut seq: u16 = 0;
    let mut nonce: u32 = 0;
    let mut quality = NetworkQualityTracker::default();

    loop {
        tokio::select! {
            cmd = cmd_rx.recv() => match cmd {
                Some(Command::SendAudio(payload)) => {
                    if let Some(p) = peer {
                        if sock.send_to(&Packet::audio(seq, payload).encode(), p).await.is_ok() {
                            quality.audio_sent += 1;
                        }
                        seq = seq.wrapping_add(1);
                    }
                }
                Some(Command::Connect(_)) => {}
                Some(Command::AcceptCall(from)) if peer.is_none() && pending == Some(from) => {
                    pending = None;
                    pending_since = None;
                    peer = Some(from);
                    last_heard = Instant::now();
                    let _ = sock.send_to(&Packet::hello().encode(), from).await;
                    let _ = evt_tx.send(Event::Connected(from));
                }
                Some(Command::RejectCall(from)) if pending == Some(from) => {
                    pending = None;
                    pending_since = None;
                    let _ = sock.send_to(&Packet::bye().encode(), from).await;
                }
                Some(Command::AcceptCall(_) | Command::RejectCall(_)) => {}
                Some(Command::Stop) | None => {
                    if let Some(p) = peer {
                        let _ = sock.send_to(&Packet::bye().encode(), p).await;
                    }
                    if let Some(p) = pending {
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
                        if peer == Some(from) {
                            last_heard = Instant::now();
                            let _ = sock.send_to(&Packet::hello().encode(), from).await;
                        } else if peer.is_none() && pending.is_none() {
                            pending = Some(from);
                            pending_since = Some(Instant::now());
                            let _ = evt_tx.send(Event::IncomingCall(from));
                        } else if pending != Some(from) {
                            // Uma solicitação pendente já reservou o lugar da chamada.
                            let _ = sock.send_to(&Packet::bye().encode(), from).await;
                        } else {
                            // HELLOs repetidos do solicitante ficam aguardando aceite.
                        }
                    }
                    kind::PING if peer == Some(from) => {
                        last_heard = Instant::now();
                        if let Some(nonce) = pkt.nonce() {
                            let _ = sock.send_to(&Packet::pong(nonce).encode(), from).await;
                        }
                    }
                    kind::PONG if peer == Some(from) => {
                        last_heard = Instant::now();
                        if let Some(nonce) = pkt.nonce() {
                            quality.pong_received(nonce, Instant::now());
                        }
                    }
                    kind::AUDIO if peer == Some(from) => {
                        last_heard = Instant::now();
                        quality.audio_received(pkt.seq, Instant::now());
                        let _ = evt_tx.send(Event::Audio(pkt.payload));
                    }
                    kind::BYE if peer == Some(from) => {
                        let _ = evt_tx.send(Event::CallEnded);
                        return Ok(());
                    }
                    kind::BYE if pending == Some(from) => {
                        pending = None;
                        pending_since = None;
                        let _ = evt_tx.send(Event::IncomingCallCancelled(from));
                    }
                    _ => {}
                }
            }
            _ = keepalive.tick() => {
                if pending_since.is_some_and(|since| since.elapsed() > Duration::from_secs(HANDSHAKE_SECS)) {
                    if let Some(from) = pending.take() {
                        let _ = sock.send_to(&Packet::bye().encode(), from).await;
                        let _ = evt_tx.send(Event::IncomingCallCancelled(from));
                    }
                    pending_since = None;
                }
                if let Some(p) = peer {
                    if last_heard.elapsed() > Duration::from_secs(PEER_SECS) {
                        return Err("conexão perdida".into());
                    }
                    let sent = Instant::now();
                    let _ = sock.send_to(&Packet::ping(nonce).encode(), p).await;
                    quality.ping_sent(nonce, sent);
                    nonce = nonce.wrapping_add(1);
                }
            }
            _ = quality_tick.tick() => {
                if peer.is_some() {
                    let _ = evt_tx.send(Event::NetworkQuality(quality.snapshot()));
                }
            }
        }
    }
}

// ── client ────────────────────────────────────────────────────────────

async fn run_client(
    mut cmd_rx: mpsc::UnboundedReceiver<Command>,
    evt_tx: std_mpsc::Sender<Event>,
    direct_address: Option<SocketAddr>,
) -> Result<(), String> {
    let sock = UdpSocket::bind(("0.0.0.0", 0))
        .await
        .map_err(|e| format!("udp: {e}"))?;
    let _ = evt_tx.send(Event::NetworkDiagnostic(NetworkDiagnostic::LocalIpv4(
        local_ipv4(),
    )));

    if let Some(address) = direct_address {
        return client_session(&sock, &mut cmd_rx, &evt_tx, address).await;
    }

    // ── descoberta mDNS ──
    let daemon = ServiceDaemon::new().map_err(|e| format!("mDNS: {e}"))?;
    let browse = daemon
        .browse(SERVICE_TYPE)
        .map_err(|e| format!("busca mDNS: {e}"))?;
    let _ = evt_tx.send(Event::NetworkDiagnostic(NetworkDiagnostic::DiscoveryReady));
    let _ = evt_tx.send(Event::Status(format!("procurando {SERVICE_TYPE}")));
    let result = loop {
        tokio::select! {
            cmd = cmd_rx.recv() => match cmd {
                Some(Command::SendAudio(_)) => {} // áudio antes de conectar: descarta
                Some(Command::AcceptCall(_) | Command::RejectCall(_)) => {}
                Some(Command::Connect(server_addr)) => {
                    let _ = evt_tx.send(Event::Status(format!("conectando a {server_addr}")));
                    break client_session(&sock, &mut cmd_rx, &evt_tx, server_addr).await;
                }
                Some(Command::Stop) | None => break Ok(()),
            },
            ev = browse.recv_async() => match ev {
                Ok(event) => publish_discovery_event(event, &evt_tx),
                Err(_) => break Err("busca mDNS encerrada".into()),
            }
        }
    };
    let _ = daemon.shutdown();
    result
}

fn publish_discovery_event(event: ServiceEvent, evt_tx: &std_mpsc::Sender<Event>) {
    match event {
        ServiceEvent::ServiceResolved(info) if info.get_type() == SERVICE_TYPE => {
            if let Some(peer) = peer_from_service(&info) {
                let _ = evt_tx.send(Event::PeerFound(peer));
            }
        }
        ServiceEvent::ServiceRemoved(service_type, fullname) if service_type == SERVICE_TYPE => {
            let _ = evt_tx.send(Event::PeerRemoved(fullname));
        }
        _ => {}
    }
}

async fn client_session(
    sock: &UdpSocket,
    cmd_rx: &mut mpsc::UnboundedReceiver<Command>,
    evt_tx: &std_mpsc::Sender<Event>,
    server_addr: SocketAddr,
) -> Result<(), String> {
    let mut buf = [0u8; 2048];
    let mut hello_retry = interval(Duration::from_millis(RETRY_MS));
    let mut keepalive = interval(Duration::from_secs(PING_SECS));
    let mut quality_tick = interval(Duration::from_secs(QUALITY_SECS));
    let mut connected = false;
    let mut last_heard = Instant::now();
    let handshake_since = Instant::now();
    let mut seq: u16 = 0;
    let mut nonce: u32 = 0;
    let mut quality = NetworkQualityTracker::default();

    loop {
        tokio::select! {
            cmd = cmd_rx.recv() => match cmd {
                Some(Command::SendAudio(payload)) => {
                    if connected {
                        if sock.send_to(&Packet::audio(seq, payload).encode(), server_addr).await.is_ok() {
                            quality.audio_sent += 1;
                        }
                        seq = seq.wrapping_add(1);
                    }
                }
                Some(Command::Connect(_)) => {}
                Some(Command::AcceptCall(_) | Command::RejectCall(_)) => {}
                Some(Command::Stop) | None => {
                    let _ = sock.send_to(&Packet::bye().encode(), server_addr).await;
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
                            let _ = evt_tx.send(Event::Connected(server_addr));
                        }
                    }
                    kind::PING => {
                        last_heard = Instant::now();
                        if let Some(nonce) = pkt.nonce() {
                            let _ = sock.send_to(&Packet::pong(nonce).encode(), server_addr).await;
                        }
                    }
                    kind::PONG => {
                        last_heard = Instant::now();
                        if let Some(nonce) = pkt.nonce() {
                            quality.pong_received(nonce, Instant::now());
                        }
                    }
                    kind::AUDIO => {
                        last_heard = Instant::now();
                        quality.audio_received(pkt.seq, Instant::now());
                        let _ = evt_tx.send(Event::Audio(pkt.payload));
                    }
                    kind::BYE if !connected => {
                        let _ = evt_tx.send(Event::CallRejected(
                            "a solicitação foi recusada ou encerrada pelo computador".into(),
                        ));
                        return Ok(());
                    }
                    kind::BYE => {
                        let _ = evt_tx.send(Event::CallEnded);
                        return Ok(());
                    }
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
                let sent = Instant::now();
                let _ = sock.send_to(&Packet::ping(nonce).encode(), server_addr).await;
                quality.ping_sent(nonce, sent);
                nonce = nonce.wrapping_add(1);
            }
            _ = quality_tick.tick() => {
                if connected {
                    let _ = evt_tx.send(Event::NetworkQuality(quality.snapshot()));
                }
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
    if_addrs::get_if_addrs()
        .ok()?
        .into_iter()
        .find_map(|i| match (i.is_loopback(), i.addr) {
            (false, if_addrs::IfAddr::V4(v4)) => Some(IpAddr::V4(v4.ip)),
            _ => None,
        })
}

fn service_info(port: u16, ip: IpAddr) -> Result<ServiceInfo, String> {
    // O endereço pode mudar entre anúncios. O identificador acompanha o processo.
    static INSTANCE_ID: OnceLock<u64> = OnceLock::new();
    let instance_id = *INSTANCE_ID.get_or_init(|| RandomState::new().hash_one(std::process::id()));
    let hostname = gethostname::gethostname();
    service_info_for_instance(port, ip, &hostname.to_string_lossy(), instance_id)
}

fn service_info_for_instance(
    port: u16,
    ip: IpAddr,
    hostname: &str,
    instance_id: u64,
) -> Result<ServiceInfo, String> {
    let name = computer_name(hostname);
    // Deixa espaço no rótulo DNS de 63 bytes para o prefixo e o identificador.
    let dns_name: String = name
        .chars()
        .take(32)
        .map(|ch| {
            if ch.is_ascii_alphanumeric() {
                ch.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let dns_name = dns_name.trim_matches('-');
    let instance = if dns_name.is_empty() {
        format!("{SERVICE_NAME}-{instance_id:016x}")
    } else {
        format!("{SERVICE_NAME}-{dns_name}-{instance_id:016x}")
    };
    let name = if name.is_empty() {
        format!("Computador {ip}")
    } else {
        name
    };

    ServiceInfo::new(
        SERVICE_TYPE,
        &instance,
        &format!("{instance}.local."),
        ip,
        port,
        &[(COMPUTER_NAME_TXT, name)][..],
    )
    .map_err(|e| format!("ServiceInfo: {e}"))
}

fn computer_name(name: &str) -> String {
    // Limita o nome UTF-8 a 240 bytes para caber no campo TXT com a chave.
    name.trim()
        .chars()
        .filter(|ch| !ch.is_control())
        .take(60)
        .collect::<String>()
        .trim()
        .to_owned()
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

#[cfg(test)]
mod call_decision_tests {
    use super::*;
    use tokio::time::timeout;

    const TEST_TIMEOUT: Duration = Duration::from_secs(2);

    async fn next_event(events: std_mpsc::Receiver<Event>) -> (Event, std_mpsc::Receiver<Event>) {
        tokio::task::spawn_blocking(move || (events.recv_timeout(TEST_TIMEOUT).unwrap(), events))
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn stale_decisions_do_not_apply_to_the_next_caller() {
        for stale_acceptance in [true, false] {
            let server = UdpSocket::bind("127.0.0.1:0").await.unwrap();
            let server_address = server.local_addr().unwrap();
            let first = UdpSocket::bind("127.0.0.1:0").await.unwrap();
            let second = UdpSocket::bind("127.0.0.1:0").await.unwrap();
            let first_address = first.local_addr().unwrap();
            let second_address = second.local_addr().unwrap();
            let (commands, cmd_rx) = mpsc::unbounded_channel();
            let (evt_tx, events) = std_mpsc::channel();
            let session =
                tokio::spawn(async move { server_session(&server, cmd_rx, &evt_tx).await });

            first
                .send_to(&Packet::hello().encode(), server_address)
                .await
                .unwrap();
            let (event, events) = next_event(events).await;
            assert!(matches!(event, Event::IncomingCall(peer) if peer == first_address));
            first
                .send_to(&Packet::bye().encode(), server_address)
                .await
                .unwrap();
            let (event, events) = next_event(events).await;
            assert!(matches!(event, Event::IncomingCallCancelled(peer) if peer == first_address));

            second
                .send_to(&Packet::hello().encode(), server_address)
                .await
                .unwrap();
            let (event, _events) = next_event(events).await;
            assert!(matches!(event, Event::IncomingCall(peer) if peer == second_address));

            let (stale_decision, current_decision, expected_packet) = if stale_acceptance {
                (
                    Command::AcceptCall(first_address),
                    Command::RejectCall(second_address),
                    kind::BYE,
                )
            } else {
                (
                    Command::RejectCall(first_address),
                    Command::AcceptCall(second_address),
                    kind::HELLO,
                )
            };
            commands.send(stale_decision).unwrap();
            commands.send(current_decision).unwrap();
            let mut packet = [0; 64];
            let (length, _) = timeout(TEST_TIMEOUT, second.recv_from(&mut packet))
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                Packet::decode(&packet[..length]).unwrap().kind,
                expected_packet
            );
            commands.send(Command::Stop).unwrap();
            timeout(TEST_TIMEOUT, session)
                .await
                .unwrap()
                .unwrap()
                .unwrap();
        }
    }
}

#[cfg(test)]
mod peer_list_tests {
    use super::*;

    fn service(instance: &str, ip: &str, port: u16) -> ServiceInfo {
        ServiceInfo::new(
            SERVICE_TYPE,
            instance,
            "audiolan.local.",
            ip,
            port,
            None::<std::collections::HashMap<String, String>>,
        )
        .unwrap()
    }

    #[test]
    fn local_advertisement_has_its_own_service_and_address_record_names() {
        let info = service_info(PORT, "192.168.1.20".parse().unwrap()).unwrap();

        assert_ne!(info.get_fullname(), "audiolan._audiolan._udp.local.");
        assert_ne!(info.get_hostname(), "audiolan.local.");
        assert!(info.get_property_val_str("name").is_some());
    }

    #[test]
    fn reopening_room_keeps_its_identity_after_address_changes() {
        let first = service_info(PORT, "192.168.1.20".parse().unwrap()).unwrap();
        let reopened = service_info(PORT, "192.168.1.21".parse().unwrap()).unwrap();

        assert_eq!(first.get_fullname(), reopened.get_fullname());
        assert_eq!(first.get_hostname(), reopened.get_hostname());
        assert_eq!(
            pick_addr(&reopened),
            Some("192.168.1.21:47823".parse().unwrap())
        );
    }

    #[test]
    fn rooms_from_computers_sharing_a_hostname_discover_separately() {
        let first =
            service_info_for_instance(PORT, "192.168.1.20".parse().unwrap(), "Studio", 1).unwrap();
        let second =
            service_info_for_instance(PORT, "192.168.1.21".parse().unwrap(), "Studio", 2).unwrap();
        assert_ne!(first.get_hostname(), second.get_hostname());

        let first = peer_from_service(&first).unwrap();
        let second = peer_from_service(&second).unwrap();
        let mut peers = PeerDirectory::default();
        peers.upsert(first.clone());
        peers.upsert(second.clone());

        assert_eq!(peers.len(), 2);
        assert_eq!(
            peers.selected_address(&first.id),
            Some("192.168.1.20:47823".parse().unwrap())
        );
        assert_eq!(
            peers.selected_address(&second.id),
            Some("192.168.1.21:47823".parse().unwrap())
        );
    }

    #[test]
    fn discovered_computer_uses_its_display_name_from_txt() {
        let info = ServiceInfo::new(
            SERVICE_TYPE,
            "audiolan-estacao-1234",
            "audiolan-estacao-1234.local.",
            "192.168.1.20",
            PORT,
            &[("name", "Estação. Principal")][..],
        )
        .unwrap();

        let peer = peer_from_service(&info).unwrap();

        assert_eq!(peer.name, "Estação. Principal");
        assert_eq!(peer.id, "audiolan-estacao-1234._audiolan._udp.local.");
    }

    #[test]
    fn legacy_generic_name_is_distinguished_by_ipv4_address() {
        let peer = peer_from_service(&service("audiolan", "192.168.1.20", PORT)).unwrap();

        assert_eq!(peer.name, "Computador 192.168.1.20");
        assert_eq!(peer.address, "192.168.1.20:47823".parse().unwrap());
    }

    #[test]
    fn legacy_instance_name_keeps_embedded_periods() {
        let peer = peer_from_service(&service("Studio.Principal", "192.168.1.20", PORT)).unwrap();

        assert_eq!(peer.name, "Studio.Principal");
    }

    #[test]
    fn peer_list_updates_and_removes_by_stable_service_name() {
        let mut peers = PeerDirectory::default();
        let first = peer_from_service(&service("Studio", "192.168.1.20", PORT)).unwrap();
        peers.upsert(first.clone());

        let updated = peer_from_service(&service("Studio", "192.168.1.21", PORT + 1)).unwrap();
        peers.upsert(updated.clone());

        assert_eq!(peers.len(), 1);
        assert_eq!(peers.get(&first.id), Some(&updated));
        assert_eq!(peers.remove(&first.id), Some(updated));
        assert!(peers.is_empty());
    }

    #[test]
    fn selected_peer_keeps_its_address_when_multiple_services_exist() {
        let studio = peer_from_service(&service("Studio", "192.168.1.20", PORT)).unwrap();
        let laptop = peer_from_service(&service("Laptop", "192.168.1.30", PORT + 1)).unwrap();
        let mut peers = PeerDirectory::default();
        peers.upsert(studio.clone());
        peers.upsert(laptop.clone());

        assert_eq!(peers.selected_address(&laptop.id), Some(laptop.address));
        assert_ne!(peers.selected_address(&laptop.id), Some(studio.address));
    }
}

#[cfg(test)]
mod quality_tests {
    use super::*;

    #[test]
    fn missing_samples_are_not_reported_as_a_good_connection() {
        let quality = NetworkQualityTracker::default().snapshot();
        assert!(!quality.sufficient_samples);
        assert_eq!(quality.grade, QualityGrade::AwaitingData);
        assert_eq!(quality.rtt_ms, None);
        assert_eq!(quality.jitter_ms, None);
        assert_eq!(quality.loss_percent, None);
    }

    #[test]
    fn a_matching_pong_records_round_trip_time() {
        let mut tracker = NetworkQualityTracker::default();
        let sent = Instant::now();
        tracker.ping_sent(0xDEAD_BEEF, sent);
        tracker.pong_received(0xDEAD_BEEF, sent + Duration::from_millis(8));

        assert_eq!(tracker.snapshot().rtt_ms, Some(8.0));
    }

    #[test]
    fn reordered_and_duplicate_audio_packets_do_not_overcount_loss() {
        let mut tracker = NetworkQualityTracker::default();
        let start = Instant::now();
        tracker.audio_received(65_534, start);
        tracker.audio_received(0, start + Duration::from_millis(40));
        assert_eq!(tracker.snapshot().loss_percent, Some(33.3));

        tracker.audio_received(65_535, start + Duration::from_millis(60));
        tracker.audio_received(65_535, start + Duration::from_millis(80));
        assert_eq!(tracker.snapshot().loss_percent, Some(0.0));
        assert_eq!(tracker.snapshot().jitter_ms, Some(0.0));
    }

    #[test]
    fn quality_thresholds_keep_an_unstable_link_connected() {
        let mut tracker = NetworkQualityTracker::default();
        let start = Instant::now();
        for nonce in 0_u32..3 {
            let sent = start + Duration::from_secs(u64::from(nonce));
            tracker.ping_sent(nonce, sent);
            tracker.pong_received(nonce, sent + Duration::from_millis(200));
        }
        for seq in 0..20 {
            tracker.audio_received(seq, start + Duration::from_millis(u64::from(seq) * 20));
        }

        let quality = tracker.snapshot();
        assert!(quality.sufficient_samples);
        assert_eq!(quality.grade, QualityGrade::Unstable);
    }
}
