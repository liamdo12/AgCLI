//! Opens a `file:line[:column]` link at that line in the user's editor (`$VISUAL` or
//! `$EDITOR`). GUI editors are started directly; terminal editors (vim, nvim, hx…) need a
//! terminal, so the workspace opens them in a new tab. Without an editor, or for a
//! plain path, the file opens in its default app.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// How to open a file at a line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditorLaunch {
    /// Run this program with these arguments.
    Spawn { program: String, args: Vec<String> },
    /// Type this command into a new terminal tab.
    InTab(String),
    /// Let macOS open the file with its default app.
    System,
}

/// Decides how `editor` (the value of `$VISUAL`/`$EDITOR`, which may carry arguments)
/// opens `path` at `line`/`column`.
pub fn launch_for(editor: Option<&str>, path: &Path, line: Option<u32>, column: Option<u32>) -> EditorLaunch {
    let (Some(editor), Some(line)) = (editor.map(str::trim).filter(|e| !e.is_empty()), line) else {
        return EditorLaunch::System;
    };
    let mut words = editor.split_whitespace();
    let Some(program) = words.next() else {
        return EditorLaunch::System;
    };
    // Flags like `--wait` make sense for git, not for opening a file from a click.
    let extra: Vec<String> = words
        .filter(|w| !matches!(*w, "-w" | "--wait" | "-n" | "--new-window"))
        .map(str::to_owned)
        .collect();
    let file = path.display().to_string();
    let col = column.unwrap_or(1);
    let base = program.rsplit('/').next().unwrap_or(program);
    match base {
        "code" | "code-insiders" | "cursor" | "windsurf" | "codium" => EditorLaunch::Spawn {
            program: program.to_owned(),
            args: [extra, vec!["-g".to_owned(), format!("{file}:{line}:{col}")]].concat(),
        },
        "zed" | "subl" | "sublime_text" => EditorLaunch::Spawn {
            program: program.to_owned(),
            args: [extra, vec![format!("{file}:{line}:{col}")]].concat(),
        },
        "vim" | "nvim" | "vi" | "nano" | "emacs" | "micro" | "kak" | "mg" => {
            let mut command = vec![program.to_owned()];
            command.extend(extra);
            command.push(format!("+{line}"));
            command.push(shell_quote(&file));
            EditorLaunch::InTab(command.join(" "))
        }
        "hx" | "helix" => {
            let mut command = vec![program.to_owned()];
            command.extend(extra);
            command.push(shell_quote(&format!("{file}:{line}:{col}")));
            EditorLaunch::InTab(command.join(" "))
        }
        _ => EditorLaunch::System,
    }
}

/// Single-quotes a word for POSIX shells.
fn shell_quote(word: &str) -> String {
    if !word.is_empty()
        && word
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/._-+:~".contains(&b))
    {
        return word.to_owned();
    }
    format!("'{}'", word.replace('\'', r"'\''"))
}

/// The user's editor: `$VISUAL` or `$EDITOR` from our environment, or, when AgCLI was
/// opened from Finder (no shell environment), from a login shell, asked once.
pub fn user_editor() -> Option<String> {
    static EDITOR: OnceLock<Option<String>> = OnceLock::new();
    EDITOR
        .get_or_init(|| {
            for key in ["VISUAL", "EDITOR"] {
                if let Some(value) = std::env::var(key).ok().filter(|v| !v.trim().is_empty()) {
                    return Some(value);
                }
            }
            editor_from_login_shell()
        })
        .clone()
}

fn editor_from_login_shell() -> Option<String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".to_owned());
    let mut child = {
        // A concurrent fork could inherit std's exec pipe and hang (see `spawn_lock`).
        let _guard = term::spawn_lock();
        Command::new(&shell)
            .args(["-l", "-i", "-c", "printf '\\036%s\\036' \"${VISUAL:-$EDITOR}\""])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?
    };
    let started = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() < std::time::Duration::from_secs(3) => {
                std::thread::sleep(std::time::Duration::from_millis(20))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut out = String::new();
    child.stdout.take()?.read_to_string(&mut out).ok()?;
    // Startup files may print banners; the value sits between the markers.
    let value = out.split('\u{1e}').nth(1)?.trim().to_owned();
    (!value.is_empty()).then_some(value)
}

/// Spawns a GUI editor without waiting for it.
pub fn spawn(program: &str, args: &[String]) -> std::io::Result<()> {
    let _guard = term::spawn_lock();
    std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(drop)
}

/// The folder a new editor tab should start in.
pub fn folder_of(path: &Path) -> PathBuf {
    if path.is_dir() {
        path.to_path_buf()
    } else {
        path.parent()
            .map_or_else(|| PathBuf::from("/"), Path::to_path_buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launch(editor: &str, line: Option<u32>) -> EditorLaunch {
        launch_for(Some(editor), Path::new("/repo/src/main.rs"), line, Some(5))
    }

    #[test]
    fn gui_editors_open_at_the_line() {
        assert_eq!(
            launch("code --wait", Some(12)),
            EditorLaunch::Spawn {
                program: "code".into(),
                args: vec!["-g".into(), "/repo/src/main.rs:12:5".into()]
            }
        );
        assert_eq!(
            launch("/usr/local/bin/zed", Some(3)),
            EditorLaunch::Spawn {
                program: "/usr/local/bin/zed".into(),
                args: vec!["/repo/src/main.rs:3:5".into()]
            }
        );
    }

    #[test]
    fn terminal_editors_go_to_a_tab() {
        assert_eq!(
            launch("nvim", Some(12)),
            EditorLaunch::InTab("nvim +12 /repo/src/main.rs".into())
        );
        assert_eq!(
            launch("hx", Some(2)),
            EditorLaunch::InTab("hx /repo/src/main.rs:2:5".into())
        );
        assert_eq!(
            launch_for(Some("vim"), Path::new("/a b/it's.rs"), Some(1), None),
            EditorLaunch::InTab(r"vim +1 '/a b/it'\''s.rs'".into())
        );
    }

    #[test]
    fn default_app_without_editor_line_or_known_editor() {
        assert_eq!(
            launch_for(None, Path::new("/a"), Some(1), None),
            EditorLaunch::System
        );
        assert_eq!(launch("code", None), EditorLaunch::System);
        assert_eq!(launch("ed", Some(1)), EditorLaunch::System);
        assert_eq!(launch("  ", Some(1)), EditorLaunch::System);
    }
}
