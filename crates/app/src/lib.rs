//! GUI compartilhada (iced) — mesma janela para servidor e cliente.
//!
//! Direção aprovada (ver AGENTS.md): descoberta e controles de chamada juntos,
//! navegação lateral, qualidade de rede e ferramentas avançadas de áudio.
//!
//! A GUI consulta os workers de rede e áudio sem espera em [`Message::Tick`].

mod call_history;

use std::net::IpAddr;
#[cfg(target_os = "linux")]
use std::process::Command;
use std::time::{Duration, Instant};

use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::widget::{button, column, container, row, slider, text, Canvas, Space};
use iced::{
    mouse, Background, Border, Color, Element, Font, Length, Point, Rectangle, Renderer, Size,
    Subscription, Task, Theme,
};

use audiolan_audio::call::{AudioWorker, CallAudio};
use audiolan_audio::{AnalysisSnapshot, AudioDevice, AudioDeviceList, AudioEngine, VoiceControls};
use audiolan_net::{
    Command as NetCommand, Event as NetEvent, NetHandle, NetworkDiagnostic, NetworkQuality,
    PeerDirectory, QualityGrade, Side,
};

mod audio_check;
#[cfg(target_os = "linux")]
mod hyprland_mini;
mod invitation_alert;
mod keyboard_controls;
mod layout;
mod updates;

const APP_TITLE: &str = "audiolan";
const MINI_TITLE: &str = "audiolan mini";

// ── tokens ────────────────────────────────────────────────────────────
const fn rgb8(r: u8, g: u8, b: u8) -> Color {
    Color {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a: 1.0,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AppearanceMode {
    Light,
    Dark,
}

impl AppearanceMode {
    fn from_system(mode: dark_light::Mode) -> Self {
        match mode {
            dark_light::Mode::Light => Self::Light,
            dark_light::Mode::Dark | dark_light::Mode::Unspecified => Self::Dark,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct SemanticPalette {
    background: Color,
    background_top: Color,
    surface: Color,
    line: Color,
    accent: Color,
    text: Color,
    muted: Color,
    danger: Color,
    input_signal: Color,
    output_signal: Color,
}

impl SemanticPalette {
    const fn for_mode(mode: AppearanceMode) -> Self {
        match mode {
            AppearanceMode::Dark => Self {
                background: rgb8(0x08, 0x0D, 0x10),
                background_top: rgb8(0x0E, 0x16, 0x1A),
                surface: rgb8(0x15, 0x20, 0x26),
                line: rgb8(0x35, 0x4B, 0x54),
                accent: rgb8(0x00, 0xE5, 0xA0),
                text: rgb8(0xEC, 0xEC, 0xEF),
                muted: rgb8(0xA3, 0xA3, 0xAA),
                danger: rgb8(0xED, 0x77, 0x77),
                input_signal: rgb8(0xA2, 0xC7, 0xF5),
                output_signal: rgb8(0x83, 0xE7, 0xBC),
            },
            AppearanceMode::Light => Self {
                background: rgb8(0xE9, 0xEF, 0xEF),
                background_top: rgb8(0xFF, 0xFF, 0xFF),
                surface: rgb8(0xF5, 0xF8, 0xF8),
                line: rgb8(0xBD, 0xCB, 0xCE),
                accent: rgb8(0x00, 0x82, 0x5E),
                text: rgb8(0x17, 0x20, 0x26),
                muted: rgb8(0x5E, 0x69, 0x70),
                danger: rgb8(0xB8, 0x31, 0x3A),
                input_signal: rgb8(0x28, 0x54, 0x85),
                output_signal: rgb8(0x22, 0x62, 0x50),
            },
        }
    }
}

fn color_luminance(color: Color) -> f32 {
    let linear = |channel: f32| {
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
}

fn contrast_ratio(foreground: Color, background: Color) -> f32 {
    let first = color_luminance(foreground);
    let second = color_luminance(background);
    (first.max(second) + 0.05) / (first.min(second) + 0.05)
}

fn safe_accent(accent: Color, mode: AppearanceMode) -> Color {
    let background = SemanticPalette::for_mode(mode).background_top;
    if contrast_ratio(accent, background) >= 4.5 {
        return accent;
    }

    let target = if color_luminance(background) > 0.5 {
        Color::BLACK
    } else {
        Color::WHITE
    };
    for step in 1..=100 {
        let amount = step as f32 / 100.0;
        let candidate = Color {
            r: accent.r + (target.r - accent.r) * amount,
            g: accent.g + (target.g - accent.g) * amount,
            b: accent.b + (target.b - accent.b) * amount,
            a: 1.0,
        };
        if contrast_ratio(candidate, background) >= 4.5 {
            return candidate;
        }
    }
    target
}

fn accent_foreground(accent: Color) -> Color {
    let dark = Color::BLACK;
    let light = Color::WHITE;
    if contrast_ratio(dark, accent) >= contrast_ratio(light, accent) {
        dark
    } else {
        light
    }
}

#[cfg(target_os = "linux")]
fn parse_system_accent(value: &str) -> Option<Color> {
    match value
        .trim()
        .trim_matches(['\'', '"'])
        .to_ascii_lowercase()
        .as_str()
    {
        "blue" => Some(rgb8(0x35, 0x84, 0xE4)),
        "teal" => Some(rgb8(0x21, 0x90, 0xA4)),
        "green" => Some(rgb8(0x3A, 0x94, 0x4A)),
        "yellow" => Some(rgb8(0xC8, 0x88, 0x00)),
        "orange" => Some(rgb8(0xED, 0x5B, 0x00)),
        "red" => Some(rgb8(0xE6, 0x2D, 0x42)),
        "pink" => Some(rgb8(0xD5, 0x61, 0x99)),
        "purple" => Some(rgb8(0x91, 0x41, 0xAC)),
        "slate" => Some(rgb8(0x6F, 0x83, 0x96)),
        _ => None,
    }
}

fn read_system_accent() -> Option<Color> {
    #[cfg(target_os = "linux")]
    {
        let output = Command::new("gsettings")
            .args(["get", "org.gnome.desktop.interface", "accent-color"])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        return parse_system_accent(std::str::from_utf8(&output.stdout).ok()?);
    }

    #[cfg(not(target_os = "linux"))]
    None
}

const MONO: Font = Font {
    family: iced::font::Family::Monospace,
    weight: iced::font::Weight::Normal,
    stretch: iced::font::Stretch::Normal,
    style: iced::font::Style::Normal,
};
const WAVEFORM_SAMPLES: usize = 96;
const GAIN_SLIDER_STEP: f32 = 0.01;

/// Títulos hero — sans-serif em bold (2 pesos, ver AGENTS.md).
const HERO: Font = Font {
    family: iced::font::Family::SansSerif,
    weight: iced::font::Weight::Bold,
    stretch: iced::font::Stretch::Normal,
    style: iced::font::Style::Normal,
};

// Escala tipográfica compartilhada por todas as páginas da interface.
const TYPE_CAPTION: u16 = 12;
const TYPE_LABEL: u16 = 14;
const TYPE_BODY: u16 = 15;
const TYPE_SECTION: u16 = 17;
const TYPE_HEADING: u16 = 19;
const TYPE_TITLE: u16 = 23;
const TYPE_PAGE_TITLE: u16 = 29;
const TYPE_CONNECTED_COMPACT: u16 = 29;
const TYPE_CONNECTED: u16 = 38;
const TYPE_IDLE_COMPACT: u16 = 31;
const TYPE_IDLE: u16 = 35;

fn fade(color: Color, opacity: f32) -> Color {
    Color {
        a: color.a * opacity.clamp(0.0, 1.0),
        ..color
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Server,
    Client,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Disconnected,
    Browsing,
    Connecting,
    Connected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DiscoveryTab {
    Available,
    History,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AdvancedTab {
    Analyzer,
    Equalizer,
    Effects,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AppPage {
    Call,
    Advanced,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SpectrumPresentation {
    Waiting,
    Unavailable,
    Quiet,
    Active,
}

fn phase_metric_label(phase_difference_deg: Option<f32>) -> Option<String> {
    phase_difference_deg
        .filter(|phase| phase.is_finite())
        .map(|phase| format!("{phase:.0}°"))
}

fn spectrum_presentation(
    connected: bool,
    has_audio: bool,
    values: &[f32; 64],
) -> SpectrumPresentation {
    if !connected {
        SpectrumPresentation::Waiting
    } else if !has_audio {
        SpectrumPresentation::Unavailable
    } else if values.iter().any(|dbfs| *dbfs > -110.0) {
        SpectrumPresentation::Active
    } else {
        SpectrumPresentation::Quiet
    }
}

fn compact_layout(width: f32) -> bool {
    width < 800.0
}

fn compact_navigation(width: f32) -> bool {
    width < 850.0
}

fn peer_actions_allowed(phase: Phase) -> bool {
    phase == Phase::Browsing
}

fn should_reset_call_scroll(
    previous_phase: Phase,
    phase: Phase,
    page: AppPage,
    width: f32,
) -> bool {
    previous_phase != Phase::Connected
        && phase == Phase::Connected
        && page == AppPage::Call
        && compact_navigation(width)
}

fn quantize_gain(value: f32) -> f32 {
    (value.clamp(0.0, 1.0) / GAIN_SLIDER_STEP).round() * GAIN_SLIDER_STEP
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VoicePreset {
    Natural,
    Clear,
    Broadcast,
}

struct App {
    role: Role,
    page: AppPage,
    appearance: AppearanceMode,
    system_accent: Option<Color>,
    mint_accent: bool,
    reduced_motion: bool,
    show_network_details: bool,
    phase: Phase,
    muted: bool,
    mic_gain: f32,
    out_gain: f32,
    waveform_levels: [[f32; WAVEFORM_SAMPLES]; 2],
    started: Option<Instant>,
    /// Worker de rede; Some enquanto conectando/conectado.
    net: Option<NetHandle>,
    audio_worker: Option<AudioWorker>,
    audio_opening: Option<CallAudio>,
    /// Pipeline de áudio (cpal + opus); Some quando os dispositivos estão prontos.
    audio: Option<CallAudio>,
    audio_start_pending: bool,
    audio_start_error: Option<String>,
    /// Motivo da última queda, exibido enquanto a descoberta/serviço é retomado.
    connection_notice: Option<String>,
    reconnect_at: Option<Instant>,
    peers: PeerDirectory,
    selected_peer: Option<String>,
    direct_address: Option<String>,
    direct_address_id: iced::widget::text_input::Id,
    copied_room_ip: bool,
    outgoing_address: Option<std::net::SocketAddr>,
    connected_peer: Option<String>,
    incoming_call: Option<std::net::SocketAddr>,
    accepting_call: Option<std::net::SocketAddr>,
    invitation_alert: invitation_alert::InvitationAlert,
    call_history: call_history::CallHistory,
    discovery_tab: DiscoveryTab,
    network_quality: Option<NetworkQuality>,
    network_diagnostics: NetworkDiagnostics,
    main_window: Option<iced::window::Id>,
    main_window_size: Size,
    restore_window_size: Option<Size>,
    mini_mode: bool,
    #[cfg(target_os = "linux")]
    hyprland_mini: hyprland_mini::HyprlandMini,
    call_scroll_id: iced::widget::scrollable::Id,
    advanced_scroll_id: iced::widget::scrollable::Id,
    settings_scroll_id: iced::widget::scrollable::Id,
    advanced_tab: AdvancedTab,
    voice_controls: VoiceControls,
    analysis: AnalysisSnapshot,
    audio_devices: AudioDeviceList,
    selected_input_device: Option<AudioDevice>,
    selected_output_device: Option<AudioDevice>,
    audio_devices_error: Option<String>,
    audio_check: audio_check::AudioCheck,
    keyboard_focus: Option<keyboard_controls::Target>,
    keyboard_activation: Option<(iced::keyboard::Key, keyboard_controls::Target)>,
    updates: updates::Updates,
}

#[derive(Debug, Default)]
struct NetworkDiagnostics {
    local_ipv4_checked: bool,
    local_ipv4: Option<IpAddr>,
    discovery_ready: bool,
    server_ready: bool,
    search_started_at: Option<Instant>,
}

impl App {
    fn new(role: Role) -> Self {
        Self {
            role,
            page: AppPage::Call,
            appearance: AppearanceMode::Dark,
            system_accent: None,
            mint_accent: false,
            reduced_motion: false,
            show_network_details: false,
            phase: Phase::Disconnected,
            muted: true,
            mic_gain: 0.7,
            out_gain: 0.55,
            waveform_levels: [[0.0; WAVEFORM_SAMPLES]; 2],
            started: None,
            net: None,
            audio_worker: None,
            audio_opening: None,
            audio: None,
            audio_start_pending: false,
            audio_start_error: None,
            connection_notice: None,
            reconnect_at: None,
            peers: PeerDirectory::default(),
            selected_peer: None,
            direct_address: None,
            direct_address_id: iced::widget::text_input::Id::unique(),
            copied_room_ip: false,
            outgoing_address: None,
            connected_peer: None,
            incoming_call: None,
            accepting_call: None,
            invitation_alert: invitation_alert::InvitationAlert::default(),
            call_history: call_history::CallHistory::default(),
            discovery_tab: DiscoveryTab::Available,
            network_quality: None,
            network_diagnostics: NetworkDiagnostics::default(),
            main_window: None,
            main_window_size: Size::new(900.0, 720.0),
            restore_window_size: None,
            mini_mode: false,
            #[cfg(target_os = "linux")]
            hyprland_mini: hyprland_mini::HyprlandMini::default(),
            call_scroll_id: iced::widget::scrollable::Id::unique(),
            advanced_scroll_id: iced::widget::scrollable::Id::unique(),
            settings_scroll_id: iced::widget::scrollable::Id::unique(),
            advanced_tab: AdvancedTab::Analyzer,
            voice_controls: VoiceControls::default(),
            analysis: AnalysisSnapshot::default(),
            audio_devices: AudioDeviceList::default(),
            selected_input_device: None,
            selected_output_device: None,
            audio_devices_error: None,
            audio_check: audio_check::AudioCheck::default(),
            keyboard_focus: None,
            keyboard_activation: None,
            updates: updates::Updates::default(),
        }
    }

    fn set_phase(&mut self, phase: Phase) {
        if self.phase != phase {
            self.keyboard_focus = None;
            self.keyboard_activation = None;
        }
        if self.phase != Phase::Connected && phase == Phase::Connected {
            self.muted = true;
        }
        if phase != Phase::Connecting {
            self.accepting_call = None;
        }
        if phase != Phase::Connected {
            self.waveform_levels = [[0.0; WAVEFORM_SAMPLES]; 2];
            self.analysis = AnalysisSnapshot::default();
            self.audio = None;
            self.audio_opening = None;
            self.audio_start_pending = false;
            self.audio_start_error = None;
        }
        if matches!(phase, Phase::Connecting | Phase::Connected) {
            self.audio_check.stop();
        }
        self.phase = phase;
    }

    fn record_waveform(&mut self, levels: [f32; 2]) {
        for (history, level) in self.waveform_levels.iter_mut().zip(levels) {
            if self.reduced_motion {
                history.fill(level);
            } else {
                history.rotate_left(1);
                history[WAVEFORM_SAMPLES - 1] = level;
            }
        }
    }

    fn elapsed(&self) -> String {
        match self.started {
            Some(t) => {
                let s = t.elapsed().as_secs();
                format!("{:02}:{:02}", s / 60, s % 60)
            }
            None => "--:--".into(),
        }
    }

    fn palette(&self) -> SemanticPalette {
        let mut palette = SemanticPalette::for_mode(self.appearance);
        if let Some(accent) = self.system_accent.filter(|_| !self.mint_accent) {
            palette.accent = safe_accent(accent, self.appearance);
        }
        palette
    }

    fn selected_peer_name(&self) -> Option<String> {
        self.selected_peer
            .as_deref()
            .and_then(|id| self.peers.list().into_iter().find(|peer| peer.id == id))
            .map(|peer| peer.name)
    }

    fn discovery_timed_out(&self) -> bool {
        self.role == Role::Client
            && self.phase == Phase::Browsing
            && self.peers.is_empty()
            && self
                .network_diagnostics
                .search_started_at
                .is_some_and(|started| started.elapsed() >= Duration::from_secs(10))
    }

    fn remember_connected_peer(&mut self, address: std::net::SocketAddr) {
        self.connected_peer = Some(
            self.selected_peer_name()
                .or_else(|| self.call_history.active_name().map(str::to_owned))
                .unwrap_or_else(|| {
                    let role = match self.role {
                        Role::Server => "Cliente",
                        Role::Client => "Servidor",
                    };
                    format!("{role} · {}", address.ip())
                }),
        );
    }

    fn connected_peer_name(&self) -> String {
        self.connected_peer
            .clone()
            .or_else(|| self.selected_peer_name())
            .unwrap_or_else(|| "Conectado".into())
    }
}

#[derive(Debug, Clone)]
enum Message {
    AppearanceChanged(AppearanceMode),
    SystemAccentDetected(Option<Color>),
    Navigate(AppPage),
    ChooseRole(Role),
    Start,
    RefreshPeers,
    #[cfg(test)]
    SelectPeer(String),
    ConnectPeer(std::net::SocketAddr),
    ToggleDirectAddress,
    EditDirectAddress(String),
    SubmitDirectAddress,
    CopyAddress(String),
    AcceptCall(std::net::SocketAddr),
    RejectCall(std::net::SocketAddr),
    Cancel,
    Disconnect,
    RecoverAudio,
    MiniNext,
    ToggleMute,
    MicGain(f32),
    OutGain(f32),
    SelectAdvancedTab(AdvancedTab),
    SelectDiscoveryTab(DiscoveryTab),
    EqGain(usize, f32),
    ToggleGate,
    ToggleCompressor,
    TogglePresence,
    SetVoiceControls(VoiceControls),
    AudioDevicesLoaded(Result<AudioDeviceList, String>),
    AudioCheck(audio_check::Event),
    Keyboard(iced::keyboard::Key, iced::keyboard::Modifiers),
    KeyboardActivation {
        key: iced::keyboard::Key,
        modifiers: iced::keyboard::Modifiers,
        pressed: bool,
    },
    RefreshAudioDevices,
    SelectInputDevice(AudioDevice),
    SelectOutputDevice(AudioDevice),
    SetMintAccent(bool),
    ToggleReducedMotion,
    ToggleNetworkDetails,
    OpenMini,
    RestoreMain,
    #[cfg(target_os = "linux")]
    HyprlandMiniResized {
        revision: u64,
        size: Size,
    },
    MainOpened,
    WindowFocused(iced::window::Id, bool),
    WindowResized(iced::window::Id, Size),
    CloseRequested(iced::window::Id),
    Tick(Instant),
    Update(updates::Action),
    /// Esc: expande o mini ou retorna aos controles da chamada.
    Escape,
}

fn update(app: &mut App, msg: Message) -> Task<Message> {
    let task = update_inner(app, msg);
    if let Some(id) = app.main_window {
        return Task::batch([task, app.invitation_alert.update(id, app.incoming_call)]);
    }
    task
}

fn update_inner(app: &mut App, msg: Message) -> Task<Message> {
    match msg {
        Message::AppearanceChanged(mode) => app.appearance = mode,
        Message::Update(action) => return updates::handle(app, action),
        Message::AudioCheck(event) => return audio_check::update(app, event),
        Message::Keyboard(key, modifiers) => return update_keyboard(app, key, modifiers),
        Message::KeyboardActivation {
            key,
            modifiers,
            pressed,
        } => {
            if pressed {
                if let Some(keyboard_controls::Command::Activate(target)) =
                    keyboard_controls::command(key.clone(), modifiers, app.keyboard_focus)
                {
                    app.keyboard_activation.get_or_insert((key, target));
                }
            } else if let Some((armed_key, target)) = app.keyboard_activation.take() {
                if key == armed_key && app.keyboard_focus == Some(target) {
                    return update_keyboard(app, key, modifiers);
                }
            }
        }
        Message::SystemAccentDetected(accent) => app.system_accent = accent,
        Message::Navigate(page) => {
            if app.page != page {
                app.keyboard_focus = Some(keyboard_controls::Target::Navigate(page));
                app.audio_check.stop();
            }
            app.page = page;
            if cfg!(windows) && page == AppPage::Settings {
                return audio_devices_task();
            }
        }
        Message::SetMintAccent(mint) => app.mint_accent = mint,
        Message::ToggleReducedMotion => {
            app.reduced_motion = !app.reduced_motion;
            let levels = app.waveform_levels.map(|lane| lane[WAVEFORM_SAMPLES - 1]);
            app.waveform_levels = [[0.0; WAVEFORM_SAMPLES]; 2];
            app.record_waveform(levels);
        }
        Message::ToggleNetworkDetails => app.show_network_details = !app.show_network_details,
        Message::ChooseRole(role) => choose_role(app, role),
        Message::Start => {
            app.connection_notice = None;
            start_network(app);
        }
        Message::RefreshPeers => {
            if matches!(app.role, Role::Client) && app.phase != Phase::Connected {
                app.net = None;
                app.connection_notice = None;
                start_network(app);
            }
        }
        #[cfg(test)]
        Message::SelectPeer(id) if peer_actions_allowed(app.phase) => app.selected_peer = Some(id),
        #[cfg(test)]
        Message::SelectPeer(_) => {}
        Message::CopyAddress(address) => {
            app.copied_room_ip = true;
            return iced::clipboard::write(address);
        }
        Message::ToggleDirectAddress => {
            app.direct_address = app.direct_address.is_none().then(String::new);
            if app.direct_address.is_some() {
                app.keyboard_focus = Some(keyboard_controls::Target::AddressInput);
                return iced::widget::text_input::focus(app.direct_address_id.clone());
            }
            app.keyboard_focus = Some(keyboard_controls::Target::DirectAddress);
        }
        Message::EditDirectAddress(value) => {
            app.direct_address = Some(value);
            app.keyboard_focus = Some(keyboard_controls::Target::AddressInput);
        }
        Message::SubmitDirectAddress => {
            if !app.updates.installing
                && app.role == Role::Client
                && matches!(app.phase, Phase::Browsing | Phase::Disconnected)
            {
                if let Some(address) = app.direct_address.as_deref().and_then(parse_direct_address)
                {
                    app.net = Some(NetHandle::spawn(Side::DirectClient(address)));
                    app.selected_peer = None;
                    app.outgoing_address = Some(address);
                    app.call_history.incoming(address);
                    app.direct_address = None;
                    app.connection_notice = None;
                    app.reconnect_at = None;
                    app.network_diagnostics = NetworkDiagnostics::default();
                    app.set_phase(Phase::Connecting);
                }
            }
        }
        Message::ConnectPeer(address) => {
            if app.role == Role::Client && peer_actions_allowed(app.phase) {
                if let Some(net) = &app.net {
                    app.selected_peer = app
                        .peers
                        .list()
                        .into_iter()
                        .find(|peer| peer.address == address)
                        .map(|peer| peer.id);
                    app.outgoing_address = Some(address);
                    app.call_history
                        .incoming_named(address, app.selected_peer_name());
                    app.direct_address = None;
                    app.connection_notice = None;
                    net.send(NetCommand::Connect(address));
                    app.set_phase(Phase::Connecting);
                }
            }
        }
        Message::AcceptCall(address) if app.incoming_call == Some(address) => {
            if let Some(net) = &app.net {
                app.audio_check.stop();
                net.send(NetCommand::AcceptCall(address));
                app.accepting_call = Some(address);
                app.incoming_call = None;
                app.keyboard_focus = None;
            }
        }
        Message::RejectCall(address) if app.incoming_call == Some(address) => {
            if let Some(net) = &app.net {
                net.send(NetCommand::RejectCall(address));
                app.call_history.rejected(address);
                app.incoming_call = None;
                app.keyboard_focus = None;
            }
        }
        Message::AcceptCall(_) | Message::RejectCall(_) => {}
        Message::Cancel => {
            if let Some(address) = app.outgoing_address.or(app.incoming_call) {
                app.call_history.cancelled(address);
            }
            app.audio_check.stop();
            app.net = None; // Drop manda Stop no worker
            app.reconnect_at = None;
            app.connection_notice = None;
            app.set_phase(Phase::Disconnected);
            app.peers.clear();
            app.outgoing_address = None;
            app.selected_peer = None;
            app.connected_peer = None;
            app.network_quality = None;
            app.network_diagnostics = NetworkDiagnostics::default();
            app.incoming_call = None;
        }
        Message::Disconnect => {
            end_call(app);
        }
        Message::RecoverAudio
            if app.phase == Phase::Connected && app.audio_start_error.is_some() =>
        {
            end_call(app);
            let settings = update(app, Message::Navigate(AppPage::Settings));
            let restore = update(app, Message::RestoreMain);
            return Task::batch([settings, restore]);
        }
        Message::RecoverAudio => {}
        Message::MiniNext => {
            if app.mini_mode && mini_next_label(app).is_some() {
                if app.phase == Phase::Disconnected && app.reconnect_at.is_none() {
                    app.connection_notice = None;
                    start_network(app);
                }
                app.discovery_tab = DiscoveryTab::Available;
                app.page = AppPage::Call;
                return update(app, Message::RestoreMain);
            }
        }
        Message::Escape => {
            if app.mini_mode {
                return update(app, Message::RestoreMain);
            }
            if app.page != AppPage::Call {
                return update(app, Message::Navigate(AppPage::Call));
            } else if app.direct_address.is_some() {
                return update(app, Message::ToggleDirectAddress);
            } else {
                app.show_network_details = false;
            }
        }
        Message::SelectDiscoveryTab(tab) => {
            app.discovery_tab = tab;
            app.keyboard_focus = Some(keyboard_controls::Target::Discovery(tab));
        }
        Message::ToggleMute => {
            if app.phase == Phase::Connected
                && !app.audio_start_pending
                && app.audio_start_error.is_none()
            {
                app.muted = !app.muted;
                if app.muted {
                    app.waveform_levels[0].fill(0.0);
                }
                if let Some(a) = &app.audio {
                    a.set_muted(app.muted);
                }
            }
        }
        Message::MicGain(v) => {
            app.mic_gain = quantize_gain(v);
            if let Some(a) = &app.audio {
                a.set_mic_gain(app.mic_gain);
            }
        }
        Message::OutGain(v) => {
            app.out_gain = quantize_gain(v);
            if let Some(a) = &app.audio {
                a.set_out_gain(app.out_gain);
            }
        }
        Message::SelectAdvancedTab(tab) => {
            app.advanced_tab = tab;
            app.keyboard_focus = Some(keyboard_controls::Target::Advanced(tab));
        }
        Message::EqGain(band, value) => {
            if let Some(gain) = app.voice_controls.eq_gain_db.get_mut(band) {
                *gain = value;
                if let Some(audio) = &app.audio {
                    audio.set_voice_controls(app.voice_controls);
                }
            }
        }
        Message::ToggleGate => {
            app.voice_controls.noise_gate = !app.voice_controls.noise_gate;
            if let Some(audio) = &app.audio {
                audio.set_voice_controls(app.voice_controls);
            }
        }
        Message::ToggleCompressor => {
            app.voice_controls.compressor = !app.voice_controls.compressor;
            if let Some(audio) = &app.audio {
                audio.set_voice_controls(app.voice_controls);
            }
        }
        Message::TogglePresence => {
            app.voice_controls.presence = !app.voice_controls.presence;
            if let Some(audio) = &app.audio {
                audio.set_voice_controls(app.voice_controls);
            }
        }
        Message::SetVoiceControls(controls) => {
            app.voice_controls = controls;
            if let Some(audio) = &app.audio {
                audio.set_voice_controls(controls);
            }
        }
        Message::AudioDevicesLoaded(Ok(devices)) => {
            app.selected_input_device = pick_audio_device(
                app.selected_input_device.as_ref(),
                &devices.inputs,
                cfg!(windows),
            );
            app.selected_output_device = pick_audio_device(
                app.selected_output_device.as_ref(),
                &devices.outputs,
                cfg!(windows),
            );
            app.audio_devices = devices;
            app.audio_devices_error = None;
        }
        Message::AudioDevicesLoaded(Err(error)) => app.audio_devices_error = Some(error),
        Message::RefreshAudioDevices => return audio_devices_task(),
        Message::SelectInputDevice(device) if !cfg!(windows) && app.phase != Phase::Connected => {
            app.selected_input_device = Some(device);
        }
        Message::SelectInputDevice(_) => {}
        Message::SelectOutputDevice(device) if !cfg!(windows) && app.phase != Phase::Connected => {
            app.selected_output_device = Some(device);
        }
        Message::SelectOutputDevice(_) => {}
        Message::OpenMini => {
            app.keyboard_focus = None;
            app.audio_check.stop();
            if !app.mini_mode {
                if let Some(id) = app.main_window {
                    app.restore_window_size = Some(app.main_window_size);
                    app.main_window_size = mini_window_size();
                    app.mini_mode = true;
                    return resize_for_mini(app, id, true, mini_window_size());
                }
            }
        }
        Message::RestoreMain => {
            app.keyboard_focus = None;
            if app.mini_mode {
                if let Some(id) = app.main_window {
                    let restored_size = app
                        .restore_window_size
                        .take()
                        .unwrap_or_else(default_main_window_size);
                    app.main_window_size = restored_size;
                    app.mini_mode = false;
                    return resize_for_mini(app, id, false, restored_size);
                }
            }
        }
        #[cfg(target_os = "linux")]
        Message::HyprlandMiniResized { revision, size } => {
            if app.hyprland_mini.is_current(revision) {
                if let Some(id) = app.main_window {
                    return iced::window::resize(id, size);
                }
            }
        }
        Message::WindowFocused(id, focused) => {
            if app.main_window == Some(id) {
                app.invitation_alert.focus(focused);
            }
        }
        Message::MainOpened => {
            if let Some(id) = app.main_window {
                return iced::window::get_size(id)
                    .map(move |size| Message::WindowResized(id, size));
            }
        }
        Message::WindowResized(id, size) => {
            if app.main_window == Some(id) {
                app.main_window_size = size;
                if !app.mini_mode && (size.width < 560.0 || size.height < 430.0) {
                    let readable_size = Size::new(size.width.max(560.0), size.height.max(430.0));
                    app.main_window_size = readable_size;
                    return iced::window::resize::<Message>(id, readable_size).discard();
                }
            }
        }
        Message::CloseRequested(id) => {
            if app.main_window == Some(id) && !app.updates.installing {
                app.audio_check.stop();
                app.incoming_call = None;
                return app
                    .invitation_alert
                    .close(Task::batch([iced::window::close(id), iced::exit()]));
            }
        }
        Message::Tick(now) => {
            let _ = audio_check::update(app, audio_check::Event::Tick);
            let previous_phase = app.phase;
            let previous_invitation = app.incoming_call;

            if app.net.is_none() && app.reconnect_at.is_some_and(|at| now >= at) {
                start_network(app);
            }

            // Drena eventos do worker de rede (nunca bloqueia a UI).
            let events: Vec<NetEvent> = app.net.as_ref().map(|n| n.poll()).unwrap_or_default();
            for ev in events {
                match ev {
                    NetEvent::Status(_) | NetEvent::ServiceActive => {}
                    NetEvent::NetworkDiagnostic(diagnostic) => match diagnostic {
                        NetworkDiagnostic::LocalIpv4(address) => {
                            app.network_diagnostics.local_ipv4_checked = true;
                            app.network_diagnostics.local_ipv4 = address;
                        }
                        NetworkDiagnostic::DiscoveryReady => {
                            app.network_diagnostics.discovery_ready = true;
                            app.network_diagnostics.search_started_at = Some(now);
                        }
                        NetworkDiagnostic::ServerReady => {
                            app.network_diagnostics.server_ready = true;
                        }
                    },
                    NetEvent::PeerFound(peer) => {
                        app.peers.upsert(peer);
                        if app.selected_peer.is_none() && app.outgoing_address.is_none() {
                            app.selected_peer =
                                app.peers.list().first().map(|peer| peer.id.clone());
                        }
                    }
                    NetEvent::PeerRemoved(id) => {
                        app.peers.remove(&id);
                        if app.outgoing_address.is_none()
                            && app.selected_peer.as_deref() == Some(&id)
                        {
                            app.selected_peer =
                                app.peers.list().first().map(|peer| peer.id.clone());
                        }
                    }
                    NetEvent::IncomingCall(address) => {
                        if matches!(app.role, Role::Server) && app.phase != Phase::Connected {
                            app.audio_check.stop();
                            app.incoming_call = Some(address);
                            app.call_history.incoming(address);
                            app.page = AppPage::Call;
                            app.keyboard_focus = None;
                        }
                    }
                    NetEvent::IncomingCallCancelled(address) => {
                        app.call_history.cancelled(address);
                        if app.incoming_call == Some(address) {
                            app.incoming_call = None;
                            app.keyboard_focus = None;
                        }
                        if app.accepting_call == Some(address) {
                            app.accepting_call = None;
                        }
                    }
                    NetEvent::NetworkQuality(quality) => app.network_quality = Some(quality),
                    NetEvent::Connected(address)
                        if app.net.is_some() && app.phase != Phase::Connected =>
                    {
                        app.call_history
                            .connected_named(address, app.selected_peer_name());
                        app.incoming_call = None;
                        app.remember_connected_peer(address);
                        app.outgoing_address = None;
                        app.connection_notice = None;
                        app.set_phase(Phase::Connected);
                        app.started = Some(now);
                        app.audio_start_error = None;
                        app.audio_start_pending = true;
                    }
                    NetEvent::Connected(_) => {}
                    NetEvent::Disconnected(reason) => {
                        network_lost(app, reason);
                    }
                    NetEvent::CallEnded => end_call(app),
                    NetEvent::CallRejected(reason) => {
                        if let Some(address) = app.outgoing_address {
                            app.call_history.rejected(address);
                        }
                        app.net = None;
                        app.reconnect_at = None;
                        app.started = None;
                        app.peers.clear();
                        app.outgoing_address = None;
                        app.selected_peer = None;
                        app.connected_peer = None;
                        app.network_quality = None;
                        app.network_diagnostics = NetworkDiagnostics::default();
                        app.incoming_call = None;
                        app.connection_notice = Some(reason);
                        app.set_phase(Phase::Disconnected);
                    }
                    NetEvent::Audio(frame) => {
                        // Frame Opus do par → jitter buffer → alto-falante.
                        if let Some(audio) = &app.audio {
                            audio.play(frame);
                        }
                    }
                }
            }

            if app.audio_start_pending {
                start_call_audio(app);
            }

            // Os dois níveis vêm do mesmo snapshot de análise usado pela página avançada.
            app.analysis = app
                .audio
                .as_ref()
                .map(CallAudio::analysis)
                .unwrap_or_default();
            if app.phase == Phase::Connected && app.audio.is_some() {
                app.record_waveform(layout::player_waveform_levels(app));
            }

            if should_open_mini_for_call(previous_phase, app.phase) {
                return update(app, Message::OpenMini);
            }
            let invitation_arrived =
                previous_invitation != app.incoming_call && app.incoming_call.is_some();
            if invitation_arrived
                || should_reset_call_scroll(
                    previous_phase,
                    app.phase,
                    app.page,
                    app.main_window_size.width,
                )
            {
                return iced::widget::scrollable::snap_to(
                    app.call_scroll_id.clone(),
                    iced::widget::scrollable::RelativeOffset::START,
                );
            }
        }
    }
    Task::none()
}

fn should_open_mini_for_call(previous: Phase, current: Phase) -> bool {
    previous != Phase::Connected && current == Phase::Connected
}

fn keyboard_targets(app: &App) -> Vec<keyboard_controls::Target> {
    use keyboard_controls::Target;

    let mut targets = if app.mini_mode {
        vec![Target::Expand]
    } else {
        vec![
            Target::Navigate(AppPage::Call),
            Target::Navigate(AppPage::Advanced),
            Target::Navigate(AppPage::Settings),
        ]
    };
    if !app.mini_mode && app.phase == Phase::Connected {
        targets.push(Target::Mini);
    }
    if app.mini_mode {
        if app.updates.show_mini_action() {
            targets.push(Target::ViewUpdate);
        }
    } else {
        updates::banner_targets(app, &mut targets);
        match app.page {
            AppPage::Advanced => {
                targets.extend([
                    Target::Advanced(AdvancedTab::Analyzer),
                    Target::Advanced(AdvancedTab::Equalizer),
                    Target::Advanced(AdvancedTab::Effects),
                ]);
                match app.advanced_tab {
                    AdvancedTab::Analyzer => {
                        targets.extend([Target::MicGain, Target::OutputVolume])
                    }
                    AdvancedTab::Equalizer => targets.extend((0..5).map(Target::EqBand)),
                    AdvancedTab::Effects => targets.extend([
                        Target::Preset(VoicePreset::Natural),
                        Target::Preset(VoicePreset::Clear),
                        Target::Preset(VoicePreset::Broadcast),
                        Target::Gate,
                        Target::Compressor,
                        Target::Presence,
                    ]),
                }
                return targets;
            }
            AppPage::Settings => {
                if !cfg!(windows) && app.phase != Phase::Connected {
                    if !app.audio_devices.inputs.is_empty() {
                        targets.push(Target::InputDevice);
                    }
                    if !app.audio_devices.outputs.is_empty() {
                        targets.push(Target::OutputDevice);
                    }
                }
                if cfg!(windows) || app.phase != Phase::Connected {
                    targets.push(Target::RefreshDevices);
                }
                if let Some((action, _)) = audio_check::keyboard_action(app) {
                    targets.push(Target::AudioCheck(action));
                }
                targets.extend([
                    Target::Accent(false),
                    Target::Accent(true),
                    Target::ReduceMotion,
                ]);
                updates::settings_targets(app, &mut targets);
                return targets;
            }
            AppPage::Call => {}
        }
    }
    if app.incoming_call.is_some() {
        targets.extend([Target::Accept, Target::Decline]);
    } else if app.phase == Phase::Connected {
        if app.audio.is_some() {
            targets.extend([Target::Mute, Target::OutputVolume]);
        }
        if app.audio_start_error.is_some() {
            targets.push(Target::RecoverAudio);
        }
        if !app.mini_mode {
            targets.push(Target::NetworkDetails);
        }
        targets.push(Target::HangUp);
    } else if app.mini_mode {
        if mini_next_label(app).is_some() {
            targets.push(Target::MiniNext);
        }
    } else if !app.mini_mode {
        let discovering = app.role == Role::Client
            && matches!(app.phase, Phase::Browsing | Phase::Disconnected)
            && app.reconnect_at.is_none();
        if discovering {
            targets.push(Target::CreateOrSearch);
            targets.extend([
                Target::Discovery(DiscoveryTab::Available),
                Target::Discovery(DiscoveryTab::History),
            ]);
            if app.discovery_tab == DiscoveryTab::Available {
                targets.push(Target::Refresh);
            }
            if app.discovery_tab == DiscoveryTab::Available && peer_actions_allowed(app.phase) {
                targets.extend(
                    app.peers
                        .list()
                        .into_iter()
                        .map(|peer| Target::Peer(peer.address)),
                );
            }
            targets.push(Target::DirectAddress);
            if let Some(address) = app.direct_address.as_deref() {
                targets.push(Target::AddressInput);
                if parse_direct_address(address).is_some() {
                    targets.push(Target::SubmitAddress);
                }
            }
            if app.phase == Phase::Browsing {
                targets.push(Target::Cancel);
            }
            if let Some((action, _)) = audio_check::keyboard_action(app) {
                targets.push(Target::AudioCheck(action));
            }
        } else {
            if app.role == Role::Server {
                targets.push(Target::CreateOrSearch);
                if app.network_diagnostics.server_ready
                    && app.network_diagnostics.local_ipv4.is_some()
                {
                    targets.push(Target::CopyAddress);
                }
            }
            targets.push(if app.phase == Phase::Connecting || app.net.is_some() {
                Target::Cancel
            } else {
                Target::Refresh
            });
        }
    }
    if !app.mini_mode && app.incoming_call.is_none() && app.phase != Phase::Connected {
        targets.push(Target::NetworkDetails);
    }
    targets
}

fn update_keyboard(
    app: &mut App,
    key: iced::keyboard::Key,
    modifiers: iced::keyboard::Modifiers,
) -> Task<Message> {
    use keyboard_controls::{Command, Target};

    let targets = keyboard_targets(app);
    let current = app.keyboard_focus.filter(|focus| targets.contains(focus));
    let message = match keyboard_controls::command(key, modifiers, current) {
        Some(Command::MoveFocus { backwards }) => {
            app.keyboard_activation = None;
            let next = keyboard_controls::next_target(&targets, current, backwards);
            app.keyboard_focus = next;
            let input = if next == Some(Target::AddressInput) {
                iced::widget::text_input::focus(app.direct_address_id.clone())
            } else if current == Some(Target::AddressInput) {
                // Iced unfocuses all other inputs when focusing by ID. This ID has no widget.
                iced::widget::text_input::focus(iced::widget::text_input::Id::unique())
            } else {
                Task::none()
            };
            let reveal = next.map_or_else(Task::none, keyboard_controls::reveal);
            return Task::batch([input, reveal]);
        }
        Some(Command::Activate(target)) => match target {
            Target::Navigate(page) => Message::Navigate(page),
            Target::Advanced(tab) => Message::SelectAdvancedTab(tab),
            Target::Discovery(tab) => Message::SelectDiscoveryTab(tab),
            Target::Mini => Message::OpenMini,
            Target::Expand => Message::RestoreMain,
            Target::MiniNext => Message::MiniNext,
            Target::Peer(address) => Message::ConnectPeer(address),
            Target::CreateOrSearch => Message::ChooseRole(match app.role {
                Role::Client => Role::Server,
                Role::Server => Role::Client,
            }),
            Target::Refresh if app.phase == Phase::Browsing => Message::RefreshPeers,
            Target::Refresh => Message::Start,
            Target::DirectAddress => Message::ToggleDirectAddress,
            Target::SubmitAddress => Message::SubmitDirectAddress,
            Target::CopyAddress => {
                let Some(address) = app.network_diagnostics.local_ipv4 else {
                    return Task::none();
                };
                Message::CopyAddress(address.to_string())
            }
            Target::Accept | Target::Decline => {
                let Some(address) = app.incoming_call else {
                    return Task::none();
                };
                if target == Target::Accept {
                    Message::AcceptCall(address)
                } else {
                    Message::RejectCall(address)
                }
            }
            Target::Cancel => Message::Cancel,
            Target::Mute => Message::ToggleMute,
            Target::HangUp => Message::Disconnect,
            Target::NetworkDetails => Message::ToggleNetworkDetails,
            Target::RecoverAudio => Message::RecoverAudio,
            Target::ReduceMotion => Message::ToggleReducedMotion,
            Target::RefreshDevices => Message::RefreshAudioDevices,
            Target::Accent(mint) => Message::SetMintAccent(mint),
            Target::CheckUpdate => Message::Update(updates::Action::CheckNow),
            Target::InstallUpdate => Message::Update(updates::Action::Install),
            Target::DismissUpdate => Message::Update(updates::Action::Later),
            Target::ViewUpdate => Message::Update(updates::Action::View),
            Target::Preset(preset) => Message::SetVoiceControls(voice_preset_controls(preset)),
            Target::Gate => Message::ToggleGate,
            Target::Compressor => Message::ToggleCompressor,
            Target::Presence => Message::TogglePresence,
            Target::AudioCheck(action) => {
                let Some((current_action, event)) = audio_check::keyboard_action(app) else {
                    return Task::none();
                };
                if action != current_action {
                    return Task::none();
                }
                Message::AudioCheck(event)
            }
            Target::InputDevice | Target::OutputDevice => {
                return adjust_audio_device(app, target, 1);
            }
            Target::AddressInput | Target::MicGain | Target::OutputVolume | Target::EqBand(_) => {
                return Task::none();
            }
        },
        Some(Command::AdjustGain(Target::MicGain, change)) => {
            Message::MicGain(app.mic_gain + f32::from(change) * GAIN_SLIDER_STEP)
        }
        Some(Command::AdjustGain(Target::OutputVolume, change)) => {
            Message::OutGain(app.out_gain + f32::from(change) * GAIN_SLIDER_STEP)
        }
        Some(Command::AdjustGain(Target::EqBand(band), change)) => Message::EqGain(
            band,
            (app.voice_controls.eq_gain_db[band] + f32::from(change)).clamp(-12.0, 12.0),
        ),
        Some(Command::AdjustGain(
            target @ (Target::InputDevice | Target::OutputDevice),
            change,
        )) => {
            return adjust_audio_device(app, target, change);
        }
        Some(Command::Cancel) => Message::Escape,
        Some(Command::AdjustGain(_, _)) | None => return Task::none(),
    };
    update(app, message)
}

fn adjust_audio_device(
    app: &mut App,
    target: keyboard_controls::Target,
    change: i8,
) -> Task<Message> {
    let input = target == keyboard_controls::Target::InputDevice;
    let (devices, current) = if input {
        (&app.audio_devices.inputs, &app.selected_input_device)
    } else {
        (&app.audio_devices.outputs, &app.selected_output_device)
    };
    if devices.is_empty() {
        return Task::none();
    }
    let next = match current
        .as_ref()
        .and_then(|device| devices.iter().position(|item| item == device))
    {
        Some(index) => {
            (index as isize + isize::from(change)).rem_euclid(devices.len() as isize) as usize
        }
        None if change < 0 => devices.len() - 1,
        None => 0,
    };
    let device = devices[next].clone();
    update(
        app,
        if input {
            Message::SelectInputDevice(device)
        } else {
            Message::SelectOutputDevice(device)
        },
    )
}

fn start_call_audio(app: &mut App) {
    if let Some(opening) = app.audio_opening.as_ref() {
        let Some(result) = opening.poll_started() else {
            return;
        };
        let opening = app.audio_opening.take().unwrap();
        app.audio_start_pending = false;
        match result {
            Ok(()) => {
                opening.set_mic_gain(app.mic_gain);
                opening.set_out_gain(app.out_gain);
                opening.set_voice_controls(app.voice_controls);
                app.audio = Some(opening);
            }
            Err(error) => app.audio_start_error = Some(error),
        }
        return;
    }

    if app.audio_check.is_stopping() {
        return;
    }
    let Some(sender) = app.net.as_ref().map(NetHandle::sender) else {
        app.audio_start_pending = false;
        return;
    };
    let input = if cfg!(windows) {
        None
    } else {
        app.selected_input_device.clone()
    };
    let output = if cfg!(windows) {
        None
    } else {
        app.selected_output_device.clone()
    };
    let worker = app.audio_worker.take().map_or_else(AudioWorker::new, Ok);
    match worker.and_then(|worker| Ok((worker.start(sender, input, output)?, worker))) {
        Ok((opening, worker)) => {
            app.audio_worker = Some(worker);
            app.audio_opening = Some(opening);
        }
        Err(error) => {
            app.audio_start_pending = false;
            app.audio_start_error = Some(error);
        }
    }
}

fn parse_direct_address(value: &str) -> Option<std::net::SocketAddr> {
    use std::net::{Ipv4Addr, SocketAddrV4};
    let value = value.trim();
    let address = value.parse::<SocketAddrV4>().ok().or_else(|| {
        value
            .parse::<Ipv4Addr>()
            .ok()
            .map(|ip| SocketAddrV4::new(ip, audiolan_proto::PORT))
    })?;
    let ip = address.ip();
    (address.port() != 0 && !ip.is_unspecified() && !ip.is_multicast() && !ip.is_broadcast())
        .then_some(address.into())
}

fn start_network(app: &mut App) {
    if app.net.is_some() || app.updates.installing {
        return; // Enter repetido não reinicia a sessão
    }
    let side = match app.role {
        Role::Server => Side::Server,
        Role::Client => Side::Client,
    };
    app.net = Some(NetHandle::spawn(side));
    app.copied_room_ip = false;
    app.reconnect_at = None;
    app.network_quality = None;
    app.network_diagnostics = NetworkDiagnostics::default();
    if matches!(app.role, Role::Client) {
        app.peers.clear();
        app.outgoing_address = None;
        app.selected_peer = None;
        app.set_phase(Phase::Browsing);
    } else {
        app.set_phase(Phase::Connecting);
    }
}

fn choose_role(app: &mut App, role: Role) {
    if app.phase == Phase::Connected {
        return;
    }
    if app.role == role && app.net.is_some() {
        return;
    }

    app.net = None;
    app.reconnect_at = None;
    app.connection_notice = None;
    app.peers.clear();
    app.outgoing_address = None;
    app.selected_peer = None;
    app.connected_peer = None;
    app.incoming_call = None;
    app.network_quality = None;
    app.set_phase(Phase::Disconnected);
    app.role = role;
    start_network(app);
}

fn network_lost(app: &mut App, reason: String) {
    app.call_history.failed();
    let reason = app
        .outgoing_address
        .take()
        .map_or_else(|| reason.clone(), |address| format!("{address} · {reason}"));
    app.net = None;
    app.started = None;
    app.connected_peer = None;
    app.incoming_call = None;
    app.accepting_call = None;
    app.network_quality = None;
    app.network_diagnostics = NetworkDiagnostics::default();
    app.connection_notice = Some(reason);
    app.set_phase(Phase::Connecting);
    app.reconnect_at = Some(Instant::now() + Duration::from_secs(1));
}

fn end_call(app: &mut App) {
    app.call_history
        .finished(call_history::CallOutcome::Answered);
    app.net = None;
    app.started = None;
    app.reconnect_at = None;
    app.incoming_call = None;
    app.connected_peer = None;
    app.network_quality = None;
    app.network_diagnostics = NetworkDiagnostics::default();
    app.peers.clear();
    app.outgoing_address = None;
    app.selected_peer = None;
    app.connection_notice = Some("chamada encerrada".into());
    app.set_phase(Phase::Disconnected);
}

fn boot_app(role: Role) -> (App, Task<Message>) {
    let mut app = App::new(role);
    let start_task = update(&mut app, Message::Start);
    (app, start_task)
}

fn pick_audio_device(
    selection: Option<&AudioDevice>,
    devices: &[AudioDevice],
    follow_system: bool,
) -> Option<AudioDevice> {
    if follow_system {
        // None asks CPAL to resolve the system default when the stream opens.
        return None;
    }
    devices
        .iter()
        .find(|device| selection.is_some_and(|selection| selection.id == device.id))
        .or_else(|| devices.iter().find(|device| device.is_default))
        .or_else(|| devices.first())
        .cloned()
}

fn audio_devices_task() -> Task<Message> {
    Task::perform(
        async {
            tokio::task::spawn_blocking(AudioEngine::devices)
                .await
                .map_err(|error| format!("não foi possível consultar o áudio: {error}"))?
        },
        Message::AudioDevicesLoaded,
    )
}

fn resize_for_mini(app: &App, id: iced::window::Id, compact: bool, size: Size) -> Task<Message> {
    let level = if compact {
        iced::window::Level::AlwaysOnTop
    } else {
        iced::window::Level::Normal
    };
    let change_level = iced::window::change_level(id, level);

    #[cfg(target_os = "linux")]
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
        return Task::batch([change_level, app.hyprland_mini.resize(compact, size)]);
    }
    #[cfg(not(target_os = "linux"))]
    let _ = app;
    change_level.chain(iced::window::resize(id, size))
}

fn mini_connection_label(app: &App) -> &'static str {
    match (app.phase, app.role) {
        (Phase::Connected, _) => "Conectado",
        (Phase::Browsing, _) => "Buscando dispositivos",
        (Phase::Connecting, Role::Server) if app.network_diagnostics.server_ready => {
            "Aguardando cliente"
        }
        (Phase::Connecting, Role::Server) => "Preparando sala",
        (Phase::Connecting, Role::Client) => "Conectando",
        (Phase::Disconnected, _) => "Sem conexão",
    }
}

fn mini_next_label(app: &App) -> Option<&'static str> {
    if app.updates.installing || app.incoming_call.is_some() {
        return None;
    }
    match (app.phase, app.role, app.reconnect_at.is_some()) {
        (Phase::Connected, _, _) => None,
        (Phase::Disconnected, Role::Server, false) => Some("Criar chamada"),
        (Phase::Disconnected, Role::Client, false) => Some("Buscar salas"),
        (_, Role::Client, _) => Some("Ver salas"),
        (_, Role::Server, _) => Some("Ver sala"),
    }
}

// ── view ──────────────────────────────────────────────────────────────

fn view(app: &App, window: iced::window::Id) -> Element<'_, Message> {
    if app.mini_mode && app.main_window == Some(window) {
        return mini_view(app);
    }
    let palette = app.palette();
    let gradient = iced::gradient::Linear::new(std::f32::consts::FRAC_PI_2)
        .add_stop(0.0, palette.background_top)
        .add_stop(1.0, palette.background);

    container(layout::page(app))
        .width(iced::Length::Fill)
        .height(iced::Length::Fill)
        .style(move |_: &Theme| container::Style {
            background: Some(Background::Gradient(iced::Gradient::Linear(gradient))),
            ..Default::default()
        })
        .into()
}

#[derive(Clone, Copy)]
enum Icon {
    Mic,
    MicOff,
    Speaker,
    HangUp,
    Phone,
    Expand,
    Mini,
    Audio,
    Settings,
    Refresh,
    Computer,
}

struct IconDrawing(Icon, Color);

impl canvas::Program<Message> for IconDrawing {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let path = Path::new(|p| {
            let point = |(x, y)| Point::new(x, y);
            macro_rules! line {
                ($start:expr, $($end:expr),+) => {{
                    p.move_to(point($start));
                    $(p.line_to(point($end));)+
                }};
            }
            match self.0 {
                Icon::Mic | Icon::MicOff => {
                    p.rounded_rectangle(Point::new(6.0, 2.0), Size::new(6.0, 9.0), 3.0.into());
                    line!(
                        (3.5, 8.5),
                        (3.5, 10.5),
                        (6.0, 14.0),
                        (12.0, 14.0),
                        (14.5, 10.5),
                        (14.5, 8.5)
                    );
                    line!((9.0, 14.0), (9.0, 17.0));
                    line!((6.5, 17.0), (11.5, 17.0));
                    if matches!(self.0, Icon::MicOff) {
                        line!((2.0, 2.0), (16.0, 16.0));
                    }
                }
                Icon::Speaker => {
                    line!(
                        (2.0, 7.0),
                        (5.0, 7.0),
                        (9.0, 3.0),
                        (9.0, 15.0),
                        (5.0, 11.0),
                        (2.0, 11.0),
                        (2.0, 7.0)
                    );
                    p.move_to(point((12.0, 6.0)));
                    p.quadratic_curve_to(point((15.0, 9.0)), point((12.0, 12.0)));
                    p.move_to(point((14.0, 3.0)));
                    p.quadratic_curve_to(point((20.0, 9.0)), point((14.0, 15.0)));
                }
                Icon::HangUp => {
                    p.move_to(point((2.0, 11.0)));
                    p.quadratic_curve_to(point((9.0, 4.0)), point((16.0, 11.0)));
                    line!((2.0, 11.0), (3.0, 14.0), (6.0, 13.0), (6.0, 10.0));
                    line!((16.0, 11.0), (15.0, 14.0), (12.0, 13.0), (12.0, 10.0));
                }
                Icon::Phone => {
                    line!(
                        (3.0, 3.0),
                        (6.0, 2.0),
                        (8.0, 6.0),
                        (6.0, 8.0),
                        (10.0, 12.0),
                        (12.0, 10.0),
                        (16.0, 12.0),
                        (15.0, 15.0),
                        (12.0, 16.0),
                        (7.0, 14.0),
                        (4.0, 11.0),
                        (2.0, 6.0),
                        (3.0, 3.0)
                    );
                }
                Icon::Expand => {
                    line!((11.0, 2.5), (15.5, 2.5), (15.5, 7.0));
                    line!((15.5, 2.5), (10.5, 7.5));
                    line!((7.0, 15.5), (2.5, 15.5), (2.5, 11.0));
                    line!((2.5, 15.5), (7.5, 10.5));
                }
                Icon::Mini => {
                    line!(
                        (6.5, 14.0),
                        (2.0, 14.0),
                        (2.0, 3.0),
                        (16.0, 3.0),
                        (16.0, 7.0)
                    );
                    p.rounded_rectangle(Point::new(9.0, 9.0), Size::new(7.0, 6.0), 1.0.into());
                }
                Icon::Computer => {
                    p.rounded_rectangle(Point::new(2.0, 3.0), Size::new(14.0, 10.0), 1.5.into());
                    line!((9.0, 13.0), (9.0, 16.0));
                    line!((6.0, 16.0), (12.0, 16.0));
                }
                Icon::Audio => line!(
                    (1.0, 9.0),
                    (4.0, 9.0),
                    (6.0, 4.0),
                    (9.0, 14.0),
                    (12.0, 6.0),
                    (14.0, 9.0),
                    (17.0, 9.0)
                ),
                Icon::Settings => {
                    for (x, y) in [(3.0, 5.0), (9.0, 12.0), (15.0, 7.0)] {
                        line!((x, 2.0), (x, y - 2.0));
                        line!((x, y + 2.0), (x, 16.0));
                        p.circle(Point::new(x, y), 2.0);
                    }
                }
                Icon::Refresh => {
                    p.move_to(point((15.0, 6.0)));
                    p.quadratic_curve_to(point((12.0, 0.0)), point((6.0, 3.0)));
                    p.quadratic_curve_to(point((0.0, 6.0)), point((4.0, 13.0)));
                    p.quadratic_curve_to(point((9.0, 19.0)), point((15.0, 12.0)));
                    line!((15.0, 2.0), (15.0, 7.0), (10.0, 7.0));
                }
            }
        });
        frame.stroke(
            &path,
            Stroke::default()
                .with_color(self.1)
                .with_width(1.45)
                .with_line_cap(canvas::LineCap::Round)
                .with_line_join(canvas::LineJoin::Round),
        );
        vec![frame.into_geometry()]
    }
}

fn icon(icon: Icon, color: Color) -> Element<'static, Message> {
    Canvas::new(IconDrawing(icon, color))
        .width(18)
        .height(18)
        .into()
}

fn icon_label(icon_id: Icon, label: &'static str, color: Color) -> Element<'static, Message> {
    row![
        icon(icon_id, color),
        text(label).size(TYPE_CAPTION).color(color)
    ]
    .align_y(iced::Alignment::Center)
    .spacing(6)
    .into()
}

fn brand_mark(palette: SemanticPalette) -> Element<'static, Message> {
    container(icon(Icon::Audio, accent_foreground(palette.accent)))
        .center_x(27)
        .center_y(27)
        .style(move |_| container::Style {
            background: Some(Background::Color(palette.accent)),
            border: Border {
                radius: 7.0.into(),
                ..Default::default()
            },
            ..Default::default()
        })
        .into()
}

fn end_call_style(status: button::Status) -> button::Style {
    button::Style {
        background: Some(Background::Color(
            if matches!(status, button::Status::Hovered) {
                rgb8(194, 49, 56)
            } else {
                rgb8(171, 37, 44)
            },
        )),
        text_color: Color::WHITE,
        border: Border {
            radius: 8.0.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn accent_button(
    label: &'static str,
    mint: bool,
    selected: bool,
    focused: bool,
    palette: SemanticPalette,
) -> Element<'static, Message> {
    keyboard_controls::anchor(
        keyboard_controls::Target::Accent(mint),
        button(text(label).size(TYPE_LABEL))
            .on_press(Message::SetMintAccent(mint))
            .padding([7, 12])
            .style(move |theme, status| {
                let style = if mint == selected {
                    primary_button(palette, theme, status)
                } else {
                    ghost_button(palette, theme, status)
                };
                keyboard_controls::focus_button(style, focused, palette)
            }),
    )
}

fn mini_view(app: &App) -> Element<'_, Message> {
    use keyboard_controls::{focus_button, focus_slider, Target};

    let palette = app.palette();
    let connected = app.phase == Phase::Connected;
    let incoming = app.incoming_call.is_some();
    let active_audio = connected && app.audio.is_some();
    let name = if let Some(address) = app.incoming_call {
        format!("Chamada de {}", address.ip())
    } else if connected {
        app.connected_peer_name()
    } else if app.reconnect_at.is_some() {
        "Reconectando".into()
    } else {
        mini_connection_label(app).into()
    };
    let detail = if incoming {
        Some("Solicitação recebida".into())
    } else if connected && !active_audio {
        Some(if app.audio_start_pending {
            "Preparando áudio…".into()
        } else {
            "Áudio indisponível".into()
        })
    } else {
        app.connection_notice.clone()
    };
    let focused = |target| app.keyboard_focus == Some(target);
    let expand_focused = focused(Target::Expand);
    let expand = || {
        button(icon_label(Icon::Expand, "Expandir", palette.text))
            .on_press(Message::RestoreMain)
            .padding([9, 10])
            .style(move |theme, status| {
                focus_button(mini_button(palette, theme, status), expand_focused, palette)
            })
    };
    let header = row![
        brand_mark(palette),
        text("AUDIOLAN").font(MONO).size(TYPE_SECTION),
        container(text("")).width(Length::Fill),
        updates::mini_notice(app, palette),
        expand(),
    ]
    .align_y(iced::Alignment::Center)
    .spacing(9);
    let alignment = if connected || incoming {
        iced::Alignment::Start
    } else {
        iced::Alignment::Center
    };
    let mut identity = row![text(name)
        .font(HERO)
        .size(TYPE_TITLE)
        .width(Length::Fill)
        .align_x(alignment)]
    .spacing(10)
    .align_y(iced::Alignment::Center);
    if connected {
        identity = identity.push(
            text(app.elapsed())
                .font(MONO)
                .size(TYPE_LABEL)
                .color(palette.muted),
        );
    }
    let mut center = column![identity]
        .spacing(6)
        .align_x(alignment)
        .width(Length::Fill);
    if let Some(detail) = detail {
        center = center.push(text(detail).font(MONO).size(TYPE_LABEL).color(
            if connected && !active_audio && !app.audio_start_pending {
                palette.danger
            } else {
                palette.muted
            },
        ));
    }
    if active_audio {
        let (quality, color) = network_quality_summary(app.network_quality, palette);
        let summary = app
            .network_quality
            .and_then(|q| q.rtt_ms)
            .map(|rtt| format!("{quality} · {rtt:.0} ms"))
            .unwrap_or_else(|| quality.into());
        center = center.push(text(summary).font(MONO).size(TYPE_CAPTION).color(color));
        center = center.push(layout::compact_signal_meters(app, palette));
    }
    let display = container(center)
        .padding([5, 11])
        .width(Length::Fill)
        .style(move |_| layout::player_display_style(palette));
    let mut controls = row![].align_y(iced::Alignment::Center).spacing(7);
    if let Some(address) = app.incoming_call {
        let accept_focused = focused(Target::Accept);
        let decline_focused = focused(Target::Decline);
        controls = controls
            .push(
                button(icon_label(
                    Icon::Phone,
                    "Aceitar",
                    accent_foreground(palette.accent),
                ))
                .on_press(Message::AcceptCall(address))
                .padding([10, 12])
                .style(move |theme, status| {
                    focus_button(
                        primary_button(palette, theme, status),
                        accept_focused,
                        palette,
                    )
                }),
            )
            .push(
                button(icon_label(Icon::HangUp, "Recusar", palette.text))
                    .on_press(Message::RejectCall(address))
                    .padding([10, 12])
                    .style(move |theme, status| {
                        focus_button(
                            mini_button(palette, theme, status),
                            decline_focused,
                            palette,
                        )
                    }),
            );
    } else if connected {
        let mute_focused = focused(Target::Mute);
        let volume_focused = focused(Target::OutputVolume);
        let hangup_focused = focused(Target::HangUp);
        if active_audio {
            let (mic_icon, action, color) = if app.muted {
                (Icon::MicOff, "Ativar mic.", palette.text)
            } else {
                (Icon::Mic, "Silenciar", palette.accent)
            };
            controls = controls.push(
                button(icon_label(mic_icon, action, color))
                    .on_press(Message::ToggleMute)
                    .padding([10, 9])
                    .style(move |theme, status| {
                        focus_button(mini_button(palette, theme, status), mute_focused, palette)
                    }),
            );
            controls = controls
                .push(icon(Icon::Speaker, palette.muted))
                .push(
                    slider(0.0..=1.0, app.out_gain, Message::OutGain)
                        .step(GAIN_SLIDER_STEP)
                        .style(move |theme, status| {
                            focus_slider(
                                slider_style(palette, theme, status),
                                volume_focused,
                                palette,
                            )
                        }),
                )
                .push(text(format!("{:.0}%", app.out_gain * 100.0)).size(TYPE_CAPTION));
        } else if app.audio_start_error.is_some() {
            controls = controls.push(recover_audio_button(app, false));
        }
        if !active_audio {
            controls = controls.push(Space::with_width(Length::Fill));
        }
        controls = controls.push(
            button(icon_label(Icon::HangUp, "Encerrar", Color::WHITE))
                .on_press(Message::Disconnect)
                .padding([10, 9])
                .style(move |_, status| {
                    focus_button(end_call_style(status), hangup_focused, palette)
                }),
        );
    } else if let Some(label) = mini_next_label(app) {
        controls = controls.push(
            button(text(label).size(TYPE_CAPTION))
                .on_press(Message::MiniNext)
                .padding([9, 12])
                .style(move |theme, status| {
                    focus_button(
                        primary_button(palette, theme, status),
                        focused(Target::MiniNext),
                        palette,
                    )
                }),
        );
    }
    let bar = move |_: &Theme| container::Style {
        background: Some(Background::Color(palette.surface)),
        border: Border {
            width: 1.0,
            color: palette.line,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut player = column![
        container(header)
            .width(Length::Fill)
            .padding([7, 11])
            .style(bar),
        display,
    ]
    .spacing(8)
    .width(Length::Fill)
    .max_width(mini_window_size().width);
    if connected || incoming || mini_next_label(app).is_some() {
        let controls: Element<'_, Message> = if let Some(address) = app.incoming_call {
            invitation_alert::controls(address, controls)
        } else {
            controls.into()
        };
        player = player.push(
            container(controls)
                .width(Length::Fill)
                .padding([8, 10])
                .style(bar),
        );
    }
    container(player)
        .padding(8)
        .center_x(Length::Fill)
        .center_y(Length::Fill)
        .into()
}

fn recover_audio_button(app: &App, anchor: bool) -> Element<'static, Message> {
    let palette = app.palette();
    let target = keyboard_controls::Target::RecoverAudio;
    let focused = app.keyboard_focus == Some(target);
    let control = button(text("Encerrar e ajustar áudio").size(TYPE_CAPTION))
        .on_press(Message::RecoverAudio)
        .padding([9, 10])
        .style(move |theme, status| {
            keyboard_controls::focus_button(
                primary_button(palette, theme, status),
                focused,
                palette,
            )
        });
    if anchor {
        keyboard_controls::anchor(target, control)
    } else {
        control.into()
    }
}

fn status_dot(color: Color) -> Element<'static, Message> {
    container(text(""))
        .width(8)
        .height(8)
        .style(move |_| container::Style {
            background: Some(Background::Color(color)),
            border: Border {
                radius: 4.0.into(),
                ..Default::default()
            },
            ..Default::default()
        })
        .into()
}

fn mini_button(palette: SemanticPalette, theme: &Theme, status: button::Status) -> button::Style {
    let mut style = ghost_button(palette, theme, status);
    style.background = Some(Background::Color(
        if matches!(status, button::Status::Hovered) {
            palette.background_top
        } else {
            palette.surface
        },
    ));
    style.border = Border {
        color: palette.line,
        width: 1.0,
        radius: 8.0.into(),
    };
    style
}

fn main_window_settings() -> iced::window::Settings {
    iced::window::Settings {
        size: default_main_window_size(),
        min_size: Some(mini_minimum_size()),
        position: iced::window::Position::Centered,
        exit_on_close_request: false,
        ..Default::default()
    }
}

fn default_main_window_size() -> Size {
    Size::new(900.0, 720.0)
}

fn mini_window_size() -> Size {
    Size::new(470.0, 264.0)
}

fn mini_minimum_size() -> Size {
    Size::new(440.0, 248.0)
}

fn card<'a>(content: Element<'a, Message>, palette: SemanticPalette) -> Element<'a, Message> {
    container(content)
        .padding(17)
        .width(iced::Length::Fill)
        .style(move |_: &Theme| container::Style {
            background: Some(Background::Color(palette.surface)),
            border: Border {
                width: 1.0,
                color: fade(palette.line, 0.82),
                radius: 5.0.into(),
            },
            ..Default::default()
        })
        .into()
}

fn tab_button(
    label: &'static str,
    tab: AdvancedTab,
    selected: AdvancedTab,
    focused: bool,
    palette: SemanticPalette,
) -> Element<'static, Message> {
    let color = if tab == selected {
        palette.text
    } else {
        palette.muted
    };
    keyboard_controls::anchor(
        keyboard_controls::Target::Advanced(tab),
        button(text(label).size(TYPE_LABEL))
            .on_press(Message::SelectAdvancedTab(tab))
            .padding([9, 13])
            .style(move |_, status| {
                keyboard_controls::focus_button(
                    button::Style {
                        background: Some(Background::Color(if tab == selected {
                            palette.surface
                        } else if matches!(status, button::Status::Hovered) {
                            palette.surface
                        } else {
                            palette.background
                        })),
                        text_color: color,
                        border: Border {
                            width: 1.0,
                            color: if tab == selected {
                                palette.accent
                            } else {
                                palette.line
                            },
                            radius: 9.0.into(),
                        },
                        ..Default::default()
                    },
                    focused,
                    palette,
                )
            }),
    )
}

fn network_quality_summary(
    quality: Option<NetworkQuality>,
    palette: SemanticPalette,
) -> (&'static str, Color) {
    if quality.is_some_and(|q| q.grade == QualityGrade::AwaitingData && q.rtt_ms.is_some()) {
        return ("Rede conectada · aguardando áudio", palette.muted);
    }
    match quality
        .map(|q| q.grade)
        .unwrap_or(QualityGrade::AwaitingData)
    {
        QualityGrade::VeryGood => ("Muito boa", palette.accent),
        QualityGrade::Stable => ("Estável", palette.text),
        QualityGrade::Unstable => ("Instável", palette.danger),
        QualityGrade::AwaitingData => ("Aguardando dados", palette.muted),
    }
}

fn network_quality_card(
    quality: Option<NetworkQuality>,
    palette: SemanticPalette,
) -> Element<'static, Message> {
    let text_value =
        |v: Option<f32>, suffix: &str| v.map_or("—".into(), |n| format!("{n:.1}{suffix}"));
    let (title, color) = network_quality_summary(quality, palette);
    let (rtt, jitter, loss) = quality
        .map(|q| (q.rtt_ms, q.jitter_ms, q.loss_percent))
        .unwrap_or((None, None, None));
    card(
        column![
            text("Qualidade da rede").font(HERO).size(TYPE_SECTION),
            row![status_dot(color), text(title).size(TYPE_LABEL).color(color)]
                .spacing(7)
                .align_y(iced::Alignment::Center),
            row![
                metric("RTT (ms)", text_value(rtt, ""), palette),
                metric("JITTER (ms)", text_value(jitter, ""), palette),
                metric("PERDA (%)", text_value(loss, ""), palette)
            ]
            .spacing(15)
        ]
        .spacing(12)
        .into(),
        palette,
    )
}

fn network_diagnostics_card(app: &App, palette: SemanticPalette) -> Element<'static, Message> {
    let network_text = if !app.network_diagnostics.local_ipv4_checked {
        "Verificando endereço IPv4 local…".to_string()
    } else if let Some(address) = app.network_diagnostics.local_ipv4 {
        format!("IPv4 local disponível · {address}")
    } else {
        "Nenhum endereço IPv4 local utilizável foi encontrado.".to_string()
    };

    let no_server_after_wait = app.discovery_timed_out();

    let discovery_text = match app.role {
        Role::Client if app.net.is_none() => "Busca mDNS pausada.".to_string(),
        Role::Client
            if !app.network_diagnostics.discovery_ready
                && matches!(app.phase, Phase::Connecting | Phase::Connected) =>
        {
            "Conexão direta por endereço IP.".to_string()
        }
        Role::Client if !app.network_diagnostics.discovery_ready => {
            "Iniciando descoberta mDNS…".to_string()
        }
        Role::Client if !app.peers.is_empty() => {
            "Audiolan encontrado por mDNS; conectividade UDP será confirmada ao conectar.".into()
        }
        Role::Client if no_server_after_wait => {
            "Nenhum Audiolan encontrado após 10 s. Confira se os dispositivos estão na mesma LAN e se mDNS/multicast é permitido.".into()
        }
        Role::Client => "Busca mDNS ativa; procurando computadores Audiolan…".into(),
        Role::Server if app.network_diagnostics.server_ready => {
            format!("Serviço anunciado · UDP/{} disponível neste computador.", audiolan_proto::PORT)
        }
        Role::Server if app.net.is_some() => {
            format!("Abrindo UDP/{} e anunciando serviço mDNS…", audiolan_proto::PORT)
        }
        Role::Server => "Servidor parado; escolha Criar chamada para anunciar o serviço.".into(),
    };

    let firewall_text = if no_server_after_wait {
        "Firewall não confirmado diretamente. Se a rede for a mesma, confira regras de mDNS e UDP/47823 no Windows ou Linux.".to_string()
    } else if matches!(app.role, Role::Server) && app.network_diagnostics.server_ready {
        "O serviço está aberto localmente; o firewall ou o roteador ainda podem impedir o acesso do outro computador.".to_string()
    } else {
        "O estado do firewall não pode ser confirmado apenas pela verificação local.".to_string()
    };

    let summary = if app.reconnect_at.is_some() {
        "Reconectando"
    } else if app.phase == Phase::Connected {
        "Conexão local ativa"
    } else if app.network_diagnostics.server_ready {
        "Sala disponível na rede"
    } else if no_server_after_wait {
        "Nenhum computador encontrado"
    } else if app.network_diagnostics.discovery_ready {
        "Buscando na rede local"
    } else if app.net.is_none() {
        "Rede pausada"
    } else {
        "Verificando a rede local"
    };
    let focused = app.keyboard_focus == Some(keyboard_controls::Target::NetworkDetails);
    let toggle = if app.show_network_details {
        "Recolher detalhes"
    } else {
        "Ver diagnóstico"
    };
    let mut heading = row![text("Rede local")
        .font(HERO)
        .size(TYPE_SECTION)
        .width(Length::Fill),]
    .align_y(iced::Alignment::Center);
    if app.phase != Phase::Connected {
        heading = heading.push(keyboard_controls::anchor(
            keyboard_controls::Target::NetworkDetails,
            button(text(toggle).size(TYPE_CAPTION))
                .on_press(Message::ToggleNetworkDetails)
                .style(move |theme, status| {
                    keyboard_controls::focus_button(
                        ghost_button(palette, theme, status),
                        focused,
                        palette,
                    )
                }),
        ));
    }
    if app.phase != Phase::Connected && !app.show_network_details {
        return row![
            Space::with_width(Length::Fill),
            keyboard_controls::anchor(
                keyboard_controls::Target::NetworkDetails,
                button(text("Diagnóstico de rede").size(TYPE_CAPTION))
                    .on_press(Message::ToggleNetworkDetails)
                    .padding([7, 8])
                    .style(move |theme, status| keyboard_controls::focus_button(
                        ghost_button(palette, theme, status),
                        focused,
                        palette,
                    ))
            ),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center)
        .into();
    }
    let mut body = column![heading].spacing(7);
    if app.show_network_details || app.phase == Phase::Connected {
        body = body.push(text(summary).size(TYPE_LABEL));
    }
    if app.phase == Phase::Connected {
        if let Some(quality) = app.network_quality.filter(|_| app.show_network_details) {
            body = body.push(
                text(format!(
                    "Pacotes de áudio · enviados: {} · recebidos: {}",
                    quality.audio_sent, quality.audio_received
                ))
                .size(TYPE_CAPTION),
            );
        }
        if app.show_network_details && app.audio.is_some() {
            body = body.push(
                text(format!(
                    "Nível de áudio · entrada {:.0} dBFS · saída {:.0} dBFS",
                    app.analysis.input_rms_dbfs, app.analysis.output_rms_dbfs
                ))
                .size(TYPE_CAPTION),
            );
        }
    }
    if app.show_network_details {
        for detail in [
            network_text,
            discovery_text,
            format!("mDNS · UDP/{}", audiolan_proto::PORT),
            firewall_text,
        ] {
            body = body.push(text(detail).size(TYPE_CAPTION).color(palette.muted));
        }
    }
    card(body.into(), palette)
}

fn metric(
    label: &'static str,
    value: String,
    palette: SemanticPalette,
) -> Element<'static, Message> {
    container(
        column![
            text(label)
                .size(TYPE_CAPTION)
                .font(MONO)
                .style(move |_: &Theme| text::Style {
                    color: Some(palette.muted)
                }),
            text(value)
                .size(TYPE_HEADING)
                .font(MONO)
                .style(move |_: &Theme| text::Style {
                    color: Some(palette.text)
                })
        ]
        .spacing(5),
    )
    .width(Length::Fill)
    .padding([9, 10])
    .style(move |_: &Theme| container::Style {
        background: Some(Background::Color(palette.background_top)),
        border: Border {
            color: fade(palette.line, 0.65),
            width: 1.0,
            radius: 13.0.into(),
        },
        ..Default::default()
    })
    .into()
}

fn advanced_panel(app: &App, palette: SemanticPalette) -> Element<'_, Message> {
    match app.advanced_tab {
        AdvancedTab::Analyzer => {
            let has_audio = app.audio.is_some();
            let connected = app.phase == Phase::Connected;
            let input_state =
                spectrum_presentation(connected, has_audio, &app.analysis.input_spectrum_db);
            let output_state =
                spectrum_presentation(connected, has_audio, &app.analysis.output_spectrum_db);
            let input_rms = if has_audio {
                format!("{:.1} dBFS", app.analysis.input_rms_dbfs)
            } else {
                "— dBFS".into()
            };
            let output_rms = if has_audio {
                format!("{:.1} dBFS", app.analysis.output_rms_dbfs)
            } else {
                "— dBFS".into()
            };
            let compact = compact_layout(app.main_window_size.width);
            let input_card = spectrum_source_card(
                "ENTRADA",
                "Microfone local",
                app.analysis.input_spectrum_db,
                input_state,
                input_rms,
                palette.input_signal,
                layout::player_gain(
                    "Ganho do microfone",
                    app.mic_gain,
                    Message::MicGain,
                    keyboard_controls::Target::MicGain,
                    app.keyboard_focus,
                    palette,
                ),
                palette,
            );
            let output_card = spectrum_source_card(
                "SAÍDA",
                "Retorno do par",
                app.analysis.output_spectrum_db,
                output_state,
                output_rms,
                palette.output_signal,
                layout::player_gain(
                    "Volume de saída",
                    app.out_gain,
                    Message::OutGain,
                    keyboard_controls::Target::OutputVolume,
                    app.keyboard_focus,
                    palette,
                ),
                palette,
            );
            let charts: Element<'_, Message> = if compact {
                column![input_card, output_card].spacing(12).into()
            } else {
                row![input_card, output_card].spacing(12).into()
            };
            let mut content = column![
                row![
                    text("Estúdio de áudio")
                        .size(TYPE_SECTION)
                        .font(HERO)
                        .style(move |_: &Theme| text::Style {
                            color: Some(palette.text)
                        }),
                    container(text("")).width(Length::Fill),
                    text(match (connected, has_audio) {
                        (true, true) => "ANÁLISE AO VIVO",
                        (true, false) => "ÁUDIO INDISPONÍVEL",
                        (false, _) => "SEM CHAMADA",
                    })
                    .size(TYPE_CAPTION)
                    .font(MONO)
                    .style(move |_: &Theme| text::Style {
                        color: Some(palette.muted)
                    })
                ]
                .align_y(iced::Alignment::Center),
                charts
            ]
            .spacing(12);
            if let Some(phase) = phase_metric_label(app.analysis.phase_difference_deg) {
                content = content.push(metric("FASE RELATIVA", phase, palette));
            }
            card(content.into(), palette)
        }
        AdvancedTab::Equalizer => {
            let labels = ["100 Hz", "350 Hz", "1 kHz", "3.5 kHz", "10 kHz"];
            let rows = labels
                .into_iter()
                .enumerate()
                .map(|(index, label)| {
                    let target = keyboard_controls::Target::EqBand(index);
                    row![
                        text(label).size(TYPE_LABEL).width(72).font(MONO).style(
                            move |_: &Theme| text::Style {
                                color: Some(palette.muted)
                            }
                        ),
                        keyboard_controls::anchor(
                            target,
                            slider(
                                -12.0..=12.0,
                                app.voice_controls.eq_gain_db[index],
                                move |value| Message::EqGain(index, value)
                            )
                            .style(move |theme, status| {
                                keyboard_controls::focus_slider(
                                    slider_style(palette, theme, status),
                                    app.keyboard_focus == Some(target),
                                    palette,
                                )
                            })
                        ),
                        text(format!("{:+.1} dB", app.voice_controls.eq_gain_db[index]))
                            .size(TYPE_LABEL)
                            .font(MONO)
                            .width(iced::Length::Fixed(58.0))
                            .style(move |_: &Theme| text::Style {
                                color: Some(palette.text)
                            })
                    ]
                    .align_y(iced::Alignment::Center)
                    .spacing(12)
                    .into()
                })
                .collect::<Vec<Element<'_, Message>>>();
            card(
                column![
                    text("Equalizador de cinco bandas")
                        .size(TYPE_HEADING)
                        .font(HERO)
                        .style(move |_: &Theme| text::Style {
                            color: Some(palette.text)
                        }),
                    text("Processamento aplicado ao microfone antes do envio.")
                        .size(TYPE_BODY)
                        .style(move |_: &Theme| text::Style {
                            color: Some(palette.muted)
                        }),
                    column(rows).spacing(14)
                ]
                .spacing(14)
                .into(),
                palette,
            )
        }
        AdvancedTab::Effects => card(
            column![
                text("Tratamento de voz")
                    .size(TYPE_HEADING)
                    .font(HERO)
                    .style(move |_: &Theme| text::Style {
                        color: Some(palette.text)
                    }),
                text("Ative apenas o que precisar. Todos os efeitos começam desligados.")
                    .size(TYPE_BODY)
                    .style(move |_: &Theme| text::Style {
                        color: Some(palette.muted)
                    }),
                row![
                    preset_button("Natural", VoicePreset::Natural, app, palette),
                    preset_button("Clara", VoicePreset::Clear, app, palette),
                    preset_button("Broadcast", VoicePreset::Broadcast, app, palette),
                ]
                .spacing(8),
                effect_button(
                    "Gate de ruído",
                    "Reduz o ruído entre frases",
                    app.voice_controls.noise_gate,
                    Message::ToggleGate,
                    keyboard_controls::Target::Gate,
                    app.keyboard_focus,
                    palette
                ),
                effect_button(
                    "Compressor",
                    "Controla picos de volume",
                    app.voice_controls.compressor,
                    Message::ToggleCompressor,
                    keyboard_controls::Target::Compressor,
                    app.keyboard_focus,
                    palette
                ),
                effect_button(
                    "Presença",
                    "Realce leve para inteligibilidade",
                    app.voice_controls.presence,
                    Message::TogglePresence,
                    keyboard_controls::Target::Presence,
                    app.keyboard_focus,
                    palette
                )
            ]
            .spacing(12)
            .into(),
            palette,
        ),
    }
}

fn preset_button(
    label: &'static str,
    preset: VoicePreset,
    app: &App,
    palette: SemanticPalette,
) -> Element<'static, Message> {
    let controls = voice_preset_controls(preset);
    let target = keyboard_controls::Target::Preset(preset);
    let focused = app.keyboard_focus == Some(target);
    let selected = app.voice_controls == controls;
    keyboard_controls::anchor(
        target,
        button(text(label).size(TYPE_BODY))
            .on_press(Message::SetVoiceControls(controls))
            .padding([8, 12])
            .style(move |theme, status| {
                let mut style = mini_button(palette, theme, status);
                if selected {
                    style.border.color = palette.accent;
                    style.background = Some(Background::Color(fade(palette.accent, 0.14)));
                }
                keyboard_controls::focus_button(style, focused, palette)
            }),
    )
}

fn voice_preset_controls(preset: VoicePreset) -> VoiceControls {
    match preset {
        VoicePreset::Natural => VoiceControls::default(),
        VoicePreset::Clear => VoiceControls {
            eq_gain_db: [0.0, -1.0, 1.5, 2.0, 1.0],
            noise_gate: true,
            presence: true,
            presence_gain_db: 2.0,
            ..VoiceControls::default()
        },
        VoicePreset::Broadcast => VoiceControls {
            eq_gain_db: [1.0, 1.0, 0.0, 1.5, 2.0],
            noise_gate: true,
            compressor: true,
            compressor_ratio: 3.5,
            presence: true,
            presence_gain_db: 3.0,
            ..VoiceControls::default()
        },
    }
}

fn effect_button(
    title: &'static str,
    description: &'static str,
    enabled: bool,
    message: Message,
    target: keyboard_controls::Target,
    focus: Option<keyboard_controls::Target>,
    palette: SemanticPalette,
) -> Element<'static, Message> {
    let state = if enabled { "ATIVO" } else { "DESLIGADO" };
    keyboard_controls::anchor(
        target,
        button(
            row![
                column![
                    text(title)
                        .size(TYPE_SECTION)
                        .font(HERO)
                        .style(move |_: &Theme| text::Style {
                            color: Some(palette.text)
                        }),
                    text(description)
                        .size(TYPE_LABEL)
                        .style(move |_: &Theme| text::Style {
                            color: Some(palette.muted)
                        })
                ]
                .spacing(4),
                container(text("")).width(iced::Length::Fill),
                text(state)
                    .size(TYPE_CAPTION)
                    .font(MONO)
                    .style(move |_: &Theme| text::Style {
                        color: Some(if enabled { palette.text } else { palette.muted })
                    })
            ]
            .align_y(iced::Alignment::Center)
            .spacing(12),
        )
        .on_press(message)
        .padding(12)
        .style(move |theme, status| {
            let mut style = mini_button(palette, theme, status);
            if enabled {
                style.border.color = palette.accent;
            }
            keyboard_controls::focus_button(style, focus == Some(target), palette)
        }),
    )
}

fn spectrum_source_card(
    title: &'static str,
    subtitle: &'static str,
    spectrum: [f32; 64],
    state: SpectrumPresentation,
    rms: String,
    color: Color,
    control: Element<'static, Message>,
    palette: SemanticPalette,
) -> Element<'static, Message> {
    let state_label = match state {
        SpectrumPresentation::Waiting | SpectrumPresentation::Unavailable => "",
        SpectrumPresentation::Quiet => "SINAL BAIXO",
        SpectrumPresentation::Active => "AO VIVO",
    };
    container(
        column![
            row![
                column![
                    text(title)
                        .size(TYPE_CAPTION)
                        .font(MONO)
                        .style(move |_: &Theme| text::Style { color: Some(color) }),
                    text(subtitle)
                        .size(TYPE_LABEL)
                        .style(move |_: &Theme| text::Style {
                            color: Some(palette.muted)
                        })
                ]
                .spacing(3),
                container(text("")).width(Length::Fill),
                text(state_label)
                    .size(TYPE_CAPTION)
                    .font(MONO)
                    .style(move |_: &Theme| text::Style {
                        color: Some(palette.muted)
                    })
            ]
            .align_y(iced::Alignment::Center),
            spectrum_chart(spectrum, state, color, palette),
            metric("RMS", rms, palette),
            control
        ]
        .spacing(10),
    )
    .width(Length::Fill)
    .padding(12)
    .style(move |_: &Theme| container::Style {
        background: Some(Background::Color(palette.background_top)),
        border: Border {
            color: fade(palette.line, 0.75),
            width: 1.0,
            radius: 12.0.into(),
        },
        ..Default::default()
    })
    .into()
}

fn spectrum_chart(
    spectrum: [f32; 64],
    state: SpectrumPresentation,
    color: Color,
    palette: SemanticPalette,
) -> Element<'static, Message> {
    Canvas::new(SpectrumChart {
        spectrum,
        state,
        color,
        background: palette.background,
        grid: palette.line,
        labels: palette.muted,
    })
    .width(Length::Fill)
    .height(Length::Fixed(172.0))
    .into()
}

struct SpectrumChart {
    spectrum: [f32; 64],
    state: SpectrumPresentation,
    color: Color,
    background: Color,
    grid: Color,
    labels: Color,
}

const SPECTRUM_AXIS_BOTTOM: i32 = -120;

fn spectrum_y(dbfs: f32, height: f32) -> f32 {
    let bottom = SPECTRUM_AXIS_BOTTOM as f32;
    let level = ((dbfs - bottom) / -bottom).clamp(0.0, 1.0);
    height - 8.0 - level * (height - 16.0).max(0.0)
}

impl canvas::Program<Message> for SpectrumChart {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let width = bounds.width.max(1.0);
        let plot_left = 62.0;
        let plot_width = (width - plot_left - 5.0).max(1.0);
        let height = (bounds.height - 22.0).max(1.0);
        frame.fill_rectangle(Point::ORIGIN, Size::new(width, height), self.background);

        let grid = Stroke::default().with_color(self.grid).with_width(1.0);
        for index in 0..5 {
            let dbfs = SPECTRUM_AXIS_BOTTOM * index / 4;
            let y = spectrum_y(dbfs as f32, height);
            frame.stroke(
                &Path::line(Point::new(plot_left, y), Point::new(width, y)),
                grid,
            );
            frame.fill_text(canvas::Text {
                content: format!("{dbfs} dB"),
                position: Point::new(plot_left - 5.0, y),
                color: self.labels,
                size: TYPE_CAPTION.into(),
                font: MONO,
                horizontal_alignment: iced::alignment::Horizontal::Right,
                vertical_alignment: iced::alignment::Vertical::Center,
                ..canvas::Text::default()
            });
        }
        for (index, (frequency, label, alignment)) in [
            (20.0_f32, "20 Hz", iced::alignment::Horizontal::Left),
            (100.0, "100 Hz", iced::alignment::Horizontal::Center),
            (1000.0, "1 kHz", iced::alignment::Horizontal::Center),
            (5000.0, "5 kHz", iced::alignment::Horizontal::Center),
            (20000.0, "20 kHz", iced::alignment::Horizontal::Right),
        ]
        .into_iter()
        .enumerate()
        {
            let x = plot_left + plot_width * (frequency / 20.0).log10() / 3.0;
            frame.stroke(&Path::line(Point::new(x, 0.0), Point::new(x, height)), grid);
            if !show_spectrum_label(index, plot_width) {
                continue;
            }
            frame.fill_text(canvas::Text {
                content: label.into(),
                position: Point::new(x, height + 5.0),
                color: self.labels,
                size: TYPE_CAPTION.into(),
                font: MONO,
                horizontal_alignment: alignment,
                ..canvas::Text::default()
            });
        }

        draw_spectrum(
            &mut frame,
            &self.spectrum,
            self.state,
            self.color,
            plot_left,
            plot_width,
            height,
        );
        vec![frame.into_geometry()]
    }
}

fn show_spectrum_label(index: usize, plot_width: f32) -> bool {
    match index {
        2 => true,
        0 | 4 => plot_width >= 145.0,
        _ => plot_width >= 315.0,
    }
}

fn draw_spectrum(
    frame: &mut Frame,
    values: &[f32; 64],
    state: SpectrumPresentation,
    color: Color,
    left: f32,
    width: f32,
    height: f32,
) {
    if matches!(
        state,
        SpectrumPresentation::Waiting | SpectrumPresentation::Unavailable
    ) {
        return;
    }

    let points = values.iter().enumerate().map(|(index, dbfs)| {
        let x = left + width * (index as f32 + 0.5) / values.len() as f32;
        let y = spectrum_y(*dbfs, height);
        Point::new(x, y)
    });
    let points: Vec<Point> = points.collect();
    let Some(first) = points.first().copied() else {
        return;
    };

    let line = Path::new(|path| {
        path.move_to(first);
        for point in points.iter().copied().skip(1) {
            path.line_to(point);
        }
    });
    let area = Path::new(|path| {
        path.move_to(Point::new(left, height - 8.0));
        path.line_to(first);
        for point in points.iter().copied().skip(1) {
            path.line_to(point);
        }
        path.line_to(Point::new(left + width, height - 8.0));
        path.close();
    });
    frame.fill(&area, Color { a: 0.10, ..color });
    frame.stroke(
        &line,
        Stroke::default()
            .with_color(if state == SpectrumPresentation::Quiet {
                Color { a: 0.42, ..color }
            } else {
                color
            })
            .with_width(2.0),
    );
}

fn mute_control(app: &App) -> Element<'_, Message> {
    let palette = app.palette();
    let enabled = app.phase == Phase::Connected && app.audio.is_some();
    let focused = app.keyboard_focus == Some(keyboard_controls::Target::Mute);
    let prominent = enabled && app.muted;
    button(icon_label(
        if app.muted { Icon::MicOff } else { Icon::Mic },
        if app.muted {
            "Ativar microfone"
        } else {
            "Silenciar microfone"
        },
        if prominent {
            accent_foreground(palette.accent)
        } else if enabled {
            palette.text
        } else {
            palette.muted
        },
    ))
    .on_press_maybe(enabled.then_some(Message::ToggleMute))
    .padding([12, 13])
    .style(move |theme, status| {
        let style = if prominent {
            primary_button(palette, theme, status)
        } else {
            mini_button(palette, theme, status)
        };
        keyboard_controls::focus_button(style, focused, palette)
    })
    .into()
}

fn slider_style(palette: SemanticPalette, _: &Theme, status: slider::Status) -> slider::Style {
    let active = match status {
        slider::Status::Active => palette.accent,
        slider::Status::Hovered => palette.text,
        slider::Status::Dragged => palette.accent,
    };
    slider::Style {
        rail: slider::Rail {
            backgrounds: (Background::Color(active), Background::Color(palette.line)),
            width: 4.0,
            border: Border {
                radius: 1.5.into(),
                ..Default::default()
            },
        },
        handle: slider::Handle {
            shape: slider::HandleShape::Circle { radius: 8.0 },
            background: Background::Color(palette.text),
            border_width: 0.0,
            border_color: Color::TRANSPARENT,
        },
    }
}

// ── estilos ───────────────────────────────────────────────────────────

fn primary_button(palette: SemanticPalette, _: &Theme, status: button::Status) -> button::Style {
    let (bg, shadow_alpha) = match status {
        button::Status::Hovered => (palette.accent, 0.22),
        button::Status::Pressed => (palette.accent, 0.04),
        button::Status::Active => (palette.accent, 0.10),
        button::Status::Disabled => (palette.line, 0.0),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: if status == button::Status::Disabled {
            palette.muted
        } else {
            accent_foreground(palette.accent)
        },
        border: Border {
            radius: 9.0.into(),
            ..Default::default()
        },
        shadow: iced::Shadow {
            color: fade(palette.accent, shadow_alpha),
            offset: iced::Vector::new(0.0, 4.0),
            blur_radius: 16.0,
        },
    }
}

fn ghost_button(palette: SemanticPalette, _: &Theme, status: button::Status) -> button::Style {
    let highlighted = matches!(status, button::Status::Hovered | button::Status::Pressed);
    button::Style {
        background: if highlighted {
            Some(Background::Color(fade(palette.accent, 0.08)))
        } else {
            None
        },
        text_color: if status == button::Status::Disabled {
            palette.muted
        } else {
            palette.text
        },
        border: Border {
            width: 1.0,
            color: if highlighted {
                palette.line
            } else {
                Color::TRANSPARENT
            },
            radius: 9.0.into(),
        },
        ..Default::default()
    }
}

// ── tema e bootstrap ──────────────────────────────────────────────────

fn theme(app: &App, _window: iced::window::Id) -> Theme {
    let palette = app.palette();
    Theme::custom(
        "audiolan".to_string(),
        iced::theme::Palette {
            background: palette.background,
            text: palette.text,
            primary: palette.accent,
            success: palette.accent,
            danger: palette.danger,
        },
    )
}

fn system_appearance() -> Subscription<Message> {
    let stream = iced::stream::channel(1, |mut output| async move {
        use iced::futures::{SinkExt, StreamExt};
        let initial = tokio::task::spawn_blocking(dark_light::detect)
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or(dark_light::Mode::Unspecified);
        if output
            .send(Message::AppearanceChanged(AppearanceMode::from_system(
                initial,
            )))
            .await
            .is_err()
        {
            return;
        }

        let Ok(mut changes) = tokio::task::spawn_blocking(dark_light::stream)
            .await
            .ok()
            .and_then(Result::ok)
            .ok_or(())
        else {
            return;
        };
        while let Some(mode) = changes.next().await {
            if output
                .send(Message::AppearanceChanged(AppearanceMode::from_system(
                    mode,
                )))
                .await
                .is_err()
            {
                break;
            }
        }
    });
    Subscription::run_with_id("system-appearance", stream)
}

fn subscription(_: &App) -> Subscription<Message> {
    // Tick contínuo (fade + medidor) + atalhos de teclado globais.
    Subscription::batch([
        iced::time::every(Duration::from_millis(50)).map(Message::Tick),
        iced::time::every(updates::CHECK_INTERVAL).map(|_| Message::Update(updates::Action::Check)),
        iced::event::listen_with(keyboard_event),
        iced::event::listen_with(window_focus_event),
        iced::window::close_requests().map(Message::CloseRequested),
        iced::window::resize_events().map(|(id, size)| Message::WindowResized(id, size)),
        system_appearance(),
    ])
}

fn window_focus_event(
    event: iced::Event,
    _: iced::event::Status,
    id: iced::window::Id,
) -> Option<Message> {
    match event {
        iced::Event::Window(iced::window::Event::Focused) => Some(Message::WindowFocused(id, true)),
        iced::Event::Window(iced::window::Event::Unfocused) => {
            Some(Message::WindowFocused(id, false))
        }
        _ => None,
    }
}

fn keyboard_event(
    event: iced::Event,
    status: iced::event::Status,
    _: iced::window::Id,
) -> Option<Message> {
    use iced::keyboard::{key::Named, Event, Key};

    match event {
        iced::Event::Keyboard(Event::KeyPressed { key, modifiers, .. }) => match key {
            Key::Named(Named::Enter | Named::Space) if status == iced::event::Status::Ignored => {
                Some(Message::KeyboardActivation {
                    key,
                    modifiers,
                    pressed: true,
                })
            }
            Key::Named(Named::Tab | Named::Escape | Named::ArrowLeft | Named::ArrowRight) => {
                Some(Message::Keyboard(key, modifiers))
            }
            Key::Named(Named::ArrowUp | Named::ArrowDown)
                if status == iced::event::Status::Ignored =>
            {
                Some(Message::Keyboard(key, modifiers))
            }
            _ => None,
        },
        iced::Event::Keyboard(Event::KeyReleased {
            key: key @ Key::Named(Named::Enter | Named::Space),
            modifiers,
            ..
        }) => Some(Message::KeyboardActivation {
            key,
            modifiers,
            pressed: false,
        }),
        _ => None,
    }
}

pub fn run(role: Role) -> iced::Result {
    iced::daemon(
        |app: &App, window| {
            let main = app.main_window == Some(window);
            let title = if main && app.mini_mode {
                MINI_TITLE
            } else {
                APP_TITLE
            };
            if let Some(peer) = app.incoming_call.filter(|_| main) {
                format!("{title} · chamada de {}", peer.ip())
            } else {
                title.to_string()
            }
        },
        update,
        view,
    )
    .theme(theme)
    .subscription(subscription)
    .run_with(move || {
        let (mut app, start_task) = boot_app(role);
        let (id, task) = iced::window::open(main_window_settings());
        app.main_window = Some(id);
        let accent_task =
            Task::perform(tokio::task::spawn_blocking(read_system_accent), |result| {
                Message::SystemAccentDetected(result.unwrap_or(None))
            });
        (
            app,
            Task::batch([
                task.map(|_| Message::MainOpened),
                start_task,
                accent_task,
                audio_devices_task(),
                Task::done(Message::Update(updates::Action::Check)),
            ]),
        )
    })
}

#[cfg(all(test, target_os = "linux"))]
mod audio_start_tests {
    use super::*;

    #[test]
    fn scheduling_call_audio_leaves_the_open_pending() {
        let mut app = App::new(Role::Client);
        app.net = Some(NetHandle::spawn(Side::DirectClient(
            "127.0.0.1:9".parse().unwrap(),
        )));
        app.set_phase(Phase::Connected);
        app.audio_start_pending = true;
        app.selected_input_device = Some(AudioDevice {
            id: String::new(),
            name: "Entrada de teste indisponível".into(),
            is_default: false,
        });

        start_call_audio(&mut app);

        assert!(app.audio_start_pending);
        assert!(app.audio_start_error.is_none());
        assert!(app.audio.is_none());
    }
}

#[cfg(test)]
mod appearance_tests {
    use super::*;

    #[test]
    fn unspecified_system_appearance_falls_back_to_dark() {
        assert_eq!(
            AppearanceMode::from_system(dark_light::Mode::Unspecified),
            AppearanceMode::Dark
        );
    }

    #[test]
    fn light_and_dark_appearances_have_readable_distinct_palettes() {
        let dark = SemanticPalette::for_mode(AppearanceMode::Dark);
        let light = SemanticPalette::for_mode(AppearanceMode::Light);

        assert_eq!(dark.background, rgb8(0x08, 0x0D, 0x10));
        assert!(contrast_ratio(dark.text, dark.background_top) >= 4.5);
        assert!(contrast_ratio(light.text, light.background_top) >= 4.5);
        assert_eq!(dark.surface, rgb8(0x15, 0x20, 0x26));
        assert_eq!(dark.line, rgb8(0x35, 0x4B, 0x54));
        assert_eq!(light.background, rgb8(0xE9, 0xEF, 0xEF));
        assert_eq!(dark.text, rgb8(0xEC, 0xEC, 0xEF));
        assert_eq!(light.text, rgb8(0x17, 0x20, 0x26));
        assert_ne!(dark.background, light.background);
        assert_eq!(dark.accent, rgb8(0x00, 0xE5, 0xA0));
        assert_eq!(light.accent, rgb8(0x00, 0x82, 0x5E));
        assert_ne!(dark.accent, light.accent);
    }

    #[test]
    fn changing_appearance_preserves_an_active_call_and_controls() {
        let mut app = App::new(Role::Client);
        app.set_phase(Phase::Connected);
        app.muted = true;
        app.mic_gain = 0.31;
        app.out_gain = 0.82;
        app.started = Some(Instant::now());

        let _ = update(&mut app, Message::AppearanceChanged(AppearanceMode::Light));

        assert_eq!(app.phase, Phase::Connected);
        assert!(app.muted);
        assert_eq!(app.mic_gain, 0.31);
        assert_eq!(app.out_gain, 0.82);
        assert!(app.started.is_some());
        assert_eq!(app.appearance, AppearanceMode::Light);
    }

    #[test]
    fn system_accent_name_is_mapped_and_unknown_values_use_the_fallback() {
        assert_eq!(parse_system_accent("'blue'"), Some(rgb8(0x35, 0x84, 0xE4)));
        assert_eq!(parse_system_accent("'not-a-desktop-color'"), None);
    }

    #[test]
    fn app_palette_uses_the_detected_system_accent() {
        let mut app = App::new(Role::Client);
        update(
            &mut app,
            Message::SystemAccentDetected(Some(rgb8(0x35, 0x84, 0xE4))),
        );

        assert_eq!(
            app.palette().accent,
            safe_accent(rgb8(0x35, 0x84, 0xE4), app.appearance)
        );
    }

    #[test]
    fn system_accents_keep_readable_contrast_in_both_appearances() {
        for mode in [AppearanceMode::Light, AppearanceMode::Dark] {
            let palette = SemanticPalette::for_mode(mode);
            for accent in [rgb8(0x35, 0x84, 0xE4), rgb8(0xC8, 0x88, 0x00)] {
                let adjusted = safe_accent(accent, mode);
                assert!(contrast_ratio(adjusted, palette.background_top) >= 4.5);
                assert!(contrast_ratio(accent_foreground(adjusted), adjusted) >= 4.5);
            }
        }
    }
}

#[cfg(test)]
mod spectrum_presentation_tests {
    use super::*;

    #[test]
    fn spectrum_scale_uses_the_same_range_as_the_measured_audio() {
        assert_eq!(spectrum_y(0.0, 120.0), 8.0);
        assert_eq!(spectrum_y(-60.0, 120.0), 60.0);
        assert_eq!(spectrum_y(-120.0, 120.0), 112.0);
    }

    #[test]
    fn disconnected_spectrum_is_waiting_without_rendering_floor_values_as_signal() {
        assert_eq!(
            spectrum_presentation(false, false, &AnalysisSnapshot::default().input_spectrum_db),
            SpectrumPresentation::Waiting
        );
    }

    #[test]
    fn connected_floor_spectrum_is_reported_as_quiet() {
        assert_eq!(
            spectrum_presentation(true, true, &AnalysisSnapshot::default().input_spectrum_db),
            SpectrumPresentation::Quiet
        );
    }

    #[test]
    fn measured_spectrum_above_floor_is_reported_as_active() {
        let mut spectrum = AnalysisSnapshot::default().input_spectrum_db;
        spectrum[18] = -36.0;

        assert_eq!(
            spectrum_presentation(true, true, &spectrum),
            SpectrumPresentation::Active
        );
    }

    #[test]
    fn connected_call_without_audio_engine_is_not_reported_as_disconnected() {
        assert_eq!(
            spectrum_presentation(true, false, &AnalysisSnapshot::default().input_spectrum_db),
            SpectrumPresentation::Unavailable
        );
    }
}

#[cfg(test)]
mod responsive_layout_tests {
    use super::*;

    #[test]
    fn reducing_motion_keeps_the_live_meter_level_without_old_history() {
        let mut app = App::new(Role::Client);
        app.set_phase(Phase::Connected);
        app.record_waveform([0.2, 0.7]);
        app.record_waveform([0.5, 0.3]);
        assert_eq!(app.waveform_levels[0][WAVEFORM_SAMPLES - 2], 0.2);
        assert_eq!(app.waveform_levels[1][WAVEFORM_SAMPLES - 2], 0.7);

        update(&mut app, Message::ToggleReducedMotion);
        app.record_waveform([0.4, 0.6]);
        assert_eq!(app.waveform_levels[0], [0.4; WAVEFORM_SAMPLES]);
        assert_eq!(app.waveform_levels[1], [0.6; WAVEFORM_SAMPLES]);

        update(&mut app, Message::ToggleReducedMotion);
        assert_eq!(app.waveform_levels[0][WAVEFORM_SAMPLES - 2], 0.0);
        assert_eq!(app.waveform_levels[0][WAVEFORM_SAMPLES - 1], 0.4);

        app.set_phase(Phase::Disconnected);
        assert_eq!(app.waveform_levels, [[0.0; WAVEFORM_SAMPLES]; 2]);
    }

    #[test]
    fn keyboard_has_separate_targets_for_ip_toggle_and_valid_submission() {
        use keyboard_controls::Target;

        let mut app = App::new(Role::Client);
        app.direct_address = Some("invalid".into());
        let targets = keyboard_targets(&app);
        assert!(targets.contains(&Target::DirectAddress));
        assert!(targets.contains(&Target::AddressInput));
        assert!(!targets.contains(&Target::SubmitAddress));

        app.direct_address = Some("192.168.1.42".into());
        let targets = keyboard_targets(&app);
        assert!(targets.windows(3).any(|targets| {
            targets
                == [
                    Target::DirectAddress,
                    Target::AddressInput,
                    Target::SubmitAddress,
                ]
        }));
    }

    #[test]
    fn releasing_a_key_after_moving_focus_does_not_activate_the_new_control() {
        use iced::keyboard::{key::Named, Key, Modifiers};
        use keyboard_controls::Target;

        let mut app = App::new(Role::Client);
        app.page = AppPage::Settings;
        app.keyboard_focus = Some(Target::Accent(true));
        let enter = |pressed| Message::KeyboardActivation {
            key: Key::Named(Named::Enter),
            modifiers: Modifiers::empty(),
            pressed,
        };
        update(&mut app, enter(true));
        update(
            &mut app,
            Message::Keyboard(Key::Named(Named::Tab), Modifiers::empty()),
        );
        update(&mut app, enter(false));

        assert_eq!(app.keyboard_focus, Some(Target::ReduceMotion));
        assert!(!app.reduced_motion);

        update(&mut app, enter(true));
        update(&mut app, enter(false));
        assert!(app.reduced_motion);
    }

    #[test]
    fn direct_address_uses_call_port_and_rejects_invalid_destinations() {
        assert_eq!(
            parse_direct_address(" 192.168.1.42 "),
            Some("192.168.1.42:47823".parse().unwrap())
        );
        assert_eq!(
            parse_direct_address("192.168.1.42:47824"),
            Some("192.168.1.42:47824".parse().unwrap())
        );
        for invalid in [
            "host.local",
            "0.0.0.0",
            "255.255.255.255",
            "224.0.0.251",
            "192.168.1.42:0",
        ] {
            assert_eq!(parse_direct_address(invalid), None);
        }
    }

    #[test]
    fn every_new_call_starts_muted() {
        let mut app = App::new(Role::Client);
        app.set_phase(Phase::Connected);
        let _ = update(&mut app, Message::ToggleMute);
        assert!(!app.muted);

        end_call(&mut app);
        app.set_phase(Phase::Connecting);
        app.set_phase(Phase::Connected);

        assert!(app.muted);
    }

    #[test]
    fn player_layout_stacks_only_below_its_narrow_window_breakpoint() {
        assert!(compact_layout(640.0));
        assert!(!compact_layout(900.0));
        assert!(!compact_navigation(920.0));
        assert!(compact_navigation(640.0));
        assert!(!compact_layout(1200.0));
    }

    #[test]
    fn peer_actions_are_available_only_while_discovering() {
        assert!(peer_actions_allowed(Phase::Browsing));
        assert!(!peer_actions_allowed(Phase::Connecting));
        assert!(!peer_actions_allowed(Phase::Connected));
        assert!(!peer_actions_allowed(Phase::Disconnected));
    }

    #[test]
    fn selecting_another_computer_does_not_change_an_active_call() {
        let mut app = App::new(Role::Client);
        app.phase = Phase::Connected;
        app.selected_peer = Some("current-peer".into());

        let _ = update(&mut app, Message::SelectPeer("another-peer".into()));

        assert_eq!(app.phase, Phase::Connected);
        assert_eq!(app.selected_peer.as_deref(), Some("current-peer"));
    }

    #[test]
    fn phase_metric_is_absent_without_a_relative_reference_measurement() {
        assert_eq!(phase_metric_label(None), None);
        assert_eq!(phase_metric_label(Some(f32::NAN)), None);
        assert_eq!(phase_metric_label(Some(-37.5)), Some("-38°".into()));
    }

    #[test]
    fn compact_call_scroll_resets_only_when_a_call_starts_on_the_call_page() {
        assert!(should_reset_call_scroll(
            Phase::Connecting,
            Phase::Connected,
            AppPage::Call,
            640.0
        ));
        assert!(!should_reset_call_scroll(
            Phase::Connecting,
            Phase::Connected,
            AppPage::Advanced,
            640.0
        ));
        assert!(!should_reset_call_scroll(
            Phase::Connecting,
            Phase::Connected,
            AppPage::Call,
            1000.0
        ));
        assert!(!should_reset_call_scroll(
            Phase::Connected,
            Phase::Connected,
            AppPage::Call,
            640.0
        ));
    }

    #[test]
    fn gain_values_round_to_one_percent_steps_without_losing_intermediate_levels() {
        assert!((quantize_gain(0.376) - 0.38).abs() < f32::EPSILON);
        assert!((quantize_gain(0.37) - 0.37).abs() < f32::EPSILON);
    }
}

#[cfg(test)]
mod console_tests {
    use super::*;

    #[test]
    fn advanced_tab_selection_is_preserved_in_app_state() {
        let mut app = App::new(Role::Client);
        update(&mut app, Message::SelectAdvancedTab(AdvancedTab::Equalizer));
        assert_eq!(app.advanced_tab, AdvancedTab::Equalizer);
    }

    #[test]
    fn selected_peer_resolves_to_the_selected_service() {
        let mut app = App::new(Role::Client);
        app.set_phase(Phase::Browsing);
        let first = audiolan_net::Peer {
            id: "a".into(),
            name: "Sala".into(),
            address: "192.168.1.10:47823".parse().unwrap(),
        };
        let second = audiolan_net::Peer {
            id: "b".into(),
            name: "Estúdio".into(),
            address: "192.168.1.20:47823".parse().unwrap(),
        };
        app.peers.upsert(first);
        app.peers.upsert(second);
        update(&mut app, Message::SelectPeer("b".into()));

        assert_eq!(app.selected_peer_name().as_deref(), Some("Estúdio"));
    }

    #[test]
    fn active_call_has_a_single_remote_peer_and_basic_controls() {
        let mut app = App::new(Role::Server);
        app.set_phase(Phase::Connected);
        app.muted = true;
        app.out_gain = 0.42;

        assert_eq!(app.phase, Phase::Connected);
        assert_eq!(app.out_gain, 0.42);
        assert!(app.muted);
    }

    #[test]
    fn voice_preset_updates_the_shared_processing_controls() {
        let mut app = App::new(Role::Client);
        update(
            &mut app,
            Message::SetVoiceControls(voice_preset_controls(VoicePreset::Broadcast)),
        );
        assert!(app.voice_controls.noise_gate);
        assert!(app.voice_controls.compressor);
        assert!(app.voice_controls.presence);
        assert_eq!(app.voice_controls.compressor_ratio, 3.5);
    }
}

#[cfg(test)]
mod audio_device_selection_tests {
    use super::*;

    #[test]
    fn following_system_does_not_pin_the_detected_default() {
        let default = AudioDevice {
            id: "wasapi:headset".into(),
            name: "Headset".into(),
            is_default: true,
        };
        assert_eq!(pick_audio_device(None, &[default], true), None);
    }

    #[cfg(not(windows))]
    #[test]
    fn device_picker_uses_defaults_then_keeps_user_selection() {
        let mut app = App::new(Role::Client);
        let default_input = AudioDevice {
            id: "input:0".into(),
            name: "Microfone padrão".into(),
            is_default: true,
        };
        let alternate_input = AudioDevice {
            id: "input:1".into(),
            name: "Microfone USB".into(),
            is_default: false,
        };
        let default_output = AudioDevice {
            id: "output:0".into(),
            name: "Saída padrão".into(),
            is_default: true,
        };
        let alternate_output = AudioDevice {
            id: "output:1".into(),
            name: "Fones USB".into(),
            is_default: false,
        };

        let _task = update(
            &mut app,
            Message::AudioDevicesLoaded(Ok(AudioDeviceList {
                inputs: vec![default_input.clone(), alternate_input.clone()],
                outputs: vec![default_output.clone(), alternate_output.clone()],
            })),
        );
        assert_eq!(app.selected_input_device, Some(default_input.clone()));
        assert_eq!(app.selected_output_device, Some(default_output.clone()));

        let _task = update(
            &mut app,
            Message::SelectInputDevice(alternate_input.clone()),
        );
        let _task = update(
            &mut app,
            Message::SelectOutputDevice(alternate_output.clone()),
        );
        assert_eq!(app.selected_input_device, Some(alternate_input.clone()));
        assert_eq!(app.selected_output_device, Some(alternate_output.clone()));

        app.set_phase(Phase::Connected);
        let _task = update(&mut app, Message::SelectInputDevice(default_input));
        let _task = update(&mut app, Message::SelectOutputDevice(default_output));
        assert_eq!(app.selected_input_device, Some(alternate_input));
        assert_eq!(app.selected_output_device, Some(alternate_output));
    }
}

#[cfg(test)]
mod mini_window_tests {
    use super::*;

    #[test]
    fn mini_controls_stay_available_by_keyboard_if_audio_failed() {
        use keyboard_controls::Target;

        let mut app = App::new(Role::Client);
        app.set_phase(Phase::Connected);
        app.mini_mode = true;
        app.audio_start_error = Some("dispositivo indisponível".into());
        assert_eq!(
            keyboard_targets(&app),
            [Target::Expand, Target::RecoverAudio, Target::HangUp]
        );
        let _ = update(&mut app, Message::RecoverAudio);
        assert_eq!(app.phase, Phase::Disconnected);
        assert_eq!(app.page, AppPage::Settings);
    }

    #[test]
    fn mini_mute_and_volume_use_the_same_app_state() {
        let mut app = App::new(Role::Client);
        app.set_phase(Phase::Connected);
        assert!(app.muted, "microfone deve iniciar silenciado");
        update(&mut app, Message::ToggleMute);
        update(&mut app, Message::OutGain(0.37));

        assert!(!app.muted, "o controle deve alternar o estado do mudo");
        assert_eq!(app.out_gain, 0.37);
        assert_eq!(app.phase, Phase::Connected);
    }

    #[test]
    fn mini_mode_uses_the_main_window_and_restores_its_previous_geometry() {
        let mut app = App::new(Role::Server);
        app.set_phase(Phase::Connected);
        let main = iced::window::Id::unique();
        let full_size = Size::new(1024.0, 768.0);
        app.main_window = Some(main);
        app.main_window_size = full_size;

        let _ = update(&mut app, Message::OpenMini);
        assert!(app.mini_mode);
        assert_eq!(app.main_window, Some(main));
        assert_eq!(app.restore_window_size, Some(full_size));

        let _ = update(&mut app, Message::RestoreMain);
        assert!(!app.mini_mode);
        assert_eq!(app.main_window, Some(main));
        assert_eq!(app.main_window_size, full_size);
        assert_eq!(app.restore_window_size, None);
        assert_eq!(app.phase, Phase::Connected);
    }

    #[test]
    fn mini_mode_uses_compact_dimensions_below_the_main_minimum() {
        assert!(mini_window_size().width < 500.0);
        assert!(mini_window_size().height < 300.0);
        assert!(mini_window_size().width >= mini_minimum_size().width);
        assert!(mini_window_size().height >= mini_minimum_size().height);
    }
}

#[cfg(test)]
mod layout_window_tests {
    use super::*;

    #[test]
    fn main_minimum_size_allows_the_in_place_mini_mode() {
        let settings = main_window_settings();
        let minimum = settings.min_size.unwrap();
        assert!(minimum.width <= mini_window_size().width);
        assert!(minimum.height <= mini_window_size().height);
    }
}

#[cfg(test)]
mod session_identity_tests {
    use super::*;

    #[test]
    fn server_keeps_the_remote_client_address_for_the_call() {
        let mut app = App::new(Role::Server);
        app.remember_connected_peer("192.168.1.42:47823".parse().unwrap());
        assert_eq!(
            app.connected_peer.as_deref(),
            Some("Cliente · 192.168.1.42")
        );
    }

    #[test]
    fn client_keeps_the_selected_peer_name_after_mdns_removal() {
        let mut app = App::new(Role::Client);
        app.peers.upsert(audiolan_net::Peer {
            id: "audiolan-estudio._audiolan._udp.local".into(),
            name: "estudio".into(),
            address: "192.168.1.42:47823".parse().unwrap(),
        });
        app.selected_peer = Some("audiolan-estudio._audiolan._udp.local".into());
        app.remember_connected_peer("192.168.1.42:47823".parse().unwrap());

        app.peers.remove("audiolan-estudio._audiolan._udp.local");
        app.selected_peer = None;
        assert_eq!(app.connected_peer.as_deref(), Some("estudio"));
    }
}

#[cfg(test)]
mod startup_flow_tests {
    use super::*;

    fn tick(app: &mut App) {
        let _task = update(app, Message::Tick(Instant::now()));
    }

    fn wait_until(timeout: Duration, mut condition: impl FnMut() -> bool) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if condition() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        false
    }

    #[test]
    fn application_starts_network_on_the_main_screen_for_both_roles() {
        let (client, _) = boot_app(Role::Client);
        assert_eq!(client.phase, Phase::Browsing);
        assert!(client.net.is_some());

        let (server, _) = boot_app(Role::Server);
        assert_eq!(server.phase, Phase::Connecting);
        assert!(server.net.is_some());
    }

    #[test]
    fn dropped_connection_restarts_network_and_keeps_reason_for_mini_window() {
        let (mut app, _) = boot_app(Role::Client);
        network_lost(&mut app, "conexão perdida".into());

        assert_eq!(app.phase, Phase::Connecting);
        assert!(app.net.is_none());
        assert_eq!(app.connection_notice.as_deref(), Some("conexão perdida"));
        assert_eq!(mini_connection_label(&app), "Conectando");

        let retry_time = app.reconnect_at.unwrap() + Duration::from_millis(1);
        update(&mut app, Message::Tick(retry_time));
        assert_eq!(app.phase, Phase::Browsing);
        assert!(app.net.is_some());
    }

    #[test]
    fn cancel_during_reconnect_prevents_automatic_restart() {
        let mut app = App::new(Role::Client);
        network_lost(&mut app, "conexão perdida".into());
        let retry_time = app.reconnect_at.unwrap() + Duration::from_secs(1);

        update(&mut app, Message::Cancel);
        update(&mut app, Message::Tick(retry_time));

        assert_eq!(app.phase, Phase::Disconnected);
        assert!(app.net.is_none());
        assert!(app.reconnect_at.is_none());
    }

    #[test]
    #[ignore = "requer mDNS multicast local; dirige as mesmas mensagens dos botões sem clique físico"]
    fn gui_message_flow_accepts_a_local_call_and_keeps_microphones_muted() {
        let (mut server, _) = boot_app(Role::Server);
        let (mut client, _) = boot_app(Role::Client);

        let found_peer = wait_until(Duration::from_secs(20), || {
            tick(&mut client);
            !client.peers.list().is_empty()
        });
        assert!(found_peer, "cliente deve descobrir servidor via mDNS");
        let peer = client.peers.list().remove(0);

        let _task = update(&mut client, Message::ConnectPeer(peer.address));
        assert_connects_with_explicit_acceptance(&mut server, &mut client);
    }

    #[test]
    #[ignore = "requer UDP/47823 e um IPv4 local para iniciar a sala"]
    fn manually_entered_address_connects_without_client_discovery() {
        let (mut server, _) = boot_app(Role::Server);
        let mut client = App::new(Role::Client);
        assert!(wait_until(Duration::from_secs(5), || {
            tick(&mut server);
            server.network_diagnostics.server_ready
        }));
        let address = server.network_diagnostics.local_ipv4.unwrap().to_string();
        let _ = update(&mut client, Message::EditDirectAddress(address));
        let _ = update(&mut client, Message::SubmitDirectAddress);
        assert_connects_with_explicit_acceptance(&mut server, &mut client);
        assert!(!client.network_diagnostics.discovery_ready);
        assert!(client.peers.is_empty());
    }

    fn assert_connects_with_explicit_acceptance(server: &mut App, client: &mut App) {
        let incoming = wait_until(Duration::from_secs(10), || {
            tick(server);
            server.incoming_call.is_some()
        });
        assert!(
            incoming,
            "servidor deve receber a solicitação antes da conexão"
        );
        assert_ne!(client.phase, Phase::Connected);

        let address = server.incoming_call.unwrap();
        let _task = update(server, Message::AcceptCall(address));
        let connected = wait_until(Duration::from_secs(10), || {
            tick(server);
            tick(client);
            server.phase == Phase::Connected && client.phase == Phase::Connected
        });
        assert!(
            connected,
            "aceite deve conectar os dois estados da interface"
        );
        assert!(
            server.muted && client.muted,
            "ambos os microfones devem continuar mudos"
        );
    }
}

#[cfg(test)]
mod app_navigation_tests {
    use super::*;

    #[test]
    fn advanced_controls_follow_the_active_audio_tab() {
        use keyboard_controls::Target;
        let mut app = App::new(Role::Client);
        app.page = AppPage::Advanced;
        app.advanced_tab = AdvancedTab::Equalizer;
        let targets = keyboard_targets(&app);
        assert!(targets.contains(&Target::Advanced(AdvancedTab::Effects)));
        assert!(targets.contains(&Target::EqBand(4)));
        assert!(!targets.contains(&Target::MicGain));
    }

    #[test]
    fn mini_offers_a_new_search_after_an_intentional_end() {
        use keyboard_controls::Target;
        let mut app = App::new(Role::Server);
        app.mini_mode = true;
        assert!(keyboard_targets(&app).contains(&Target::MiniNext));
        app.set_phase(Phase::Connected);
        assert!(!keyboard_targets(&app).contains(&Target::MiniNext));
    }

    #[test]
    fn navigation_preserves_call_and_audio_control_state() {
        let mut app = App::new(Role::Client);
        app.set_phase(Phase::Connected);
        app.connected_peer = Some("PC Estúdio".into());
        app.started = Some(Instant::now());
        app.muted = true;
        app.mic_gain = 0.37;
        app.out_gain = 0.82;
        app.voice_controls = voice_preset_controls(VoicePreset::Broadcast);

        update(&mut app, Message::Navigate(AppPage::Advanced));
        assert_eq!(app.page, AppPage::Advanced);
        assert_eq!(app.phase, Phase::Connected);
        assert_eq!(app.connected_peer.as_deref(), Some("PC Estúdio"));
        assert!(app.started.is_some());
        assert!(app.muted);
        assert_eq!(app.mic_gain, 0.37);
        assert_eq!(app.out_gain, 0.82);
        assert_eq!(
            app.voice_controls,
            voice_preset_controls(VoicePreset::Broadcast)
        );

        update(&mut app, Message::Navigate(AppPage::Call));
        assert_eq!(app.page, AppPage::Call);
        assert_eq!(app.phase, Phase::Connected);
    }

    #[test]
    fn refresh_restarts_client_discovery_and_drops_stale_peers() {
        let (mut app, _) = boot_app(Role::Client);
        app.peers.upsert(audiolan_net::Peer {
            id: "stale._audiolan._udp.local".into(),
            name: "Desconectado".into(),
            address: "192.168.1.8:47823".parse().unwrap(),
        });

        update(&mut app, Message::RefreshPeers);

        assert_eq!(app.phase, Phase::Browsing);
        assert!(app.net.is_some());
        assert!(app.peers.is_empty());
    }
}

#[cfg(test)]
mod signal_start_tests {
    use super::*;
    #[test]
    fn switching_discovery_tabs_focuses_the_selected_tab() {
        let mut app = App::new(Role::Client);
        app.keyboard_focus = Some(keyboard_controls::Target::Refresh);
        let _ = update(&mut app, Message::SelectDiscoveryTab(DiscoveryTab::History));
        assert_eq!(app.discovery_tab, DiscoveryTab::History);
        assert_eq!(
            app.keyboard_focus,
            Some(keyboard_controls::Target::Discovery(DiscoveryTab::History))
        );
    }

    #[test]
    fn first_window_opens_expanded_without_enabling_the_microphone() {
        let mut app = App::new(Role::Client);
        app.main_window = Some(iced::window::Id::unique());
        let _ = update(&mut app, Message::MainOpened);
        assert!(!app.mini_mode);
        assert!(app.muted);
    }

    #[test]
    fn mini_opens_only_when_call_becomes_connected() {
        assert!(should_open_mini_for_call(
            Phase::Connecting,
            Phase::Connected
        ));
        assert!(!should_open_mini_for_call(
            Phase::Connected,
            Phase::Connected
        ));
        assert!(!should_open_mini_for_call(
            Phase::Browsing,
            Phase::Connecting
        ));
    }
}
