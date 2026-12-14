//! "Check for updates automatically": at most once a day, asks GitHub for the latest
//! release of AgCLI and, if it is newer, shows a notice in the status bar that opens the
//! release page. Nothing is downloaded or installed. The request goes only to
//! api.github.com, uses macOS's `curl`, and sends no information about the user.

use std::path::Path;
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui::{App, Global};

use crate::settings::Settings;

pub const RELEASES_API: &str = "https://api.github.com/repos/liamdo12/AgCLI/releases/latest";
const CHECK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);
const STAMP_FILE: &str = "update-check.json";

/// A newer release, shown in the status bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateAvailable {
    pub version: String,
    pub url: String,
}

impl Global for UpdateAvailable {}

/// `0.2.10` > `0.2.9`; a leading `v` is ignored; anything unparsable counts as older.
pub fn is_newer(candidate: &str, current: &str) -> bool {
    let parse = |v: &str| -> Option<Vec<u64>> {
        v.trim()
            .trim_start_matches('v')
            .split(['.', '-', '+'])
            .take(3)
            .map(|p| p.parse::<u64>().ok())
            .collect()
    };
    match (parse(candidate), parse(current)) {
        (Some(a), Some(b)) => a > b,
        _ => false,
    }
}

/// Reads `tag_name` and `html_url` from the GitHub API reply.
pub fn parse_release(json: &str) -> Option<UpdateAvailable> {
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    let version = value
        .get("tag_name")?
        .as_str()?
        .trim_start_matches('v')
        .to_owned();
    let url = value.get("html_url")?.as_str()?.to_owned();
    url.starts_with("https://github.com/")
        .then_some(UpdateAvailable { version, url })
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default()
}

fn due(data_dir: &Path) -> bool {
    let last = std::fs::read_to_string(data_dir.join(STAMP_FILE))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.get("lastCheck").and_then(|n| n.as_u64()))
        .unwrap_or(0);
    now_secs().saturating_sub(last) >= CHECK_EVERY.as_secs()
}

fn fetch_latest() -> Option<String> {
    let child = {
        // Same lock as tab shells: concurrent spawns can leak pipes on macOS.
        let _guard = term::spawn_lock();
        Command::new("/usr/bin/curl")
            .args([
                "-fsSL",
                "--max-time",
                "10",
                "-H",
                "Accept: application/vnd.github+json",
                RELEASES_API,
            ])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .ok()?
    };
    let output = child.wait_with_output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Starts a check in the background if the setting is on and the last one was more than
/// a day ago.
pub fn check_in_background(data_dir: &Path, cx: &mut App) {
    let enabled = cx
        .try_global::<Settings>()
        .is_some_and(|s| s.general.check_for_updates);
    if !enabled || !due(data_dir) || std::env::var_os("VTT_NO_UPDATE_CHECK").is_some() {
        return;
    }
    let stamp = data_dir.join(STAMP_FILE);
    let task = cx.background_executor().spawn(async move {
        let reply = fetch_latest();
        let _ = std::fs::write(&stamp, format!("{{\"lastCheck\": {}}}\n", now_secs()));
        reply.and_then(|json| parse_release(&json))
    });
    cx.spawn(async move |cx| {
        if let Some(release) = task.await
            && is_newer(&release.version, env!("CARGO_PKG_VERSION"))
        {
            cx.update(|cx| {
                cx.set_global(release);
                cx.refresh_windows();
            });
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_order() {
        assert!(is_newer("0.2.0", "0.1.0"));
        assert!(is_newer("v0.1.10", "0.1.9"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.0.9", "0.1.0"));
        assert!(!is_newer("garbage", "0.1.0"));
    }

    #[test]
    fn release_reply_is_read_defensively() {
        let ok = parse_release(
            r#"{"tag_name":"v0.2.0","html_url":"https://github.com/liamdo12/AgCLI/releases/tag/v0.2.0"}"#,
        );
        assert_eq!(ok.unwrap().version, "0.2.0");
        assert!(parse_release(r#"{"tag_name":"v9","html_url":"https://evil.example/x"}"#).is_none());
        assert!(parse_release("not json").is_none());
    }

    #[test]
    fn checks_at_most_daily() {
        let dir = tempfile::tempdir().unwrap();
        assert!(due(dir.path()));
        std::fs::write(
            dir.path().join(STAMP_FILE),
            format!("{{\"lastCheck\": {}}}", now_secs()),
        )
        .unwrap();
        assert!(!due(dir.path()));
    }
}
