//! `session.json`: every window's groups, tabs and layout.
//!
//! Writes are atomic: the new file is written to a temporary file in the same folder,
//! flushed to disk and renamed over `session.json`; the previous version is kept as
//! `session.json.bak`. Loading falls back to the backup, then to a fresh session, and
//! moves an unreadable file aside instead of deleting it.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::ids::IdGen;
use crate::session::Session;

pub const FILE_NAME: &str = "session.json";
const BACKUP_NAME: &str = "session.json.bak";
const TEMP_NAME: &str = "session.json.tmp";
const VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionFile {
    pub version: u32,
    /// One entry per window, front-most first.
    pub windows: Vec<Session>,
}

impl SessionFile {
    pub fn new(windows: Vec<Session>) -> Self {
        Self {
            version: VERSION,
            windows,
        }
    }

    fn max_id(&self) -> u64 {
        self.windows.iter().map(Session::max_id).max().unwrap_or(0)
    }
}

/// Writes `file` atomically into `dir` (created if missing).
pub fn save_session_file(dir: &Path, file: &SessionFile) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let json = serde_json::to_vec_pretty(file).map_err(io::Error::other)?;
    let temp = dir.join(TEMP_NAME);
    {
        let mut out = fs::File::create(&temp)?;
        out.write_all(&json)?;
        out.sync_all()?;
    }
    let current = dir.join(FILE_NAME);
    if current.exists() {
        // Keep the last good version. If we crash between these renames, loading
        // finds no session.json and uses the backup.
        fs::rename(&current, dir.join(BACKUP_NAME))?;
    }
    fs::rename(&temp, &current)?;
    if let Ok(d) = fs::File::open(dir) {
        let _ = d.sync_all();
    }
    Ok(())
}

/// Where a loaded session came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadSource {
    Primary,
    Backup,
    /// Nothing usable on disk; a fresh session.
    Fresh,
}

#[derive(Debug)]
pub struct Loaded {
    pub file: SessionFile,
    pub ids: IdGen,
    pub source: LoadSource,
}

/// Loads the session file from `dir`, repairing any broken invariant. Never fails:
/// unreadable files are moved aside and a fresh session in `default_cwd` is returned.
pub fn load_session_file(dir: &Path, default_cwd: PathBuf) -> Loaded {
    let candidates = [
        (dir.join(FILE_NAME), LoadSource::Primary),
        (dir.join(BACKUP_NAME), LoadSource::Backup),
    ];
    for (path, source) in candidates {
        match read(&path) {
            Ok(Some(mut file)) => {
                let mut ids = IdGen::after(file.max_id());
                for window in &mut file.windows {
                    if window.repair(&mut ids, default_cwd.clone()) {
                        tracing::warn!(path = %path.display(), "repaired session window");
                    }
                }
                if !file.windows.is_empty() {
                    return Loaded { file, ids, source };
                }
            }
            Ok(None) => {}
            Err(error) => {
                let aside = dir.join(format!("session.corrupt-{}.json", unix_time()));
                tracing::warn!(path = %path.display(), %error, aside = %aside.display(), "unreadable session file");
                let _ = fs::rename(&path, aside);
            }
        }
    }
    let mut ids = IdGen::default();
    let file = SessionFile::new(vec![Session::new(&mut ids, default_cwd)]);
    Loaded {
        file,
        ids,
        source: LoadSource::Fresh,
    }
}

/// `Ok(None)` if the file does not exist.
fn read(path: &Path) -> Result<Option<SessionFile>, String> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    let file: SessionFile = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if file.version > VERSION {
        return Err(format!("written by a newer version ({})", file.version));
    }
    Ok(Some(file))
}

fn unix_time() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::Command;
    use crate::session::{Group, GroupColor};

    fn sample() -> SessionFile {
        let mut ids = IdGen::default();
        let mut s = Session::new(&mut ids, "/home/me".into());
        s.apply(
            Command::NewTab {
                group: None,
                cwd: "/tmp".into(),
                after: None,
            },
            &mut ids,
        )
        .unwrap();
        let g = ids.group();
        s.groups.push(Group {
            id: g,
            name: "api".into(),
            color: GroupColor::Purple,
            cwd: "/srv".into(),
            collapsed: true,
        });
        s.tabs[0].group = Some(g);
        s.tabs[0].title = "server".into();
        s.layout.ratios.columns = 0.3;
        assert_eq!(s.check(), Ok(()));
        SessionFile::new(vec![s])
    }

    #[test]
    fn round_trip_keeps_groups_order_titles_cwd_and_layout() {
        let dir = tempfile::tempdir().unwrap();
        let file = sample();
        save_session_file(dir.path(), &file).unwrap();
        let loaded = load_session_file(dir.path(), "/".into());
        assert_eq!(loaded.source, LoadSource::Primary);
        assert_eq!(loaded.file, file);
        let mut ids = loaded.ids;
        assert!(
            ids.tab().0 > file.max_id(),
            "new ids never collide with saved ones"
        );
    }

    #[test]
    fn second_save_keeps_previous_version_as_backup() {
        let dir = tempfile::tempdir().unwrap();
        let first = sample();
        save_session_file(dir.path(), &first).unwrap();
        let mut second = first.clone();
        second.windows[0].tabs[1].title = "changed".into();
        save_session_file(dir.path(), &second).unwrap();
        let backup: SessionFile =
            serde_json::from_slice(&fs::read(dir.path().join(BACKUP_NAME)).unwrap()).unwrap();
        assert_eq!(backup, first);
        assert!(!dir.path().join(TEMP_NAME).exists());
    }

    #[test]
    fn corrupt_file_falls_back_to_backup_and_is_moved_aside() {
        let dir = tempfile::tempdir().unwrap();
        let file = sample();
        save_session_file(dir.path(), &file).unwrap();
        save_session_file(dir.path(), &file).unwrap();
        fs::write(dir.path().join(FILE_NAME), b"{ not json").unwrap();
        let loaded = load_session_file(dir.path(), "/".into());
        assert_eq!(loaded.source, LoadSource::Backup);
        assert_eq!(loaded.file, file);
        let names: Vec<String> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert!(
            names.iter().any(|n| n.starts_with("session.corrupt-")),
            "{names:?}"
        );
    }

    #[test]
    fn missing_primary_after_interrupted_save_uses_backup() {
        let dir = tempfile::tempdir().unwrap();
        let file = sample();
        save_session_file(dir.path(), &file).unwrap();
        save_session_file(dir.path(), &file).unwrap();
        fs::remove_file(dir.path().join(FILE_NAME)).unwrap();
        assert_eq!(
            load_session_file(dir.path(), "/".into()).source,
            LoadSource::Backup
        );
    }

    #[test]
    fn nothing_on_disk_gives_a_fresh_session() {
        let dir = tempfile::tempdir().unwrap();
        let loaded = load_session_file(dir.path(), "/start".into());
        assert_eq!(loaded.source, LoadSource::Fresh);
        assert_eq!(loaded.file.windows.len(), 1);
        assert_eq!(loaded.file.windows[0].tabs[0].cwd, PathBuf::from("/start"));
    }

    #[test]
    fn invalid_layout_on_disk_is_repaired() {
        let dir = tempfile::tempdir().unwrap();
        let mut file = sample();
        let extra = file.windows[0].tabs[1].id;
        file.windows[0].layout.shown = vec![extra; 6];
        fs::write(dir.path().join(FILE_NAME), serde_json::to_vec(&file).unwrap()).unwrap();
        let loaded = load_session_file(dir.path(), "/".into());
        assert_eq!(loaded.file.windows[0].layout.shown, vec![extra]);
        assert_eq!(loaded.file.windows[0].check(), Ok(()));
    }

    #[test]
    fn newer_version_is_not_loaded() {
        let dir = tempfile::tempdir().unwrap();
        let mut file = sample();
        file.version = 99;
        fs::write(dir.path().join(FILE_NAME), serde_json::to_vec(&file).unwrap()).unwrap();
        assert_eq!(
            load_session_file(dir.path(), "/".into()).source,
            LoadSource::Fresh
        );
    }
}
