//! `.vttconfig`: AgCLI's settings in one file, to back them up or move them to another
//! Mac (Settings › Advanced › Export… / Import…). Pure logic, no files or UI:
//!
//! - [`export`] builds the file from a [`Snapshot`] for the chosen sections, scrubbing
//!   anything that looks like a secret and writing home paths as `~/…`.
//! - [`parse`] validates a whole file before anything is shown, and refuses files from a
//!   newer, incompatible format.
//! - [`plan`] lists every change an import would make ("label: old → new"), with
//!   conflicts and keys this version doesn't know.
//! - [`apply`] builds the new state in memory; the caller writes it only if it succeeds,
//!   so a bad file never partly applies.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Map, Value, json};

use crate::settings::{Claude, GroupPreset, SettingDescriptor, Settings};

pub const FORMAT: &str = "vttconfig";
/// Changes only for incompatible changes; readers accept files up to this version.
pub const FORMAT_VERSION: u64 = 1;
/// Larger files are refused before parsing.
pub const MAX_FILE_BYTES: usize = 5 * 1024 * 1024;

/// One part of the file, with its own checkbox in the dialogs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SectionId {
    Settings,
    Keymap,
    Themes,
    GroupPresets,
    ClaudePanel,
    ClaudeFiles,
    Layout,
}

impl SectionId {
    pub const ALL: [Self; 7] = [
        Self::Settings,
        Self::Keymap,
        Self::Themes,
        Self::GroupPresets,
        Self::ClaudePanel,
        Self::ClaudeFiles,
        Self::Layout,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Settings => "settings",
            Self::Keymap => "keymap",
            Self::Themes => "themes",
            Self::GroupPresets => "groupPresets",
            Self::ClaudePanel => "claudePanel",
            Self::ClaudeFiles => "claudeFiles",
            Self::Layout => "layout",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.key() == key)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Settings => "Terminal settings",
            Self::Keymap => "Keyboard shortcuts",
            Self::Themes => "Custom themes",
            Self::GroupPresets => "Group presets",
            Self::ClaudePanel => "Claude Code panel settings",
            Self::ClaudeFiles => "Claude Code theme and keybindings",
            Self::Layout => "Open tabs and layout",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Settings => "Everything on the Settings screen except presets and the Claude panel.",
            Self::Keymap => "Shortcuts you changed (keymap.json).",
            Self::Themes => "Your themes from the themes folder.",
            Self::GroupPresets => "Named groups with a colour and folder.",
            Self::ClaudePanel => "Panel position, sections and warnings.",
            Self::ClaudeFiles => "Only the files in ~/.claude that AgCLI manages.",
            Self::Layout => "Groups, tab order and folders. Running programs are not saved.",
        }
    }

    /// Checked by default in the export dialog.
    pub fn default_on(self) -> bool {
        !matches!(self, Self::ClaudeFiles | Self::Layout)
    }
}

/// The app's current state, as far as export and import are concerned.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub settings: Settings,
    /// The user's keymap file: an array of `{ context?, bindings: { keys: action|null } }`.
    pub keymap: Value,
    /// User themes by name (the JSON of `themes/<name>.json`).
    pub themes: BTreeMap<String, Value>,
    /// Files in `~/.claude` that AgCLI manages, by relative path.
    pub claude_files: BTreeMap<String, Value>,
    /// The window's session (groups, tabs, layout), if layout is exported or imported.
    pub layout: Option<Value>,
}

/// What a section of the snapshot looks like in the file.
fn section_value(s: &Snapshot, id: SectionId) -> Option<Value> {
    Some(match id {
        SectionId::Settings => {
            let mut v = serde_json::to_value(&s.settings).ok()?;
            let obj = v.as_object_mut()?;
            obj.remove("version");
            obj.remove("claude");
            if let Some(tabs) = obj.get_mut("tabs").and_then(Value::as_object_mut) {
                tabs.remove("groupPresets");
            }
            v
        }
        SectionId::Keymap => s.keymap.clone(),
        SectionId::Themes => serde_json::to_value(&s.themes).ok()?,
        SectionId::GroupPresets => serde_json::to_value(&s.settings.tabs.group_presets).ok()?,
        SectionId::ClaudePanel => serde_json::to_value(&s.settings.claude).ok()?,
        SectionId::ClaudeFiles => {
            if s.claude_files.is_empty() {
                return None;
            }
            serde_json::to_value(&s.claude_files).ok()?
        }
        SectionId::Layout => s.layout.clone()?,
    })
}

/// Bytes a section would take in the file (for the export dialog), or `None` if there is
/// nothing to export for it.
pub fn section_size(s: &Snapshot, id: SectionId) -> Option<usize> {
    section_value(s, id).map(|v| serde_json::to_string_pretty(&v).map_or(0, |t| t.len()))
}

/// Builds the file. Returns it and the paths of anything removed as a possible secret.
pub fn export(
    snapshot: &Snapshot,
    sections: &[SectionId],
    app_version: &str,
    exported_at: &str,
    machine: &str,
    home: Option<&Path>,
) -> (Value, Vec<String>) {
    let mut out = Map::new();
    for id in SectionId::ALL.into_iter().filter(|id| sections.contains(id)) {
        if let Some(v) = section_value(snapshot, id) {
            out.insert(id.key().to_owned(), v);
        }
    }
    let mut body = Value::Object(out);
    let mut removed = Vec::new();
    scrub_secrets(&mut body, "", &mut removed);
    if let Some(home) = home {
        rewrite_paths(&mut body, &|s| shorten_home(s, home));
    }
    let file = json!({
        "format": FORMAT,
        "formatVersion": FORMAT_VERSION,
        "appVersion": app_version,
        "exportedAt": exported_at,
        "machine": machine,
        "sections": body,
    });
    (file, removed)
}

// ---------------------------------------------------------------- secrets

fn secret_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase().replace(['-', '_'], "");
    [
        "token",
        "secret",
        "password",
        "passwd",
        "apikey",
        "auth",
        "credential",
        "bearer",
        "cookie",
        "privatekey",
    ]
    .iter()
    .any(|w| k.contains(w))
}

/// Shannon entropy per character.
fn entropy(s: &str) -> f64 {
    let mut counts = BTreeMap::new();
    for c in s.chars() {
        *counts.entry(c).or_insert(0usize) += 1;
    }
    let n = s.chars().count() as f64;
    counts
        .values()
        .map(|&c| {
            let p = c as f64 / n;
            -p * p.log2()
        })
        .sum()
}

/// Strings that look like API keys, tokens or JWTs.
pub fn looks_like_secret(s: &str) -> bool {
    let t = s.trim();
    let prefixes = [
        "sk-",
        "sk_live_",
        "ghp_",
        "gho_",
        "ghu_",
        "ghs_",
        "github_pat_",
        "xoxb-",
        "xoxp-",
        "xoxa-",
        "AKIA",
        "ASIA",
        "AIza",
        "glpat-",
    ];
    if prefixes.iter().any(|p| t.starts_with(p)) && t.len() >= 12 {
        return true;
    }
    let jwt = t.starts_with("eyJ") && t.matches('.').count() == 2 && t.len() > 30;
    let opaque = t.len() >= 32
        && !t.contains(['/', ' ', '\\'])
        && t.chars().any(|c| c.is_ascii_digit())
        && t.chars().any(|c| c.is_ascii_alphabetic())
        && entropy(t) >= 4.2;
    jwt || opaque || t.contains("-----BEGIN")
}

/// Removes values whose key or content looks secret; records their paths.
pub fn scrub_secrets(v: &mut Value, path: &str, removed: &mut Vec<String>) {
    match v {
        Value::Object(map) => {
            let keys: Vec<String> = map.keys().cloned().collect();
            for k in keys {
                let p = if path.is_empty() {
                    k.clone()
                } else {
                    format!("{path}.{k}")
                };
                let drop = secret_key(&k) && !matches!(map.get(&k), Some(Value::Bool(_)) | Some(Value::Null))
                    || map.get(&k).and_then(Value::as_str).is_some_and(looks_like_secret);
                if drop {
                    map.remove(&k);
                    removed.push(p);
                } else if let Some(child) = map.get_mut(&k) {
                    scrub_secrets(child, &p, removed);
                }
            }
        }
        Value::Array(items) => {
            let mut index = 0;
            items.retain_mut(|item| {
                let p = format!("{path}[{index}]");
                index += 1;
                if item.as_str().is_some_and(looks_like_secret) {
                    removed.push(p);
                    return false;
                }
                scrub_secrets(item, &p, removed);
                true
            });
        }
        _ => {}
    }
}

fn rewrite_paths(v: &mut Value, f: &dyn Fn(&str) -> Option<String>) {
    match v {
        Value::String(s) => {
            if let Some(new) = f(s) {
                *s = new;
            }
        }
        Value::Object(map) => map.values_mut().for_each(|c| rewrite_paths(c, f)),
        Value::Array(items) => items.iter_mut().for_each(|c| rewrite_paths(c, f)),
        _ => {}
    }
}

fn shorten_home(s: &str, home: &Path) -> Option<String> {
    let home = home.to_str()?;
    if s == home {
        Some("~".into())
    } else {
        s.strip_prefix(&format!("{home}/"))
            .map(|rest| format!("~/{rest}"))
    }
}

fn expand_home(s: &str, home: &Path) -> Option<String> {
    let home = home.to_str()?;
    if s == "~" {
        Some(home.to_owned())
    } else {
        s.strip_prefix("~/").map(|rest| format!("{home}/{rest}"))
    }
}

// ---------------------------------------------------------------- reading

/// The header shown above the import preview.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    pub format_version: u64,
    pub app_version: String,
    pub exported_at: String,
    pub machine: String,
}

/// A validated file.
#[derive(Clone, Debug, PartialEq)]
pub struct Parsed {
    pub header: Header,
    pub sections: BTreeMap<SectionId, Value>,
    /// Sections this version doesn't know (from a newer AgCLI); skipped.
    pub unknown_sections: Vec<String>,
}

/// Reads and checks a whole file. Nothing in it is used unless this succeeds.
pub fn parse(text: &str, home: Option<&Path>) -> Result<Parsed, String> {
    if text.len() > MAX_FILE_BYTES {
        return Err("The file is larger than 5 MB; it is not an AgCLI settings file.".into());
    }
    let v: Value = serde_json::from_str(text).map_err(|e| format!("The file is not valid JSON ({e})."))?;
    let obj = v.as_object().ok_or("The file is not an AgCLI settings file.")?;
    if obj.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err("The file is not an AgCLI settings file (no \"format\": \"vttconfig\").".into());
    }
    let version = obj
        .get("formatVersion")
        .and_then(Value::as_u64)
        .ok_or("The file has no valid formatVersion.")?;
    if version > FORMAT_VERSION {
        return Err(format!(
            "This file was made by a newer AgCLI (format {version}). Update AgCLI to import it."
        ));
    }
    let text_of = |k: &str| obj.get(k).and_then(Value::as_str).unwrap_or_default().to_owned();
    let header = Header {
        format_version: version,
        app_version: text_of("appVersion"),
        exported_at: text_of("exportedAt"),
        machine: text_of("machine"),
    };
    let body = obj
        .get("sections")
        .and_then(Value::as_object)
        .ok_or("The file has no sections.")?;
    let mut sections = BTreeMap::new();
    let mut unknown_sections = Vec::new();
    for (key, value) in body {
        let Some(id) = SectionId::from_key(key) else {
            unknown_sections.push(key.clone());
            continue;
        };
        let mut value = value.clone();
        if let Some(home) = home {
            rewrite_paths(&mut value, &|s| expand_home(s, home));
        }
        validate_section(id, &value).map_err(|e| format!("{}: {e}", id.label()))?;
        sections.insert(id, value);
    }
    Ok(Parsed {
        header,
        sections,
        unknown_sections,
    })
}

fn validate_section(id: SectionId, v: &Value) -> Result<(), String> {
    match id {
        SectionId::Settings => {
            let obj = v.as_object().ok_or("must be an object")?;
            // Unknown sections and keys (from a newer version) are skipped, not errors.
            let known = serde_json::to_value(Settings::new()).map_err(|e| e.to_string())?;
            let mut base = known.clone();
            overlay(&mut base, &Value::Object(obj.clone()), &known);
            let settings: Settings = serde_json::from_value(base).map_err(|e| e.to_string())?;
            settings.validate().map(|_| ())
        }
        SectionId::Keymap => {
            let blocks = v.as_array().ok_or("must be a list of keymap blocks")?;
            for b in blocks {
                let bindings = b
                    .get("bindings")
                    .and_then(Value::as_object)
                    .ok_or("a block has no bindings")?;
                if bindings.values().any(|a| !(a.is_string() || a.is_null())) {
                    return Err("a binding is not an action name or null".into());
                }
            }
            Ok(())
        }
        SectionId::Themes | SectionId::ClaudeFiles => {
            let obj = v.as_object().ok_or("must be an object")?;
            if obj
                .keys()
                .any(|k| k.contains('/') && id == SectionId::Themes || k.contains("..") || k.starts_with('/'))
            {
                return Err("a name contains a path".into());
            }
            Ok(())
        }
        SectionId::GroupPresets => {
            let presets: Vec<GroupPreset> = serde_json::from_value(v.clone()).map_err(|e| e.to_string())?;
            if presets.iter().any(|p| p.name.trim().is_empty()) {
                return Err("a preset has no name".into());
            }
            Ok(())
        }
        SectionId::ClaudePanel => {
            let mut s = Settings::new();
            s.claude = serde_json::from_value::<Claude>(v.clone()).map_err(|e| e.to_string())?;
            s.validate().map(|_| ())
        }
        SectionId::Layout => {
            let session: crate::Session = serde_json::from_value(v.clone()).map_err(|e| e.to_string())?;
            session.check()
        }
    }
}

// ---------------------------------------------------------------- planning

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Change only the values that differ in the checked sections.
    Merge,
    /// The checked sections become the file's (everything else in them goes to defaults).
    Replace,
}

/// One line of the change list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub label: String,
    pub old: String,
    pub new: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SectionPlan {
    pub changes: Vec<Change>,
    /// What happens where the file and the current state disagree in a way that matters.
    pub conflicts: Vec<String>,
    /// Keys from a newer version; skipped.
    pub unknown_keys: Vec<String>,
}

impl SectionPlan {
    /// "5 changes", "+2 new", "Already the same".
    pub fn summary(&self) -> String {
        let added = self.changes.iter().filter(|c| c.old == "—").count();
        let changed = self.changes.len() - added;
        match (changed, added) {
            (0, 0) => "Already the same".into(),
            (0, a) => format!("+{a} new"),
            (c, 0) => format!("{c} change{}", if c == 1 { "" } else { "s" }),
            (c, a) => format!("{c} change{}, +{a} new", if c == 1 { "" } else { "s" }),
        }
    }
}

fn show(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => "none".into(),
        other => other.to_string(),
    }
}

/// Every change importing `parsed` would make, per section in the file.
pub fn plan(
    current: &Snapshot,
    parsed: &Parsed,
    mode: Mode,
    default_keymap: &Value,
) -> BTreeMap<SectionId, SectionPlan> {
    let next = apply(
        current,
        parsed,
        mode,
        &parsed.sections.keys().copied().collect::<Vec<_>>(),
    );
    let mut out = BTreeMap::new();
    for (&id, file_value) in &parsed.sections {
        let mut p = SectionPlan::default();
        match id {
            SectionId::Settings | SectionId::ClaudePanel => {
                let before = serde_json::to_value(&current.settings).unwrap_or_default();
                let after = next
                    .as_ref()
                    .map(|n| serde_json::to_value(&n.settings).unwrap_or_default())
                    .unwrap_or_default();
                let prefix = if id == SectionId::ClaudePanel {
                    Some("claude")
                } else {
                    None
                };
                diff_settings(&before, &after, prefix, &mut p.changes);
                p.unknown_keys = unknown_setting_keys(file_value, prefix);
            }
            SectionId::Keymap => {
                let before = flatten_keymap(&current.keymap);
                let after = next
                    .as_ref()
                    .map(|n| flatten_keymap(&n.keymap))
                    .unwrap_or_default();
                for (k, a) in &after {
                    if before.get(k) != Some(a) {
                        p.changes.push(Change {
                            label: key_label(k),
                            old: before.get(k).cloned().unwrap_or_else(|| "—".into()),
                            new: a.clone(),
                        });
                    }
                }
                for (k, a) in &before {
                    if !after.contains_key(k) {
                        p.changes.push(Change {
                            label: key_label(k),
                            old: a.clone(),
                            new: "default".into(),
                        });
                    }
                }
                let defaults = flatten_keymap(default_keymap);
                for (k, a) in flatten_keymap(file_value) {
                    let current_action = before.get(&k).or_else(|| defaults.get(&k));
                    if let Some(old) = current_action.filter(|old| **old != a && a != "none") {
                        p.conflicts.push(format!(
                            "{} runs {old} now; it will run {a} instead.",
                            key_label(&k)
                        ));
                    }
                }
            }
            SectionId::Themes | SectionId::ClaudeFiles => {
                let (before, after) = match id {
                    SectionId::Themes => (
                        &current.themes,
                        next.as_ref().map(|n| n.themes.clone()).unwrap_or_default(),
                    ),
                    _ => (
                        &current.claude_files,
                        next.as_ref().map(|n| n.claude_files.clone()).unwrap_or_default(),
                    ),
                };
                for (name, v) in &after {
                    match before.get(name) {
                        None => p.changes.push(Change {
                            label: name.clone(),
                            old: "—".into(),
                            new: "added".into(),
                        }),
                        Some(old) if old != v => {
                            p.changes.push(Change {
                                label: name.clone(),
                                old: "yours".into(),
                                new: "the file's".into(),
                            });
                            p.conflicts
                                .push(format!("“{name}” exists; the file's version replaces it."));
                        }
                        _ => {}
                    }
                }
                for name in before.keys().filter(|n| !after.contains_key(*n)) {
                    p.changes.push(Change {
                        label: name.clone(),
                        old: "yours".into(),
                        new: "removed".into(),
                    });
                }
            }
            SectionId::GroupPresets => {
                let before = &current.settings.tabs.group_presets;
                let file: Vec<GroupPreset> = serde_json::from_value(file_value.clone()).unwrap_or_default();
                let after = next
                    .as_ref()
                    .map(|n| n.settings.tabs.group_presets.clone())
                    .unwrap_or_default();
                for preset in &after {
                    if !before.contains(preset) {
                        p.changes.push(Change {
                            label: preset.name.clone(),
                            old: "—".into(),
                            new: format!("{:?}", preset.color).to_lowercase(),
                        });
                    }
                }
                for preset in before.iter().filter(|b| !after.iter().any(|a| a.name == b.name)) {
                    p.changes.push(Change {
                        label: preset.name.clone(),
                        old: "yours".into(),
                        new: "removed".into(),
                    });
                }
                if mode == Mode::Merge {
                    for f in &file {
                        if before.iter().any(|b| b.name == f.name && b != f) {
                            p.conflicts.push(format!(
                                "A preset named “{}” exists; the imported one is added as “{} (imported)”.",
                                f.name, f.name
                            ));
                        }
                    }
                }
            }
            SectionId::Layout => {
                let tabs = file_value
                    .get("tabs")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len);
                let groups = file_value
                    .get("groups")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len);
                p.changes.push(Change {
                    label: "New window".into(),
                    old: "—".into(),
                    new: format!(
                        "{tabs} tab{} in {groups} group{}",
                        if tabs == 1 { "" } else { "s" },
                        if groups == 1 { "" } else { "s" }
                    ),
                });
            }
        }
        out.insert(id, p);
    }
    out
}

fn diff_settings(before: &Value, after: &Value, only: Option<&str>, out: &mut Vec<Change>) {
    let (Some(b), Some(a)) = (before.as_object(), after.as_object()) else {
        return;
    };
    for (section, fields) in a {
        if section == "version"
            || only.is_some_and(|o| o != section)
            || (only.is_none() && section == "claude")
        {
            continue;
        }
        let Some(fields) = fields.as_object() else {
            continue;
        };
        for (key, new) in fields {
            if only.is_none() && section == "tabs" && key == "groupPresets" {
                continue;
            }
            let old = b
                .get(section)
                .and_then(|s| s.get(key))
                .cloned()
                .unwrap_or(Value::Null);
            if &old != new {
                let path = format!("{section}.{key}");
                let label = SettingDescriptor::find(&path).map_or(path.clone(), |d| d.label.to_owned());
                out.push(Change {
                    label,
                    old: show(&old),
                    new: show(new),
                });
            }
        }
    }
}

fn unknown_setting_keys(file: &Value, only: Option<&str>) -> Vec<String> {
    let known = serde_json::to_value(Settings::new()).unwrap_or_default();
    let mut out = Vec::new();
    let check = |section: &str, fields: &Map<String, Value>, out: &mut Vec<String>| {
        let known_fields = known.get(section).and_then(Value::as_object);
        for k in fields.keys() {
            if known_fields.is_none_or(|kf| !kf.contains_key(k)) {
                out.push(format!("{section}.{k}"));
            }
        }
    };
    match (only, file.as_object()) {
        (Some(section), Some(fields)) => check(section, fields, &mut out),
        (None, Some(obj)) => {
            for (section, fields) in obj {
                match fields.as_object() {
                    Some(f) if known.get(section).is_some() => check(section, f, &mut out),
                    _ => out.push(section.clone()),
                }
            }
        }
        _ => {}
    }
    out
}

/// `(context, keystroke)` → action ("none" for an unbinding).
fn flatten_keymap(v: &Value) -> BTreeMap<(String, String), String> {
    let mut out = BTreeMap::new();
    for block in v.as_array().into_iter().flatten() {
        let context = block
            .get("context")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        for (k, a) in block
            .get("bindings")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
        {
            out.insert(
                (context.clone(), k.clone()),
                a.as_str().unwrap_or("none").to_owned(),
            );
        }
    }
    out
}

fn key_label((context, keys): &(String, String)) -> String {
    if context.is_empty() {
        keys.clone()
    } else {
        format!("{keys} ({context})")
    }
}

fn unflatten_keymap(map: &BTreeMap<(String, String), String>) -> Value {
    let mut blocks: Vec<(String, Map<String, Value>)> = Vec::new();
    for ((context, keys), action) in map {
        let value = if action == "none" {
            Value::Null
        } else {
            Value::String(action.clone())
        };
        match blocks.iter_mut().find(|(c, _)| c == context) {
            Some((_, m)) => {
                m.insert(keys.clone(), value);
            }
            None => {
                let mut m = Map::new();
                m.insert(keys.clone(), value);
                blocks.push((context.clone(), m));
            }
        }
    }
    Value::Array(
        blocks
            .into_iter()
            .map(|(context, bindings)| {
                let mut b = Map::new();
                if !context.is_empty() {
                    b.insert("context".into(), Value::String(context));
                }
                b.insert("bindings".into(), Value::Object(bindings));
                Value::Object(b)
            })
            .collect(),
    )
}

// ---------------------------------------------------------------- applying

/// Overlays `file` (an object of objects) onto `base`, one level deep, skipping keys the
/// target struct doesn't know.
fn overlay(base: &mut Value, file: &Value, known: &Value) {
    let (Some(base), Some(file), Some(known)) = (base.as_object_mut(), file.as_object(), known.as_object())
    else {
        return;
    };
    for (k, v) in file {
        let Some(known_child) = known.get(k) else { continue };
        match (base.get_mut(k), v, known_child) {
            (Some(b @ Value::Object(_)), Value::Object(_), Value::Object(_)) => overlay(b, v, known_child),
            _ => {
                base.insert(k.clone(), v.clone());
            }
        }
    }
}

/// The state after importing the `selected` sections. Fails (changing nothing) if the
/// result isn't valid.
pub fn apply(
    current: &Snapshot,
    parsed: &Parsed,
    mode: Mode,
    selected: &[SectionId],
) -> Result<Snapshot, String> {
    let mut next = current.clone();
    let known = serde_json::to_value(Settings::new()).map_err(|e| e.to_string())?;
    for (&id, file) in parsed.sections.iter().filter(|(id, _)| selected.contains(id)) {
        match id {
            SectionId::Settings => {
                let mut base = match mode {
                    Mode::Merge => serde_json::to_value(&next.settings),
                    Mode::Replace => serde_json::to_value(Settings::new()),
                }
                .map_err(|e| e.to_string())?;
                // Presets and the Claude panel are their own sections.
                let keep_presets =
                    serde_json::to_value(&next.settings.tabs.group_presets).map_err(|e| e.to_string())?;
                let keep_claude = serde_json::to_value(&next.settings.claude).map_err(|e| e.to_string())?;
                let mut file = file.clone();
                if let Some(obj) = file.as_object_mut() {
                    obj.remove("claude");
                    obj.remove("version");
                    if let Some(tabs) = obj.get_mut("tabs").and_then(Value::as_object_mut) {
                        tabs.remove("groupPresets");
                    }
                }
                overlay(&mut base, &file, &known);
                base["tabs"]["groupPresets"] = keep_presets;
                base["claude"] = keep_claude;
                let settings: Settings = serde_json::from_value(base).map_err(|e| e.to_string())?;
                next.settings = settings.validate()?;
            }
            SectionId::ClaudePanel => {
                let mut base = match mode {
                    Mode::Merge => serde_json::to_value(&next.settings.claude),
                    Mode::Replace => serde_json::to_value(Claude::default()),
                }
                .map_err(|e| e.to_string())?;
                overlay(&mut base, file, &known["claude"]);
                next.settings.claude = serde_json::from_value(base).map_err(|e| e.to_string())?;
                next.settings = next.settings.clone().validate()?;
            }
            SectionId::GroupPresets => {
                let file: Vec<GroupPreset> =
                    serde_json::from_value(file.clone()).map_err(|e| e.to_string())?;
                next.settings.tabs.group_presets = match mode {
                    Mode::Replace => file,
                    Mode::Merge => {
                        let mut list = next.settings.tabs.group_presets.clone();
                        for mut f in file {
                            match list.iter().find(|p| p.name == f.name) {
                                Some(existing) if *existing == f => {}
                                Some(_) => {
                                    f.name = format!("{} (imported)", f.name);
                                    if !list.iter().any(|p| p.name == f.name) {
                                        list.push(f);
                                    }
                                }
                                None => list.push(f),
                            }
                        }
                        list
                    }
                };
            }
            SectionId::Keymap => {
                let mut map = match mode {
                    Mode::Merge => flatten_keymap(&next.keymap),
                    Mode::Replace => BTreeMap::new(),
                };
                map.extend(flatten_keymap(file));
                next.keymap = unflatten_keymap(&map);
            }
            SectionId::Themes | SectionId::ClaudeFiles => {
                let file: BTreeMap<String, Value> =
                    serde_json::from_value(file.clone()).map_err(|e| e.to_string())?;
                let target = if id == SectionId::Themes {
                    &mut next.themes
                } else {
                    &mut next.claude_files
                };
                if mode == Mode::Replace {
                    target.clear();
                }
                target.extend(file);
            }
            // Opened in a new window by the caller; nothing existing changes.
            SectionId::Layout => next.layout = Some(file.clone()),
        }
    }
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::GroupColor;

    fn snapshot() -> Snapshot {
        let mut settings = Settings::new();
        settings.appearance.font_size = 15.0;
        settings.general.shell = Some("/Users/me/bin/fish".into());
        settings.tabs.group_presets.push(GroupPreset {
            name: "API".into(),
            color: GroupColor::Green,
            folder: Some("/Users/me/Work/api".into()),
        });
        let mut themes = BTreeMap::new();
        themes.insert(
            "Nord".into(),
            json!({"base": "dark", "colors": {"accent": "#88C0D0"}}),
        );
        Snapshot {
            settings,
            keymap: json!([{"bindings": {"cmd-n": "workspace::NewTab", "cmd-t": null}}]),
            themes,
            ..Snapshot::default()
        }
    }

    fn export_text(s: &Snapshot, sections: &[SectionId]) -> String {
        let (file, _) = export(
            s,
            sections,
            "0.2.0",
            "2026-12-20T10:00:00+07:00",
            "",
            Some(Path::new("/Users/me")),
        );
        serde_json::to_string_pretty(&file).unwrap()
    }

    #[test]
    fn round_trip_gives_identical_settings() {
        let s = snapshot();
        let text = export_text(&s, &SectionId::ALL);
        assert!(text.contains("\"~/bin/fish\""), "home paths are written as ~/…");
        let parsed = parse(&text, Some(Path::new("/Users/me"))).unwrap();
        let fresh = Snapshot {
            settings: Settings::new(),
            ..Snapshot::default()
        };
        let back = apply(&fresh, &parsed, Mode::Replace, &SectionId::ALL).unwrap();
        assert_eq!(back.settings, s.settings);
        assert_eq!(back.themes, s.themes);
        assert_eq!(flatten_keymap(&back.keymap), flatten_keymap(&s.keymap));
    }

    #[test]
    fn merge_keeps_other_values_and_replace_resets_them() {
        let mut theirs = Settings::new();
        theirs.appearance.cursor_shape = crate::settings::CursorShape::Bar;
        let file_snapshot = Snapshot {
            settings: theirs,
            ..Snapshot::default()
        };
        let mut text_value: Value =
            serde_json::from_str(&export_text(&file_snapshot, &[SectionId::Settings])).unwrap();
        // Only cursorShape in the file's appearance section.
        text_value["sections"]["settings"] = json!({"appearance": {"cursorShape": "bar"}});
        let parsed = parse(&text_value.to_string(), None).unwrap();
        let mine = snapshot();
        let merged = apply(&mine, &parsed, Mode::Merge, &[SectionId::Settings]).unwrap();
        assert_eq!(
            merged.settings.appearance.font_size, 15.0,
            "merge keeps my other values"
        );
        assert_eq!(
            merged.settings.appearance.cursor_shape,
            crate::settings::CursorShape::Bar
        );
        let replaced = apply(&mine, &parsed, Mode::Replace, &[SectionId::Settings]).unwrap();
        assert_eq!(
            replaced.settings.appearance.font_size, 13.0,
            "replace resets the rest of the section"
        );
        assert_eq!(
            replaced.settings.tabs.group_presets, mine.settings.tabs.group_presets,
            "other sections stay"
        );
        let plans = plan(&mine, &parsed, Mode::Merge, &json!([]));
        assert_eq!(plans[&SectionId::Settings].changes.len(), 1);
        assert_eq!(plans[&SectionId::Settings].changes[0].label, "Cursor shape");
    }

    #[test]
    fn conflicts_are_reported() {
        let mine = snapshot();
        let file = json!({
            "format": "vttconfig", "formatVersion": 1,
            "sections": {
                "keymap": [{"bindings": {"cmd-k": "workspace::NewTab"}}],
                "groupPresets": [{"name": "API", "color": "red"}]
            }
        });
        let parsed = parse(&file.to_string(), None).unwrap();
        let defaults = json!([{"bindings": {"cmd-k": "workspace::OpenPalette"}}]);
        let plans = plan(&mine, &parsed, Mode::Merge, &defaults);
        assert!(plans[&SectionId::Keymap].conflicts[0].contains("OpenPalette"));
        assert!(plans[&SectionId::GroupPresets].conflicts[0].contains("API (imported)"));
        let next = apply(&mine, &parsed, Mode::Merge, &[SectionId::GroupPresets]).unwrap();
        let names: Vec<&str> = next
            .settings
            .tabs
            .group_presets
            .iter()
            .map(|p| p.name.as_str())
            .collect();
        assert_eq!(names, vec!["API", "API (imported)"]);
    }

    #[test]
    fn unknown_keys_are_skipped_and_listed() {
        let file = json!({
            "format": "vttconfig", "formatVersion": 1,
            "sections": {"settings": {"appearance": {"fontSize": 14, "glow": true}, "future": {"x": 1}}, "newThing": {}}
        });
        let parsed = parse(&file.to_string(), None).unwrap();
        assert_eq!(parsed.unknown_sections, vec!["newThing".to_owned()]);
        let mine = snapshot();
        let plans = plan(&mine, &parsed, Mode::Merge, &json!([]));
        assert_eq!(
            plans[&SectionId::Settings].unknown_keys,
            vec!["appearance.glow".to_owned(), "future".to_owned()]
        );
        let next = apply(&mine, &parsed, Mode::Merge, &[SectionId::Settings]).unwrap();
        assert_eq!(next.settings.appearance.font_size, 14.0);
    }

    #[test]
    fn newer_format_and_broken_files_are_refused() {
        let newer = json!({"format": "vttconfig", "formatVersion": 2, "sections": {}});
        assert!(
            parse(&newer.to_string(), None)
                .unwrap_err()
                .contains("newer AgCLI (format 2)")
        );
        assert!(parse("{ nope", None).is_err());
        assert!(parse("[]", None).is_err());
        assert!(parse(r#"{"format":"other","formatVersion":1,"sections":{}}"#, None).is_err());
        let bad_value = json!({"format": "vttconfig", "formatVersion": 1, "sections": {"settings": {"appearance": {"fontSize": 99}}}});
        assert!(
            parse(&bad_value.to_string(), None).is_err(),
            "out-of-range values refuse the whole file"
        );
        let hostile =
            json!({"format": "vttconfig", "formatVersion": 1, "sections": {"themes": {"../../evil": {}}}});
        assert!(
            parse(&hostile.to_string(), None).is_err(),
            "names can't escape the themes folder"
        );
        assert!(parse(&"x".repeat(MAX_FILE_BYTES + 1), None).is_err());
    }

    #[test]
    fn secrets_are_never_exported() {
        let mut s = snapshot();
        s.themes.insert("Leaky".into(), json!({
            "base": "dark",
            "apiKey": "abc",
            "colors": {"accent": "#112233"},
            "note": "sk-ant-api03-AbCdEfGhIjKlMnOpQrStUvWxYz0123456789",
            "jwt": "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U",
            "list": ["ghp_0123456789abcdefghijklmnopqrstuvwxyz", "fine"]
        }));
        let text = export_text(&s, &SectionId::ALL);
        for leaked in ["sk-ant", "eyJhbGci", "ghp_", "apiKey"] {
            assert!(!text.contains(leaked), "{leaked} leaked into the export");
        }
        assert!(
            text.contains("#112233") && text.contains("\"fine\""),
            "ordinary values stay"
        );
        assert!(!looks_like_secret("/Users/me/Work/some/long/path/to/project"));
        assert!(!looks_like_secret("JetBrains Mono"));
    }

    #[test]
    fn summaries() {
        let mut p = SectionPlan::default();
        assert_eq!(p.summary(), "Already the same");
        p.changes.push(Change {
            label: "a".into(),
            old: "1".into(),
            new: "2".into(),
        });
        p.changes.push(Change {
            label: "b".into(),
            old: "—".into(),
            new: "added".into(),
        });
        assert_eq!(p.summary(), "1 change, +1 new");
    }
}
