//! GUI compartilhada (iced) — mesma janela para servidor e cliente.
//!
//! Direção aprovada (ver AGENTS.md): dark `#0A0A0C`, acento menta `#00E5A0`,
//! anel do botão de mudo = medidor de nível, waveform como elemento herói.
//!
//! A GUI nunca bloqueia: rede vive no worker (`NetHandle::poll` no tick) e
//! áudio vive nos callbacks do cpal (`AudioEngine`), ligados aqui em
//! [`Message::Tick`] / eventos do worker.

use std::time::{Duration, Instant};

use iced::widget::{button, column, container, row, slider, text};
use iced::{Background, Border, Color, Element, Font, Subscription, Task, Theme};

use audiolan_audio::AudioEngine;
use audiolan_net::{Event as NetEvent, NetHandle, Side};

// ── tokens ────────────────────────────────────────────────────────────
const fn rgb8(r: u8, g: u8, b: u8) -> Color {
    Color {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a: 1.0,
    }
}

const BG: Color = rgb8(0x0A, 0x0A, 0x0C);
const BG_TOP: Color = rgb8(0x0E, 0x0E, 0x13); // topo do gradiente (sutil)
const BG_SOFT: Color = rgb8(0x12, 0x12, 0x16);
const LINE: Color = rgb8(0x22, 0x22, 0x2A); // divisores/hairlines
const ACCENT: Color = rgb8(0x00, 0xE5, 0xA0);
const TEXT: Color = rgb8(0xE8, 0xE8, 0xEA);
const DIM: Color = rgb8(0x6E, 0x6E, 0x76);
const DANGER: Color = rgb8(0xFF, 0x5C, 0x5C);

const MONO: Font = Font {
    family: iced::font::Family::Monospace,
    weight: iced::font::Weight::Normal,
    stretch: iced::font::Stretch::Normal,
    style: iced::font::Style::Normal,
};

/// Títulos hero — sans-serif em bold (2 pesos, ver AGENTS.md).
const HERO: Font = Font {
    family: iced::font::Family::SansSerif,
    weight: iced::font::Weight::Bold,
    stretch: iced::font::Stretch::Normal,
    style: iced::font::Style::Normal,
};

/// Cor com alpha multiplicado — usado nos fades de transição de tela.
fn fade(c: Color, t: f32) -> Color {
    Color { a: c.a * t.clamp(0.0, 1.0), ..c }
}

/// Aceleração suave (ease-out cúbico) para as animações de tela.
fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

#[derive(Debug, Clone, Copy)]
pub enum Role {
    Server,
    Client,
}

impl Role {
    fn label(self) -> &'static str {
        match self {
            Role::Server => "SERVIDOR",
            Role::Client => "CLIENTE",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Disconnected,
    Connecting,
    Connected,
}

struct App {
    role: Role,
    phase: Phase,
    muted: bool,
    mic_gain: f32,
    out_gain: f32,
    level: f32,
    started: Option<Instant>,
    tick: u64,
    /// Worker de rede; Some enquanto conectando/conectado.
    net: Option<NetHandle>,
    /// Pipeline de áudio (cpal + opus); Some enquanto conectado e com dispositivo.
    audio: Option<AudioEngine>,
    /// Última linha de status do worker (rodapé / tela de conexão).
    status: String,
    /// Quando a fase atual começou — alimenta o fade de transição de tela.
    phase_entered: Instant,
}

impl App {
    fn new(role: Role) -> Self {
        Self {
            role,
            phase: Phase::Disconnected,
            muted: false,
            mic_gain: 0.7,
            out_gain: 0.55,
            level: 0.0,
            started: None,
            tick: 0,
            net: None,
            audio: None,
            status: String::new(),
            phase_entered: Instant::now(),
        }
    }

    /// Progresso 0..1 do fade-in da tela atual (~450 ms, ease-out).
    fn fade(&self) -> f32 {
        let ms = self.phase_entered.elapsed().as_millis() as f32;
        ease_out(ms / 450.0)
    }

    fn set_phase(&mut self, phase: Phase) {
        if self.phase != phase {
            self.phase = phase;
            self.phase_entered = Instant::now();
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
}

#[derive(Debug, Clone)]
enum Message {
    Start,
    Cancel,
    Disconnect,
    ToggleMute,
    MicGain(f32),
    OutGain(f32),
    Tick(Instant),
    /// Esc: cancela ao conectar, desconecta na sessão.
    Escape,
}

/// Atalhos globais: `Enter` inicia, `M` alterna o mudo, `Esc` volta/fecha a sessão.
fn key_press(key: iced::keyboard::Key, modifiers: iced::keyboard::Modifiers) -> Option<Message> {
    eprintln!("[dbg] key={key:?} mods={modifiers:?}"); // TEMP: diagnóstico
    if !modifiers.is_empty() {
        return None;
    }
    match key {
        iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape) => Some(Message::Escape),
        iced::keyboard::Key::Named(iced::keyboard::key::Named::Enter) => Some(Message::Start),
        iced::keyboard::Key::Character(c) if c.as_str() == "m" || c.as_str() == "M" => {
            Some(Message::ToggleMute)
        }
        _ => None,
    }
}

fn update(app: &mut App, msg: Message) -> Task<Message> {
    match msg {
        Message::Start => {
            if app.net.is_some() {
                return Task::none(); // Enter repetido não reinicia a sessão
            }
            let side = match app.role {
                Role::Server => Side::Server,
                Role::Client => Side::Client,
            };
            app.net = Some(NetHandle::spawn(side));
            app.set_phase(Phase::Connecting);
            app.status = "iniciando…".into();
        }
        Message::Cancel => {
            app.audio = None;
            app.net = None; // Drop manda Stop no worker
            app.set_phase(Phase::Disconnected);
            app.status.clear();
        }
        Message::Disconnect => {
            app.audio = None;
            app.net = None;
            app.set_phase(Phase::Disconnected);
            app.started = None;
            app.level = 0.0;
            app.status.clear();
        }
        Message::Escape => match app.phase {
            Phase::Connecting => return update(app, Message::Cancel),
            Phase::Connected => return update(app, Message::Disconnect),
            Phase::Disconnected => {}
        },
        Message::ToggleMute => {
            app.muted = !app.muted;
            if let Some(a) = &app.audio {
                a.set_muted(app.muted);
            }
        }
        Message::MicGain(v) => {
            app.mic_gain = v;
            if let Some(a) = &app.audio {
                a.set_mic_gain(v);
            }
        }
        Message::OutGain(v) => {
            app.out_gain = v;
            if let Some(a) = &app.audio {
                a.set_out_gain(v);
            }
        }
        Message::Tick(now) => {
            app.tick += 1;

            // Drena eventos do worker de rede (nunca bloqueia a UI).
            let events: Vec<NetEvent> = app.net.as_ref().map(|n| n.poll()).unwrap_or_default();
            for ev in events {
                match ev {
                    NetEvent::Status(s) => app.status = s,
                    NetEvent::Connected => {
                        app.set_phase(Phase::Connected);
                        app.started = Some(now);
                        app.status.clear();

                        // Liga o pipeline de áudio (captura → opus → rede).
                        let sender = app.net.as_ref().map(|n| n.sender());
                        if let Some(sender) = sender {
                            match AudioEngine::start(sender) {
                                Ok(engine) => {
                                    engine.set_muted(app.muted);
                                    engine.set_mic_gain(app.mic_gain);
                                    engine.set_out_gain(app.out_gain);
                                    app.audio = Some(engine);
                                }
                                Err(e) => {
                                    app.audio = None;
                                    app.status = format!("sem áudio: {e}");
                                }
                            }
                        }
                    }
                    NetEvent::Disconnected(reason) => {
                        app.audio = None;
                        app.net = None;
                        app.set_phase(Phase::Disconnected);
                        app.started = None;
                        app.level = 0.0;
                        app.status = reason;
                    }
                    NetEvent::Audio(frame) => {
                        // Frame Opus do par → jitter buffer → alto-falante.
                        if let Some(a) = &mut app.audio {
                            a.play(&frame);
                        }
                    }
                }
            }

            // Nível real do microfone (RMS do callback cpal) com suavização.
            let target = app.audio.as_ref().map(|a| a.level()).unwrap_or(0.0);
            if app.phase == Phase::Connected && !app.muted {
                app.level += (target - app.level) * 0.3;
            } else {
                app.level *= 0.8; // decai suave ao silenciar
            }
        }
    }
    Task::none()
}

// ── view ──────────────────────────────────────────────────────────────

fn view(app: &App) -> Element<'_, Message> {
    let body: Element<'_, Message> = match app.phase {
        Phase::Disconnected => disconnected(app),
        Phase::Connecting => connecting(app),
        Phase::Connected => connected(app),
    };

    // Gradiente vertical quase imperceptível — dá profundidade ao fundo chapado.
    let gradient = iced::gradient::Linear::new(std::f32::consts::FRAC_PI_2)
        .add_stop(0.0, BG_TOP)
        .add_stop(1.0, BG);

    container(body)
        .width(iced::Length::Fill)
        .height(iced::Length::Fill)
        .center_x(iced::Length::Fill)
        .center_y(iced::Length::Fill)
        .style(move |_: &Theme| container::Style {
            background: Some(Background::Gradient(iced::Gradient::Linear(gradient))),
            ..Default::default()
        })
        .into()
}

fn disconnected(app: &App) -> Element<'_, Message> {
    let action = match app.role {
        Role::Server => "iniciar",
        Role::Client => "conectar",
    };
    let t = app.fade();

    let mut col = column![
        text("DOIS DISPOSITIVOS")
            .size(38)
            .font(HERO)
            .style(move |_: &Theme| text::Style { color: Some(fade(TEXT, t)) }),
        text("UMA REDE")
            .size(38)
            .font(HERO)
            .style(move |_: &Theme| text::Style { color: Some(fade(ACCENT, t)) }),
        container(text("").height(iced::Length::Fixed(20.0))),
        container(
            text(format!("você é o {}", app.role.label().to_lowercase()))
                .size(12)
                .font(MONO)
                .style(move |_: &Theme| text::Style { color: Some(fade(DIM, t)) }),
        )
        .padding([7, 14])
        .style(move |_: &Theme| container::Style {
            background: Some(Background::Color(fade(BG_SOFT, t))),
            border: Border {
                width: 1.0,
                color: fade(LINE, t),
                radius: 999.0.into(),
            },
            ..Default::default()
        }),
        container(text("").height(iced::Length::Fixed(30.0))),
        button(text(action).size(15).font(iced::font::Font {
            weight: iced::font::Weight::Semibold,
            ..HERO
        }))
        .on_press(Message::Start)
        .style(primary_button),
        container(text("").height(iced::Length::Fixed(14.0))),
        text("Enter inicia")
            .size(10)
            .font(MONO)
            .style(move |_: &Theme| text::Style { color: Some(fade(DIM, t * 0.6)) }),
    ]
    .align_x(iced::Alignment::Center);

    // Motivo da última queda (ex.: "servidor não encontrado em 10 s").
    if !app.status.is_empty() {
        col = col.push(container(text("").height(iced::Length::Fixed(18.0)))).push(
            text(format!("↳ {}", app.status))
                .size(11)
                .font(MONO)
                .style(move |_: &Theme| text::Style { color: Some(fade(DIM, t)) }),
        );
    }

    col.into()
}

fn connecting(app: &App) -> Element<'_, Message> {
    let t = app.fade();

    // Pulso lento e contínuo (seno), não um blink de 2 estados.
    let pulse = (app.tick as f32 * 0.14).sin() * 0.5 + 0.5; // 0..1
    let dot_color = fade(ACCENT, 0.35 + pulse * 0.65);

    // Reticências animadas: "procurando" → "procurando." → ".." → "..."
    let dots = ".".repeat(((app.tick / 4) % 4) as usize);

    let col = column![
        row![
            container(text("").width(iced::Length::Fixed(8.0)).height(iced::Length::Fixed(8.0)))
                .style(move |_: &Theme| container::Style {
                    background: Some(Background::Color(dot_color)),
                    border: Border { radius: 4.0.into(), ..Default::default() },
                    shadow: iced::Shadow {
                        color: fade(ACCENT, 0.4 * pulse),
                        offset: iced::Vector::new(0.0, 0.0),
                        blur_radius: 10.0,
                    },
                    ..Default::default()
                }),
            text(format!("  CONECTANDO{dots}"))
                .size(13)
                .font(MONO)
                .style(move |_: &Theme| text::Style { color: Some(fade(TEXT, t)) }),
        ]
        .align_y(iced::Alignment::Center),
        container(text("").height(iced::Length::Fixed(12.0))),
        // Progresso real do worker: "procurando…", "servidor em …", etc.
        text(if app.status.is_empty() { "…" } else { &app.status })
            .size(11)
            .font(MONO)
            .style(move |_: &Theme| text::Style { color: Some(fade(DIM, t)) }),
        container(text("").height(iced::Length::Fixed(16.0))),
        button(text("cancelar").size(13))
            .on_press(Message::Cancel)
            .style(ghost_button),
    ]
    .align_x(iced::Alignment::Center);

    col.into()
}

fn connected(app: &App) -> Element<'_, Message> {
    let t = app.fade();
    let status = if app.muted { "M U D O" } else { "C O N E C T A D O" };
    let status_color = if app.muted { DANGER } else { ACCENT };

    let footer = format!(
        "audiolan · {} · {} · _audiolan._udp.local",
        app.role.label().to_lowercase(),
        app.elapsed(),
    );
    let audio_dead = app.audio.is_none();

    let audio_hint: Element<'_, Message> = if audio_dead {
        text("SEM ÁUDIO")
            .size(10)
            .font(MONO)
            .style(move |_: &Theme| text::Style { color: Some(fade(DANGER, t)) })
            .into()
    } else {
        text("").into()
    };

    column![
        // Respiro no topo — senão o status fica colado na borda da janela.
        container(text("").height(iced::Length::Fixed(36.0))),
        text(status)
            .size(14)
            .font(MONO)
            .style(move |_: &Theme| text::Style { color: Some(fade(status_color, t)) }),
        container(text("").height(iced::Length::Fixed(8.0))),
        waveform(app),
        container(text("").height(iced::Length::Fixed(36.0))),
        mute_ring(app),
        container(text("").height(iced::Length::Fixed(12.0))),
        // Atalhos de teclado, discreto.
        text("M  mudo      Esc  desconectar")
            .size(10)
            .font(MONO)
            .style(move |_: &Theme| text::Style { color: Some(fade(DIM, t * 0.7)) }),
        container(text("").height(iced::Length::Fixed(24.0))),
        gains(app),
        container(text("").height(iced::Length::Fill)),
        // Hairline acima do rodapé.
        container(text(""))
            .width(iced::Length::Fill)
            .height(iced::Length::Fixed(1.0))
            .style(move |_: &Theme| container::Style {
                background: Some(Background::Color(fade(LINE, t))),
                ..Default::default()
            }),
        container(text("").height(iced::Length::Fixed(12.0))),
        row![
            text(footer)
                .size(11)
                .font(MONO)
                .style(move |_: &Theme| text::Style { color: Some(fade(DIM, t)) }),
            container(text("")).width(iced::Length::Fill),
            audio_hint,
            container(text("")).width(iced::Length::Fixed(14.0)),
            button(text("desconectar").size(11).font(MONO))
                .on_press(Message::Disconnect)
                .style(ghost_button),
        ]
        .align_y(iced::Alignment::Center),
        // Respiro embaixo — o rodapé não deve encostar na borda.
        container(text("").height(iced::Length::Fixed(16.0))),
    ]
    .align_x(iced::Alignment::Center)
    .width(iced::Length::Fixed(560.0))
    .into()
}

/// Barras horizontais animadas — decoração + indicador de atividade.
fn waveform(app: &App) -> Element<'_, Message> {
    const BARS: usize = 44;
    let color = if app.muted { DIM } else { ACCENT };
    let level = if app.muted { 0.05 } else { app.level };
    let t = app.fade();

    let bars = (0..BARS)
        .map(|i| {
            // Movimento com duas frequências p/ parecer orgânico (não periódico óbvio).
            let p1 = (app.tick as f32 * 0.14 + i as f32 * 0.55).sin();
            let p2 = (app.tick as f32 * 0.061 + i as f32 * 1.31).sin();
            let shape = ((p1 * 0.7 + p2 * 0.3) * 0.5 + 0.5).powi(2);

            // Envoltório: barras das pontas são mais baixas — silhouette de waveform.
            let edge = (i as f32 / (BARS - 1) as f32 - 0.5).abs() * 2.0; // 0 centro, 1 ponta
            let envelope = 1.0 - edge.powf(2.2) * 0.75;

            let h = 4.0 + shape * (8.0 + level * 44.0) * envelope;
            // Pontas com alpha menor — profundidade.
            let alpha = t * (1.0 - edge * 0.55);

            container(text(""))
                .width(iced::Length::Fixed(3.0))
                .height(iced::Length::Fixed(h))
                .style(move |_: &Theme| container::Style {
                    background: Some(Background::Color(fade(color, alpha))),
                    border: Border { radius: 1.5.into(), ..Default::default() },
                    ..Default::default()
                })
        })
        .map(Element::from)
        .collect::<Vec<_>>();

    row(bars)
        .align_y(iced::Alignment::Center)
        .spacing(4)
        .into()
}

/// Botão circular central — o ANEL é o medidor de nível (design aprovado).
fn mute_ring(app: &App) -> Element<'_, Message> {
    let (ring_color, label_color) = if app.muted { (DANGER, DANGER) } else { (ACCENT, TEXT) };
    let ring_width = 2.0 + if app.muted { 0.0 } else { app.level * 6.0 };
    // Glow proporcional ao nível — o anel "respira" com a voz.
    let glow_alpha = if app.muted { 0.35 } else { 0.10 + app.level * 0.45 };

    let inner = text(if app.muted { "MUDO" } else { "MIC" })
        .size(11)
        .font(MONO)
        .style(move |_: &Theme| text::Style { color: Some(label_color) });

    button(container(inner).width(iced::Length::Fixed(92.0)).height(iced::Length::Fixed(92.0)).align_x(iced::Alignment::Center).align_y(iced::Alignment::Center))
    .on_press(Message::ToggleMute)
    .padding(0)
    .style(move |_: &Theme, status: button::Status| {
        let hovered = matches!(status, button::Status::Hovered);
        let width = ring_width + if hovered && !app.muted { 1.0 } else { 0.0 };
        button::Style {
            background: Some(Background::Color(BG_SOFT)),
            text_color: TEXT,
            border: Border {
                width,
                color: ring_color,
                radius: 46.0.into(),
            },
            shadow: iced::Shadow {
                color: fade(ring_color, glow_alpha),
                offset: iced::Vector::new(0.0, 0.0),
                blur_radius: if app.muted { 14.0 } else { 8.0 + app.level * 22.0 },
            },
        }
    })
    .into()
}

fn gains(app: &App) -> Element<'_, Message> {
    fn gain_row(label: &str, value: f32, on_change: fn(f32) -> Message) -> Element<'_, Message> {
        row![
            text(label)
                .size(11)
                .font(MONO)
                .width(iced::Length::Fixed(78.0))
                .style(|_: &Theme| text::Style { color: Some(DIM) }),
            slider(0.0..=1.0, value, on_change)
                .width(iced::Length::Fixed(300.0))
                .style(slider_style),
            text(format!("{:>3}%", (value * 100.0).round() as i32))
                .size(11)
                .font(MONO)
                .width(iced::Length::Fixed(44.0))
                .style(|_: &Theme| text::Style { color: Some(TEXT) }),
        ]
        .align_y(iced::Alignment::Center)
        .spacing(10)
        .into()
    }

    column![
        gain_row("microfone", app.mic_gain, Message::MicGain),
        gain_row("saída", app.out_gain, Message::OutGain),
    ]
    .spacing(16)
    .align_x(iced::Alignment::Center)
    .into()
}

/// Slider fino e escuro: trilho hairline, preenchimento menta, handle pequeno.
fn slider_style(_: &Theme, status: slider::Status) -> slider::Style {
    let active = match status {
        slider::Status::Active => ACCENT,
        slider::Status::Hovered => TEXT,
        slider::Status::Dragged => ACCENT,
    };
    slider::Style {
        rail: slider::Rail {
            backgrounds: (Background::Color(active), Background::Color(LINE)),
            width: 3.0,
            border: Border { radius: 1.5.into(), ..Default::default() },
        },
        handle: slider::Handle {
            shape: slider::HandleShape::Circle { radius: 6.0 },
            background: Background::Color(TEXT),
            border_width: 0.0,
            border_color: Color::TRANSPARENT,
        },
    }
}

// ── estilos ───────────────────────────────────────────────────────────

fn primary_button(_: &Theme, status: button::Status) -> button::Style {
    let (bg, shadow_alpha) = match status {
        button::Status::Hovered => (ACCENT, 0.45),
        button::Status::Pressed => (rgb8(0x00, 0xA8, 0x74), 0.2),
        button::Status::Active | button::Status::Disabled => (rgb8(0x00, 0xC2, 0x86), 0.35),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: BG,
        border: Border { radius: 8.0.into(), ..Default::default() },
        shadow: iced::Shadow {
            color: fade(ACCENT, shadow_alpha),
            offset: iced::Vector::new(0.0, 4.0),
            blur_radius: 16.0,
        },
    }
}

fn ghost_button(_: &Theme, status: button::Status) -> button::Style {
    let hovered = matches!(status, button::Status::Hovered);
    button::Style {
        background: if hovered { Some(Background::Color(BG_SOFT)) } else { None },
        text_color: if hovered { TEXT } else { DIM },
        border: Border {
            width: 1.0,
            color: if hovered { LINE } else { Color::TRANSPARENT },
            radius: 8.0.into(),
        },
        ..Default::default()
    }
}

// ── tema e bootstrap ──────────────────────────────────────────────────

fn theme(_: &App) -> Theme {
    Theme::custom(
        "audiolan".to_string(),
        iced::theme::Palette {
            background: BG,
            text: TEXT,
            primary: ACCENT,
            success: ACCENT,
            danger: DANGER,
        },
    )
}

fn subscription(_: &App) -> Subscription<Message> {
    // Tick contínuo (fade + medidor) + atalhos de teclado globais.
    Subscription::batch([
        iced::time::every(Duration::from_millis(50)).map(Message::Tick),
        iced::keyboard::on_key_press(key_press),
    ])
}

pub fn run(role: Role) -> iced::Result {
    iced::application("audiolan", update, view)
        .theme(theme)
        .subscription(subscription)
        .window(iced::window::Settings {
            size: iced::Size::new(760.0, 620.0),
            min_size: Some(iced::Size::new(640.0, 560.0)),
            position: iced::window::Position::Centered,
            ..Default::default()
        })
        .run_with(move || (App::new(role), Task::none()))
}
