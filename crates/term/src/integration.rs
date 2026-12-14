//! Shell integration: scripts that make zsh, bash and fish report prompts, commands
//! (OSC 133) and the working directory (OSC 7), injected without editing the user's
//! dotfiles.
//!
//! - zsh: `ZDOTDIR` points at our folder; our `.zshenv` restores the user's
//!   `ZDOTDIR`, sources their `.zshenv` and loads the hooks.
//! - bash: started with `--rcfile` set to our script, which reads the user's startup
//!   files (login files when a login shell was asked for) and adds the hooks.
//!   (macOS's bash 3.2 ignores `ENV` in posix mode, so that route is not used.)
//! - fish: our folder is prepended to `XDG_DATA_DIRS`, so fish loads
//!   `fish/vendor_conf.d/vtt.fish`, which removes it again.

use std::collections::HashMap;
use std::io;
use std::path::Path;

use crate::spawn::ShellSpec;

const FILES: &[(&str, &str)] = &[
    (
        "zsh/.zshenv",
        include_str!("../../../assets/shell-integration/zsh/.zshenv"),
    ),
    (
        "zsh/vtt.zsh",
        include_str!("../../../assets/shell-integration/zsh/vtt.zsh"),
    ),
    (
        "bash/vtt.bash",
        include_str!("../../../assets/shell-integration/bash/vtt.bash"),
    ),
    (
        "fish/vendor_conf.d/vtt.fish",
        include_str!("../../../assets/shell-integration/fish/vtt.fish"),
    ),
];

/// Writes the scripts into `dir` (rewriting only files whose content changed).
pub fn install(dir: &Path) -> io::Result<()> {
    for (relative, content) in FILES {
        let path = dir.join(relative);
        if std::fs::read_to_string(&path).is_ok_and(|current| current == *content) {
            continue;
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, content)?;
    }
    Ok(())
}

/// How to start a shell with integration: replacement arguments and extra variables.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Injection {
    pub args: Vec<String>,
    pub env: HashMap<String, String>,
}

/// Integration for `shell`, or `None` for shells we have no script for.
/// `current_env` reads the variables the shell would otherwise inherit.
pub fn prepare(
    shell: &ShellSpec,
    dir: &Path,
    current_env: &dyn Fn(&str) -> Option<String>,
) -> Option<Injection> {
    let dir_str = dir.to_str()?.to_owned();
    let mut env = HashMap::new();
    let login = shell.args.iter().any(|a| a == "-l" || a == "--login");
    match shell.name() {
        "zsh" => {
            env.insert("ZDOTDIR".into(), format!("{dir_str}/zsh"));
            env.insert("VTT_INTEGRATION_DIR".into(), dir_str);
            if let Some(original) = current_env("ZDOTDIR") {
                env.insert("VTT_ORIG_ZDOTDIR".into(), original);
            }
            Some(Injection {
                args: shell.args.clone(),
                env,
            })
        }
        "bash" => {
            if login {
                env.insert("VTT_BASH_LOGIN".into(), "1".into());
            }
            Some(Injection {
                args: vec!["--rcfile".into(), format!("{dir_str}/bash/vtt.bash")],
                env,
            })
        }
        "fish" => {
            let rest = current_env("XDG_DATA_DIRS")
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| "/usr/local/share:/usr/share".to_owned());
            env.insert("XDG_DATA_DIRS".into(), format!("{dir_str}:{rest}"));
            env.insert("VTT_FISH_XDG_DIR".into(), dir_str);
            Some(Injection {
                args: shell.args.clone(),
                env,
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{TermEvent, TermSize, TerminalCore};
    use crate::osc::ShellEvent;
    use crate::spawn::SpawnOptions;
    use std::time::{Duration, Instant};

    fn shell(program: &str) -> ShellSpec {
        ShellSpec {
            program: program.into(),
            args: vec!["-l".into()],
        }
    }

    #[test]
    fn install_writes_every_script_and_is_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        install(dir.path()).unwrap();
        for (relative, content) in FILES {
            assert_eq!(
                std::fs::read_to_string(dir.path().join(relative)).unwrap(),
                *content
            );
        }
        let stamp = std::fs::metadata(dir.path().join("zsh/vtt.zsh"))
            .unwrap()
            .modified()
            .unwrap();
        install(dir.path()).unwrap();
        assert_eq!(
            std::fs::metadata(dir.path().join("zsh/vtt.zsh"))
                .unwrap()
                .modified()
                .unwrap(),
            stamp
        );
    }

    #[test]
    fn zsh_points_zdotdir_at_us_and_remembers_the_users() {
        let env = |k: &str| (k == "ZDOTDIR").then(|| "/Users/me/.config/zsh".to_owned());
        let i = prepare(&shell("/bin/zsh"), Path::new("/data/si"), &env).unwrap();
        assert_eq!(i.args, vec!["-l"]);
        assert_eq!(i.env["ZDOTDIR"], "/data/si/zsh");
        assert_eq!(i.env["VTT_ORIG_ZDOTDIR"], "/Users/me/.config/zsh");
        let i = prepare(&shell("/bin/zsh"), Path::new("/data/si"), &|_| None).unwrap();
        assert!(!i.env.contains_key("VTT_ORIG_ZDOTDIR"));
    }

    #[test]
    fn bash_uses_rcfile_and_keeps_login_semantics() {
        let i = prepare(&shell("/opt/homebrew/bin/bash"), Path::new("/d"), &|_| None).unwrap();
        assert_eq!(i.args, vec!["--rcfile", "/d/bash/vtt.bash"]);
        assert_eq!(i.env["VTT_BASH_LOGIN"], "1");
    }

    #[test]
    fn fish_prepends_our_data_dir() {
        let env = |k: &str| (k == "XDG_DATA_DIRS").then(|| "/a:/b".to_owned());
        let i = prepare(&shell("/opt/homebrew/bin/fish"), Path::new("/d"), &env).unwrap();
        assert_eq!(i.env["XDG_DATA_DIRS"], "/d:/a:/b");
        let i = prepare(&shell("fish"), Path::new("/d"), &|_| None).unwrap();
        assert_eq!(i.env["XDG_DATA_DIRS"], "/d:/usr/local/share:/usr/share");
    }

    #[test]
    fn other_shells_get_no_integration() {
        assert!(prepare(&shell("/bin/sh"), Path::new("/d"), &|_| None).is_none());
        assert!(prepare(&shell("/usr/local/bin/nu"), Path::new("/d"), &|_| None).is_none());
    }

    /// Runs a real shell with integration in an empty home folder, waits for the
    /// first prompt, runs `false`, `cd /tmp` and `exit`, and returns the shell events.
    fn smoke(program: &str) -> Option<Vec<ShellEvent>> {
        if !Path::new(program).exists() {
            return None;
        }
        let integration = tempfile::tempdir().unwrap();
        install(integration.path()).unwrap();
        let home = tempfile::tempdir().unwrap();
        let spec = shell(program);
        let injection = prepare(&spec, integration.path(), &|_| None).unwrap();
        let mut env = injection.env;
        env.insert("HOME".into(), home.path().display().to_string());
        let options = SpawnOptions {
            shell: ShellSpec {
                program: program.into(),
                args: injection.args,
            },
            cwd: Some(home.path().to_path_buf()),
            extra_env: env,
            scrollback_lines: 100,
            record_to: None,
            cursor: crate::snapshot::CursorKind::Block,
        };
        let (tx, mut rx) = futures::channel::mpsc::unbounded();
        let core = TerminalCore::spawn(options, TermSize::new(80, 24, 8, 16), tx).unwrap();
        let mut events = Vec::new();
        let mut prompts = 0;
        let script: [&[u8]; 3] = [b"false\r", b"cd /tmp\r", b"exit\r"];
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(20) {
            match rx.try_recv() {
                Ok(TermEvent::Shell(event)) => {
                    if event == ShellEvent::PromptStart {
                        if let Some(line) = script.get(prompts) {
                            core.write(line.to_vec());
                        }
                        prompts += 1;
                    }
                    events.push(event);
                }
                Ok(TermEvent::Exited(_)) => break,
                Ok(_) => {}
                Err(futures::channel::mpsc::TryRecvError::Closed) => break,
                Err(_) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
        Some(events)
    }

    fn assert_marks(events: &[ShellEvent]) {
        assert_eq!(
            events.first(),
            Some(&ShellEvent::Cwd(events_cwd(events))),
            "{events:?}"
        );
        assert!(events.contains(&ShellEvent::PromptStart), "{events:?}");
        assert!(events.contains(&ShellEvent::CommandStart), "{events:?}");
        assert!(
            events.contains(&ShellEvent::CommandFinished { exit_code: Some(1) }),
            "`false` reports 1: {events:?}"
        );
        assert!(
            events
                .iter()
                .any(|e| matches!(e, ShellEvent::Cwd(p) if p.ends_with("tmp"))),
            "`cd /tmp` reports the new folder: {events:?}"
        );
    }

    fn events_cwd(events: &[ShellEvent]) -> std::path::PathBuf {
        match events.first() {
            Some(ShellEvent::Cwd(p)) => p.clone(),
            _ => std::path::PathBuf::new(),
        }
    }

    #[test]
    fn zsh_reports_prompts_commands_exit_codes_and_cwd() {
        if let Some(events) = smoke("/bin/zsh") {
            assert_marks(&events);
        }
    }

    #[test]
    fn bash_reports_prompts_commands_exit_codes_and_cwd() {
        if let Some(events) = smoke("/bin/bash") {
            assert_marks(&events);
        }
    }

    #[test]
    fn fish_reports_prompts_commands_exit_codes_and_cwd() {
        for program in ["/opt/homebrew/bin/fish", "/usr/local/bin/fish"] {
            if let Some(events) = smoke(program) {
                assert_marks(&events);
                return;
            }
        }
    }
}
