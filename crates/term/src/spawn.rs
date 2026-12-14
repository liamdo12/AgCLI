//! Shell resolution and the environment every tab's shell starts with.

use std::collections::HashMap;
use std::ffi::CStr;
use std::path::PathBuf;

/// The program and arguments used to start a tab's shell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellSpec {
    pub program: String,
    pub args: Vec<String>,
}

impl ShellSpec {
    /// The user's login shell started as a login shell (`-l`), so apps launched from
    /// Finder still get the PATH that the user's profile builds.
    pub fn login(configured: Option<&str>) -> Self {
        let program = configured
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned)
            .or_else(|| std::env::var("SHELL").ok().filter(|s| !s.is_empty()))
            .or_else(passwd_shell)
            .unwrap_or_else(|| "/bin/zsh".to_owned());
        Self {
            program,
            args: vec!["-l".to_owned()],
        }
    }

    /// File name of the shell program, e.g. `zsh`.
    pub fn name(&self) -> &str {
        self.program.rsplit('/').next().unwrap_or(&self.program)
    }
}

fn passwd_shell() -> Option<String> {
    // SAFETY: getpwuid returns a pointer into static storage or null; we copy the string out
    // immediately and never keep the pointer.
    unsafe {
        let entry = libc::getpwuid(libc::getuid());
        if entry.is_null() || (*entry).pw_shell.is_null() {
            return None;
        }
        CStr::from_ptr((*entry).pw_shell)
            .to_str()
            .ok()
            .map(str::to_owned)
            .filter(|s| !s.is_empty())
    }
}

/// Everything needed to start one tab.
#[derive(Clone, Debug)]
pub struct SpawnOptions {
    pub shell: ShellSpec,
    pub cwd: Option<PathBuf>,
    /// Extra variables (e.g. shell integration) layered over [`base_env`].
    pub extra_env: HashMap<String, String>,
    pub scrollback_lines: usize,
    /// Write all PTY output with timings to this `.vttrec` file (benchmark fixtures).
    pub record_to: Option<PathBuf>,
    /// Cursor shape until a program sets one.
    pub cursor: crate::snapshot::CursorKind,
}

/// Variables we set for every shell. The rest of the user's environment is inherited.
pub fn base_env(current_lang: Option<&str>) -> HashMap<String, String> {
    let mut env = HashMap::new();
    env.insert("TERM".into(), "xterm-256color".into());
    env.insert("COLORTERM".into(), "truecolor".into());
    env.insert("TERM_PROGRAM".into(), "VerticalTabTerminal".into());
    env.insert("TERM_PROGRAM_VERSION".into(), env!("CARGO_PKG_VERSION").into());
    let lang = match current_lang {
        Some(lang) if is_utf8_locale(lang) => lang.to_owned(),
        _ => "en_US.UTF-8".to_owned(),
    };
    env.insert("LANG".into(), lang);
    env
}

fn is_utf8_locale(lang: &str) -> bool {
    let lower = lang.to_ascii_lowercase();
    lower.ends_with(".utf-8") || lower.ends_with(".utf8")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_env_sets_terminal_identity() {
        let env = base_env(None);
        assert_eq!(env["TERM"], "xterm-256color");
        assert_eq!(env["COLORTERM"], "truecolor");
        assert_eq!(env["TERM_PROGRAM"], "VerticalTabTerminal");
        assert_eq!(env["LANG"], "en_US.UTF-8");
    }

    #[test]
    fn base_env_keeps_a_utf8_lang_and_replaces_others() {
        assert_eq!(base_env(Some("vi_VN.UTF-8"))["LANG"], "vi_VN.UTF-8");
        assert_eq!(base_env(Some("ja_JP.utf8"))["LANG"], "ja_JP.utf8");
        assert_eq!(base_env(Some("C"))["LANG"], "en_US.UTF-8");
    }

    #[test]
    fn login_shell_prefers_configured_then_falls_back() {
        let spec = ShellSpec::login(Some("/opt/homebrew/bin/fish"));
        assert_eq!(spec.program, "/opt/homebrew/bin/fish");
        assert_eq!(spec.args, vec!["-l"]);
        assert_eq!(spec.name(), "fish");
        let spec = ShellSpec::login(Some("  "));
        assert!(!spec.program.trim().is_empty());
    }
}
