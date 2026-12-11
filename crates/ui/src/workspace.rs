//! The window's root view. For now it hosts a single terminal; tabs, the sidebar and
//! layouts build on it in later milestones.

use std::path::PathBuf;

use gpui::{
    AppContext as _, Context, Entity, Focusable, IntoElement, ParentElement, Render, SharedString, Styled,
    Subscription, Window, div, px, rgb,
};

use crate::settings::Settings;
use crate::terminal_session::TerminalSession;
use crate::terminal_view::{TerminalView, TerminalViewEvent};
use crate::title_bar::title_bar;

pub struct Workspace {
    terminal: Option<Entity<TerminalView>>,
    error: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl Workspace {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut workspace = Self {
            terminal: None,
            error: None,
            _subscriptions: Vec::new(),
        };
        workspace.open_terminal(None, window, cx);
        workspace
    }

    fn open_terminal(&mut self, cwd: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let settings = cx.try_global::<Settings>().cloned().unwrap_or_default();
        match TerminalSession::start(cwd, &settings) {
            Ok(started) => {
                let session = cx.new(|cx| TerminalSession::new(started, cx));
                let view = cx.new(|cx| TerminalView::new(session, window, cx));
                let subscription =
                    cx.subscribe_in(&view, window, |this, view, event, window, cx| match event {
                        TerminalViewEvent::TitleChanged => cx.notify(),
                        TerminalViewEvent::RestartRequested => {
                            let cwd = view.read(cx).session().read(cx).cwd().cloned();
                            this.open_terminal(cwd, window, cx);
                        }
                    });
                view.read(cx).focus_handle(cx).focus(window, cx);
                self._subscriptions = vec![subscription];
                self.terminal = Some(view);
                self.error = None;
            }
            Err(error) => {
                tracing::error!(%error, "failed to start shell");
                self.error = Some(format!("Could not start the shell: {error}"));
            }
        }
        cx.notify();
    }

    fn title(&self, cx: &Context<Self>) -> (SharedString, bool) {
        let Some(view) = &self.terminal else {
            return ("Vertical Tab Terminal".into(), false);
        };
        let session = view.read(cx).session().read(cx);
        let running = session.exit_code().is_none() && session.core().has_foreground_job();
        let title = session.title().map(str::to_owned).unwrap_or_else(|| {
            session
                .cwd()
                .map(|p| display_path(p))
                .unwrap_or_else(|| "Shell".to_owned())
        });
        (title.into(), running)
    }
}

/// Shows a path with the home folder as `~`.
pub fn display_path(path: &std::path::Path) -> String {
    match std::env::var_os("HOME").map(PathBuf::from) {
        Some(home) if path.starts_with(&home) => {
            let rest = path.strip_prefix(&home).unwrap_or(path);
            if rest.as_os_str().is_empty() {
                "~".to_owned()
            } else {
                format!("~/{}", rest.display())
            }
        }
        _ => path.display().to_string(),
    }
}

impl Render for Workspace {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (title, running) = self.title(cx);
        let body = match (&self.terminal, &self.error) {
            (_, Some(error)) => div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(rgb(theme::status::ERROR_TEXT))
                .child(error.clone()),
            (Some(view), None) => div().flex_1().min_h_0().child(view.clone()),
            (None, None) => div().flex_1(),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(theme::bg::APP))
            .font_family(theme::font::UI)
            .text_size(px(theme::size::UI_FONT))
            .text_color(rgb(theme::text::PRIMARY))
            .child(title_bar(title, running))
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_is_shown_as_tilde() {
        let home = PathBuf::from(std::env::var("HOME").unwrap());
        assert_eq!(display_path(&home), "~");
        assert_eq!(display_path(&home.join("src/app")), "~/src/app");
        assert_eq!(display_path(std::path::Path::new("/tmp")), "/tmp");
    }
}
