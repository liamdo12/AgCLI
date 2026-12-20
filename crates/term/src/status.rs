//! What a tab is doing, from OSC 133 shell marks, the foreground process group and
//! the shell's exit. Pure state machine; the UI feeds it events and shows `status()`.
//!
//! The status follows the last command:
//! - `Running` while a command runs;
//! - `Done` (exit 0) or `Error { code }` until the next command starts;
//! - `Idle` at a prompt before any command, or after a command whose exit code is
//!   unknown (shells without integration).

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Idle,
    Running,
    Done,
    Error {
        code: i32,
    },
    /// A program (OSC 7501 `blocked`) is waiting on the user, e.g. a permission prompt.
    NeedsYou,
    /// A program reported an error (OSC 7501 `error`); there is no exit code.
    Failed,
}

/// The status to show when a program in the tab reports its own (OSC 7501): its report
/// replaces the shell's view, which would only say "a program is running".
pub fn with_program(shell: Status, top: Option<&crate::program_status::ProgramReport>) -> Status {
    use crate::program_status::ProgramState;
    match top.map(|r| r.state) {
        None | Some(ProgramState::Clear) => shell,
        Some(ProgramState::Blocked) => Status::NeedsYou,
        Some(ProgramState::Error) => Status::Failed,
        Some(ProgramState::Working) => Status::Running,
        Some(ProgramState::Done) => Status::Done,
        Some(ProgramState::Idle) => Status::Idle,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusInput {
    /// OSC 133;A: a prompt is shown.
    PromptStart,
    /// OSC 133;C: a command started.
    CommandStart,
    /// OSC 133;D: a command finished (code if the shell sent it).
    CommandFinished(Option<i32>),
    /// Periodic `tcgetpgrp` check: is a program other than the shell in front?
    ForegroundJob(bool),
    /// The shell itself exited.
    ShellExited(Option<i32>),
}

#[derive(Clone, Debug, Default)]
pub struct StatusMachine {
    /// The shell sends OSC 133 marks, so they win over `tcgetpgrp` guesses.
    integrated: bool,
    status: Status,
    exited: bool,
}

impl StatusMachine {
    pub fn status(&self) -> Status {
        self.status
    }

    /// True once the shell has sent OSC 133 marks.
    pub fn is_integrated(&self) -> bool {
        self.integrated
    }

    /// Applies an input; returns true if the status changed.
    pub fn apply(&mut self, input: StatusInput) -> bool {
        let before = self.status;
        if self.exited {
            return false;
        }
        match input {
            StatusInput::PromptStart => {
                self.integrated = true;
                // A prompt without a finish mark (e.g. Ctrl-C) ends a running command.
                if self.status == Status::Running {
                    self.status = Status::Idle;
                }
            }
            StatusInput::CommandStart => {
                self.integrated = true;
                self.status = Status::Running;
            }
            StatusInput::CommandFinished(code) => {
                self.integrated = true;
                self.status = finished(code);
            }
            StatusInput::ForegroundJob(running) => {
                if !self.integrated {
                    self.status = match (running, self.status) {
                        (true, _) => Status::Running,
                        (false, Status::Running) => Status::Idle,
                        (false, other) => other,
                    };
                }
            }
            StatusInput::ShellExited(code) => {
                self.exited = true;
                self.status = finished(code);
            }
        }
        self.status != before
    }
}

fn finished(code: Option<i32>) -> Status {
    match code {
        Some(0) => Status::Done,
        Some(code) => Status::Error { code },
        None => Status::Idle,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(inputs: &[StatusInput]) -> Status {
        let mut m = StatusMachine::default();
        for i in inputs {
            m.apply(*i);
        }
        m.status()
    }

    use StatusInput::*;

    #[test]
    fn idle_before_the_first_command() {
        assert_eq!(run(&[]), Status::Idle);
        assert_eq!(run(&[PromptStart]), Status::Idle);
    }

    #[test]
    fn follows_the_last_command() {
        assert_eq!(run(&[PromptStart, CommandStart]), Status::Running);
        assert_eq!(
            run(&[PromptStart, CommandStart, CommandFinished(Some(0)), PromptStart]),
            Status::Done
        );
        assert_eq!(
            run(&[CommandStart, CommandFinished(Some(1)), PromptStart]),
            Status::Error { code: 1 },
            "Error stays until the next command"
        );
        assert_eq!(
            run(&[CommandStart, CommandFinished(Some(1)), PromptStart, CommandStart]),
            Status::Running
        );
    }

    #[test]
    fn interrupted_command_without_finish_mark_goes_idle() {
        assert_eq!(run(&[PromptStart, CommandStart, PromptStart]), Status::Idle);
    }

    #[test]
    fn integration_wins_over_foreground_guesses() {
        assert_eq!(run(&[PromptStart, ForegroundJob(true)]), Status::Idle);
        assert_eq!(run(&[CommandStart, ForegroundJob(false)]), Status::Running);
    }

    #[test]
    fn without_integration_the_foreground_job_decides() {
        assert_eq!(run(&[ForegroundJob(true)]), Status::Running);
        assert_eq!(run(&[ForegroundJob(true), ForegroundJob(false)]), Status::Idle);
    }

    #[test]
    fn program_reports_replace_the_shell_status() {
        use crate::program_status::{Osc7501, parse};
        let r = |b: &str| match parse(b.as_bytes()) {
            Some(Osc7501::Report(r)) => r,
            _ => unreachable!(),
        };
        assert_eq!(with_program(Status::Running, None), Status::Running);
        assert_eq!(
            with_program(Status::Running, Some(&r("state=blocked"))),
            Status::NeedsYou
        );
        assert_eq!(
            with_program(Status::Running, Some(&r("state=working"))),
            Status::Running
        );
        assert_eq!(
            with_program(Status::Running, Some(&r("state=done"))),
            Status::Done
        );
        assert_eq!(
            with_program(Status::Running, Some(&r("state=idle"))),
            Status::Idle
        );
        assert_eq!(
            with_program(Status::Idle, Some(&r("state=error"))),
            Status::Failed
        );
    }

    #[test]
    fn shell_exit_is_final() {
        assert_eq!(run(&[ShellExited(Some(0))]), Status::Done);
        assert_eq!(
            run(&[ShellExited(Some(3)), CommandStart]),
            Status::Error { code: 3 }
        );
        let mut m = StatusMachine::default();
        assert!(m.apply(CommandStart));
        assert!(!m.apply(CommandStart), "no change reported twice");
    }
}
