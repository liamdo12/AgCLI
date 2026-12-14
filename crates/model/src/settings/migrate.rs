//! Upgrades older `settings.json` layouts to the current one, as JSON values, so keys
//! this version doesn't know are carried along untouched.

use serde_json::{Map, Value, json};

use super::Scrollback;

/// Version written by this build.
pub const CURRENT_VERSION: u32 = 2;

/// Result of reading the `version` key: files without one are version 1.
pub fn file_version(value: &Value) -> u64 {
    value.get("version").and_then(Value::as_u64).unwrap_or(1)
}

/// Brings `value` up to [`CURRENT_VERSION`]. Returns the value and the version it had.
/// Files from a newer version are returned unchanged.
pub fn migrate(value: Value) -> Result<(Value, u64), String> {
    let Value::Object(_) = &value else {
        return Err("settings.json must contain a JSON object ({ … })".into());
    };
    let from = file_version(&value);
    let mut value = value;
    if from < 2 {
        value = v1_to_v2(value);
    }
    Ok((value, from))
}

/// Version 1 was flat: `font_family`, `font_size`, `line_height` (points), `theme`,
/// `shell`, `option_as_meta`, `bell_notifications`, `shell_integration`,
/// `scrollback_lines`. Unknown keys stay at the top level (and get reported).
fn v1_to_v2(value: Value) -> Value {
    let Value::Object(mut old) = value else {
        return value;
    };
    let mut appearance = Map::new();
    let mut general = Map::new();
    let mut keyboard = Map::new();
    let mut notifications = Map::new();
    let mut advanced = Map::new();

    let font_size = old.get("font_size").and_then(Value::as_f64);
    if let Some(v) = old.remove("font_family") {
        appearance.insert("fontFamily".into(), v);
    }
    if let Some(size) = font_size {
        old.remove("font_size");
        appearance.insert("fontSize".into(), json!(size.clamp(9.0, 24.0)));
    }
    if let Some(line_height) = old.remove("line_height").and_then(|v| v.as_f64()) {
        let size = font_size.unwrap_or(13.0).max(1.0);
        // Nearest 0.05 step, inside the slider's range.
        let spacing = ((line_height / size) * 20.0).round() / 20.0;
        appearance.insert("lineSpacing".into(), json!(spacing.clamp(1.0, 2.0)));
    }
    if let Some(v) = old.remove("theme") {
        appearance.insert("theme".into(), v);
    }
    if let Some(v) = old.remove("shell") {
        general.insert("shell".into(), v);
    }
    if let Some(v) = old.remove("option_as_meta") {
        keyboard.insert("optionAsMeta".into(), v);
    }
    if let Some(v) = old.remove("bell_notifications") {
        notifications.insert("bellHidden".into(), v);
    }
    if let Some(v) = old.remove("shell_integration") {
        advanced.insert("shellIntegration".into(), v);
    }
    if let Some(lines) = old.remove("scrollback_lines").and_then(|v| v.as_u64()) {
        let preset = serde_json::to_value(Scrollback::from_lines(lines)).expect("preset serializes");
        advanced.insert("scrollback".into(), preset);
    }

    let mut out = Map::new();
    out.insert("version".into(), json!(2));
    for (name, section) in [
        ("general", general),
        ("appearance", appearance),
        ("keyboard", keyboard),
        ("notifications", notifications),
        ("advanced", advanced),
    ] {
        if !section.is_empty() {
            out.insert(name.into(), Value::Object(section));
        }
    }
    out.extend(old);
    Value::Object(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{OptionAsMeta, Settings};

    /// The exact shape of a real version-1 file written by M7.
    const V1: &str = r#"{
  "font_family": "JetBrains Mono",
  "font_size": 13.0,
  "line_height": 20.0,
  "theme": "dark",
  "shell": null,
  "option_as_meta": "left",
  "bell_notifications": false,
  "shell_integration": true,
  "scrollback_lines": 50000
}"#;

    #[test]
    fn version_one_files_become_version_two() {
        let (value, from) = migrate(serde_json::from_str(V1).unwrap()).unwrap();
        assert_eq!(from, 1);
        assert_eq!(value["version"], 2);
        let s: Settings = serde_json::from_value(value).unwrap();
        let s = s.validate().unwrap();
        assert_eq!(s.appearance.font_family, "JetBrains Mono");
        assert_eq!(s.appearance.line_spacing, 1.55);
        assert_eq!(s.line_height(), 20.0, "the line height stays the same");
        assert_eq!(s.keyboard.option_as_meta, OptionAsMeta::Left);
        assert!(!s.notifications.bell_hidden);
        assert_eq!(s.advanced.scrollback, Scrollback::Lines50k);
        assert_eq!(s.general.shell, None);
    }

    #[test]
    fn unknown_version_one_keys_are_kept() {
        let (value, _) = migrate(json!({"font_size": 30, "mystery": 1})).unwrap();
        assert_eq!(value["mystery"], 1);
        assert_eq!(value["appearance"]["fontSize"], 24.0, "clamped to the new range");
    }

    #[test]
    fn current_and_newer_files_are_left_alone() {
        let v2 = json!({"version": 2, "appearance": {"fontSize": 14}});
        assert_eq!(migrate(v2.clone()).unwrap(), (v2, 2));
        let v9 = json!({"version": 9, "future": true});
        assert_eq!(migrate(v9.clone()).unwrap(), (v9, 9));
        assert!(migrate(json!([1, 2])).is_err());
    }
}
