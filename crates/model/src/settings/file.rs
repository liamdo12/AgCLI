//! Reading and writing `settings.json` without ever losing what the user wrote:
//! problems are reported with a line number, unknown keys are kept, and writes are
//! atomic (temp file + rename) and only touch keys this version knows.

use std::io::Write;
use std::path::Path;

use serde_json::{Map, Value};

use super::Settings;
use super::migrate::{CURRENT_VERSION, migrate};

/// Why `settings.json` could not be used. The last good settings stay in effect.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileProblem {
    pub message: String,
    /// 1-based line in the file, when it can be pointed at.
    pub line: Option<usize>,
    pub column: Option<usize>,
}

impl std::fmt::Display for FileProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (self.line, self.column) {
            (Some(line), Some(col)) => write!(f, "line {line}, column {col}: {}", self.message),
            (Some(line), None) => write!(f, "line {line}: {}", self.message),
            _ => f.write_str(&self.message),
        }
    }
}

/// A successfully read settings file.
#[derive(Clone, Debug, PartialEq)]
pub struct LoadedSettings {
    pub settings: Settings,
    /// The file's JSON after migration; writes merge into it.
    pub document: Value,
    /// The version the file had, if it was migrated from an older one.
    pub migrated_from: Option<u64>,
    /// Keys this version does not know (kept in the file, shown as a warning).
    pub unknown_keys: Vec<String>,
    /// False for files written by a newer AgCLI: we never write over them.
    pub writable: bool,
    /// The file did not exist yet.
    pub missing: bool,
}

/// Reads `settings.json`. A missing or empty file gives the defaults.
pub fn load_settings(path: &Path) -> Result<LoadedSettings, FileProblem> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(LoadedSettings {
                settings: Settings::new(),
                document: Value::Object(Map::new()),
                migrated_from: None,
                unknown_keys: Vec::new(),
                writable: true,
                missing: true,
            });
        }
        Err(e) => return Err(problem(format!("cannot read settings.json: {e}"), None)),
    };
    parse_settings(&text)
}

/// Parses settings text (see [`load_settings`]).
pub fn parse_settings(text: &str) -> Result<LoadedSettings, FileProblem> {
    if text.trim().is_empty() {
        return Ok(LoadedSettings {
            settings: Settings::new(),
            document: Value::Object(Map::new()),
            migrated_from: None,
            unknown_keys: Vec::new(),
            writable: true,
            missing: false,
        });
    }
    let raw: Value = serde_json::from_str(text).map_err(|e| FileProblem {
        message: syntax_message(&e),
        line: Some(e.line()),
        column: Some(e.column()),
    })?;
    let (document, from) = migrate(raw).map_err(|m| problem(m, None))?;
    let settings = deserialize_with_key(&document, text)?;
    let settings = settings.validate().map_err(|message| {
        let line = key_path_in(&message).and_then(|path| line_of_key(text, &path));
        problem(message, line)
    })?;
    Ok(LoadedSettings {
        unknown_keys: unknown_keys(&document),
        settings,
        document,
        migrated_from: (from < u64::from(CURRENT_VERSION)).then_some(from),
        writable: from <= u64::from(CURRENT_VERSION),
        missing: false,
    })
}

fn problem(message: String, line: Option<usize>) -> FileProblem {
    FileProblem {
        message,
        line,
        column: None,
    }
}

fn syntax_message(e: &serde_json::Error) -> String {
    // serde_json appends " at line X column Y"; we show the position separately.
    let text = e.to_string();
    match text.rfind(" at line ") {
        Some(i) => text[..i].to_owned(),
        None => text,
    }
}

/// Deserializes, and on a type error finds the exact `section.key` that is wrong.
fn deserialize_with_key(document: &Value, text: &str) -> Result<Settings, FileProblem> {
    match serde_json::from_value::<Settings>(document.clone()) {
        Ok(settings) => Ok(settings),
        Err(whole) => {
            let Some(top) = document.as_object() else {
                return Err(problem(whole.to_string(), None));
            };
            for (section, value) in top {
                let Some(fields) = value.as_object() else {
                    if let Err(e) = check_one(section, value) {
                        return Err(problem(format!("{section}: {e}"), line_of_key(text, section)));
                    }
                    continue;
                };
                for (key, v) in fields {
                    let mut probe = Map::new();
                    probe.insert(key.clone(), v.clone());
                    let mut doc = Map::new();
                    doc.insert(section.clone(), Value::Object(probe));
                    if let Err(e) = serde_json::from_value::<Settings>(Value::Object(doc)) {
                        let path = format!("{section}.{key}");
                        return Err(problem(format!("{path}: {e}"), line_of_key(text, &path)));
                    }
                }
            }
            Err(problem(whole.to_string(), None))
        }
    }
}

fn check_one(section: &str, value: &Value) -> Result<(), serde_json::Error> {
    let mut doc = Map::new();
    doc.insert(section.to_owned(), value.clone());
    serde_json::from_value::<Settings>(Value::Object(doc)).map(|_| ())
}

/// `appearance.fontSize` mentioned at the start of a validation message.
fn key_path_in(message: &str) -> Option<String> {
    let word = message.split_whitespace().next()?;
    let word = word.trim_end_matches(':');
    word.contains('.').then(|| word.to_owned())
}

/// Line of `"key"` (for `section.key`, the first `"key"` after `"section"`).
fn line_of_key(text: &str, path: &str) -> Option<usize> {
    let mut from = 0;
    for part in path.split('.') {
        let needle = format!("\"{part}\"");
        from += text[from..].find(&needle)?;
        from += needle.len();
    }
    Some(text[..from].matches('\n').count() + 1)
}

/// Keys of `document` that `Settings` does not define (one level into each section).
fn unknown_keys(document: &Value) -> Vec<String> {
    let known = serde_json::to_value(Settings::new()).expect("settings serialize");
    let mut out = Vec::new();
    let (Some(doc), Some(known)) = (document.as_object(), known.as_object()) else {
        return out;
    };
    for (key, value) in doc {
        match known.get(key) {
            None => out.push(key.clone()),
            Some(Value::Object(fields)) => {
                if let Some(obj) = value.as_object() {
                    out.extend(
                        obj.keys()
                            .filter(|k| !fields.contains_key(*k))
                            .map(|k| format!("{key}.{k}")),
                    );
                }
            }
            Some(_) => {}
        }
    }
    out
}

/// Writes `settings` into the file's existing JSON: known keys get our values, unknown
/// keys and the order of existing keys are kept, new keys are appended.
pub fn merge_into(document: &Value, settings: &Settings) -> Value {
    let ours = serde_json::to_value(settings).expect("settings serialize");
    let mut out = document.as_object().cloned().unwrap_or_default();
    if let Value::Object(ours) = ours {
        for (key, value) in ours {
            match (out.get_mut(&key), value) {
                (Some(Value::Object(existing)), Value::Object(fields)) => {
                    for (k, v) in fields {
                        existing.insert(k, v);
                    }
                }
                (_, value) => {
                    out.insert(key, value);
                }
            }
        }
    }
    Value::Object(out)
}

/// Atomically writes `document` (pretty-printed) and returns the bytes written, so the
/// file watcher can recognise its own write.
pub fn write_settings(path: &Path, document: &Value) -> std::io::Result<Vec<u8>> {
    let mut bytes = serde_json::to_vec_pretty(document).map_err(std::io::Error::other)?;
    bytes.push(b'\n');
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(".settings.json.{}.tmp", std::process::id()));
    {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
    }
    std::fs::rename(&tmp, path)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn syntax_errors_point_at_the_line() {
        let err = parse_settings("{\n  \"version\": 2,\n  \"appearance\": {\n    \"fontSize\": 14,,\n  }\n}")
            .unwrap_err();
        assert_eq!(err.line, Some(4));
        assert!(err.column.is_some());
        assert!(!err.message.contains(" at line "));
    }

    #[test]
    fn type_errors_name_the_key_and_line() {
        let text = "{\n  \"version\": 2,\n  \"appearance\": {\n    \"theme\": \"dark\",\n    \"fontSize\": \"big\"\n  }\n}";
        let err = parse_settings(text).unwrap_err();
        assert!(err.message.starts_with("appearance.fontSize"), "{}", err.message);
        assert_eq!(err.line, Some(5));
    }

    #[test]
    fn range_errors_name_the_key_and_line() {
        let text = "{\n  \"version\": 2,\n  \"tabs\": {\n    \"sidebarWidth\": 9000\n  }\n}";
        let err = parse_settings(text).unwrap_err();
        assert!(err.message.contains("tabs.sidebarWidth"));
        assert_eq!(err.line, Some(4));
    }

    #[test]
    fn unknown_keys_are_reported_but_not_fatal() {
        let loaded =
            parse_settings(r#"{"version":2,"appearance":{"fontSize":14,"glow":true},"later":{}}"#).unwrap();
        assert_eq!(loaded.settings.appearance.font_size, 14.0);
        assert_eq!(
            loaded.unknown_keys,
            vec!["appearance.glow".to_owned(), "later".to_owned()]
        );
    }

    #[test]
    fn merge_keeps_unknown_keys_and_order() {
        let doc = json!({"version": 2, "zzz": 1, "appearance": {"glow": true, "fontSize": 12.0}});
        let mut s = Settings::new();
        s.appearance.font_size = 15.0;
        let merged = merge_into(&doc, &s);
        assert_eq!(merged["zzz"], 1);
        assert_eq!(merged["appearance"]["glow"], true);
        assert_eq!(merged["appearance"]["fontSize"], 15.0);
        let keys: Vec<&String> = merged["appearance"].as_object().unwrap().keys().collect();
        assert_eq!(keys[0], "glow", "existing keys keep their place");
        let reread = parse_settings(&serde_json::to_string(&merged).unwrap()).unwrap();
        assert_eq!(reread.settings, s);
    }

    #[test]
    fn newer_files_load_read_only() {
        let loaded = parse_settings(r#"{"version":7,"appearance":{"fontSize":14},"future":1}"#).unwrap();
        assert!(!loaded.writable);
        assert_eq!(loaded.settings.appearance.font_size, 14.0);
    }

    #[test]
    fn writes_are_atomic_and_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let s = Settings::new();
        let bytes = write_settings(&path, &merge_into(&json!({}), &s)).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert_eq!(load_settings(&path).unwrap().settings, s);
        let leftovers = std::fs::read_dir(dir.path()).unwrap().count();
        assert_eq!(leftovers, 1, "no temp file left behind");
    }

    #[test]
    fn missing_and_empty_files_mean_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let loaded = load_settings(&dir.path().join("settings.json")).unwrap();
        assert!(loaded.missing);
        assert_eq!(loaded.settings, Settings::new());
        assert_eq!(parse_settings("  \n").unwrap().settings, Settings::new());
    }

    #[test]
    fn an_invalid_file_is_never_changed_by_loading() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, "{ broken").unwrap();
        assert!(load_settings(&path).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ broken");
    }
}
