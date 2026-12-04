use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};
use std::time::Duration;

use iced::{Size, Task};
use serde::Deserialize;
use tokio::{process::Command, sync::Mutex};

use super::{Message, APP_TITLE, MINI_TITLE};

#[derive(Default)]
pub(super) struct HyprlandMini {
    state: Arc<MiniState>,
}

#[derive(Default)]
struct MiniState {
    revision: AtomicU64,
    retile: Mutex<Option<HyprlandWindow>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HyprlandWindow {
    pid: u32,
    address: String,
    floating: bool,
    mapped: bool,
    title: String,
    initial_title: String,
    stable_id: Option<String>,
}

impl HyprlandMini {
    pub fn resize(&self, compact: bool, size: Size) -> Task<Message> {
        let state = Arc::clone(&self.state);
        let revision = state.revision.fetch_add(1, Ordering::Relaxed) + 1;

        Task::perform(
            async move {
                let mut retile = state.retile.lock().await;
                if state.revision.load(Ordering::Relaxed) == revision {
                    if compact {
                        if let Some(window) = main_window().await {
                            let target = window.target();
                            if !window.floating && set_floating(&target, true).await {
                                *retile = Some(window);
                            }
                            let expression = format!(
                                "hl.dsp.window.alter_zorder({{ mode = 'top', window = '{target}' }})"
                            );
                            dispatch(&expression, &["alterzorder", &format!("top,{target}")]).await;
                        }
                    } else if let (Some(window), Some(current)) =
                        (retile.as_ref(), main_window().await)
                    {
                        let same_window = current.address == window.address
                            && current.stable_id == window.stable_id;
                        if !same_window || set_floating(&window.target(), false).await {
                            *retile = None;
                        }
                    }
                }
            },
            move |()| Message::HyprlandMiniResized { revision, size },
        )
    }

    pub fn is_current(&self, revision: u64) -> bool {
        self.state.revision.load(Ordering::Relaxed) == revision
    }
}

impl HyprlandWindow {
    fn target(&self) -> String {
        format!("address:{}", self.address)
    }
}

async fn main_window() -> Option<HyprlandWindow> {
    let output = hyprctl(&["-j", "clients"]).await?;
    find_main_window(&output, std::process::id())
}

fn find_main_window(clients: &[u8], pid: u32) -> Option<HyprlandWindow> {
    let clients: Vec<serde_json::Value> = serde_json::from_slice(clients).ok()?;
    let mut matches = clients
        .into_iter()
        .filter_map(|client| serde_json::from_value::<HyprlandWindow>(client).ok())
        .filter(|window| {
            window.pid == pid
                && window.mapped
                && (window.initial_title == APP_TITLE
                    || matches!(window.title.as_str(), APP_TITLE | MINI_TITLE))
        });
    let window = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    window
        .address
        .strip_prefix("0x")
        .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_hexdigit()))
        .then_some(window)
}

async fn set_floating(target: &str, floating: bool) -> bool {
    let (action, legacy) = if floating {
        ("on", "setfloating")
    } else {
        ("off", "settiled")
    };
    let expression = format!("hl.dsp.window.float({{ action = '{action}', window = '{target}' }})");
    dispatch(&expression, &[legacy, target]).await
}

async fn dispatch(expression: &str, legacy_args: &[&str]) -> bool {
    if hyprctl(&["dispatch", expression])
        .await
        .is_some_and(|output| output.trim_ascii() == b"ok")
    {
        return true;
    }
    let mut args = vec!["dispatch"];
    args.extend_from_slice(legacy_args);
    hyprctl(&args)
        .await
        .is_some_and(|output| output.trim_ascii() == b"ok")
}

async fn hyprctl(args: &[&str]) -> Option<Vec<u8>> {
    let command = Command::new("hyprctl")
        .kill_on_drop(true)
        .args(args)
        .output();
    let output = tokio::time::timeout(Duration::from_secs(1), command)
        .await
        .ok()?
        .ok()?;
    output.status.success().then_some(output.stdout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_audiolan_window_when_another_application_has_focus() {
        let clients = br#"[
            {"pid": -1, "address": "0x123", "mapped": true, "floating": false,
             "title": "XWayland", "initialTitle": "XWayland"},
            {"pid": 1, "address": "0x111", "mapped": true, "floating": false,
             "title": "audiolan", "initialTitle": "audiolan", "focusHistoryID": 0},
            {"pid": 42, "address": "0x2ac", "mapped": true, "floating": false,
             "title": "audiolan mini", "initialTitle": "audiolan", "focusHistoryID": 1},
            {"pid": 42, "address": "0xa33", "mapped": true, "floating": true,
             "title": "Settings", "initialTitle": "Settings"},
            {"pid": 42, "address": "0xb34", "mapped": false, "floating": false,
             "title": "audiolan", "initialTitle": "audiolan"}
        ]"#;

        let window = find_main_window(clients, 42).unwrap();
        assert_eq!(window.address, "0x2ac");
        assert!(!window.floating);
    }

    #[test]
    fn refuses_to_select_an_ambiguous_window_or_an_invalid_address() {
        let ambiguous = br#"[
            {"pid": 42, "address": "0x111", "mapped": true, "floating": false,
             "title": "audiolan", "initialTitle": "audiolan"},
            {"pid": 42, "address": "0x222", "mapped": true, "floating": true,
             "title": "audiolan mini", "initialTitle": "audiolan"}
        ]"#;
        let invalid_address = br#"[
            {"pid": 42, "address": "0x''", "mapped": true, "floating": false,
             "title": "audiolan", "initialTitle": "audiolan"}
        ]"#;

        assert!(find_main_window(ambiguous, 42).is_none());
        assert!(find_main_window(invalid_address, 42).is_none());
    }
}
