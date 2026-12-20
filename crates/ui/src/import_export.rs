//! Files for Settings › Advanced › Export… / Import… (the format itself is
//! `model::vttconfig`): reading the current state, writing an export, backing up before
//! an import, applying it, and undoing the last import byte for byte.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use gpui::App;
use model::vttconfig::{SectionId, Snapshot};
use serde_json::Value;

use crate::settings::Settings;

const BACKUPS: &str = "import-backups";
const LAST: &str = "last";

/// Files an import can change (themes are handled as a folder): the settings file in
/// use (normally `<data>/settings.json`) and the user keymap.
fn files(data: &Path, settings: &Path) -> [(&'static str, PathBuf); 2] {
    [
        ("settings.json", settings.to_path_buf()),
        (crate::keymap::USER_FILE, data.join(crate::keymap::USER_FILE)),
    ]
}

fn themes_dir(data: &Path) -> PathBuf {
    data.join(crate::appearance::THEMES_DIR)
}

fn read_themes(data: &Path) -> BTreeMap<String, Value> {
    crate::appearance::custom_themes(data)
        .into_iter()
        .filter_map(|name| {
            let text = std::fs::read_to_string(themes_dir(data).join(format!("{name}.json"))).ok()?;
            Some((name, serde_json::from_str(&text).ok()?))
        })
        .collect()
}

/// The current state, with `layout` if the window's tabs should be included.
pub fn snapshot(cx: &App, layout: Option<&model::Session>) -> Snapshot {
    let data = crate::store::data_dir();
    let keymap = std::fs::read_to_string(data.join(crate::keymap::USER_FILE))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(Value::Array(Vec::new()));
    Snapshot {
        settings: cx
            .try_global::<Settings>()
            .map(|s| s.0.clone())
            .unwrap_or_default(),
        keymap,
        themes: read_themes(&data),
        claude_files: BTreeMap::new(),
        layout: layout.and_then(|s| serde_json::to_value(s).ok()),
    }
}

/// The bundled shortcuts as keymap JSON (for conflict checks).
pub fn default_keymap() -> Value {
    serde_json::from_str(crate::keymap::DEFAULT_KEYMAP).unwrap_or(Value::Array(Vec::new()))
}

/// `YYYY-MM-DD` for today (UTC), without a date library.
pub fn today() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    let (y, m, d) = civil_from_days((secs / 86_400) as i64);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Days since 1970-01-01 → (year, month, day) (Howard Hinnant's algorithm).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

pub fn default_file_name() -> String {
    format!("vtt-settings-{}.vttconfig", today())
}

/// Writes an export atomically. Returns the paths removed as possible secrets.
pub fn export_to(
    path: &Path,
    snapshot: &Snapshot,
    sections: &[SectionId],
    machine: &str,
) -> std::io::Result<Vec<String>> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let (file, removed) = model::vttconfig::export(
        snapshot,
        sections,
        env!("CARGO_PKG_VERSION"),
        &format!("{}T00:00:00Z", today()),
        machine.trim(),
        home.as_deref(),
    );
    let mut bytes = serde_json::to_vec_pretty(&file).map_err(std::io::Error::other)?;
    bytes.push(b'\n');
    let tmp = path.with_extension("vttconfig.tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(tmp, path)?;
    Ok(removed)
}

/// Copies everything an import can change to `import-backups/<time>/`, with a manifest of
/// which files existed, and remembers it as the last import. Returns its folder.
pub fn backup(data: &Path, settings: &Path) -> std::io::Result<PathBuf> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or_default();
    let dir = data.join(BACKUPS).join(stamp.to_string());
    std::fs::create_dir_all(dir.join("themes"))?;
    let mut existed = serde_json::Map::new();
    for (name, src) in files(data, settings) {
        let present = src.exists();
        if present {
            std::fs::copy(&src, dir.join(name))?;
        }
        existed.insert(name.to_owned(), Value::Bool(present));
    }
    let mut themes = Vec::new();
    for name in crate::appearance::custom_themes(data) {
        let file = format!("{name}.json");
        std::fs::copy(themes_dir(data).join(&file), dir.join("themes").join(&file))?;
        themes.push(Value::String(file));
    }
    let manifest = serde_json::json!({ "files": existed, "themes": themes });
    std::fs::write(
        dir.join("manifest.json"),
        serde_json::to_vec_pretty(&manifest).map_err(std::io::Error::other)?,
    )?;
    std::fs::write(data.join(BACKUPS).join(LAST), dir.to_string_lossy().as_bytes())?;
    Ok(dir)
}

/// The folder of the last import's backup, if it can still be undone.
pub fn last_backup(data: &Path) -> Option<PathBuf> {
    let dir = PathBuf::from(
        std::fs::read_to_string(data.join(BACKUPS).join(LAST))
            .ok()?
            .trim(),
    );
    dir.join("manifest.json").exists().then_some(dir)
}

/// Puts back exactly what the backup holds: files that didn't exist are removed again,
/// and themes added by the import are deleted.
pub fn restore(data: &Path, settings: &Path, backup: &Path) -> std::io::Result<()> {
    let manifest: Value = serde_json::from_slice(&std::fs::read(backup.join("manifest.json"))?)
        .map_err(std::io::Error::other)?;
    for (name, target) in files(data, settings) {
        let existed = manifest["files"][name].as_bool().unwrap_or(false);
        if existed {
            std::fs::copy(backup.join(name), &target)?;
        } else if target.exists() {
            std::fs::remove_file(&target)?;
        }
    }
    let keep: Vec<String> = manifest["themes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect();
    let dir = themes_dir(data);
    for name in crate::appearance::custom_themes(data) {
        let file = format!("{name}.json");
        if !keep.contains(&file) {
            std::fs::remove_file(dir.join(&file))?;
        }
    }
    if !keep.is_empty() {
        std::fs::create_dir_all(&dir)?;
    }
    for file in keep {
        std::fs::copy(backup.join("themes").join(&file), dir.join(&file))?;
    }
    let _ = std::fs::remove_file(data.join(BACKUPS).join(LAST));
    Ok(())
}

/// Writes the imported state (keymap, themes, then settings) and puts it into effect.
pub fn write_state(data: &Path, next: &Snapshot, before: &Snapshot, cx: &mut App) -> std::io::Result<()> {
    if next.keymap != before.keymap {
        let mut bytes = serde_json::to_vec_pretty(&next.keymap).map_err(std::io::Error::other)?;
        bytes.push(b'\n');
        std::fs::write(data.join(crate::keymap::USER_FILE), bytes)?;
    }
    if next.themes != before.themes {
        let dir = themes_dir(data);
        std::fs::create_dir_all(&dir)?;
        for name in before.themes.keys().filter(|n| !next.themes.contains_key(*n)) {
            std::fs::remove_file(dir.join(format!("{name}.json")))?;
        }
        for (name, theme) in &next.themes {
            let mut bytes = serde_json::to_vec_pretty(theme).map_err(std::io::Error::other)?;
            bytes.push(b'\n');
            std::fs::write(dir.join(format!("{name}.json")), bytes)?;
        }
    }
    crate::settings_watch::replace_all(next.settings.clone(), cx)?;
    crate::keymap::reload(data, cx);
    crate::appearance::apply(cx);
    Ok(())
}

/// The settings file in use.
pub fn settings_file(cx: &App) -> PathBuf {
    cx.try_global::<crate::settings::SettingsFile>()
        .map(|f| f.path.clone())
        .unwrap_or_else(|| crate::settings::settings_path(&crate::store::data_dir()))
}

/// After an undo: re-read every file the import touched.
pub fn reload_after_restore(data: &Path, cx: &mut App) {
    let path = settings_file(cx);
    crate::settings_watch::reload_from_disk(&path, cx);
    crate::keymap::reload(data, cx);
    crate::appearance::apply(cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_civil() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_807), (2026, 12, 20));
        assert_eq!(civil_from_days(11_016), (2000, 2, 29));
    }

    #[test]
    fn restore_puts_back_exactly_what_was_there() {
        let data = tempfile::tempdir().unwrap();
        let d = data.path();
        std::fs::write(d.join("settings.json"), "{\"version\": 2}\n").unwrap();
        std::fs::create_dir_all(themes_dir(d)).unwrap();
        std::fs::write(themes_dir(d).join("Mine.json"), "{\"base\":\"dark\"}").unwrap();
        let settings = d.join("settings.json");
        let backup_dir = backup(d, &settings).unwrap();
        assert_eq!(last_backup(d).as_deref(), Some(backup_dir.as_path()));

        // An import changes settings, adds a keymap and a theme, and removes Mine.
        std::fs::write(d.join("settings.json"), "{\"version\": 2, \"x\": 1}\n").unwrap();
        std::fs::write(d.join("keymap.json"), "[]").unwrap();
        std::fs::write(themes_dir(d).join("Theirs.json"), "{}").unwrap();
        std::fs::remove_file(themes_dir(d).join("Mine.json")).unwrap();

        restore(d, &settings, &backup_dir).unwrap();
        assert_eq!(
            std::fs::read_to_string(d.join("settings.json")).unwrap(),
            "{\"version\": 2}\n"
        );
        assert!(
            !d.join("keymap.json").exists(),
            "a file the import created is removed"
        );
        assert_eq!(crate::appearance::custom_themes(d), vec!["Mine".to_owned()]);
        assert!(last_backup(d).is_none(), "only undone once");
    }
}
