use crate::paths::index_dir;
use crate::media::{frame_name, preview_name};
use crate::people::FaceVec;
use crate::types::{Analysis, FaceTag, FileRecord, Person};
use anyhow::Result;
use rusqlite::{params, Connection, Row};
use serde_json::Value;
use std::collections::HashMap;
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
CREATE TABLE IF NOT EXISTS faces (
  id INTEGER PRIMARY KEY,
  file_id INTEGER NOT NULL, frame INTEGER NOT NULL DEFAULT 0,
  x REAL NOT NULL, y REAL NOT NULL, w REAL NOT NULL, h REAL NOT NULL, score REAL NOT NULL,
  vec BLOB NOT NULL, person_id INTEGER
);
CREATE INDEX IF NOT EXISTS faces_file ON faces(file_id);
CREATE TABLE IF NOT EXISTS people (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT);
CREATE TABLE IF NOT EXISTS face_scans (file_id INTEGER PRIMARY KEY, model TEXT NOT NULL);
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
        inherited_from: r.get("inherited_from")?, edited: r.get("edited")?, model: r.get("model")?, described_at: r.get("described_at")?, error: r.get("error")?, faces: vec![],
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
        let mut rows: Vec<FileRecord> = stmt.query_map([], record).map(|it| it.flatten().collect()).unwrap_or_default();
        let mut faces = self.tags("1=1");
        for r in &mut rows { r.faces = faces.remove(&r.id).unwrap_or_default(); }
        rows
    }
    pub fn all(&self) -> Vec<FileRecord> { self.query("1=1") }
    pub fn get(&self, path: &str) -> Option<FileRecord> {
        self.conn.query_row("SELECT * FROM files WHERE path = ?1", [path], record).ok().map(|r| self.with_faces(r))
    }
    pub fn get_id(&self, id: i64) -> Option<FileRecord> {
        self.conn.query_row("SELECT * FROM files WHERE id = ?1", [id], record).ok().map(|r| self.with_faces(r))
    }
    fn with_faces(&self, mut r: FileRecord) -> FileRecord {
        r.faces = self.tags(&format!("f.file_id = {}", r.id)).remove(&r.id).unwrap_or_default();
        r
    }
    /// Faces that have a person, by file, largest first.
    fn tags(&self, where_sql: &str) -> HashMap<i64, Vec<FaceTag>> {
        let sql = format!("SELECT f.id, f.file_id, f.frame, f.x, f.y, f.w, f.h, f.person_id, p.name FROM faces f JOIN people p ON p.id = f.person_id WHERE {where_sql} ORDER BY f.w * f.h DESC");
        let mut out: HashMap<i64, Vec<FaceTag>> = HashMap::new();
        let Ok(mut stmt) = self.conn.prepare(&sql) else { return out };
        let rows = stmt.query_map([], |r| {
            let (file, frame, person_id): (i64, u32, i64) = (r.get(1)?, r.get(2)?, r.get(7)?);
            Ok((file, FaceTag { id: r.get(0)?, person_id, person: label(person_id, r.get(8)?), image: if frame == 0 { preview_name(file) } else { frame_name(file, frame) }, x: r.get(3)?, y: r.get(4)?, w: r.get(5)?, h: r.get(6)? }))
        });
        if let Ok(rows) = rows { for (file, tag) in rows.flatten() { out.entry(file).or_default().push(tag); } }
        out
    }

    pub fn insert(&self, path: &str, name: &str, ext: &str, kind: &str, size: i64, mtime: i64, qhash: &str) -> Result<()> {
        self.conn.execute("INSERT INTO files (path,name,ext,kind,size,mtime,qhash) VALUES (?1,?2,?3,?4,?5,?6,?7)", params![path, name, ext, kind, size, mtime, qhash])?;
        Ok(())
    }
    /// A file changed on disk: keep the row, redo all derived work.
    pub fn reset(&self, path: &str, size: i64, mtime: i64, qhash: &str) -> Result<()> {
        self.forget_faces(path)?;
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
    pub fn remove(&self, path: &str) -> Result<()> {
        self.forget_faces(path)?;
        self.conn.execute("DELETE FROM files WHERE path=?1", [path])?;
        Ok(())
    }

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
    pub fn rollback(&self) { let _ = self.conn.execute_batch("ROLLBACK"); }

    // --- Faces and people ---

    fn forget_faces(&self, path: &str) -> Result<()> {
        for table in ["faces", "face_scans"] {
            self.conn.execute(&format!("DELETE FROM {table} WHERE file_id = (SELECT id FROM files WHERE path = ?1)"), [path])?;
        }
        Ok(())
    }
    /// Files with a preview that this face model has not looked at yet.
    pub fn without_faces(&self, model: &str) -> Vec<FileRecord> {
        let Ok(mut stmt) = self.conn.prepare("SELECT * FROM files WHERE has_thumb = 1 AND id NOT IN (SELECT file_id FROM face_scans WHERE model = ?1) ORDER BY path") else { return vec![] };
        let rows = stmt.query_map([model], record).map(|it| it.flatten().collect()).unwrap_or_default();
        rows
    }
    /// Vectors from two models cannot be compared, so faces of another model go before this one starts.
    pub fn keep_only_faces_of(&self, model: &str) -> Result<()> {
        self.conn.execute("DELETE FROM faces WHERE file_id IN (SELECT file_id FROM face_scans WHERE model != ?1)", [model])?;
        self.conn.execute("DELETE FROM face_scans WHERE model != ?1", [model])?;
        Ok(())
    }
    /// What one look at a file found. `faces` are (frame, box, score, vector); an empty list is an answer too.
    pub fn set_faces(&self, file_id: i64, model: &str, faces: &[(u32, [f64; 4], f64, Vec<f32>)]) -> Result<()> {
        self.conn.execute("DELETE FROM faces WHERE file_id = ?1", [file_id])?;
        for (frame, [x, y, w, h], score, vec) in faces {
            let bytes: Vec<u8> = vec.iter().flat_map(|v| v.to_le_bytes()).collect();
            self.conn.execute("INSERT INTO faces (file_id, frame, x, y, w, h, score, vec) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)", params![file_id, frame, x, y, w, h, score, bytes])?;
        }
        self.conn.execute("INSERT OR REPLACE INTO face_scans (file_id, model) VALUES (?1, ?2)", params![file_id, model])?;
        Ok(())
    }
    /// Every face with its vector, clearest first, ready for grouping.
    pub fn face_vecs(&self) -> Vec<FaceVec> {
        let Ok(mut stmt) = self.conn.prepare("SELECT id, file_id, frame, person_id, vec FROM faces ORDER BY score * w * h DESC, id") else { return vec![] };
        let rows = stmt.query_map([], |r| {
            let bytes: Vec<u8> = r.get(4)?;
            Ok(FaceVec { id: r.get(0)?, shot: (r.get(1)?, r.get(2)?), person: r.get(3)?, vec: bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect() })
        });
        rows.map(|it| it.flatten().collect()).unwrap_or_default()
    }
    pub fn set_face_person(&self, face: i64, person: i64) -> Result<()> { self.conn.execute("UPDATE faces SET person_id = ?1 WHERE id = ?2", params![person, face])?; Ok(()) }
    pub fn add_person(&self, id: i64) -> Result<()> { self.conn.execute("INSERT OR IGNORE INTO people (id) VALUES (?1)", [id])?; Ok(()) }
    /// The next free number. A number is never used twice, so "Person 7" never becomes somebody else.
    pub fn next_person(&self) -> i64 {
        self.conn.query_row("SELECT COALESCE(MAX(seq), 0) + 1 FROM sqlite_sequence WHERE name = 'people'", [], |r| r.get(0)).unwrap_or(1)
    }
    pub fn named_people(&self) -> Vec<i64> {
        let Ok(mut stmt) = self.conn.prepare("SELECT id FROM people WHERE name IS NOT NULL") else { return vec![] };
        let rows = stmt.query_map([], |r| r.get(0)).map(|it| it.flatten().collect()).unwrap_or_default();
        rows
    }
    /// An empty name takes the name away again.
    pub fn name_person(&self, id: i64, name: &str) -> Result<()> {
        let name = Some(name.trim()).filter(|n| !n.is_empty());
        self.conn.execute("UPDATE people SET name = ?1 WHERE id = ?2", params![name, id])?;
        Ok(())
    }
    /// `gone` and `kept` are the same person. The kept one takes the other's name if it has none.
    pub fn join_people(&self, gone: i64, kept: i64) -> Result<()> {
        self.conn.execute("UPDATE faces SET person_id = ?1 WHERE person_id = ?2", params![kept, gone])?;
        self.conn.execute("UPDATE people SET name = COALESCE(name, (SELECT name FROM people WHERE id = ?2)) WHERE id = ?1", params![kept, gone])?;
        self.conn.execute("DELETE FROM people WHERE id = ?1", [gone])?;
        Ok(())
    }
    /// People nobody named whose last picture is gone.
    pub fn drop_empty_people(&self) -> Result<()> {
        self.conn.execute("DELETE FROM people WHERE name IS NULL AND id NOT IN (SELECT person_id FROM faces WHERE person_id IS NOT NULL)", [])?;
        Ok(())
    }
    /// Everybody, the ones in the most files first.
    pub fn people(&self) -> Vec<Person> {
        let sql = "SELECT p.id, p.name, COUNT(DISTINCT f.file_id), c.id, c.file_id, c.frame, c.x, c.y, c.w, c.h FROM people p JOIN faces f ON f.person_id = p.id
            JOIN faces c ON c.id = (SELECT id FROM faces WHERE person_id = p.id ORDER BY score * w * h DESC, id LIMIT 1)
            GROUP BY p.id ORDER BY 3 DESC, p.id";
        let Ok(mut stmt) = self.conn.prepare(sql) else { return vec![] };
        let rows = stmt.query_map([], |r| {
            let (id, name, file, frame): (i64, Option<String>, i64, u32) = (r.get(0)?, r.get(1)?, r.get(4)?, r.get(5)?);
            let text = label(id, name.clone());
            let cover = FaceTag { id: r.get(3)?, person_id: id, person: text.clone(), image: if frame == 0 { preview_name(file) } else { frame_name(file, frame) }, x: r.get(6)?, y: r.get(7)?, w: r.get(8)?, h: r.get(9)? };
            Ok(Person { id, name, label: text, files: r.get(2)?, cover })
        });
        rows.map(|it| it.flatten().collect()).unwrap_or_default()
    }
}

/// What a person is called until the owner gives a name.
pub fn label(id: i64, name: Option<String>) -> String { name.unwrap_or_else(|| format!("Person {id}")) }

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("fa-db-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
    fn face(frame: u32) -> (u32, [f64; 4], f64, Vec<f32>) { (frame, [0.1, 0.2, 0.3, 0.4], 0.9, vec![0.6, 0.8]) }

    #[test]
    fn faces_follow_their_file_and_a_number_is_never_used_twice() {
        let root = folder("faces");
        let db = IndexDb::open(&root).unwrap();
        db.insert("a.jpg", "a.jpg", "jpg", "image", 1, 1, "x").unwrap();
        db.insert("clip.mp4", "clip.mp4", "mp4", "video", 1, 1, "y").unwrap();
        let (a, clip) = (db.get("a.jpg").unwrap().id, db.get("clip.mp4").unwrap().id);
        db.set_faces(a, "m", &[face(0)]).unwrap();
        db.set_faces(clip, "m", &[face(2)]).unwrap();
        let vecs = db.face_vecs();
        assert_eq!((vecs.len(), vecs[0].vec.clone()), (2, vec![0.6, 0.8]));
        for (f, person) in vecs.iter().zip([1, 2]) { db.add_person(person).unwrap(); db.set_face_person(f.id, person).unwrap(); }
        // The box of a still is measured on its preview, the box of a video face on the frame it was seen in.
        assert_eq!(db.get("a.jpg").unwrap().faces[0].image, format!("{a}_p.jpg"));
        assert_eq!(db.get("clip.mp4").unwrap().faces[0].image, format!("{clip}_f2.jpg"));

        db.name_person(2, " Sara ").unwrap();
        db.join_people(2, 1).unwrap();
        let people = db.people();
        assert_eq!((people.len(), people[0].id, people[0].label.as_str(), people[0].files), (1, 1, "Sara", 2));
        assert_eq!(db.next_person(), 3, "the number of a joined person is not given out again");

        // A changed file is looked at again, and a person nobody named goes with their last face.
        db.name_person(1, "").unwrap();
        db.reset("a.jpg", 2, 2, "z").unwrap();
        db.remove("clip.mp4").unwrap();
        db.drop_empty_people().unwrap();
        assert!(db.people().is_empty() && db.face_vecs().is_empty());
        assert_eq!(db.without_faces("m").len(), 0, "a file without a preview is not looked at");
        drop(db);
        let _ = std::fs::remove_dir_all(&root);
    }
}
