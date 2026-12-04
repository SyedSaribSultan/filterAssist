use crate::paths::index_dir;
use crate::types::{Analysis, FileRecord};
use anyhow::Result;
use rusqlite::{params, Connection, Row};
use serde_json::Value;
use std::path::Path;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS files (
  id INTEGER PRIMARY KEY,
  path TEXT NOT NULL UNIQUE,
  name TEXT NOT NULL, ext TEXT NOT NULL, kind TEXT NOT NULL,
  size INTEGER NOT NULL, mtime INTEGER NOT NULL, qhash TEXT NOT NULL,
  width INTEGER, height INTEGER, duration REAL,
  taken_at TEXT, camera TEXT, lens TEXT,
  meta TEXT NOT NULL DEFAULT '{}', meta_done INTEGER NOT NULL DEFAULT 0,
  has_thumb INTEGER NOT NULL DEFAULT 0, preview_done INTEGER NOT NULL DEFAULT 0,
  phash TEXT, group_id INTEGER,
  status TEXT NOT NULL DEFAULT 'new',
  analysis TEXT, inherited_from TEXT, edited INTEGER NOT NULL DEFAULT 0,
  model TEXT, described_at TEXT, error TEXT
);
CREATE INDEX IF NOT EXISTS files_qhash ON files(qhash);
";

/// One connection to a folder's index. Cheap to open; WAL mode lets the app read while the pipeline writes.
pub struct IndexDb { pub conn: Connection }

fn record(r: &Row) -> rusqlite::Result<FileRecord> {
    let meta: String = r.get("meta")?;
    let analysis: Option<String> = r.get("analysis")?;
    Ok(FileRecord {
        id: r.get("id")?, path: r.get("path")?, name: r.get("name")?, ext: r.get("ext")?, kind: r.get("kind")?,
        size: r.get("size")?, mtime: r.get("mtime")?, qhash: r.get("qhash")?,
        width: r.get("width")?, height: r.get("height")?, duration: r.get("duration")?,
        taken_at: r.get("taken_at")?, camera: r.get("camera")?, lens: r.get("lens")?,
        meta: serde_json::from_str(&meta).unwrap_or(Value::Null), meta_done: r.get("meta_done")?,
        has_thumb: r.get("has_thumb")?, preview_done: r.get("preview_done")?, phash: r.get("phash")?, group_id: r.get("group_id")?,
        status: r.get("status")?, analysis: analysis.and_then(|a| serde_json::from_str::<Analysis>(&a).ok()),
        inherited_from: r.get("inherited_from")?, edited: r.get("edited")?, model: r.get("model")?, described_at: r.get("described_at")?, error: r.get("error")?,
    })
}

impl IndexDb {
    pub fn open(root: &Path) -> Result<Self> {
        let conn = Connection::open(index_dir(root).join("index.db"))?;
        conn.busy_timeout(std::time::Duration::from_secs(10))?;
        conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;")?;
        conn.execute_batch(SCHEMA)?;
        Ok(IndexDb { conn })
    }

    pub fn query(&self, where_sql: &str) -> Vec<FileRecord> {
        let Ok(mut stmt) = self.conn.prepare(&format!("SELECT * FROM files WHERE {where_sql} ORDER BY path")) else { return vec![] };
        let rows = stmt.query_map([], record).map(|it| it.flatten().collect()).unwrap_or_default();
        rows
    }
    pub fn all(&self) -> Vec<FileRecord> { self.query("1=1") }
    pub fn get(&self, path: &str) -> Option<FileRecord> {
        self.conn.query_row("SELECT * FROM files WHERE path = ?1", [path], record).ok()
    }
    pub fn get_id(&self, id: i64) -> Option<FileRecord> {
        self.conn.query_row("SELECT * FROM files WHERE id = ?1", [id], record).ok()
    }

    pub fn insert(&self, path: &str, name: &str, ext: &str, kind: &str, size: i64, mtime: i64, qhash: &str) -> Result<()> {
        self.conn.execute("INSERT INTO files (path,name,ext,kind,size,mtime,qhash) VALUES (?1,?2,?3,?4,?5,?6,?7)", params![path, name, ext, kind, size, mtime, qhash])?;
        Ok(())
    }
    /// A file changed on disk: keep the row, redo all derived work.
    pub fn reset(&self, path: &str, size: i64, mtime: i64, qhash: &str) -> Result<()> {
        self.conn.execute("UPDATE files SET size=?1, mtime=?2, qhash=?3, meta='{}', meta_done=0, has_thumb=0, preview_done=0, phash=NULL, group_id=NULL,
            status='new', analysis=NULL, inherited_from=NULL, edited=0, model=NULL, described_at=NULL, error=NULL, width=NULL, height=NULL, duration=NULL WHERE path=?4", params![size, mtime, qhash, path])?;
        Ok(())
    }
    /// A file was renamed or moved: keep everything already known about it.
    pub fn rename(&self, from: &str, to: &str, name: &str, mtime: i64) -> Result<()> {
        self.conn.execute("UPDATE files SET path=?1, name=?2, mtime=?3 WHERE path=?4", params![to, name, mtime, from])?;
        Ok(())
    }
    pub fn touch(&self, path: &str, mtime: i64) -> Result<()> { self.conn.execute("UPDATE files SET mtime=?1 WHERE path=?2", params![mtime, path])?; Ok(()) }
    pub fn remove(&self, path: &str) -> Result<()> { self.conn.execute("DELETE FROM files WHERE path=?1", [path])?; Ok(()) }

    #[allow(clippy::too_many_arguments)]
    pub fn set_meta(&self, path: &str, meta: &Value, width: Option<i64>, height: Option<i64>, duration: Option<f64>, taken_at: Option<&str>, camera: Option<&str>, lens: Option<&str>) -> Result<()> {
        self.conn.execute("UPDATE files SET meta=?1, meta_done=1, width=?2, height=?3, duration=?4, taken_at=?5, camera=?6, lens=?7 WHERE path=?8",
            params![meta.to_string(), width, height, duration, taken_at, camera, lens, path])?;
        Ok(())
    }
    pub fn set_preview(&self, path: &str, ok: bool, phash: Option<&str>, meta: &Value, status: &str, error: Option<&str>) -> Result<()> {
        self.conn.execute("UPDATE files SET preview_done=1, has_thumb=?1, phash=?2, meta=?3, status=?4, error=?5 WHERE path=?6", params![ok, phash, meta.to_string(), status, error, path])?;
        Ok(())
    }
    pub fn set_group(&self, path: &str, group: i64) -> Result<()> { self.conn.execute("UPDATE files SET group_id=?1 WHERE path=?2", params![group, path])?; Ok(()) }
    pub fn set_error(&self, path: &str, error: &str) -> Result<()> { self.conn.execute("UPDATE files SET error=?1 WHERE path=?2", params![error, path])?; Ok(()) }
    pub fn set_analysis(&self, path: &str, a: &Analysis, model: Option<&str>, described_at: Option<&str>, inherited_from: Option<&str>, edited: bool) -> Result<()> {
        self.conn.execute("UPDATE files SET analysis=?1, status='described', model=COALESCE(?2, model), described_at=COALESCE(?3, described_at), inherited_from=?4, edited=?5, error=NULL WHERE path=?6",
            params![serde_json::to_string(a)?, model, described_at, inherited_from, edited, path])?;
        Ok(())
    }
    pub fn begin(&self) { let _ = self.conn.execute_batch("BEGIN"); }
    pub fn commit(&self) { let _ = self.conn.execute_batch("COMMIT"); }
}
