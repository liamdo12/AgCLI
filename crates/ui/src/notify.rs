//! Bell notifications: a macOS notification and one Dock bounce when a hidden tab
//! rings its bell. Clicking the notification opens that tab.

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

pub fn bell(window: WindowKey, tab: TabId, title: &str, detail: &str, cx: &mut App) {
    if !cx
        .try_global::<Settings>()
        .cloned()
        .unwrap_or_default()
        .notifications
        .bell_hidden
    {
        return;
    }
    cx.show_system_notification(SystemNotification {
        tag: tag(window, tab).into(),
        title: format!("Bell in {title}").into(),
        body: detail.to_owned().into(),
        actions: Vec::new(),
    });
    crate::macos::request_user_attention();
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
    fn tags_round_trip() {
        assert_eq!(parse_tag(&tag(3, TabId(42))), Some((3, TabId(42))));
        assert_eq!(parse_tag("bell:3"), None);
        assert_eq!(parse_tag("other:1:2"), None);
    }
}
