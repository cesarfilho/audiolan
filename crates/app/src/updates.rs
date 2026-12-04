use std::time::Duration;

use audiolan_update::{discover, install_and_restart, Installation, Offer};
use iced::widget::{button, column, container, row, text, Space};
use iced::{Alignment, Element, Length, Task};

use super::keyboard_controls::{anchor, focus_button, Target};
use super::{card, ghost_button, primary_button, App, Message, Phase, Role, SemanticPalette};
use super::{HERO, TYPE_BODY, TYPE_CAPTION, TYPE_HEADING};

pub(super) const CHECK_INTERVAL: Duration = Duration::from_secs(30 * 60);

#[derive(Default)]
pub(super) struct Updates {
    offer: Option<Offer>,
    dismissed: Option<String>,
    installation: Option<Result<Installation, String>>,
    checking: bool,
    pub(super) installing: bool,
    resume_network: bool,
    status: Option<String>,
}

#[derive(Debug, Clone)]
pub(super) enum Action {
    Check,
    CheckNow,
    Checked {
        offer: Result<Option<Offer>, String>,
        installation: Option<Result<Installation, String>>,
    },
    Install,
    Installed(Result<(), String>),
    Later,
    View,
}

impl Updates {
    fn prompt(&self) -> Option<&Offer> {
        self.offer
            .as_ref()
            .filter(|offer| self.dismissed.as_deref() != Some(offer.version().to_string().as_str()))
    }

    pub(super) fn show_mini_action(&self) -> bool {
        !self.installing && self.prompt().is_some()
    }
}

pub(super) fn banner_targets(app: &App, targets: &mut Vec<Target>) {
    if app.updates.show_mini_action() {
        if can_install(app) {
            targets.push(Target::InstallUpdate);
        }
        targets.push(Target::DismissUpdate);
    }
}

pub(super) fn settings_targets(app: &App, targets: &mut Vec<Target>) {
    if !app.updates.installing && !app.updates.checking {
        targets.push(Target::CheckUpdate);
    }
    if app.updates.offer.is_some() && can_install(app) && !app.updates.show_mini_action() {
        targets.push(Target::InstallUpdate);
    }
}

fn may_install(app: &App) -> bool {
    app.phase != Phase::Connected
        && (app.phase != Phase::Connecting || app.role == Role::Server)
        && app.incoming_call.is_none()
        && app.accepting_call.is_none()
}

fn can_install(app: &App) -> bool {
    !app.updates.installing && may_install(app) && matches!(app.updates.installation, Some(Ok(_)))
}

fn update_detail(app: &App) -> Option<&str> {
    app.updates.status.as_deref().or_else(|| {
        app.updates.offer.as_ref()?;
        if !may_install(app) {
            Some("Conclua a chamada para instalar.")
        } else if let Some(Err(error)) = &app.updates.installation {
            Some(error.as_str())
        } else {
            None
        }
    })
}

pub(super) fn handle(app: &mut App, action: Action) -> Task<Message> {
    match action {
        Action::Check | Action::CheckNow if !app.updates.checking && !app.updates.installing => {
            let need_installation = app.updates.installation.is_none();
            app.updates.checking = true;
            return Task::perform(
                async move {
                    match tokio::task::spawn_blocking(move || {
                        let offer = discover(env!("CARGO_PKG_VERSION")).map_err(|e| e.to_string());
                        let installation = need_installation.then(|| {
                            Installation::current().map_err(|error| {
                                format!("Não foi possível preparar a instalação. {error}")
                            })
                        });
                        Action::Checked {
                            offer,
                            installation,
                        }
                    })
                    .await
                    {
                        Ok(action) => action,
                        Err(error) => Action::Checked {
                            offer: Err(error.to_string()),
                            installation: None,
                        },
                    }
                },
                Message::Update,
            );
        }
        Action::Checked {
            offer,
            installation,
        } => {
            app.updates.checking = false;
            if app.updates.installing {
                return Task::none();
            }
            if installation.is_some() {
                app.updates.installation = installation;
            }
            match offer {
                Ok(offer) => {
                    app.updates.status = offer
                        .is_none()
                        .then(|| "Nenhuma atualização compatível encontrada no GitHub.".into());
                    app.updates.offer = offer;
                }
                Err(error) => {
                    app.updates.status = Some(error);
                    app.updates.offer = None;
                }
            }
        }
        Action::Install if can_install(app) => {
            if let (Some(offer), Some(Ok(installation))) =
                (app.updates.offer.clone(), app.updates.installation.clone())
            {
                app.updates.resume_network = app.net.is_some();
                let _ = super::update(app, Message::Cancel);
                app.updates.installing = true;
                app.updates.status = None;
                return Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            install_and_restart(&installation, &offer)
                        })
                        .await
                        .map_err(|error| error.to_string())?
                        .map_err(|error| error.to_string())
                    },
                    |result| Message::Update(Action::Installed(result)),
                );
            }
        }
        Action::Installed(Ok(())) => return iced::exit(),
        Action::Installed(Err(error)) => {
            app.updates.installing = false;
            app.updates.status = Some(format!("Falha ao atualizar. {error}"));
            if std::mem::take(&mut app.updates.resume_network) {
                super::start_network(app);
            }
        }
        Action::Later => {
            app.updates.dismissed = app
                .updates
                .offer
                .as_ref()
                .map(|offer| offer.version().to_string());
        }
        Action::View => {
            app.page = super::AppPage::Settings;
            return super::update(app, Message::RestoreMain);
        }
        _ => {}
    }
    Task::none()
}

fn install_button(
    app: &App,
    palette: SemanticPalette,
    in_settings: bool,
) -> Element<'static, Message> {
    let focused = app.keyboard_focus == Some(Target::InstallUpdate);
    let control = button(text("Atualizar e reabrir").size(TYPE_CAPTION).font(HERO))
        .on_press_maybe(can_install(app).then_some(Message::Update(Action::Install)))
        .padding([8, 10])
        .style(move |theme, status| {
            focus_button(primary_button(palette, theme, status), focused, palette)
        });
    if in_settings {
        anchor(Target::InstallUpdate, control)
    } else {
        control.into()
    }
}

pub(super) fn banner(app: &App, palette: SemanticPalette) -> Element<'_, Message> {
    let updates = &app.updates;
    if updates.installing {
        return container(text("Baixando e instalando a atualização…").size(TYPE_BODY))
            .padding([8, 18])
            .width(Length::Fill)
            .into();
    }
    let Some(offer) = updates.prompt() else {
        return Space::with_height(0).into();
    };
    let detail = update_detail(app);
    let mut summary = column![
        text(format!("Audiolan {} disponível no GitHub", offer.version()))
            .size(TYPE_CAPTION)
            .font(HERO),
    ]
    .width(Length::Fill)
    .spacing(3);
    if let Some(detail) = detail {
        summary = summary.push(text(detail).size(TYPE_CAPTION).color(palette.muted));
    }
    container(
        row![
            summary,
            install_button(app, palette, false),
            button(text("Depois").size(TYPE_CAPTION))
                .on_press(Message::Update(Action::Later))
                .style(move |theme, status| focus_button(
                    ghost_button(palette, theme, status),
                    app.keyboard_focus == Some(Target::DismissUpdate),
                    palette,
                )),
        ]
        .align_y(Alignment::Center)
        .spacing(8),
    )
    .padding([8, 18])
    .width(Length::Fill)
    .style(move |_| container::Style {
        background: Some(iced::Background::Color(palette.surface)),
        ..Default::default()
    })
    .into()
}

pub(super) fn mini_notice(app: &App, palette: SemanticPalette) -> Element<'static, Message> {
    if app.updates.installing {
        return text("Atualizando…").size(TYPE_CAPTION).into();
    }
    if app.updates.prompt().is_some() {
        let focused = app.keyboard_focus == Some(Target::ViewUpdate);
        return button(text("Atualização").size(TYPE_CAPTION).color(palette.accent))
            .on_press(Message::Update(Action::View))
            .style(move |theme, status| {
                focus_button(ghost_button(palette, theme, status), focused, palette)
            })
            .into();
    }
    Space::with_width(0).into()
}

pub(super) fn settings(app: &App, palette: SemanticPalette) -> Element<'_, Message> {
    let updates = &app.updates;
    let mut content = column![
        text("Atualizações pelo GitHub")
            .font(HERO)
            .size(TYPE_HEADING),
        text(concat!("Versão instalada ", env!("CARGO_PKG_VERSION")))
            .size(TYPE_CAPTION)
            .color(palette.muted),
    ]
    .spacing(8);
    if let Some(offer) = &updates.offer {
        content =
            content.push(text(format!("Versão {} disponível", offer.version())).size(TYPE_BODY));
    }
    if updates.installing {
        content = content.push(text("Baixando e instalando…").size(TYPE_CAPTION));
    } else if updates.checking {
        content = content.push(text("Consultando as Releases do GitHub…").size(TYPE_CAPTION));
    } else if let Some(status) = update_detail(app) {
        content = content.push(text(status).size(TYPE_CAPTION).color(palette.muted));
    }
    let focused = app.keyboard_focus == Some(Target::CheckUpdate);
    let mut actions = row![anchor(
        Target::CheckUpdate,
        button(text("Verificar agora").size(TYPE_CAPTION))
            .on_press_maybe(
                (!updates.checking && !updates.installing)
                    .then_some(Message::Update(Action::CheckNow))
            )
            .style(move |theme, status| focus_button(
                ghost_button(palette, theme, status),
                focused,
                palette
            )),
    )]
    .spacing(8);
    if updates.offer.is_some() && !updates.installing && !updates.show_mini_action() {
        actions = actions.push(install_button(app, palette, true));
    }
    card(content.push(actions).into(), palette)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cannot_install_during_the_incoming_call_handshake() {
        let mut app = App::new(Role::Server);
        app.phase = Phase::Connecting;
        assert!(may_install(&app));

        app.accepting_call = Some("192.0.2.10:47823".parse().unwrap());
        assert!(!may_install(&app));
    }
}
