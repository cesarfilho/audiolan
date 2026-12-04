use std::net::SocketAddr;

use iced::advanced::{layout, renderer, widget::Tree, Clipboard, Layout, Shell, Widget};
use iced::{event, mouse, Element, Event, Length, Rectangle, Renderer, Size, Theme};
use iced::{window, Task};

use super::Message;

pub(super) fn controls<'a>(
    caller: SocketAddr,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    Element::new(InvitationControls {
        caller,
        content: content.into(),
    })
}

struct InvitationControls<'a> {
    caller: SocketAddr,
    content: Element<'a, Message>,
}

impl Widget<Message, Theme, Renderer> for InvitationControls<'_> {
    fn tag(&self) -> iced::advanced::widget::tree::Tag {
        iced::advanced::widget::tree::Tag::of::<InvitationControls<'static>>()
    }

    fn state(&self) -> iced::advanced::widget::tree::State {
        iced::advanced::widget::tree::State::new(self.caller)
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(self.content.as_widget())]
    }

    fn diff(&self, tree: &mut Tree) {
        let caller = tree.state.downcast_mut::<SocketAddr>();
        if *caller == self.caller {
            tree.children[0].diff(self.content.as_widget());
        } else {
            // A pointer press made for the old caller must never activate a new invitation.
            *caller = self.caller;
            tree.children[0] = Tree::new(self.content.as_widget());
        }
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(
        &self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn on_event(
        &mut self,
        tree: &mut Tree,
        event: Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) -> event::Status {
        self.content.as_widget_mut().on_event(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        )
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Attention {
    Show(SocketAddr),
    Clear,
}

#[derive(Default)]
struct InvitationAttention {
    invite: Option<SocketAddr>,
    active: bool,
}

impl InvitationAttention {
    fn update(&mut self, invite: Option<SocketAddr>, focused: bool) -> Option<Attention> {
        let changed = self.invite != invite;
        self.invite = invite;

        if let Some(peer) = invite.filter(|_| changed && !focused) {
            self.active = true;
            Some(Attention::Show(peer))
        } else if (changed || focused) && std::mem::take(&mut self.active) {
            Some(Attention::Clear)
        } else {
            None
        }
    }
}

#[derive(Default)]
pub(super) struct InvitationAlert {
    focused: bool,
    closing: bool,
    attention: InvitationAttention,
    #[cfg(target_os = "linux")]
    notification: linux::DesktopNotification,
}

impl InvitationAlert {
    pub fn focus(&mut self, focused: bool) {
        self.focused = focused;
    }

    pub fn update(&mut self, id: window::Id, invite: Option<SocketAddr>) -> Task<Message> {
        if self.closing {
            return Task::none();
        }
        let Some(change) = self.attention.update(invite, self.focused) else {
            return Task::none();
        };
        let attention = match change {
            Attention::Show(_) => Some(window::UserAttention::Informational),
            Attention::Clear => None,
        };
        let task = window::request_user_attention(id, attention);
        #[cfg(target_os = "linux")]
        {
            let peer = match change {
                Attention::Show(peer) => Some(peer.ip()),
                Attention::Clear => None,
            };
            Task::batch([task, self.notification.set_peer(peer)])
        }
        #[cfg(not(target_os = "linux"))]
        task
    }

    pub fn close(&mut self, task: Task<Message>) -> Task<Message> {
        self.closing = true;
        #[cfg(target_os = "linux")]
        return self.notification.set_peer(None).chain(task);
        #[cfg(not(target_os = "linux"))]
        task
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::collections::HashMap;
    use std::net::IpAddr;
    use std::sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    };
    use std::time::Duration;

    use iced::Task;
    use tokio::sync::Mutex;
    use zbus::{fdo::DBusProxy, names::OwnedUniqueName, zvariant::Value, Connection, Proxy};

    use super::Message;

    const SERVICE: &str = "org.freedesktop.Notifications";
    const PATH: &str = "/org/freedesktop/Notifications";
    const TIMEOUT: Duration = Duration::from_millis(750);

    #[derive(Default)]
    pub(super) struct DesktopNotification {
        state: Arc<DesktopState>,
    }

    #[derive(Default)]
    struct DesktopState {
        revision: AtomicU64,
        notification: Mutex<Notification>,
    }

    #[derive(Default)]
    struct Notification {
        connection: Option<Connection>,
        shown: Option<(OwnedUniqueName, u32)>,
    }

    impl DesktopNotification {
        pub fn set_peer(&self, peer: Option<IpAddr>) -> Task<Message> {
            let state = Arc::clone(&self.state);
            let revision = state.revision.fetch_add(1, Ordering::Relaxed) + 1;

            Task::future(async move {
                let mut notification = state.notification.lock().await;
                if state.revision.load(Ordering::Relaxed) == revision {
                    let _ = tokio::time::timeout(TIMEOUT, notification.update(peer)).await;
                }
            })
            .discard()
        }
    }

    impl Notification {
        async fn update(&mut self, peer: Option<IpAddr>) -> zbus::Result<()> {
            if let Some(peer) = peer {
                if self.connection.is_none() {
                    self.connection = Some(Connection::session().await?);
                }
                let connection = self.connection.as_ref().unwrap();
                let dbus = DBusProxy::new(connection).await?;
                let owner = dbus.get_name_owner(SERVICE.try_into()?).await?;
                let proxy = Proxy::new(connection, owner.as_ref(), PATH, SERVICE).await?;
                let previous_id = self
                    .shown
                    .as_ref()
                    .filter(|(previous_owner, _)| *previous_owner == owner)
                    .map_or(0, |(_, id)| *id);
                let hints = HashMap::from([("transient", Value::from(true))]);
                let id: u32 = proxy
                    .call(
                        "Notify",
                        &(
                            "Audiolan",
                            previous_id,
                            "call-start",
                            "Chamada recebida",
                            format!("Chamador: {peer}"),
                            Vec::<&str>::new(),
                            hints,
                            6_000_i32,
                        ),
                    )
                    .await?;
                self.shown = Some((owner, id));
            } else if let Some((owner, id)) = self.shown.take() {
                if let Some(connection) = &self.connection {
                    let proxy = Proxy::new(connection, owner.as_ref(), PATH, SERVICE).await?;
                    proxy.call::<_, _, ()>("CloseNotification", &(id,)).await?;
                }
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_background_invite_is_replaced_when_the_caller_changes_and_cleared_when_resolved() {
        let first = "192.168.1.10:49152".parse().unwrap();
        let second = "192.168.1.11:49153".parse().unwrap();
        let mut alert = InvitationAttention::default();

        assert_eq!(
            alert.update(Some(first), false),
            Some(Attention::Show(first))
        );
        assert_eq!(alert.update(Some(first), false), None);
        assert_eq!(
            alert.update(Some(second), false),
            Some(Attention::Show(second))
        );
        assert_eq!(alert.update(None, false), Some(Attention::Clear));
    }

    #[test]
    fn focusing_the_invite_dismisses_the_alert_and_blurring_does_not_replay_it() {
        let peer = "192.168.1.10:49152".parse().unwrap();
        let mut alert = InvitationAttention::default();

        assert_eq!(alert.update(Some(peer), false), Some(Attention::Show(peer)));
        assert_eq!(alert.update(Some(peer), true), Some(Attention::Clear));
        assert_eq!(alert.update(Some(peer), false), None);
    }

    #[test]
    fn a_foreground_invite_does_not_send_a_desktop_alert() {
        let peer = "192.168.1.10:49152".parse().unwrap();
        let mut alert = InvitationAttention::default();

        assert_eq!(alert.update(Some(peer), true), None);
        assert_eq!(alert.update(Some(peer), false), None);
        assert_eq!(alert.update(None, false), None);
    }
}
