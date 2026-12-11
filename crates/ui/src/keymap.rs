//! Key bindings from `assets/keymap.json` (embedded), optionally overridden by a
//! user `keymap.json` in the data folder. Both use the same format: a list of
//! `{ "context": "...", "bindings": { "keystroke": "namespace::Action" } }` blocks;
//! an action of `null` removes a default binding.

use std::rc::Rc;

use gpui::{App, KeyBinding, KeyBindingContextPredicate};
use serde::Deserialize;

pub const DEFAULT_KEYMAP: &str = include_str!("../../../assets/keymap.json");

#[derive(Deserialize)]
struct Block {
    context: Option<String>,
    bindings: std::collections::BTreeMap<String, Option<String>>,
}

/// One binding as written in a keymap file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub context: Option<String>,
    pub keystrokes: String,
    /// `None` unbinds the keystroke in this context.
    pub action: Option<String>,
}

/// Parses a keymap file into entries (no GPUI needed).
pub fn parse(json: &str) -> Result<Vec<Entry>, String> {
    let blocks: Vec<Block> = serde_json::from_str(json).map_err(|e| e.to_string())?;
    Ok(blocks
        .into_iter()
        .flat_map(|b| {
            let context = b.context;
            b.bindings.into_iter().map(move |(keystrokes, action)| Entry {
                context: context.clone(),
                keystrokes,
                action,
            })
        })
        .collect())
}

/// Default entries with the user's entries layered on top (same keystroke and
/// context replaces; `null` removes).
pub fn merge(defaults: Vec<Entry>, user: Vec<Entry>) -> Vec<Entry> {
    let mut merged = defaults;
    for entry in user {
        merged.retain(|e| !(e.keystrokes == entry.keystrokes && e.context == entry.context));
        if entry.action.is_some() {
            merged.push(entry);
        }
    }
    merged
}

/// Builds GPUI bindings; returns them plus a message for each entry that failed.
pub fn build(entries: &[Entry], cx: &App) -> (Vec<KeyBinding>, Vec<String>) {
    let mut bindings = Vec::new();
    let mut errors = Vec::new();
    for entry in entries {
        let Some(name) = &entry.action else { continue };
        let action = match cx.build_action(name, None) {
            Ok(action) => action,
            Err(e) => {
                errors.push(format!("{}: {name}: {e}", entry.keystrokes));
                continue;
            }
        };
        let context: Option<Rc<KeyBindingContextPredicate>> = match &entry.context {
            Some(c) => match KeyBindingContextPredicate::parse(c) {
                Ok(p) => Some(Rc::new(p)),
                Err(e) => {
                    errors.push(format!("{}: context {c}: {e}", entry.keystrokes));
                    continue;
                }
            },
            None => None,
        };
        match KeyBinding::load(&entry.keystrokes, action, context, false, None, cx) {
            Ok(binding) => bindings.push(binding),
            Err(e) => errors.push(format!("{}: {e}", entry.keystrokes)),
        }
    }
    (bindings, errors)
}

/// The default bindings plus the user's `keymap.json` from `user_dir`, if present.
pub fn load(user_dir: Option<&std::path::Path>, cx: &App) -> Vec<KeyBinding> {
    let defaults = parse(DEFAULT_KEYMAP).expect("bundled keymap is valid");
    let user = user_dir
        .map(|d| d.join("keymap.json"))
        .filter(|p| p.exists())
        .and_then(|p| {
            match std::fs::read_to_string(&p)
                .map_err(|e| e.to_string())
                .and_then(|s| parse(&s))
            {
                Ok(entries) => Some(entries),
                Err(error) => {
                    tracing::warn!(path = %p.display(), %error, "ignoring user keymap");
                    None
                }
            }
        })
        .unwrap_or_default();
    let (bindings, errors) = build(&merge(defaults, user), cx);
    for error in errors {
        tracing::warn!(%error, "skipping key binding");
    }
    bindings
}

/// The bundled bindings only (used by tests).
pub fn default_bindings(cx: &App) -> Vec<KeyBinding> {
    load(None, cx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_keymap_parses_and_has_the_spec_shortcuts() {
        let entries = parse(DEFAULT_KEYMAP).unwrap();
        let find = |k: &str| {
            entries
                .iter()
                .find(|e| e.keystrokes == k && e.context.is_none())
                .and_then(|e| e.action.clone())
        };
        for (keys, action) in [
            ("cmd-t", "workspace::NewTab"),
            ("cmd-w", "workspace::CloseTab"),
            ("cmd-k", "workspace::OpenPalette"),
            ("cmd-b", "workspace::ToggleSidebar"),
            ("cmd-d", "workspace::ShowBeside"),
            ("cmd-shift-w", "workspace::HideFocusedPanel"),
            ("cmd-g", "workspace::MoveTabToGroup"),
            ("cmd-shift-[", "workspace::ToggleGroupCollapse"),
            ("alt-1", "workspace::JumpToTab1"),
            ("alt-9", "workspace::JumpToTab9"),
            ("cmd-alt-left", "workspace::FocusPanelLeft"),
            ("cmd-=", "workspace::IncreaseFontSize"),
            ("cmd--", "workspace::DecreaseFontSize"),
            ("cmd-0", "workspace::ResetFontSize"),
        ] {
            assert_eq!(find(keys).as_deref(), Some(action), "{keys}");
        }
    }

    #[test]
    fn user_entries_replace_and_remove_defaults() {
        let defaults = parse(r#"[{"bindings": {"cmd-t": "a::A", "cmd-w": "a::B"}}]"#).unwrap();
        let user = parse(r#"[{"bindings": {"cmd-t": "a::C", "cmd-w": null, "cmd-n": "a::D"}}]"#).unwrap();
        let merged = merge(defaults, user);
        let get = |k: &str| {
            merged
                .iter()
                .find(|e| e.keystrokes == k)
                .and_then(|e| e.action.clone())
        };
        assert_eq!(get("cmd-t").as_deref(), Some("a::C"));
        assert_eq!(get("cmd-w"), None);
        assert_eq!(get("cmd-n").as_deref(), Some("a::D"));
    }

    #[test]
    fn invalid_json_is_an_error() {
        assert!(parse("{").is_err());
    }

    #[gpui::test]
    fn every_bundled_binding_resolves_to_a_registered_action(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let (bindings, errors) = build(&parse(DEFAULT_KEYMAP).unwrap(), cx);
            assert!(errors.is_empty(), "{errors:#?}");
            assert_eq!(bindings.len(), parse(DEFAULT_KEYMAP).unwrap().len());
        });
    }
}
