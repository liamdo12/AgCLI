//! Notifications for tabs that are not on screen: a bell, or a long command finishing.
//! Each posts a macOS notification (clicking it opens the tab) and bounces the Dock once,
//! as allowed by Settings › Notifications.

use gpui::{App, SystemNotification, SystemNotificationResponse};
use model::TabId;

use crate::settings::Settings;
use crate::store::WindowKey;
use crate::windows::workspaces;

fn tag(window: WindowKey, tab: TabId) -> String {
    format!("bell:{window}:{}", tab.0)
}

/// Parses a notification tag back into the window and tab it belongs to.
pub fn parse_tag(tag: &str) -> Option<(WindowKey, TabId)> {
    let mut parts = tag.strip_prefix("bell:")?.split(':');
    let window = parts.next()?.parse().ok()?;
    let tab = parts.next()?.parse().ok()?;
    parts.next().is_none().then_some((window, TabId(tab)))
}

/// What happened in the hidden tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Bell,
    /// A command that ran at least the configured time finished.
    LongCommandDone {
        seconds: u64,
        exit_code: Option<i32>,
    },
}

/// Title of the notification for an event in tab `title`.
pub fn headline(event: &Event, title: &str) -> String {
    match event {
        Event::Bell => format!("Bell in {title}"),
        Event::LongCommandDone {
            seconds,
            exit_code: None | Some(0),
        } => {
            format!("Finished in {title} after {}", duration(*seconds))
        }
        Event::LongCommandDone {
            seconds,
            exit_code: Some(code),
        } => {
            format!("Failed in {title} (exit {code}) after {}", duration(*seconds))
        }
    }
}

fn duration(seconds: u64) -> String {
    match seconds {
        0..=59 => format!("{seconds} s"),
        60..=3599 => format!("{} min {} s", seconds / 60, seconds % 60),
        _ => format!("{} h {} min", seconds / 3600, (seconds % 3600) / 60),
    }
}

pub fn notify(window: WindowKey, tab: TabId, event: Event, title: &str, detail: &str, cx: &mut App) {
    let n = cx
        .try_global::<Settings>()
        .map(|s| s.notifications.clone())
        .unwrap_or_default();
    let allowed = match event {
        Event::Bell => n.bell_hidden,
        Event::LongCommandDone { .. } => n.long_command,
    };
    if !allowed {
        return;
    }
    cx.show_system_notification(SystemNotification {
        tag: tag(window, tab).into(),
        title: headline(&event, title).into(),
        body: detail.to_owned().into(),
        actions: Vec::new(),
    });
    if n.bounce_dock {
        crate::macos::request_user_attention();
    }
}

/// Brings the tab's window forward and opens the tab.
pub fn handle_response(response: SystemNotificationResponse, cx: &mut App) {
    let Some((key, tab)) = parse_tag(&response.tag) else {
        return;
    };
    for ws in workspaces(cx) {
        if ws.read(cx).key != key {
            continue;
        }
        let window = cx.windows().into_iter().find(|w| {
            w.downcast::<crate::workspace::Workspace>().is_some_and(|h| {
                h.update(cx, |_, _, cx| cx.entity().entity_id()).ok() == Some(ws.entity_id())
            })
        });
        if let Some(window) = window {
            let _ = window.update(cx, |_, window, cx| {
                window.activate_window();
                ws.update(cx, |ws, cx| ws.activate_tab(tab, window, cx));
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headlines_say_what_happened() {
        assert_eq!(headline(&Event::Bell, "build"), "Bell in build");
        let done = Event::LongCommandDone {
            seconds: 75,
            exit_code: Some(0),
        };
        assert_eq!(headline(&done, "build"), "Finished in build after 1 min 15 s");
        let failed = Event::LongCommandDone {
            seconds: 7300,
            exit_code: Some(2),
        };
        assert_eq!(
            headline(&failed, "build"),
            "Failed in build (exit 2) after 2 h 1 min"
        );
    }

    #[test]
    fn tags_round_trip() {
        assert_eq!(parse_tag(&tag(3, TabId(42))), Some((3, TabId(42))));
        assert_eq!(parse_tag("bell:3"), None);
        assert_eq!(parse_tag("other:1:2"), None);
    }
}
