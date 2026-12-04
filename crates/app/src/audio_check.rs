use audiolan_audio::preview::{PreviewHandle, PreviewSnapshot};
use iced::widget::{button, column, container, progress_bar, row, text};
use iced::{Background, Border, Element, Length, Task, Theme};

use super::keyboard_controls::{self, AudioCheckAction, Target};
use super::{
    ghost_button, mini_button, App, AppPage, Message, Phase, Role, SemanticPalette, TYPE_CAPTION,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Event {
    Start,
    Stop,
    Tick,
}

#[derive(Default)]
pub(super) struct AudioCheck {
    handle: Option<PreviewHandle>,
    starting: bool,
    stopping: bool,
    input_error: Option<String>,
    output_error: Option<String>,
    input_level_dbfs: Option<f32>,
}

impl AudioCheck {
    pub(super) fn stop(&mut self) {
        if let Some(handle) = &self.handle {
            self.stopping = true;
            handle.stop();
        }
    }

    pub(super) fn is_stopping(&self) -> bool {
        self.stopping
    }

    fn apply_snapshot(&mut self, snapshot: PreviewSnapshot) {
        self.starting = snapshot.starting;
        self.input_error = snapshot.input_error;
        self.output_error = snapshot.output_error;
        self.input_level_dbfs = snapshot.input_level_dbfs;
        if snapshot.stopped {
            self.handle = None;
            self.stopping = false;
        }
    }
}

pub(super) fn update(app: &mut App, event: Event) -> Task<Message> {
    match event {
        Event::Start
            if available(app)
                && !app.audio_check.starting
                && app.audio_check.handle.is_none()
                && !app.audio_check.stopping =>
        {
            let check = &mut app.audio_check;
            check.starting = true;
            check.input_error = None;
            check.output_error = None;
            check.input_level_dbfs = None;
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
            match PreviewHandle::start(input, output) {
                Ok(handle) => {
                    check.handle = Some(handle);
                }
                Err(error) => {
                    check.starting = false;
                    check.stopping = false;
                    check.input_error = Some(error);
                    check.output_error = None;
                }
            }
        }
        Event::Stop => app.audio_check.stop(),
        Event::Tick => {
            let check = &mut app.audio_check;
            if let Some(handle) = check.handle.clone() {
                check.apply_snapshot(handle.snapshot());
            }
        }
        Event::Start => {}
    }
    Task::none()
}

pub(super) fn keyboard_action(app: &App) -> Option<(AudioCheckAction, Event)> {
    if !available(app) || app.audio_check.stopping {
        return None;
    }
    if app.audio_check.starting || app.audio_check.handle.is_some() {
        Some((AudioCheckAction::Stop, Event::Stop))
    } else {
        Some((AudioCheckAction::Test, Event::Start))
    }
}

pub(super) fn available(app: &App) -> bool {
    let idle = match app.role {
        Role::Client => matches!(app.phase, Phase::Browsing | Phase::Disconnected),
        Role::Server => {
            app.page == AppPage::Settings
                && (app.phase == Phase::Disconnected
                    || (app.phase == Phase::Connecting && app.network_diagnostics.server_ready))
        }
    };
    idle && matches!(app.page, AppPage::Call | AppPage::Settings)
        && !app.mini_mode
        && !app.updates.installing
        && app.incoming_call.is_none()
        && app.accepting_call.is_none()
        && app.reconnect_at.is_none()
        && !app
            .audio_worker
            .as_ref()
            .is_some_and(|worker| worker.is_busy())
}

pub(super) fn controls(app: &App, palette: SemanticPalette) -> Element<'_, Message> {
    let check = &app.audio_check;
    let active = check.starting || check.handle.is_some();
    let mut content = column![row![
        text("Teste local · sem envio nem gravação")
            .size(TYPE_CAPTION)
            .color(palette.muted)
            .width(Length::Fill),
        action_button(app, palette),
    ]
    .spacing(8)
    .align_y(iced::Alignment::Center),];

    if active {
        let level = check.input_level_dbfs.map_or_else(
            || "Aguardando microfone".to_string(),
            |db| format!("Entrada · {db:.0} dBFS"),
        );
        content = content.push(text(level).size(TYPE_CAPTION));
        if let Some(db) = check.input_level_dbfs {
            content = content.push(
                progress_bar(0.0..=1.0, (db + 60.0).clamp(0.0, 60.0) / 60.0)
                    .height(8)
                    .style(move |_| progress_bar::Style {
                        background: Background::Color(palette.line),
                        bar: Background::Color(palette.accent),
                        border: Border {
                            radius: 4.0.into(),
                            ..Border::default()
                        },
                    }),
            );
        }
        if check.starting {
            content = content.push(text("Abrindo dispositivos de áudio…").size(TYPE_CAPTION));
        }
        if check.stopping {
            content = content.push(text("Encerrando streams de áudio…").size(TYPE_CAPTION));
        }
    }
    if let Some(error) = &check.input_error {
        content = content.push(
            text(format!("Microfone: {error}"))
                .size(TYPE_CAPTION)
                .style(move |_: &Theme| iced::widget::text::Style {
                    color: Some(palette.danger),
                }),
        );
    }
    if let Some(error) = &check.output_error {
        content = content.push(text(format!("Saída: {error}")).size(TYPE_CAPTION).style(
            move |_: &Theme| iced::widget::text::Style {
                color: Some(palette.danger),
            },
        ));
    }
    container(content.spacing(8)).width(Length::Fill).into()
}

fn action_button(app: &App, palette: SemanticPalette) -> Element<'static, Message> {
    let check = &app.audio_check;
    let active = check.starting || check.handle.is_some();
    let (label, event, focus_target) = if active {
        ("Parar", Event::Stop, AudioCheckAction::Stop)
    } else {
        ("Testar áudio", Event::Start, AudioCheckAction::Test)
    };
    let focused = !check.stopping
        && app.keyboard_focus == Some(Target::AudioCheck(focus_target))
        && keyboard_action(app).is_some_and(|(action, _)| action == focus_target);
    let style_palette = palette;
    keyboard_controls::anchor(
        Target::AudioCheck(focus_target),
        button(text(label).size(TYPE_CAPTION))
            .on_press_maybe(
                (available(app) && !check.stopping).then_some(Message::AudioCheck(event)),
            )
            .padding([8, 12])
            .style(move |theme, status| {
                let style = if active {
                    ghost_button(style_palette, theme, status)
                } else {
                    mini_button(style_palette, theme, status)
                };
                keyboard_controls::focus_button(style, focused, style_palette)
            }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Role as AppRole;

    #[test]
    fn opening_the_app_and_polling_do_not_open_audio_devices() {
        let mut app = App::new(AppRole::Client);

        update(&mut app, Event::Tick);

        assert!(app.audio_check.handle.is_none());
        assert!(!app.audio_check.starting);
        assert!(!app.audio_check.is_stopping());
    }

    #[test]
    fn focused_test_action_resolves_without_requiring_existing_focus() {
        let app = App::new(AppRole::Client);

        assert_eq!(
            keyboard_action(&app),
            Some((AudioCheckAction::Test, Event::Start))
        );
    }

    #[test]
    fn server_settings_allow_preview_only_until_an_invitation_arrives() {
        let mut app = App::new(AppRole::Server);
        app.set_phase(Phase::Connecting);
        app.page = AppPage::Settings;
        assert!(!available(&app));

        app.network_diagnostics.server_ready = true;
        assert!(available(&app));

        let peer = "127.0.0.1:47823".parse().unwrap();
        app.incoming_call = Some(peer);
        assert!(!available(&app));

        app.incoming_call = None;
        app.accepting_call = Some(peer);
        assert!(!available(&app));

        app.set_phase(Phase::Connected);
        assert!(!available(&app));

        app.set_phase(Phase::Disconnected);
        assert!(available(&app));
    }

    #[test]
    fn browsing_client_can_start_preview_from_settings() {
        let mut app = App::new(AppRole::Client);
        app.set_phase(Phase::Browsing);
        app.page = AppPage::Settings;

        assert_eq!(
            keyboard_action(&app),
            Some((AudioCheckAction::Test, Event::Start))
        );
    }
}
