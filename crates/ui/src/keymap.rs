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

// ---------------------------------------------------------------- shortcut editing

/// File name of the user's overrides in the data folder.
pub const USER_FILE: &str = "keymap.json";

/// One action's keystrokes in one context, as listed on Settings › Keyboard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub action: String,
    pub context: Option<String>,
    pub keystrokes: Vec<String>,
}

impl Shortcut {
    /// "workspace::NewTab" → "New Tab"; the context is added for non-global ones.
    pub fn label(&self) -> String {
        let name = self.action.rsplit("::").next().unwrap_or(&self.action);
        let mut out = String::new();
        for (i, ch) in name.chars().enumerate() {
            let prev_digit = out.chars().last().is_some_and(|c: char| c.is_ascii_digit());
            if i > 0 && (ch.is_uppercase() || (ch.is_ascii_digit() && !prev_digit)) {
                out.push(' ');
            }
            out.push(ch);
        }
        match &self.context {
            Some(context) => format!("{out} ({context})"),
            None => out,
        }
    }
}

/// The effective shortcuts (defaults + user), one per action and context, sorted by label.
pub fn shortcuts(merged: &[Entry]) -> Vec<Shortcut> {
    let mut list: Vec<Shortcut> = Vec::new();
    for e in merged {
        let Some(action) = &e.action else { continue };
        match list
            .iter_mut()
            .find(|s| &s.action == action && s.context == e.context)
        {
            Some(s) => s.keystrokes.push(e.keystrokes.clone()),
            None => list.push(Shortcut {
                action: action.clone(),
                context: e.context.clone(),
                keystrokes: vec![e.keystrokes.clone()],
            }),
        }
    }
    list.sort_by_key(|s| s.label());
    list
}

/// `cmd-shift-t` → `⌘⇧T` (the order macOS menus use: ⌃⌥⇧⌘).
pub fn display(keystroke: &str) -> String {
    let parts: Vec<&str> = keystroke.split('-').collect();
    // A trailing "-" means the key itself is the minus key ("cmd--").
    let (mods, key) = if keystroke.ends_with("--") {
        (&parts[..parts.len().saturating_sub(2)], "-")
    } else {
        (&parts[..parts.len() - 1], *parts.last().unwrap_or(&""))
    };
    let mut out = String::new();
    for (m, sym) in [("ctrl", "⌃"), ("alt", "⌥"), ("shift", "⇧"), ("cmd", "⌘")] {
        if mods.contains(&m) {
            out.push_str(sym);
        }
    }
    let key = match key {
        "left" => "←".to_owned(),
        "right" => "→".to_owned(),
        "up" => "↑".to_owned(),
        "down" => "↓".to_owned(),
        "enter" => "↩".to_owned(),
        "escape" => "⎋".to_owned(),
        "backspace" => "⌫".to_owned(),
        "tab" => "⇥".to_owned(),
        "space" => "Space".to_owned(),
        "pageup" => "PgUp".to_owned(),
        "pagedown" => "PgDn".to_owned(),
        other => other.to_uppercase(),
    };
    out + &key
}

/// Why a keystroke can't be used for an AgCLI shortcut, if it can't.
pub fn reserved(keystroke: &str) -> Option<&'static str> {
    let parts: Vec<&str> = keystroke.split('-').collect();
    let has = |m: &str| parts.contains(&m);
    match keystroke {
        "cmd-q" => return Some("⌘Q always quits"),
        "cmd-," => return Some("⌘, always opens Settings"),
        "ctrl-c" | "ctrl-d" | "ctrl-z" | "ctrl-\\" | "ctrl-[" | "ctrl-m" | "ctrl-i" | "ctrl-h" => {
            return Some("programs in the terminal need this key (interrupt, end of input, suspend…)");
        }
        _ => {}
    }
    let function_key = parts
        .last()
        .is_some_and(|k| k.len() > 1 && k.starts_with('f') && k[1..].parse::<u8>().is_ok());
    if !has("cmd") && !has("ctrl") && !has("alt") && !function_key {
        return Some("a shortcut needs ⌘, ⌃ or ⌥, or it would stop you typing that key");
    }
    None
}

/// Another action already using `keystroke` where it would also fire: the same context,
/// or a global binding vs. a context one (the context one wins inside that context).
pub fn conflict<'a>(
    merged: &'a [Entry],
    keystroke: &str,
    action: &str,
    context: Option<&str>,
) -> Option<&'a Entry> {
    merged.iter().find(|e| {
        e.keystrokes == keystroke
            && e.action.as_deref().is_some_and(|a| a != action)
            && (e.context.as_deref() == context || e.context.is_none() || context.is_none())
    })
}

/// Makes `keystroke` the only shortcut for `action` in `context`, by editing the user's
/// entries: its current keystrokes are unbound and the new one is added.
pub fn rebind(
    defaults: &[Entry],
    user: &mut Vec<Entry>,
    action: &str,
    context: Option<&str>,
    keystroke: &str,
) {
    let merged = merge(defaults.to_vec(), user.clone());
    let old: Vec<String> = merged
        .iter()
        .filter(|e| e.action.as_deref() == Some(action) && e.context.as_deref() == context)
        .map(|e| e.keystrokes.clone())
        .collect();
    user.retain(|e| {
        !(e.context.as_deref() == context && (e.keystrokes == keystroke || old.contains(&e.keystrokes)))
    });
    for k in old.iter().filter(|k| *k != keystroke) {
        user.push(Entry {
            context: context.map(str::to_owned),
            keystrokes: k.clone(),
            action: None,
        });
    }
    user.push(Entry {
        context: context.map(str::to_owned),
        keystrokes: keystroke.to_owned(),
        action: Some(action.to_owned()),
    });
}

/// Undoes the user's changes for `action` in `context`, so the defaults apply again.
pub fn reset(defaults: &[Entry], user: &mut Vec<Entry>, action: &str, context: Option<&str>) {
    let default_keys: Vec<&str> = defaults
        .iter()
        .filter(|e| e.action.as_deref() == Some(action) && e.context.as_deref() == context)
        .map(|e| e.keystrokes.as_str())
        .collect();
    user.retain(|e| {
        let same_context = e.context.as_deref() == context;
        let ours = e.action.as_deref() == Some(action);
        let unbinds_default = e.action.is_none() && default_keys.contains(&e.keystrokes.as_str());
        !(same_context && (ours || unbinds_default))
    });
}

/// The bundled defaults.
pub fn defaults() -> Vec<Entry> {
    parse(DEFAULT_KEYMAP).expect("bundled keymap is valid")
}

/// The user's entries from `<data>/keymap.json` (empty if missing or invalid).
pub fn user_entries(data_dir: &std::path::Path) -> Vec<Entry> {
    std::fs::read_to_string(data_dir.join(USER_FILE))
        .ok()
        .and_then(|s| parse(&s).ok())
        .unwrap_or_default()
}

/// Writes the user's entries as blocks grouped by context (atomic: temp file + rename).
pub fn write_user(data_dir: &std::path::Path, entries: &[Entry]) -> std::io::Result<()> {
    let mut blocks: Vec<(Option<String>, serde_json::Map<String, serde_json::Value>)> = Vec::new();
    for e in entries {
        let value = e
            .action
            .clone()
            .map_or(serde_json::Value::Null, serde_json::Value::String);
        match blocks.iter_mut().find(|(c, _)| *c == e.context) {
            Some((_, map)) => {
                map.insert(e.keystrokes.clone(), value);
            }
            None => {
                let mut map = serde_json::Map::new();
                map.insert(e.keystrokes.clone(), value);
                blocks.push((e.context.clone(), map));
            }
        }
    }
    let json: Vec<serde_json::Value> = blocks
        .into_iter()
        .map(|(context, bindings)| {
            let mut block = serde_json::Map::new();
            if let Some(c) = context {
                block.insert("context".into(), serde_json::Value::String(c));
            }
            block.insert("bindings".into(), serde_json::Value::Object(bindings));
            serde_json::Value::Object(block)
        })
        .collect();
    let mut bytes = serde_json::to_vec_pretty(&json).map_err(std::io::Error::other)?;
    bytes.push(b'\n');
    let path = data_dir.join(USER_FILE);
    let tmp = data_dir.join(format!(".{USER_FILE}.tmp"));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(tmp, path)
}

/// Re-reads the keymap (defaults + user file) and binds it, replacing all bindings.
pub fn reload(data_dir: &std::path::Path, cx: &mut App) {
    let bindings = load(Some(data_dir), cx);
    cx.clear_key_bindings();
    cx.bind_keys(bindings);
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
    fn labels_and_display() {
        let s = Shortcut {
            action: "workspace::JumpToTab1".into(),
            context: None,
            keystrokes: vec![],
        };
        assert_eq!(s.label(), "Jump To Tab 1");
        let s = Shortcut {
            action: "terminal::Copy".into(),
            context: Some("Terminal".into()),
            keystrokes: vec![],
        };
        assert_eq!(s.label(), "Copy (Terminal)");
        assert_eq!(display("cmd-shift-t"), "⇧⌘T");
        assert_eq!(display("cmd-alt-left"), "⌥⌘←");
        assert_eq!(display("cmd--"), "⌘-");
    }

    #[test]
    fn reserved_keys_are_refused() {
        assert!(reserved("cmd-q").is_some());
        assert!(reserved("ctrl-c").is_some());
        assert!(reserved("a").is_some(), "plain keys would stop typing");
        assert!(reserved("shift-x").is_some());
        assert!(reserved("cmd-t").is_none());
        assert!(reserved("f5").is_none());
        assert!(reserved("alt-1").is_none());
    }

    #[test]
    fn rebind_conflict_and_reset() {
        let defaults = parse(
            r#"[{"bindings": {"cmd-t": "w::NewTab", "cmd-k": "w::Palette"}},
                                 {"context": "Terminal", "bindings": {"cmd-c": "t::Copy"}}]"#,
        )
        .unwrap();
        let mut user = Vec::new();
        let merged = merge(defaults.clone(), user.clone());
        assert_eq!(
            conflict(&merged, "cmd-k", "w::NewTab", None)
                .and_then(|e| e.action.clone())
                .as_deref(),
            Some("w::Palette")
        );
        assert!(
            conflict(&merged, "cmd-c", "w::NewTab", None).is_some(),
            "global vs. Terminal still clash"
        );
        assert!(conflict(&merged, "cmd-y", "w::NewTab", None).is_none());

        rebind(&defaults, &mut user, "w::NewTab", None, "cmd-n");
        let merged = merge(defaults.clone(), user.clone());
        let list = shortcuts(&merged);
        let new_tab = list.iter().find(|s| s.action == "w::NewTab").unwrap();
        assert_eq!(new_tab.keystrokes, vec!["cmd-n".to_owned()]);
        assert!(
            merged.iter().all(|e| e.keystrokes != "cmd-t"),
            "the old key is unbound"
        );

        reset(&defaults, &mut user, "w::NewTab", None);
        assert!(user.is_empty());
        let merged = merge(defaults.clone(), user);
        assert!(merged.iter().any(|e| e.keystrokes == "cmd-t"));
    }

    #[test]
    fn user_file_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let entries = parse(r#"[{"bindings": {"cmd-n": "w::NewTab", "cmd-t": null}}, {"context": "Terminal", "bindings": {"cmd-y": "t::Copy"}}]"#).unwrap();
        write_user(dir.path(), &entries).unwrap();
        assert_eq!(user_entries(dir.path()), entries);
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
