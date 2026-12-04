//! Keyboard navigation for controls rendered on the current page.
//!
//! This module deliberately does not manufacture application messages: callers
//! must resolve a focused target against the current app state before acting.

use super::SemanticPalette;
use iced::advanced::widget::{operation, Id, Operation};
use iced::keyboard::{key::Named, Key, Modifiers};
use iced::widget::{button, container, slider};
use iced::{Element, Rectangle, Task, Vector};

/// Actions available to keyboard navigation, ordered by the current page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Target {
    Peer(std::net::SocketAddr),
    Navigate(super::AppPage),
    Advanced(super::AdvancedTab),
    Discovery(super::DiscoveryTab),
    AddressInput,
    SubmitAddress,
    DirectAddress,
    CopyAddress,
    Refresh,
    NetworkDetails,
    MicGain,
    EqBand(usize),
    Preset(super::VoicePreset),
    Gate,
    Compressor,
    Presence,
    AudioCheck(AudioCheckAction),
    ReduceMotion,
    InputDevice,
    OutputDevice,
    RefreshDevices,
    Accent(bool),
    CheckUpdate,
    InstallUpdate,
    DismissUpdate,
    ViewUpdate,
    CreateOrSearch,
    Accept,
    Decline,
    Cancel,
    Mute,
    OutputVolume,
    HangUp,
    Mini,
    Expand,
    MiniNext,
    RecoverAudio,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AudioCheckAction {
    Test,
    Stop,
}

/// An input from the keyboard layer. The UI resolves targets to its current
/// messages, so stale focus cannot execute an action that is no longer shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Command {
    MoveFocus { backwards: bool },
    Activate(Target),
    AdjustGain(Target, i8),
    Cancel,
}

/// Move focus through the currently rendered targets, wrapping at either end.
/// `targets` must be rebuilt from current visibility/phase before each move.
pub(super) fn next_target(
    targets: &[Target],
    current: Option<Target>,
    backwards: bool,
) -> Option<Target> {
    if targets.is_empty() {
        return None;
    }
    let index = current.and_then(|target| targets.iter().position(|item| *item == target));
    let next = match (index, backwards) {
        (Some(0), true) | (None, true) => targets.len() - 1,
        (Some(index), true) => index - 1,
        (Some(index), false) => (index + 1) % targets.len(),
        (None, false) => 0,
    };
    Some(targets[next])
}

/// Convert an unmodified keyboard event into a command for the focused target.
/// Call this only for events that iced reports as ignored, so text inputs and
/// native controls retain normal key behavior.
pub(super) fn command(key: Key, modifiers: Modifiers, focused: Option<Target>) -> Option<Command> {
    if modifiers.alt() || modifiers.control() || modifiers.logo() {
        return None;
    }

    match key {
        Key::Named(Named::Tab) => Some(Command::MoveFocus {
            backwards: modifiers.shift(),
        }),
        Key::Named(Named::Escape) => Some(Command::Cancel),
        Key::Named(Named::Enter | Named::Space) => focused.map(Command::Activate),
        Key::Named(Named::ArrowUp | Named::ArrowRight) if focused.is_some_and(adjustable) => {
            Some(Command::AdjustGain(focused.unwrap(), 1))
        }
        Key::Named(Named::ArrowDown | Named::ArrowLeft) if focused.is_some_and(adjustable) => {
            Some(Command::AdjustGain(focused.unwrap(), -1))
        }
        _ => None,
    }
}

fn adjustable(target: Target) -> bool {
    matches!(
        target,
        Target::OutputVolume
            | Target::MicGain
            | Target::EqBand(_)
            | Target::InputDevice
            | Target::OutputDevice
    )
}

fn focus_id(target: Target) -> String {
    format!("keyboard-{target:?}")
}

pub(super) fn anchor<'a>(
    target: Target,
    control: impl Into<Element<'a, super::Message>>,
) -> Element<'a, super::Message> {
    container(control)
        .id(container::Id::new(focus_id(target)))
        .into()
}

pub(super) fn reveal(target: Target) -> Task<super::Message> {
    iced::advanced::widget::operate(Reveal {
        target: Id::new(focus_id(target)),
        scroll: None,
        destination: None,
    })
    .discard()
}

struct Reveal {
    target: Id,
    scroll: Option<(Id, Rectangle, Vector)>,
    destination: Option<(Id, operation::scrollable::AbsoluteOffset)>,
}

impl Operation for Reveal {
    fn scrollable(
        &mut self,
        _: &mut dyn operation::Scrollable,
        id: Option<&Id>,
        bounds: Rectangle,
        _: Rectangle,
        translation: Vector,
    ) {
        self.scroll = id.map(|id| (id.clone(), bounds, translation));
    }

    fn container(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        children: &mut dyn FnMut(&mut dyn Operation),
    ) {
        if self.destination.is_some() {
            return;
        }
        if id == Some(&self.target) {
            if let Some((scroll, viewport, translation)) = &self.scroll {
                self.destination = scroll_y(bounds, *viewport, translation.y).map(|y| {
                    (
                        scroll.clone(),
                        operation::scrollable::AbsoluteOffset {
                            x: translation.x,
                            y,
                        },
                    )
                });
            }
        } else {
            children(self);
            if self
                .scroll
                .as_ref()
                .is_some_and(|(scroll, _, _)| id == Some(scroll))
            {
                self.scroll = None;
            }
        }
    }

    fn finish(&self) -> operation::Outcome<()> {
        match &self.destination {
            Some((id, offset)) => operation::Outcome::Chain(Box::new(
                operation::scrollable::scroll_to(id.clone(), *offset),
            )),
            None => operation::Outcome::None,
        }
    }
}

fn scroll_y(control: Rectangle, viewport: Rectangle, current: f32) -> Option<f32> {
    let top = control.y - viewport.y;
    let bottom = top + control.height;
    if top - current < 6.0 {
        Some((top - 6.0).max(0.0))
    } else if bottom - current > viewport.height - 6.0 {
        Some((bottom - viewport.height + 6.0).max(0.0))
    } else {
        None
    }
}

/// Add a high contrast outline for the currently keyboard-focused button.
pub(super) fn focus_button(
    mut style: button::Style,
    focused: bool,
    palette: SemanticPalette,
) -> button::Style {
    if focused {
        style.border.color = palette.text;
        style.border.width = style.border.width.max(2.0);
    }
    style
}

/// Add a visible outline to the slider handle while it owns keyboard focus.
pub(super) fn focus_slider(
    mut style: slider::Style,
    focused: bool,
    palette: SemanticPalette,
) -> slider::Style {
    if focused {
        style.handle.border_color = palette.accent;
        style.handle.border_width = style.handle.border_width.max(2.0);
        style.rail.border.color = palette.accent;
        style.rail.border.width = style.rail.border.width.max(1.5);
    }
    style
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_outline_has_contrast_next_to_a_translucent_selection() {
        let mut palette = SemanticPalette::for_mode(super::super::AppearanceMode::Dark);
        palette.accent = super::super::rgb8(0x35, 0x84, 0xe4);
        let selected = button::Style {
            background: Some(iced::Background::Color(super::super::fade(
                palette.accent,
                0.10,
            ))),
            ..button::Style::default()
        };
        let focused = focus_button(selected, true, palette);
        assert!(super::super::contrast_ratio(focused.border.color, palette.background) >= 3.0);
    }

    #[test]
    fn focus_moves_forward_and_backward_over_current_targets() {
        let targets = [Target::Refresh, Target::CreateOrSearch, Target::Mute];
        assert_eq!(next_target(&targets, None, false), Some(Target::Refresh));
        assert_eq!(
            next_target(&targets, Some(Target::Refresh), false),
            Some(Target::CreateOrSearch)
        );
        assert_eq!(
            next_target(&targets, Some(Target::Refresh), true),
            Some(Target::Mute)
        );
        assert_eq!(next_target(&[], None, false), None);
    }

    #[test]
    fn enter_only_activates_the_current_focus_target() {
        assert_eq!(
            command(
                Key::Named(Named::Enter),
                Modifiers::empty(),
                Some(Target::Accept)
            ),
            Some(Command::Activate(Target::Accept))
        );
        assert_eq!(
            command(Key::Named(Named::Enter), Modifiers::empty(), None),
            None
        );
    }

    #[test]
    fn volume_arrows_only_work_when_volume_is_focused() {
        assert_eq!(
            command(
                Key::Named(Named::ArrowUp),
                Modifiers::empty(),
                Some(Target::OutputVolume)
            ),
            Some(Command::AdjustGain(Target::OutputVolume, 1))
        );
        assert_eq!(
            command(
                Key::Named(Named::ArrowUp),
                Modifiers::empty(),
                Some(Target::Mute)
            ),
            None
        );
    }

    #[test]
    fn microphone_gain_arrows_are_scoped_to_the_gain_target() {
        assert_eq!(
            command(
                Key::Named(Named::ArrowDown),
                Modifiers::empty(),
                Some(Target::MicGain)
            ),
            Some(Command::AdjustGain(Target::MicGain, -1))
        );
    }

    #[test]
    fn text_and_modified_shortcuts_are_not_intercepted() {
        assert_eq!(
            command(
                Key::Character("m".into()),
                Modifiers::empty(),
                Some(Target::Mute)
            ),
            None
        );
        assert_eq!(
            command(
                Key::Named(Named::Enter),
                Modifiers::CTRL,
                Some(Target::Accept)
            ),
            None
        );
    }
}
