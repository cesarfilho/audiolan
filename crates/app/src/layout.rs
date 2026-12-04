use super::keyboard_controls::{anchor, focus_button, Target};
use iced::widget::canvas::{self, Canvas, Frame, Path, Stroke};
use iced::widget::{button, column, container, pick_list, row, scrollable, slider, text, Space};
use iced::{mouse, Background, Border, Element, Length, Point, Rectangle, Renderer, Theme};

use super::{
    advanced_panel, card, tab_button, AdvancedTab, App, AppPage, Message, Phase, Role,
    SemanticPalette, HERO, MONO, TYPE_BODY, TYPE_CAPTION, TYPE_CONNECTED, TYPE_CONNECTED_COMPACT,
    TYPE_HEADING, TYPE_IDLE, TYPE_IDLE_COMPACT, TYPE_LABEL, TYPE_PAGE_TITLE, TYPE_SECTION,
};

#[cfg(test)]
mod player_presentation_tests {
    use super::*;

    #[test]
    fn call_page_builds_with_scrollable_content() {
        let app = App::new(Role::Client);

        let _page = page(&app);
    }

    #[test]
    fn signal_labels_have_contrast_in_both_player_themes() {
        for appearance in [
            super::super::AppearanceMode::Dark,
            super::super::AppearanceMode::Light,
        ] {
            let palette = SemanticPalette::for_mode(appearance);
            assert_ne!(palette.input_signal, palette.output_signal);
            for backdrop in [palette.background, palette.background_top] {
                for label in [palette.input_signal, palette.output_signal] {
                    assert!(super::super::contrast_ratio(label, backdrop) >= 4.5);
                }
            }
        }
    }

    #[test]
    fn client_discovery_shows_a_local_network_prompt() {
        let mut app = App::new(Role::Client);
        app.set_phase(Phase::Browsing);

        let display = player_copy(&app);

        assert_eq!(display.status, "BUSCANDO NA REDE LOCAL");
        assert_eq!(display.title, "Buscando computadores");
        assert!(display.detail.contains("computadores Audiolan"));
    }

    #[test]
    fn server_without_network_service_shows_create_call_guidance() {
        let mut app = App::new(Role::Server);
        app.set_phase(Phase::Disconnected);

        let display = player_copy(&app);

        assert_eq!(display.status, "SALA FECHADA");
        assert_eq!(display.title, "Pronto para criar uma chamada.");
        assert!(display.detail.contains("encontre esta sala"));
    }

    #[test]
    fn room_is_announced_as_ready_only_after_network_confirmation() {
        let mut app = App::new(Role::Server);
        app.set_phase(Phase::Connecting);

        assert_eq!(player_copy(&app).status, "PREPARANDO SALA");
        app.network_diagnostics.server_ready = true;
        assert_eq!(player_copy(&app).status, "SALA ATIVA · AGUARDANDO CLIENTE");
    }

    #[test]
    fn active_call_names_the_connected_peer() {
        let mut app = App::new(Role::Client);
        app.set_phase(Phase::Connected);
        app.connected_peer = Some("Estudio-PC".into());

        let display = player_copy(&app);

        assert_eq!(display.status, "CHAMADA ATIVA");
        assert_eq!(display.title, "Estudio-PC");
    }

    #[test]
    fn reconnect_state_explains_the_network_loss_for_either_role() {
        for role in [Role::Client, Role::Server] {
            let mut app = App::new(role);
            app.set_phase(Phase::Connecting);
            app.reconnect_at = Some(std::time::Instant::now());
            app.connection_notice = Some("conexão perdida".into());

            let display = player_copy(&app);

            assert_eq!(display.status, "RECONEXÃO EM ANDAMENTO");
            assert_eq!(display.detail, "conexão perdida");

            app.reconnect_at = None;
            app.set_phase(if role == Role::Client {
                Phase::Browsing
            } else {
                Phase::Connecting
            });
            let display = player_copy(&app);
            assert!(display.detail.contains("conexão perdida"));

            if role == Role::Client {
                assert_eq!(display.status, "BUSCA RETOMADA");
                app.selected_peer = Some("estudio".into());
                app.peers.upsert(audiolan_net::Peer {
                    id: "estudio".into(),
                    name: "Estúdio".into(),
                    address: "192.168.1.42:47823".parse().unwrap(),
                });
                app.set_phase(Phase::Connecting);
                let display = player_copy(&app);
                assert_eq!(display.status, "CONECTANDO AO COMPUTADOR");
                assert!(display.detail.contains("Estúdio"));
                assert!(display.detail.contains("conexão perdida"));
            } else {
                assert_eq!(display.status, "PREPARANDO SALA");
            }
        }
    }

    #[test]
    fn player_waveform_levels_keep_input_and_output_separate_and_mute_input() {
        let mut app = App::new(Role::Client);
        app.set_phase(Phase::Connected);
        app.muted = true;
        app.waveform_levels[0][super::super::WAVEFORM_SAMPLES - 1] = 0.8;
        app.waveform_levels[1][super::super::WAVEFORM_SAMPLES - 1] = 0.6;

        app.analysis.input_rms_dbfs = -6.0;
        app.analysis.output_rms_dbfs = -12.0;
        assert_eq!(
            player_waveform_levels(&app),
            [0.0, 10.0_f32.powf(-12.0 / 20.0)]
        );

        app.muted = false;
        assert_eq!(
            player_waveform_levels(&app),
            [10.0_f32.powf(-6.0 / 20.0), 10.0_f32.powf(-12.0 / 20.0)]
        );
    }

    #[test]
    fn connected_call_reports_when_the_audio_engine_failed_to_start() {
        let mut app = App::new(Role::Client);
        app.set_phase(Phase::Connected);
        app.connected_peer = Some("Estudio-PC".into());
        app.audio_start_error = Some("dispositivo indisponível".into());

        let display = player_copy(&app);

        assert_eq!(display.status, "ÁUDIO INDISPONÍVEL");
        assert!(display.detail.contains("dispositivo indisponível"));
    }
}

pub(super) fn page(app: &App) -> Element<'_, Message> {
    let palette = app.palette();
    let narrow = app.main_window_size.width < 640.0;
    let content = match app.page {
        AppPage::Call => call_page(app, palette),
        AppPage::Advanced => advanced_page(app, palette),
        AppPage::Settings => settings_page(app, palette),
    };
    let nav_button = |label: &'static str, icon, target| {
        button(super::icon_label(icon, label, palette.text))
            .on_press(Message::Navigate(target))
            .width(Length::Fill)
            .padding([10, 12])
            .style(move |theme, status| {
                let mut style = super::ghost_button(palette, theme, status);
                if app.page == target {
                    style.background = Some(Background::Color(super::fade(palette.accent, 0.10)));
                    style.border.color = super::fade(palette.accent, 0.45);
                }
                super::keyboard_controls::focus_button(
                    style,
                    app.keyboard_focus == Some(super::keyboard_controls::Target::Navigate(target)),
                    palette,
                )
            })
    };
    let mini = || {
        button(super::icon_label(super::Icon::Mini, "Mini", palette.text))
            .on_press(Message::OpenMini)
            .padding([9, 10])
            .style(move |theme, status| {
                super::keyboard_controls::focus_button(
                    super::ghost_button(palette, theme, status),
                    app.keyboard_focus == Some(super::keyboard_controls::Target::Mini),
                    palette,
                )
            })
    };
    let mini_control: Element<'_, Message> = if app.phase == Phase::Connected {
        mini().into()
    } else {
        Space::with_width(0).into()
    };
    let header = row![
        super::brand_mark(palette),
        text("AUDIOLAN")
            .font(MONO)
            .size(TYPE_SECTION)
            .color(palette.text),
        Space::with_width(Length::Fill),
        mini_control,
    ]
    .align_y(iced::Alignment::Center)
    .spacing(8);
    let header = container(header)
        .padding([12, 18])
        .width(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(palette.background_top)),
            border: Border {
                color: palette.line,
                width: 1.0,
                radius: 0.0.into(),
            },
            ..Default::default()
        });
    let body: Element<'_, Message> = if narrow {
        column![
            row![
                nav_button("Chamada", super::Icon::Phone, AppPage::Call),
                nav_button("Áudio", super::Icon::Audio, AppPage::Advanced),
                nav_button("Ajustes", super::Icon::Settings, AppPage::Settings),
            ]
            .spacing(3),
            content,
        ]
        .height(Length::Fill)
        .into()
    } else {
        row![
            container(
                column![
                    nav_button("Chamada", super::Icon::Phone, AppPage::Call),
                    nav_button("Áudio avançado", super::Icon::Audio, AppPage::Advanced),
                    nav_button("Configurações", super::Icon::Settings, AppPage::Settings),
                ]
                .spacing(6)
            )
            .width(185)
            .height(Length::Fill)
            .padding([18, 10])
            .style(move |_| container::Style {
                background: Some(Background::Color(palette.background)),
                border: Border {
                    color: palette.line,
                    width: 1.0,
                    radius: 0.0.into()
                },
                ..Default::default()
            }),
            content,
        ]
        .height(Length::Fill)
        .into()
    };
    column![header, super::updates::banner(app, palette), body]
        .height(Length::Fill)
        .into()
}

fn content_area<'a>(app: &'a App, body: Element<'a, Message>) -> Element<'a, Message> {
    scrollable(
        container(container(body).width(Length::Fill).max_width(1120))
            .padding([
                19,
                if app.main_window_size.width < 640.0 {
                    14
                } else {
                    22
                },
            ])
            .center_x(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .id(match app.page {
        AppPage::Call => app.call_scroll_id.clone(),
        AppPage::Advanced => app.advanced_scroll_id.clone(),
        AppPage::Settings => app.settings_scroll_id.clone(),
    })
    .into()
}

#[derive(Debug, PartialEq, Eq)]
struct PlayerCopy {
    status: &'static str,
    title: String,
    detail: String,
}

fn player_copy(app: &App) -> PlayerCopy {
    if app.phase == Phase::Connected {
        let peer = app.connected_peer_name();
        let audio_error = app.audio_start_error.as_deref();
        return PlayerCopy {
            status: if audio_error.is_some() {
                "ÁUDIO INDISPONÍVEL"
            } else {
                "CHAMADA ATIVA"
            },
            title: peer,
            detail: if let Some(error) = audio_error {
                format!("O áudio não iniciou: {error}")
            } else {
                format!("Conectada · {}", app.elapsed())
            },
        };
    }

    if let Some(address) = app.incoming_call {
        return PlayerCopy {
            status: "CHAMADA RECEBIDA",
            title: format!("Chamada de {}", address.ip()),
            detail: "O microfone inicia mudo.".into(),
        };
    }

    if app.reconnect_at.is_some() {
        return PlayerCopy {
            status: "RECONEXÃO EM ANDAMENTO",
            title: "Retomando a conexão.".into(),
            detail: app.connection_notice.clone().unwrap_or_else(|| {
                "Tentando encontrar novamente os computadores da chamada.".into()
            }),
        };
    }

    if let Some(reason) = &app.connection_notice {
        return match app.phase {
            Phase::Browsing => PlayerCopy {
                status: "BUSCA RETOMADA",
                title: "Buscando computadores novamente.".into(),
                detail: format!("{reason} · procurando novamente o outro computador."),
            },
            Phase::Connecting if matches!(app.role, Role::Client) => {
                let destination = app
                    .selected_peer_name()
                    .map_or_else(|| "o outro computador".into(), |peer| peer);
                PlayerCopy {
                    status: "CONECTANDO AO COMPUTADOR",
                    title: "Aguardando aceite".into(),
                    detail: format!(
                        "A conexão anterior caiu ({reason}). Aguardando resposta de {destination}."
                    ),
                }
            }
            Phase::Connecting => server_room_copy(app),
            Phase::Disconnected => PlayerCopy {
                status: "BUSCA PAUSADA",
                title: "Pronto para conectar.".into(),
                detail: format!("{reason} · inicie a busca ou crie uma chamada."),
            },
            Phase::Connected => unreachable!("connected phase returned above"),
        };
    }

    if matches!(app.role, Role::Server) {
        return server_room_copy(app);
    }

    match app.phase {
        Phase::Browsing => PlayerCopy {
            status: "BUSCANDO NA REDE LOCAL",
            title: "Buscando computadores".into(),
            detail: "Buscando computadores Audiolan com serviço ativo na mesma rede local.".into(),
        },
        Phase::Connecting => PlayerCopy {
            status: "CONECTANDO AO COMPUTADOR",
            title: "Aguardando aceite".into(),
            detail: app.selected_peer_name().map_or_else(
                || {
                    app.outgoing_address.map_or_else(
                        || "Aguardando resposta do outro dispositivo.".into(),
                        |address| format!("Aguardando resposta de {address}."),
                    )
                },
                |peer| format!("Aguardando resposta de {peer}."),
            ),
        },
        Phase::Disconnected => PlayerCopy {
            status: "BUSCA PAUSADA",
            title: "Pronto para conectar.".into(),
            detail: "Inicie a busca ou crie uma chamada para encontrar o outro computador.".into(),
        },
        Phase::Connected => unreachable!("connected phase returned above"),
    }
}

fn server_room_copy(app: &App) -> PlayerCopy {
    let (status, title, detail) = if app.network_diagnostics.server_ready {
        (
            "SALA ATIVA · AGUARDANDO CLIENTE",
            "Sala disponível",
            "No outro computador, abra o Audiolan e selecione esta sala.",
        )
    } else if app.phase == Phase::Connecting {
        (
            "PREPARANDO SALA",
            "Iniciando serviço",
            "Aguardando o anúncio da sala na rede local.",
        )
    } else {
        (
            "SALA FECHADA",
            "Pronto para criar uma chamada.",
            "Crie uma chamada para que o outro computador encontre esta sala.",
        )
    };
    PlayerCopy {
        status,
        title: title.into(),
        detail: app
            .connection_notice
            .as_ref()
            .map_or_else(|| detail.into(), |reason| format!("{reason} · {detail}")),
    }
}

pub(super) fn player_waveform_levels(app: &App) -> [f32; 2] {
    let level = |dbfs: f32| {
        if !dbfs.is_finite() || dbfs <= -120.0 {
            0.0
        } else {
            10.0_f32.powf(dbfs.clamp(-120.0, 0.0) / 20.0)
        }
    };
    [
        if app.muted {
            0.0
        } else {
            level(app.analysis.input_rms_dbfs)
        },
        level(app.analysis.output_rms_dbfs),
    ]
}

fn history_list(app: &App, palette: SemanticPalette) -> Element<'_, Message> {
    if app.call_history.entries().is_empty() {
        text("Nenhuma chamada nesta sessão.")
            .size(TYPE_LABEL)
            .color(palette.muted)
            .into()
    } else {
        column(
            app.call_history
                .entries()
                .iter()
                .map(|entry| {
                    let status = match entry.outcome {
                        super::call_history::CallOutcome::Answered => "Atendida",
                        super::call_history::CallOutcome::Rejected => "Rejeitada",
                        super::call_history::CallOutcome::Cancelled => "Cancelada",
                        super::call_history::CallOutcome::Failed => "Conexão interrompida",
                    };
                    let minutes = entry.at.elapsed().unwrap_or_default().as_secs() / 60;
                    let when = if minutes == 0 {
                        "agora".to_string()
                    } else {
                        format!("há {minutes} min")
                    };
                    let address = entry.peer.ip().to_string();
                    let title = entry.name.as_deref().unwrap_or(&address);
                    let detail = if entry.name.is_some() {
                        format!("{address} · {when}")
                    } else {
                        when
                    };
                    row![
                        column![
                            text(title.to_owned()).size(TYPE_LABEL),
                            text(detail).size(TYPE_CAPTION).color(palette.muted)
                        ]
                        .spacing(3)
                        .width(Length::Fill),
                        text(status).size(TYPE_CAPTION).color(palette.muted)
                    ]
                    .spacing(10)
                    .into()
                })
                .collect::<Vec<Element<'_, Message>>>(),
        )
        .spacing(12)
        .into()
    }
}

fn call_page(app: &App, palette: SemanticPalette) -> Element<'_, Message> {
    let compact = super::compact_layout(app.main_window_size.width);
    if app.phase == Phase::Connected {
        return active_call_page(app, palette);
    }
    let display = player_copy(app);
    let peers = app.peers.list();
    let show_peers = app.role == Role::Client
        && matches!(app.phase, Phase::Browsing | Phase::Disconnected)
        && app.reconnect_at.is_none();
    let incoming = app.incoming_call.is_some();
    let status_color = if app.phase == Phase::Disconnected {
        palette.muted
    } else {
        palette.accent
    };

    let session_action = if app.phase == Phase::Connecting {
        (
            if matches!(app.role, Role::Client) {
                "Cancelar conexão"
            } else {
                "Fechar sala"
            },
            Some(Message::Cancel),
        )
    } else if app.net.is_none() {
        (
            if matches!(app.role, Role::Client) {
                "Iniciar busca"
            } else {
                "Criar chamada"
            },
            Some(Message::Start),
        )
    } else {
        (
            if matches!(app.role, Role::Client) {
                "Parar busca"
            } else {
                "Fechar sala"
            },
            Some(Message::Cancel),
        )
    };

    let primary_target = if matches!(session_action.1, Some(Message::Cancel)) {
        super::keyboard_controls::Target::Cancel
    } else {
        super::keyboard_controls::Target::Refresh
    };
    let session_control = || -> Element<'_, Message> {
        anchor(
            primary_target,
            button(text(session_action.0).size(TYPE_CAPTION))
                .on_press_maybe(session_action.1.clone())
                .padding([7, 8])
                .style(move |theme, status| {
                    let style = super::ghost_button(palette, theme, status);
                    super::keyboard_controls::focus_button(
                        style,
                        app.keyboard_focus == Some(primary_target),
                        palette,
                    )
                }),
        )
    };

    let mut player = column![
        row![
            super::status_dot(status_color),
            text(display.status)
                .font(HERO)
                .size(TYPE_CAPTION)
                .color(status_color),
        ]
        .align_y(iced::Alignment::Center)
        .spacing(7),
        text(display.title)
            .size(if compact {
                TYPE_IDLE_COMPACT
            } else {
                TYPE_IDLE
            })
            .font(HERO)
            .style(move |_: &Theme| text::Style {
                color: Some(palette.text)
            }),
        text(display.detail)
            .size(TYPE_BODY)
            .style(move |_: &Theme| text::Style {
                color: Some(palette.muted)
            }),
    ]
    .spacing(10)
    .width(Length::Fill);
    if let Some(address) = app.incoming_call {
        player = player.push(super::invitation_alert::controls(
            address,
            row![
                button(super::icon_label(
                    super::Icon::Phone,
                    "Aceitar chamada",
                    super::accent_foreground(palette.accent)
                ))
                .on_press(Message::AcceptCall(address))
                .width(Length::Fill)
                .padding([11, 14])
                .style(move |theme, status| {
                    let style = super::primary_button(palette, theme, status);
                    super::keyboard_controls::focus_button(
                        style,
                        app.keyboard_focus == Some(super::keyboard_controls::Target::Accept),
                        palette,
                    )
                }),
                button(super::icon_label(
                    super::Icon::HangUp,
                    "Recusar",
                    palette.text
                ))
                .on_press(Message::RejectCall(address))
                .width(Length::Fill)
                .padding([11, 14])
                .style(move |theme, status| {
                    let style = super::ghost_button(palette, theme, status);
                    super::keyboard_controls::focus_button(
                        style,
                        app.keyboard_focus == Some(super::keyboard_controls::Target::Decline),
                        palette,
                    )
                })
            ]
            .spacing(8),
        ));
    }
    let screen = container(player)
        .padding(if compact { 19 } else { 25 })
        .width(Length::Fill)
        .style(move |_: &Theme| container::Style {
            background: Some(Background::Gradient(iced::Gradient::Linear(
                iced::gradient::Linear::new(std::f32::consts::FRAC_PI_2)
                    .add_stop(0.0, palette.surface)
                    .add_stop(1.0, palette.background_top),
            ))),
            border: Border {
                color: if incoming {
                    super::fade(palette.accent, 0.6)
                } else {
                    palette.line
                },
                width: 1.0,
                radius: 4.0.into(),
            },
            ..Default::default()
        });

    let peer_rows = peers
        .iter()
        .map(|peer| {
            let address = peer.address;
            let name = peer.name.clone();
            let action =
                super::peer_actions_allowed(app.phase).then_some(Message::ConnectPeer(address));

            container(
                row![
                    super::icon(super::Icon::Computer, palette.muted),
                    column![
                        text(name)
                            .size(TYPE_BODY)
                            .font(HERO)
                            .style(move |_: &Theme| text::Style {
                                color: Some(palette.text)
                            }),
                        text(address.to_string())
                            .size(TYPE_CAPTION)
                            .font(MONO)
                            .style(move |_: &Theme| {
                                text::Style {
                                    color: Some(palette.muted),
                                }
                            })
                    ]
                    .spacing(3)
                    .width(Length::Fill),
                    anchor(
                        Target::Peer(address),
                        button(text("Conectar").font(HERO).size(TYPE_CAPTION))
                            .on_press_maybe(action)
                            .padding([7, 9])
                            .style(move |theme, state| {
                                let style = super::primary_button(palette, theme, state);
                                super::keyboard_controls::focus_button(
                                    style,
                                    app.keyboard_focus
                                        == Some(super::keyboard_controls::Target::Peer(address)),
                                    palette,
                                )
                            })
                    )
                ]
                .align_y(iced::Alignment::Center)
                .spacing(9),
            )
            .width(Length::Fill)
            .padding([9, 10])
            .style(move |_: &Theme| container::Style {
                background: Some(Background::Color(super::fade(palette.background_top, 0.52))),
                border: Border {
                    color: super::fade(palette.line, 0.65),
                    width: 1.0,
                    radius: 4.0.into(),
                },
                ..Default::default()
            })
            .into()
        })
        .collect::<Vec<Element<'_, Message>>>();

    let devices: Element<'_, Message> = if peers.is_empty() {
        let (title, detail) = if app.discovery_timed_out() {
            (
                "Nenhuma sala encontrada ainda",
                "Confira se os computadores estão na mesma rede.",
            )
        } else if app.phase == Phase::Browsing {
            ("Buscando salas…", "Crie uma chamada no outro computador.")
        } else {
            ("Busca pausada", "Inicie a busca para encontrar salas.")
        };
        container(
            column![
                super::icon(super::Icon::Computer, palette.accent),
                text(title)
                    .font(HERO)
                    .size(TYPE_SECTION)
                    .color(palette.text),
                text(detail).size(TYPE_CAPTION).color(palette.muted),
            ]
            .align_x(iced::Alignment::Center)
            .spacing(7),
        )
        .width(Length::Fill)
        .center_x(Length::Fill)
        .padding([30, 12])
        .style(move |_| player_display_style(palette))
        .into()
    } else {
        column(peer_rows).spacing(6).into()
    };

    let utility = |label, message| {
        let target = match message {
            Message::RefreshPeers | Message::Start => super::keyboard_controls::Target::Refresh,
            Message::Cancel => super::keyboard_controls::Target::Cancel,
            Message::ToggleDirectAddress => super::keyboard_controls::Target::DirectAddress,
            Message::ChooseRole(_) => super::keyboard_controls::Target::CreateOrSearch,
            Message::CopyAddress(_) => super::keyboard_controls::Target::CopyAddress,
            _ => super::keyboard_controls::Target::Refresh,
        };
        anchor(
            target,
            button(text(label).size(TYPE_CAPTION))
                .on_press(message)
                .padding([7, 8])
                .style(move |theme, status| {
                    let style = super::ghost_button(palette, theme, status);
                    super::keyboard_controls::focus_button(
                        style,
                        app.keyboard_focus == Some(target),
                        palette,
                    )
                }),
        )
    };
    let create_call = anchor(
        Target::CreateOrSearch,
        button(super::icon_label(
            super::Icon::Phone,
            "Criar chamada",
            super::accent_foreground(palette.accent),
        ))
        .on_press(Message::ChooseRole(Role::Server))
        .padding([12, 15])
        .style(move |theme, status| {
            let style = super::primary_button(palette, theme, status);
            super::keyboard_controls::focus_button(
                style,
                app.keyboard_focus == Some(super::keyboard_controls::Target::CreateOrSearch),
                palette,
            )
        }),
    );
    let tab_button = |tab, label: String| {
        let selected = app.discovery_tab == tab;
        anchor(
            Target::Discovery(tab),
            button(text(label).size(TYPE_CAPTION).color(if selected {
                palette.text
            } else {
                palette.muted
            }))
            .on_press(Message::SelectDiscoveryTab(tab))
            .padding([9, 10])
            .style(move |theme, status| {
                let mut style = super::ghost_button(palette, theme, status);
                if selected {
                    style.background = Some(Background::Color(super::fade(palette.accent, 0.10)));
                    style.border.color = super::fade(palette.accent, 0.42);
                }
                super::keyboard_controls::focus_button(
                    style,
                    app.keyboard_focus == Some(super::keyboard_controls::Target::Discovery(tab)),
                    palette,
                )
            }),
        )
    };
    let refresh = || -> Element<'_, Message> {
        utility(
            if app.phase == Phase::Browsing {
                "Atualizar"
            } else {
                "Iniciar busca"
            },
            if app.phase == Phase::Browsing {
                Message::RefreshPeers
            } else {
                Message::Start
            },
        )
    };
    let discovery_body: Element<'_, Message> = match app.discovery_tab {
        super::DiscoveryTab::Available => devices,
        super::DiscoveryTab::History => history_list(app, palette),
    };
    let mut discovery = column![
        row![
            tab_button(
                super::DiscoveryTab::Available,
                if peers.is_empty() {
                    "Disponíveis".into()
                } else {
                    format!("Disponíveis · {}", peers.len())
                }
            ),
            tab_button(super::DiscoveryTab::History, "Histórico".into()),
            Space::with_width(Length::Fill),
            if app.discovery_tab == super::DiscoveryTab::Available {
                refresh()
            } else {
                Space::with_width(0).into()
            },
        ]
        .spacing(4)
        .align_y(iced::Alignment::Center),
        discovery_body,
    ]
    .spacing(12);
    if let Some(notice) = app.connection_notice.as_ref() {
        discovery = discovery.push(text(notice).size(TYPE_CAPTION).color(palette.muted));
    }
    discovery = discovery.push(
        row![
            utility(
                if app.direct_address.is_some() {
                    "Fechar conexão por IP"
                } else {
                    "Conectar por IP"
                },
                Message::ToggleDirectAddress,
            ),
            if app.phase == Phase::Browsing {
                session_control()
            } else {
                Space::with_width(0).into()
            },
        ]
        .spacing(5),
    );
    if let Some(value) = app.direct_address.as_deref() {
        let submit = super::parse_direct_address(value).map(|_| Message::SubmitDirectAddress);
        discovery = discovery.push(
            column![
                text("Endereço IPv4 da sala")
                    .size(TYPE_CAPTION)
                    .color(palette.muted),
                row![
                    anchor(
                        Target::AddressInput,
                        iced::widget::text_input("Ex. 192.168.1.10", value)
                            .on_input(Message::EditDirectAddress)
                            .id(app.direct_address_id.clone())
                            .on_submit_maybe(submit.clone())
                            .padding(8)
                            .size(TYPE_BODY)
                    ),
                    anchor(
                        Target::SubmitAddress,
                        button(text("Conectar").size(TYPE_CAPTION))
                            .on_press_maybe(submit.clone())
                            .padding([9, 12])
                            .style(move |theme, status| {
                                let style = super::primary_button(palette, theme, status);
                                super::keyboard_controls::focus_button(
                                    style,
                                    app.keyboard_focus
                                        == Some(super::keyboard_controls::Target::SubmitAddress),
                                    palette,
                                )
                            })
                    ),
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center),
            ]
            .push_maybe((!value.trim().is_empty() && submit.is_none()).then(|| {
                text("Informe um IPv4 válido, como 192.168.1.10.")
                    .size(TYPE_CAPTION)
                    .color(palette.danger)
            }))
            .spacing(5),
        );
    }

    let mut left = column![].spacing(13);
    if show_peers && !incoming {
        left = left.push(
            row![
                text("Chamadas")
                    .font(HERO)
                    .size(TYPE_PAGE_TITLE)
                    .color(palette.text)
                    .width(Length::Fill),
                create_call,
            ]
            .align_y(iced::Alignment::Center)
            .spacing(12),
        );
    }
    if incoming {
        left = left.push(screen);
    } else {
        if show_peers {
            left = left.push(
                container(discovery)
                    .padding(if compact { 16 } else { 20 })
                    .width(Length::Fill)
                    .style(move |_| container::Style {
                        background: Some(Background::Color(palette.background_top)),
                        border: Border {
                            color: palette.line,
                            width: 1.0,
                            radius: 4.0.into(),
                        },
                        ..Default::default()
                    }),
            );
        } else {
            left = left.push(screen);
            if app.role == Role::Server {
                left = left.push(utility(
                    "Buscar computadores",
                    Message::ChooseRole(Role::Client),
                ));
                if app.network_diagnostics.server_ready {
                    if let Some(address) = app.network_diagnostics.local_ipv4 {
                        let address = address.to_string();
                        left = left.push(card(
                            row![
                                text(format!("IP da sala · {address}"))
                                    .size(TYPE_BODY)
                                    .width(Length::Fill),
                                utility(
                                    if app.copied_room_ip {
                                        "IP copiado"
                                    } else {
                                        "Copiar IP"
                                    },
                                    Message::CopyAddress(address)
                                ),
                            ]
                            .align_y(iced::Alignment::Center)
                            .into(),
                            palette,
                        ));
                    }
                }
            }
        }
        if !show_peers {
            left = left.push(session_control());
        }
    }
    if show_peers && !incoming {
        left = left.push(super::audio_check::controls(app, palette));
    }
    if !incoming {
        left = left.push(super::network_diagnostics_card(app, palette));
    }
    if app.role == Role::Server && !app.call_history.entries().is_empty() {
        left = left.push(card(
            column![
                text("Histórico da sessão").font(HERO).size(TYPE_SECTION),
                history_list(app, palette),
            ]
            .spacing(12)
            .into(),
            palette,
        ));
    }
    let workspace = left.width(Length::Fill).max_width(760).into();
    content_area(app, workspace)
}

fn active_call_page(app: &App, palette: SemanticPalette) -> Element<'_, Message> {
    let compact = super::compact_layout(app.main_window_size.width);
    let has_audio = app.audio.is_some();
    let status_color = if app.audio_start_pending || has_audio {
        palette.output_signal
    } else {
        palette.danger
    };
    let marker = if app.audio_start_pending {
        "Preparando áudio…"
    } else if has_audio {
        "Chamada ativa"
    } else {
        "Áudio indisponível"
    };
    let title_size = if compact {
        TYPE_CONNECTED_COMPACT
    } else {
        TYPE_CONNECTED
    };
    let mut display = column![
        row![
            super::status_dot(status_color),
            text(marker).font(HERO).size(TYPE_LABEL).color(status_color),
            Space::with_width(Length::Fill),
            text(app.elapsed())
                .font(MONO)
                .size(super::TYPE_TITLE)
                .color(palette.text),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center),
        text(app.connected_peer_name())
            .font(HERO)
            .size(title_size)
            .color(palette.text)
            .width(Length::Fill),
    ]
    .spacing(if compact { 6 } else { 13 });
    if has_audio {
        display = display.push(player_waveform(
            app,
            palette,
            if compact { 48.0 } else { 112.0 },
        ));
    }
    let hangup_target = super::keyboard_controls::Target::HangUp;
    let diagnostics_target = super::keyboard_controls::Target::NetworkDetails;
    let hangup = button(super::icon_label(
        super::Icon::HangUp,
        if compact {
            "Encerrar"
        } else {
            "Encerrar chamada"
        },
        iced::Color::WHITE,
    ))
    .on_press(Message::Disconnect)
    .padding([9, 12])
    .style(move |_, status| {
        super::keyboard_controls::focus_button(
            super::end_call_style(status),
            app.keyboard_focus == Some(hangup_target),
            palette,
        )
    });
    let mut controls = row![].spacing(14).align_y(iced::Alignment::Center);
    if has_audio {
        controls = controls
            .push(super::mute_control(app))
            .push(container(output_gain(app, palette)).width(Length::Fill));
    } else {
        controls = controls.push(Space::with_width(Length::Fill));
    }
    let toolbar = container(
        container(controls.push(hangup))
            .max_width(1120)
            .width(Length::Fill),
    )
    .center_x(Length::Fill)
    .padding([7, if compact { 14 } else { 22 }])
    .style(move |_| container::Style {
        background: Some(Background::Color(palette.background_top)),
        ..Default::default()
    });

    let (summary, color) = super::network_quality_summary(app.network_quality, palette);
    let diagnostics = super::keyboard_controls::anchor(
        diagnostics_target,
        button(
            text(if app.show_network_details {
                "Recolher diagnóstico"
            } else {
                "Diagnóstico"
            })
            .size(TYPE_CAPTION),
        )
        .on_press(Message::ToggleNetworkDetails)
        .padding([7, 10])
        .style(move |theme, status| {
            super::keyboard_controls::focus_button(
                super::mini_button(palette, theme, status),
                app.keyboard_focus == Some(diagnostics_target),
                palette,
            )
        }),
    );
    let mut player = column![container(display)
        .padding(if compact { 13 } else { 22 })
        .width(Length::Fill)
        .style(move |_| player_display_style(palette)),]
    .spacing(if compact { 8 } else { 12 })
    .width(Length::Fill);
    if let Some(error) = &app.audio_start_error {
        player = player.push(
            column![
                text("Confira o microfone e a saída. Para ajustar os dispositivos, encerre esta chamada.")
                    .size(TYPE_LABEL)
                    .color(palette.text),
                super::recover_audio_button(app, true),
            ]
            .spacing(8),
        );
        if app.show_network_details {
            player = player.push(text(error).size(TYPE_CAPTION).color(palette.muted));
        }
    }
    player = player.push(
        row![
            super::status_dot(color),
            text(summary)
                .size(TYPE_CAPTION)
                .color(color)
                .width(Length::Fill),
            diagnostics,
        ]
        .spacing(7)
        .align_y(iced::Alignment::Center),
    );
    let player_display = player;
    let mut body = column![player_display].spacing(12);
    if app.show_network_details {
        let quality = super::network_quality_card(app.network_quality, palette);
        let details = super::network_diagnostics_card(app, palette);
        if compact {
            body = body.push(quality).push(details);
        } else {
            body = body.push(
                row![
                    container(quality).width(Length::FillPortion(2)),
                    container(details).width(Length::FillPortion(3)),
                ]
                .spacing(12),
            );
        }
    }
    column![content_area(app, body.into()), toolbar]
        .height(Length::Fill)
        .into()
}

pub(super) fn player_display_style(palette: SemanticPalette) -> container::Style {
    container::Style {
        background: Some(Background::Gradient(iced::Gradient::Linear(
            iced::gradient::Linear::new(std::f32::consts::FRAC_PI_2)
                .add_stop(0.0, palette.background_top)
                .add_stop(1.0, palette.background),
        ))),
        border: Border {
            color: palette.line,
            width: 1.0,
            radius: 4.0.into(),
        },
        ..Default::default()
    }
}

fn output_gain(app: &App, palette: SemanticPalette) -> Element<'static, Message> {
    let value = app.out_gain;
    let focused = app.keyboard_focus == Some(super::keyboard_controls::Target::OutputVolume);
    column![
        text("Volume de saída").size(TYPE_LABEL).font(HERO),
        row![
            super::icon(super::Icon::Speaker, palette.muted),
            slider(0.0..=1.0, value, Message::OutGain)
                .step(super::GAIN_SLIDER_STEP)
                .height(30)
                .style(move |theme, status| {
                    let style = super::slider_style(palette, theme, status);
                    super::keyboard_controls::focus_slider(style, focused, palette)
                }),
            text(format!("{:.0}%", value * 100.0))
                .size(TYPE_LABEL)
                .font(MONO),
        ]
        .spacing(10)
        .align_y(iced::Alignment::Center),
    ]
    .spacing(6)
    .into()
}

pub(super) fn player_waveform(
    app: &App,
    palette: SemanticPalette,
    height: f32,
) -> Element<'static, Message> {
    column![
        waveform_lane(
            app,
            "Microfone",
            0,
            palette,
            height / 2.0,
            app.reduced_motion
        ),
        waveform_lane(app, "Saída", 1, palette, height / 2.0, app.reduced_motion),
    ]
    .spacing(8)
    .into()
}

pub(super) fn compact_signal_meters(
    app: &App,
    palette: SemanticPalette,
) -> Element<'static, Message> {
    row![
        container(waveform_lane(app, "Mic", 0, palette, 32.0, true)).width(Length::FillPortion(1)),
        container(waveform_lane(app, "Saída", 1, palette, 32.0, true))
            .width(Length::FillPortion(1)),
    ]
    .spacing(14)
    .into()
}

fn meter_segments(level: f32, count: usize) -> usize {
    if level.is_finite() {
        (level.clamp(0.0, 1.0) * count as f32).round() as usize
    } else {
        0
    }
}

struct SignalMeter {
    level: f32,
    color: iced::Color,
    track: iced::Color,
}
impl canvas::Program<Message> for SignalMeter {
    type State = ();
    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let count = ((bounds.width / 7.0).floor() as usize).clamp(1, 48);
        let lit = meter_segments(self.level, count);
        let step = bounds.width / count as f32;
        for i in 0..count {
            frame.fill_rectangle(
                Point::new(i as f32 * step, 0.0),
                iced::Size::new((step - 2.0).max(1.0), bounds.height),
                if i < lit { self.color } else { self.track },
            );
        }
        vec![frame.into_geometry()]
    }
}

struct PlayerWaveform {
    levels: [f32; super::WAVEFORM_SAMPLES],
    color: iced::Color,
    grid: iced::Color,
}

impl canvas::Program<Message> for PlayerWaveform {
    type State = ();

    fn draw(
        &self,
        _: &Self::State,
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let mid = bounds.height / 2.0;
        let grid = Path::new(|path| {
            path.move_to(Point::new(0.0, mid));
            path.line_to(Point::new(bounds.width, mid));
            for x in (12..bounds.width as usize).step_by(18) {
                let x = x as f32;
                path.move_to(Point::new(x, 0.0));
                path.line_to(Point::new(x, bounds.height));
            }
        });
        frame.stroke(
            &grid,
            Stroke::default().with_color(self.grid).with_width(1.0),
        );
        let count = (bounds.width / 6.0).clamp(1.0, super::WAVEFORM_SAMPLES as f32) as usize;
        let step = (bounds.width - 16.0).max(0.0) / count as f32;
        let lane_height = bounds.height;
        let stroke = Stroke::default()
            .with_width((step * 0.38).clamp(1.0, 3.0))
            .with_line_cap(canvas::LineCap::Round);
        let y = bounds.height / 2.0;
        let start = self.levels.len() - count;
        for (index, &level) in self.levels[start..].iter().enumerate() {
            let x = 8.0 + (index as f32 + 0.5) * step;
            let half = level.clamp(0.0, 1.0).sqrt() * (lane_height / 2.0 - 5.0).max(0.0);
            let color = if level > 0.01 {
                self.color
            } else {
                super::fade(self.color, 0.35)
            };
            frame.stroke(
                &Path::line(Point::new(x, y - half - 0.5), Point::new(x, y + half + 0.5)),
                stroke.with_color(color),
            );
        }
        vec![frame.into_geometry()]
    }
}

fn waveform_lane(
    app: &App,
    label: &'static str,
    lane: usize,
    palette: SemanticPalette,
    total_height: f32,
    segments_only: bool,
) -> Element<'static, Message> {
    let has_audio = app.audio.is_some();
    let level = player_waveform_levels(app)[lane];
    let state = if app.audio_start_pending {
        "Preparando áudio…"
    } else if app.audio_start_error.is_some() || !has_audio {
        "Áudio indisponível"
    } else if lane == 0 && app.muted {
        "Mudo"
    } else if lane == 0 {
        "Aberto"
    } else if level < 0.01 {
        "Sem sinal"
    } else {
        "Com sinal"
    };
    let channel_color = if lane == 0 {
        palette.input_signal
    } else {
        palette.output_signal
    };
    let signal_color = if state == "Áudio indisponível" {
        palette.danger
    } else if state == "Preparando áudio…" || state == "Aberto" || state == "Com sinal" {
        channel_color
    } else {
        palette.muted
    };
    let color = if has_audio && app.audio_start_error.is_none() {
        channel_color
    } else {
        palette.muted
    };
    let graph: Element<'static, Message> = if segments_only {
        Canvas::new(SignalMeter {
            level: if has_audio { level.sqrt() } else { 0.0 },
            color: channel_color,
            track: super::fade(channel_color, 0.20),
        })
        .width(Length::Fill)
        .height(8)
        .into()
    } else {
        container(
            Canvas::new(PlayerWaveform {
                levels: app.waveform_levels[lane],
                color,
                grid: super::fade(palette.line, 0.38),
            })
            .width(Length::Fill)
            .height(Length::Fixed((total_height - 14.0).max(16.0))),
        )
        .width(Length::Fill)
        .style(move |_: &Theme| container::Style {
            background: Some(Background::Color(palette.background)),
            border: Border {
                color: palette.line,
                width: 1.0,
                radius: 4.0.into(),
            },
            ..Default::default()
        })
        .into()
    };
    column![
        row![
            super::icon(
                if lane == 0 {
                    super::Icon::Mic
                } else {
                    super::Icon::Speaker
                },
                channel_color
            ),
            text(label)
                .size(TYPE_CAPTION)
                .font(HERO)
                .color(channel_color)
                .width(Length::Fill),
            text(state).size(TYPE_CAPTION).color(signal_color),
        ]
        .align_y(iced::Alignment::Center),
        graph,
    ]
    .spacing(5)
    .into()
}

pub(super) fn player_gain(
    label: &'static str,
    value: f32,
    on_change: fn(f32) -> Message,
    target: Target,
    focus: Option<Target>,
    palette: SemanticPalette,
) -> Element<'static, Message> {
    column![
        row![
            text(label)
                .size(TYPE_CAPTION)
                .style(move |_: &Theme| text::Style {
                    color: Some(palette.muted)
                }),
            container(text("")).width(Length::Fill),
            text(format!("{}%", (value * 100.0).round() as u32))
                .size(TYPE_CAPTION)
                .font(MONO)
                .style(move |_: &Theme| text::Style {
                    color: Some(palette.text)
                })
        ]
        .align_y(iced::Alignment::Center),
        anchor(
            target,
            slider(0.0..=1.0, value, on_change)
                .step(super::GAIN_SLIDER_STEP)
                .height(32.0)
                .style(move |theme, status| super::keyboard_controls::focus_slider(
                    super::slider_style(palette, theme, status),
                    focus == Some(target),
                    palette
                ))
        )
    ]
    .spacing(9)
    .into()
}

fn advanced_page(app: &App, palette: SemanticPalette) -> Element<'_, Message> {
    let heading = column![text("Áudio avançado")
        .size(TYPE_PAGE_TITLE)
        .font(HERO)
        .style(move |_: &Theme| text::Style {
            color: Some(palette.text)
        }),]
    .spacing(5);
    let tabs = row![
        tab_button(
            "Analisador",
            AdvancedTab::Analyzer,
            app.advanced_tab,
            app.keyboard_focus == Some(Target::Advanced(AdvancedTab::Analyzer)),
            palette
        ),
        tab_button(
            "Equalizador",
            AdvancedTab::Equalizer,
            app.advanced_tab,
            app.keyboard_focus == Some(Target::Advanced(AdvancedTab::Equalizer)),
            palette
        ),
        tab_button(
            "Efeitos de voz",
            AdvancedTab::Effects,
            app.advanced_tab,
            app.keyboard_focus == Some(Target::Advanced(AdvancedTab::Effects)),
            palette
        )
    ]
    .spacing(8);
    content_area(
        app,
        column![heading, tabs, advanced_panel(app, palette)]
            .spacing(14)
            .into(),
    )
}

fn settings_page(app: &App, palette: SemanticPalette) -> Element<'_, Message> {
    let appearance = match app.appearance {
        super::AppearanceMode::Dark => "Tema escuro",
        super::AppearanceMode::Light => "Tema claro",
    };
    let role = match app.role {
        Role::Client => "Cliente",
        Role::Server => "Servidor",
    };
    let about = format!("{role} · {appearance} · mDNS · UDP / Opus 48 kHz");
    let system_device = |devices: &[super::AudioDevice]| {
        devices
            .iter()
            .find(|device| device.is_default)
            .map_or_else(|| "Padrão do Windows".to_owned(), ToString::to_string)
    };
    let input_picker: Element<'_, Message> = if cfg!(windows) {
        text(system_device(&app.audio_devices.inputs))
            .size(TYPE_BODY)
            .into()
    } else if app.phase == Phase::Connected {
        text(
            app.selected_input_device
                .as_ref()
                .map_or("Padrão do sistema".to_string(), ToString::to_string),
        )
        .size(TYPE_BODY)
        .into()
    } else if app.audio_devices.inputs.is_empty() {
        text("Nenhum microfone disponível").size(TYPE_BODY).into()
    } else {
        audio_device_picker(
            app.audio_devices.inputs.clone(),
            app.selected_input_device.clone(),
            Message::SelectInputDevice,
            Target::InputDevice,
            app.keyboard_focus,
            palette,
        )
    };
    let output_picker: Element<'_, Message> = if cfg!(windows) {
        text(system_device(&app.audio_devices.outputs))
            .size(TYPE_BODY)
            .into()
    } else if app.phase == Phase::Connected {
        text(
            app.selected_output_device
                .as_ref()
                .map_or("Padrão do sistema".to_string(), ToString::to_string),
        )
        .size(TYPE_BODY)
        .into()
    } else if app.audio_devices.outputs.is_empty() {
        text("Nenhuma saída de áudio disponível")
            .size(TYPE_BODY)
            .into()
    } else {
        audio_device_picker(
            app.audio_devices.outputs.clone(),
            app.selected_output_device.clone(),
            Message::SelectOutputDevice,
            Target::OutputDevice,
            app.keyboard_focus,
            palette,
        )
    };
    let device_fields = column![
        text("Dispositivos de áudio")
            .size(TYPE_HEADING)
            .font(HERO)
            .style(move |_: &Theme| text::Style {
                color: Some(palette.text)
            }),
        text(if cfg!(windows) {
            "Usa os dispositivos padrão do Windows."
        } else if app.phase == Phase::Connected {
            "Encerre a chamada para escolher outros dispositivos."
        } else {
            "A seleção vale para a próxima chamada. Use as setas para trocar o dispositivo em foco."
        })
        .size(TYPE_BODY)
        .style(move |_: &Theme| text::Style {
            color: Some(palette.muted)
        }),
        super::icon_label(super::Icon::Mic, "Microfone", palette.text),
        input_picker,
        super::icon_label(super::Icon::Speaker, "Saída de áudio", palette.text),
        output_picker,
        row![
            text(app.audio_devices_error.as_deref().unwrap_or_default())
                .size(TYPE_CAPTION)
                .color(palette.danger)
                .width(Length::Fill),
            anchor(
                Target::RefreshDevices,
                button(super::icon_label(
                    super::Icon::Refresh,
                    "Atualizar lista",
                    palette.text
                ))
                .on_press_maybe(
                    (cfg!(windows) || app.phase != Phase::Connected)
                        .then_some(Message::RefreshAudioDevices)
                )
                .style(move |theme, state| focus_button(
                    super::ghost_button(palette, theme, state),
                    app.keyboard_focus == Some(Target::RefreshDevices),
                    palette,
                ))
            )
        ]
        .align_y(iced::Alignment::Center)
    ]
    .spacing(10);
    let device_fields = if super::audio_check::available(app) {
        device_fields.push(super::audio_check::controls(app, palette))
    } else {
        device_fields
    };
    let device_controls = card(device_fields.into(), palette);
    let accent_controls = row![
        text("Cor de destaque")
            .font(HERO)
            .size(TYPE_LABEL)
            .width(Length::Fill),
        row![
            super::accent_button(
                "Sistema",
                false,
                app.mint_accent,
                app.keyboard_focus == Some(Target::Accent(false)),
                palette
            ),
            super::accent_button(
                "Menta",
                true,
                app.mint_accent,
                app.keyboard_focus == Some(Target::Accent(true)),
                palette
            ),
        ]
        .spacing(8)
    ]
    .spacing(8)
    .align_y(iced::Alignment::Center);
    let motion_control = row![
        column![
            text("Movimento reduzido").font(HERO).size(TYPE_LABEL),
            text("Mostra apenas o nível atual do áudio.")
                .size(TYPE_CAPTION)
                .color(palette.muted),
        ]
        .spacing(4)
        .width(Length::Fill),
        anchor(
            Target::ReduceMotion,
            button(
                text(if app.reduced_motion {
                    "Ativado"
                } else {
                    "Desativado"
                })
                .size(TYPE_CAPTION)
            )
            .on_press(Message::ToggleReducedMotion)
            .padding([8, 10])
            .style(move |theme, status| {
                let style = super::ghost_button(palette, theme, status);
                super::keyboard_controls::focus_button(
                    style,
                    app.keyboard_focus == Some(super::keyboard_controls::Target::ReduceMotion),
                    palette,
                )
            })
        ),
    ]
    .align_y(iced::Alignment::Center);
    let appearance_controls = card(
        column![
            text("Aparência").font(HERO).size(TYPE_HEADING),
            accent_controls,
            motion_control
        ]
        .spacing(12)
        .into(),
        palette,
    );
    let heading = column![text("Configurações")
        .size(TYPE_PAGE_TITLE)
        .font(HERO)
        .style(move |_: &Theme| text::Style {
            color: Some(palette.text)
        }),]
    .spacing(5);
    content_area(
        app,
        column![
            heading,
            device_controls,
            appearance_controls,
            super::updates::settings(app, palette),
            text(about)
                .font(MONO)
                .size(TYPE_CAPTION)
                .color(palette.muted),
        ]
        .spacing(16)
        .into(),
    )
}

fn audio_device_picker(
    devices: Vec<super::AudioDevice>,
    selected: Option<super::AudioDevice>,
    on_select: fn(super::AudioDevice) -> Message,
    target: Target,
    focus: Option<Target>,
    palette: SemanticPalette,
) -> Element<'static, Message> {
    anchor(
        target,
        pick_list(devices, selected, on_select)
            .width(Length::Fill)
            .padding([9, 11])
            .text_size(TYPE_BODY)
            .style(move |_, status| pick_list::Style {
                text_color: palette.text,
                placeholder_color: palette.muted,
                handle_color: palette.muted,
                background: Background::Color(palette.background),
                border: Border {
                    color: if status == pick_list::Status::Active && focus != Some(target) {
                        palette.line
                    } else {
                        palette.accent
                    },
                    width: if focus == Some(target) { 2.0 } else { 1.0 },
                    radius: 8.0.into(),
                },
            })
            .menu_style(move |_| iced::widget::overlay::menu::Style {
                background: Background::Color(palette.surface),
                border: Border {
                    color: palette.line,
                    width: 1.0,
                    radius: 8.0.into(),
                },
                text_color: palette.text,
                selected_text_color: super::accent_foreground(palette.accent),
                selected_background: Background::Color(palette.accent),
            }),
    )
}

#[cfg(test)]
mod signal_meter_tests {
    use super::*;
    #[test]
    fn meter_segments_are_bounded_and_silent_for_invalid_values() {
        assert_eq!(meter_segments(0.0, 20), 0);
        assert_eq!(meter_segments(0.5, 20), 10);
        assert_eq!(meter_segments(2.0, 20), 20);
        assert_eq!(meter_segments(f32::NAN, 20), 0);
    }
}
