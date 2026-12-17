use super::{AuthResult, Sessions, valid_id};
use crate::http::Resource;
use rusqlite::{Connection, OptionalExtension, params};
use std::{collections::HashSet, fs, io, path::{Path, PathBuf}, sync::Arc};
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use tokio::sync::Mutex;

pub(super) const PURGE_WARNING: &str = "Não foi possível limpar os cursores locais.";

pub(super) fn after_purge(mut result: AuthResult, purged: Result<(), ()>) -> AuthResult {
    if purged.is_err() && let AuthResult::SignedOut { warning } = &mut result {
        *warning = Some(match warning.take() {
            Some(message) => format!("{message} {PURGE_WARNING}"),
            None => PURGE_WARNING.into(),
        });
    }
    result
}

#[derive(Default)]
pub(super) struct Cache {
    directory: Option<PathBuf>,
    gate: Arc<Mutex<()>>,
}

impl Cache {
    pub(super) fn new(root: Option<PathBuf>) -> Self {
        let directory = root.map(|path| {
            if crate::edition::fixed() { path.join("checkpoints") }
            else { scoped_directory(path, crate::edition::origin()) }
        });
        Self { directory, ..Default::default() }
    }

    pub(super) async fn purge(&self) -> Result<(), ()> {
        let Some(directory) = self.directory.clone() else { return Ok(()); };
        let guard = self.gate.clone().lock_owned().await;
        tokio::task::spawn_blocking(move || {
            let _guard = guard;
            match fs::remove_dir_all(directory) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => Err(()),
                _ => Ok(()),
            }
        }).await.map_err(|_| ())?
    }
}

// Hex keeps canonical origins distinct even on case-insensitive filesystems.
pub(crate) fn scoped_directory(mut root: PathBuf, origin: &str) -> PathBuf {
    use std::fmt::Write;
    let mut chunks = origin.as_bytes().chunks(120).peekable();
    while let Some(chunk) = chunks.next() {
        let mut part = String::with_capacity(2 * chunk.len() + 2);
        part.push_str(if chunks.peek().is_some() { "p-" } else { "s-" });
        for byte in chunk { write!(part, "{byte:02x}").unwrap(); }
        root.push(part);
    }
    root
}

fn open(directory: &Path) -> Result<Connection, ()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    builder.mode(0o700);
    builder.recursive(true).create(directory).map_err(|_| ())?;
    let meta = directory.symlink_metadata().map_err(|_| ())?;
    if !meta.is_dir() { return Err(()); }
    #[cfg(unix)]
    if meta.mode() & 0o077 != 0 { return Err(()); }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 { return Err(()); } // FILE_ATTRIBUTE_REPARSE_POINT
    }
    let path = directory.canonicalize().map_err(|_| ())?.join("cursors.sqlite3");
    let flags = rusqlite::OpenFlags::default() | rusqlite::OpenFlags::SQLITE_OPEN_NOFOLLOW;
    let exists = match path.symlink_metadata() {
        Ok(meta) if meta.is_file() => true,
        Err(e) if e.kind() == io::ErrorKind::NotFound => false,
        _ => return Err(()),
    };
    if exists {
        let db = Connection::open_with_flags(&path, flags).map_err(|_| ())?;
        match db.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0)) {
            Ok(1) => return Ok(db),
            Ok(_) => (),
            Err(e) if matches!(e.sqlite_error_code(), Some(rusqlite::ErrorCode::NotADatabase | rusqlite::ErrorCode::DatabaseCorrupt)) => (),
            Err(_) => return Err(()),
        }
        drop(db);
        fs::remove_file(&path).map_err(|_| ())?;
    }
    let db = Connection::open_with_flags(path, flags).map_err(|_| ())?;
    db.execute_batch(include_str!("../migrations/001_checkpoints.sql")).map_err(|_| ())?;
    Ok(db)
}

fn save(db: &mut Connection, key: [u64; 3], cursor: u64) -> rusqlite::Result<Option<u64>> {
    let tx = db.transaction()?;
    tx.execute("DELETE FROM checkpoints WHERE saved_at < unixepoch('now','-7 days')", [])?;
    let previous = tx.query_row(
        "SELECT cursor FROM checkpoints WHERE user_id=? AND account_id=? AND conversation_id=?",
        key, |row| row.get(0),
    ).optional()?;
    tx.execute("INSERT OR REPLACE INTO checkpoints(user_id,account_id,conversation_id,cursor) VALUES(?,?,?,?)",
        params![key[0], key[1], key[2], cursor])?;
    tx.execute("DELETE FROM checkpoints WHERE rowid IN (SELECT rowid FROM checkpoints ORDER BY rowid DESC LIMIT -1 OFFSET 512)", [])?;
    tx.commit()?;
    Ok(previous.filter(|id| valid_id(*id)))
}

impl Sessions {
    pub(super) async fn checkpoint(&self, generation: u64, conversation: u64, cursor: u64) -> Result<Option<u64>, &'static str> {
        if !valid_id(conversation) || !valid_id(cursor) { return Err("failed"); }
        let scope = self.scope.subscribe();
        let key = {
            let (state, _) = self.lock().await.map_err(|_| "stale")?;
            state.require_generation(generation).map_err(|_| "stale")?;
            let profile = state.active.as_ref().and_then(|a| a.profile.as_ref()).ok_or("stale")?;
            [profile.id, profile.account_id, conversation]
        };
        let Some(directory) = self.cache.directory.clone() else { return Ok(None); };
        // Never hold the session lock over disk I/O. A queued write must not recreate a purged cache.
        let guard = self.cache.gate.clone().lock_owned().await;
        if scope.has_changed().unwrap_or(true) { return Err("stale"); }
        let previous = tokio::task::spawn_blocking(move || {
            let _guard = guard;
            let mut db = open(&directory).ok()?;
            save(&mut db, key, cursor).ok().flatten()
        }).await.unwrap_or_default();
        if scope.has_changed().unwrap_or(true) { return Err("stale"); }
        Ok(previous)
    }

    pub(super) async fn unread(&self, generation: u64) -> Result<u64, &'static str> {
        let body = self.resource(generation, Resource::Notifications, &[], None, None).await?;
        body["data"]["meta"]["unread_count"].as_u64().filter(|n| *n == 0 || valid_id(*n)).ok_or("failed")
    }

    pub(crate) async fn push_flags(&self, generation: u64) -> Result<HashSet<String>, &'static str> {
        let body = self.resource(generation, Resource::NotificationSettings, &[], None, None).await?;
        body["selected_push_flags"].as_array().ok_or("failed")?.iter()
            .map(|flag| flag.as_str().map(str::to_owned).ok_or("failed")).collect()
    }
}

#[tauri::command]
pub async fn checkpoint(state: tauri::State<'_, Sessions>, generation: u64, conversation_id: u64, cursor: u64) -> Result<Option<u64>, &'static str> {
    state.checkpoint(generation, conversation_id, cursor).await
}

#[tauri::command]
pub async fn unread_notifications(state: tauri::State<'_, Sessions>, generation: u64) -> Result<u64, &'static str> {
    state.unread(generation).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn purge_keeps_identical_ids_on_another_origin() {
        let root = tempfile::tempdir().unwrap();
        let a = scoped_directory(root.path().into(), "https://desk.invalid");
        let b = scoped_directory(root.path().into(), "https://desk.invalid:8443");
        let key = [7, 11, 41];
        assert_eq!(save(&mut open(&a).unwrap(), key, 90).unwrap(), None);
        assert_eq!(save(&mut open(&b).unwrap(), key, 12).unwrap(), None);
        let cache = Cache { directory: Some(a.clone()), ..Default::default() };
        tauri::async_runtime::block_on(cache.purge()).unwrap();
        assert_eq!(save(&mut open(&a).unwrap(), key, 91).unwrap(), None);
        assert_eq!(save(&mut open(&b).unwrap(), key, 13).unwrap(), Some(12));
    }

    #[test]
    fn cache_restart_isolation_expiry_eviction_and_incompatible_schema() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("private");
        let mut db = open(&dir).unwrap();
        let key = [7, 11, 41];
        assert_eq!(save(&mut db, key, 90).unwrap(), None);
        drop(db);
        let mut db = open(&dir).unwrap();
        for other in [[8, 11, 41], [7, 22, 41], [7, 11, 42]] {
            assert_eq!(save(&mut db, other, 123).unwrap(), None);
        }
        assert_eq!(save(&mut db, key, 5).unwrap(), Some(90));
        db.execute("UPDATE checkpoints SET saved_at=unixepoch('now','-8 days')", []).unwrap();
        assert_eq!(save(&mut db, key, 6).unwrap(), None);
        db.execute_batch("WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<512)
            INSERT INTO checkpoints(user_id,account_id,conversation_id,cursor) SELECT 8,11,i,1 FROM n;").unwrap();
        save(&mut db, [8, 11, 512], 2).unwrap();
        assert_eq!(save(&mut db, key, 7).unwrap(), None);
        db.execute_batch("PRAGMA user_version=99").unwrap();
        drop(db);
        assert_eq!(save(&mut open(&dir).unwrap(), key, 8).unwrap(), None);
        fs::write(dir.join("cursors.sqlite3"), b"corrupt").unwrap();
        assert_eq!(save(&mut open(&dir).unwrap(), key, 9).unwrap(), None);
    }

    #[cfg(unix)]
    #[test]
    fn cache_dangling_symlink_cannot_create_external_file() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("private");
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let target = root.path().join("external");
        std::os::unix::fs::symlink(&target, dir.join("cursors.sqlite3")).unwrap();
        assert!(open(&dir).is_err());
        assert!(!target.exists());
    }

    #[test]
    fn cache_disk_full_rolls_back() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch("PRAGMA page_size=512; PRAGMA max_page_count=3;").unwrap();
        db.execute_batch(include_str!("../migrations/001_checkpoints.sql")).unwrap();
        let error = (1..=512).find_map(|id| save(&mut db, [7,11,id], id).err()).unwrap();
        assert_eq!(error.sqlite_error_code(), Some(rusqlite::ErrorCode::DiskFull));
        assert_eq!(save(&mut db, [7,11,1], 2).unwrap(), Some(1));
    }
}
