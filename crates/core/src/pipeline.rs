use crate::db::IndexDb;
use crate::export::write_index;
use crate::faces::{self, Finder};
use crate::llm::{kill, ChildSlot, Describer};
use crate::media::{exif_date, frame_name, hamming, kind_of, make_image_previews, make_video_previews, preview_name, quick_hash, read_metadata};
use crate::models::find_model;
use crate::pace::{Mode, Pacer};
use crate::people;
use crate::speed;
use crate::thermal;
use crate::paths::{abs, thumbs_dir, INDEX_DIR};
use crate::tools::{ensure_exiftool, ensure_ffmpeg, ExifTool};
use crate::types::{Analysis, FileRecord, Person, Progress, Settings};
use crate::util::{iso_seconds, now_iso, LOW_PRIORITY};
use anyhow::Result;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const SKIP_DIRS: &[&str] = &[INDEX_DIR, "node_modules", "$RECYCLE.BIN", "System Volume Information"];

pub type Emit = Arc<dyn Fn(Progress) + Send + Sync>;

#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(default)]
pub struct RunOptions {
    pub describe: bool,
    pub redescribe: bool,
    pub only: Option<Vec<String>>,
}

/// Lets another thread stop a running index: sets the flag and ends the model process.
#[derive(Clone, Default)]
pub struct StopHandle { pub flag: Arc<AtomicBool>, pub child: ChildSlot }
impl StopHandle {
    pub fn stop(&self) { self.flag.store(true, Ordering::Relaxed); kill(&self.child); }
}

pub struct Indexer {
    pub root: PathBuf,
    settings: Settings,
    emit: Emit,
    pub handle: StopHandle,
    db: IndexDb,
}

impl Indexer {
    pub fn new(root: &Path, settings: Settings, emit: Emit) -> Result<Self> {
        let root = root.to_path_buf();
        let db = IndexDb::open(&root)?;
        Ok(Indexer { root, settings, emit, handle: StopHandle::default(), db })
    }
    fn stopped(&self) -> bool { self.handle.flag.load(Ordering::Relaxed) }
    pub fn records(&self) -> Vec<FileRecord> { self.db.all() }
    fn tool_note(&self) -> impl Fn(&str, u64, u64) + Sync {
        let emit = self.emit.clone();
        move |label: &str, r: u64, t: u64| emit(Progress::new("tools", r, t).msg(format!("Downloading {}", label.to_lowercase())))
    }

    pub fn run(&self, opts: &RunOptions) -> Result<()> {
        LOW_PRIORITY.store(self.settings.pace == "cool", Ordering::Relaxed);
        let result = (|| -> Result<()> {
            self.scan()?;
            let note = self.tool_note();
            let exif = ensure_exiftool(&note)?;
            let ffmpeg = ensure_ffmpeg(&note)?;
            self.metadata(&exif)?;
            self.previews(&ffmpeg, &exif);
            if self.settings.faces { self.faces(); }
            if self.settings.group_bursts { self.group(); }
            self.export();
            if opts.describe && !self.stopped() { self.describe(opts)?; }
            Ok(())
        })();
        kill(&self.handle.child);
        self.export();
        result
    }

    /// Stage 1: find media, detect new / changed / moved / deleted files.
    fn scan(&self) -> Result<()> {
        (self.emit)(Progress::new("scan", 0, 0).msg("Looking for photos and videos"));
        struct Found { rel: String, abs: PathBuf, size: u64, mtime: i64 }
        let mut found: Vec<Found> = vec![];
        let mut stack = vec![self.root.clone()];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = fs::read_dir(&dir) else { continue };
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') || SKIP_DIRS.contains(&name.as_str()) { continue; }
                let p = e.path();
                let Ok(md) = fs::metadata(&p) else { continue };
                if md.is_dir() { stack.push(p); continue; }
                if !md.is_file() || md.len() == 0 || kind_of(&p).is_none() { continue; }
                let Ok(rel) = p.strip_prefix(&self.root) else { continue };
                let rel = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/");
                let mtime = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64).unwrap_or(0);
                found.push(Found { rel, abs: p, size: md.len(), mtime });
            }
        }
        let known: HashMap<String, FileRecord> = self.db.all().into_iter().map(|r| (r.path.clone(), r)).collect();
        let seen: HashSet<&str> = found.iter().map(|f| f.rel.as_str()).collect();
        let mut missing: HashMap<String, FileRecord> = known.values().filter(|r| !seen.contains(r.path.as_str())).map(|r| (r.qhash.clone(), r.clone())).collect();
        self.db.begin();
        for f in &found {
            let old = known.get(&f.rel);
            if let Some(o) = old { if o.size == f.size as i64 && o.mtime == f.mtime { continue; } }
            let Ok(qhash) = quick_hash(&f.abs, f.size) else { continue };
            let name = f.rel.rsplit('/').next().unwrap_or(&f.rel).to_string();
            match old {
                Some(o) if o.qhash != qhash => self.db.reset(&f.rel, f.size as i64, f.mtime, &qhash)?,
                Some(_) => self.db.touch(&f.rel, f.mtime)?,
                None => match missing.remove(&qhash) {
                    Some(moved) => self.db.rename(&moved.path, &f.rel, &name, f.mtime)?,
                    None => {
                        let ext = f.abs.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                        self.db.insert(&f.rel, &name, &ext, kind_of(&f.abs).unwrap_or("image"), f.size as i64, f.mtime, &qhash)?
                    }
                },
            }
        }
        let thumbs = thumbs_dir(&self.root);
        for gone in missing.values() {
            self.db.remove(&gone.path)?;
            if let Ok(entries) = fs::read_dir(&thumbs) {
                for e in entries.flatten() {
                    let n = e.file_name().to_string_lossy().into_owned();
                    if n.starts_with(&format!("{}.", gone.id)) || n.starts_with(&format!("{}_", gone.id)) { let _ = fs::remove_file(e.path()); }
                }
            }
        }
        self.db.commit();
        let n = found.len() as u64;
        (self.emit)(Progress::new("scan", n, n).msg(format!("{n} media files")).changed(vec!["*".into()]));
        Ok(())
    }

    /// Stage 2: hard facts from the files themselves.
    fn metadata(&self, exif: &ExifTool) -> Result<()> {
        let todo = self.db.query("meta_done = 0");
        let total = todo.len() as u64;
        let mut done = 0u64;
        for batch in todo.chunks(80) {
            if self.stopped() { break; }
            let files: Vec<PathBuf> = batch.iter().map(|r| abs(&self.root, &r.path)).collect();
            let metas = read_metadata(exif, &files);
            self.db.begin();
            for (r, m) in batch.iter().zip(metas) {
                let get = |k: &str| m.get(k);
                let int = |k: &str| get(k).and_then(|v| v.as_f64()).map(|n| n.round() as i64);
                let swap = if r.kind != "video" { matches!(int("Orientation"), Some(5..=8)) } else { matches!(int("Rotation").map(|n| n.abs()), Some(90) | Some(270)) };
                let (w, h) = (int("ImageWidth"), int("ImageHeight"));
                let (w, h) = if swap { (h, w) } else { (w, h) };
                let duration = get("Duration").and_then(|v| v.as_f64()).map(|d| (d * 100.0).round() / 100.0);
                let taken = exif_date(get("DateTimeOriginal")).or_else(|| exif_date(get("CreateDate"))).or_else(|| exif_date(get("MediaCreateDate")));
                let text = |k: &str| get(k).and_then(|v| v.as_str()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
                let camera = match (text("Make"), text("Model")) {
                    (Some(make), Some(model)) => Some(if model.to_lowercase().starts_with(&make.to_lowercase()) { model } else { format!("{make} {model}") }),
                    (a, b) => a.or(b),
                };
                let lens = text("LensModel").or_else(|| text("Lens"));
                self.db.set_meta(&r.path, &Value::Object(m), w, h, duration, taken.as_deref(), camera.as_deref(), lens.as_deref())?;
            }
            self.db.commit();
            done += batch.len() as u64;
            (self.emit)(Progress::new("metadata", done, total).changed(batch.iter().map(|r| r.path.clone()).collect()));
        }
        Ok(())
    }

    /// Stage 3: thumbnails, previews, video frames. After this the folder is fully browsable.
    fn previews(&self, ffmpeg: &Path, exif: &ExifTool) {
        let todo = self.db.query("preview_done = 0");
        if todo.is_empty() { return; }
        let dir = thumbs_dir(&self.root);
        let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
        let wanted = match self.settings.pace.as_str() { "cool" => 1, "fast" => 4, _ => 2 };
        let workers = wanted.min(cores.saturating_sub(1)).max(1).min(todo.len());
        let (next, done) = (AtomicUsize::new(0), AtomicUsize::new(0));
        // The workers borrow only thread-safe pieces (not the database connection held by `self`).
        let (root, emit, stop) = (&self.root, &self.emit, &self.handle.flag);
        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| {
                    // Each worker uses its own connection; SQLite serialises the short writes.
                    let Ok(db) = IndexDb::open(root) else { return };
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= todo.len() || stop.load(Ordering::Relaxed) { break; }
                        let r = &todo[i];
                        let file = abs(root, &r.path);
                        let res = if r.kind == "video" { make_video_previews(ffmpeg, &file, &dir, r.id, r.duration.unwrap_or(0.0)) }
                            else { make_image_previews(ffmpeg, exif, &file, &r.kind, &dir, r.id, r.meta.get("Orientation").and_then(|v| v.as_i64()).unwrap_or(1)) };
                        let mut meta = r.meta.clone();
                        if res.frames > 0 { if let Some(o) = meta.as_object_mut() { o.insert("SampledFrames".into(), json!(res.frames)); } }
                        let status = if !res.ok { "error" } else if r.status == "new" { "ready" } else { r.status.as_str() };
                        let error = if res.ok { None } else { Some("This file could not be read. It may be damaged or in a format that is not supported yet.") };
                        let _ = db.set_preview(&r.path, res.ok, res.phash.as_deref(), &meta, status, error);
                        let d = done.fetch_add(1, Ordering::Relaxed) + 1;
                        emit(Progress::new("previews", d as u64, todo.len() as u64).changed(vec![r.path.clone()]));
                    }
                });
            }
        });
    }

    /// Faces: find them in every preview, then group them into people. Never stops a run: without the
    /// face models (no internet on the first run) the folder is simply browsable without people.
    fn faces(&self) {
        let _ = self.db.keep_only_faces_of(faces::MODEL);
        let todo = self.db.without_faces(faces::MODEL);
        if !todo.is_empty() && !self.stopped() {
            let note = self.tool_note();
            let finder = match Finder::load(&note, match self.settings.pace.as_str() { "cool" => 1, "fast" => 4, _ => 2 }) {
                Ok(finder) => finder,
                Err(e) => {
                    eprintln!("faces were not looked for: {e}");
                    (self.emit)(Progress::new("no-faces", 0, 0));
                    return;
                }
            };
            let dir = thumbs_dir(&self.root);
            let total = todo.len() as u64;
            let (mut last_glance, mut cost) = (Instant::now(), Duration::ZERO);
            for (done, r) in todo.iter().enumerate() {
                if self.stopped() { break; }
                // A still is frame 0. A video is looked at in each of its sampled frames, counted from 1.
                let frames = r.meta.get("SampledFrames").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                let images: Vec<(u32, PathBuf)> = if r.kind == "video" && frames > 0 { (1..=frames).map(|i| (i, dir.join(frame_name(r.id, i)))).collect() } else { vec![(0, dir.join(preview_name(r.id)))] };
                let mut found = vec![];
                for (frame, image) in images {
                    // A picture that cannot be read has no faces; the preview stage already reported it.
                    for f in finder.look(&image).unwrap_or_default() { found.push((frame, f.rect, f.score, f.vec)); }
                }
                let _ = self.db.set_faces(r.id, faces::MODEL, &found);
                let mut progress = Progress::new("faces", done as u64 + 1, total);
                // Grouping takes longer the more faces there are, so it never gets more than a twentieth of the time.
                if last_glance.elapsed() >= GLANCE.max(cost * 20) {
                    let started = Instant::now();
                    progress.people = glance(&self.db);
                    (last_glance, cost) = (Instant::now(), started.elapsed());
                }
                (self.emit)(progress);
            }
        }
        self.people();
    }

    /// Give new faces a person. Faces that have one keep it.
    fn people(&self) {
        (self.emit)(Progress::new("people", 0, 0));
        self.db.begin();
        group_faces(&self.db);
        self.db.commit();
        (self.emit)(Progress::new("people", 1, 1).changed(vec!["*".into()]));
    }

    /// Bursts and brackets: consecutive near-identical stills get one description between them.
    fn group(&self) {
        let mut stills = self.db.query("kind != 'video' AND phash IS NOT NULL");
        stills.sort_by(|a, b| a.taken_at.clone().unwrap_or_default().cmp(&b.taken_at.clone().unwrap_or_default()).then(a.path.cmp(&b.path)));
        let parent = |p: &str| p.rfind('/').map(|i| p[..i].to_string()).unwrap_or_default();
        let mut leader: Option<&FileRecord> = None;
        self.db.begin();
        for r in &stills {
            let same = leader.map(|l| {
                let close = match (l.taken_at.as_deref().and_then(iso_seconds), r.taken_at.as_deref().and_then(iso_seconds)) {
                    (Some(a), Some(b)) => (a - b).abs() <= 10,
                    _ => parent(&l.path) == parent(&r.path),
                };
                close && hamming(l.phash.as_deref().unwrap_or(""), r.phash.as_deref().unwrap_or("")) <= 5
            }).unwrap_or(false);
            let gid = if same { leader.unwrap().id } else { leader = Some(r); r.id };
            if r.group_id != Some(gid) { let _ = self.db.set_group(&r.path, gid); }
        }
        self.db.commit();
    }

    /// Stage 4: the vision model writes a description per file (or per burst).
    fn describe(&self, opts: &RunOptions) -> Result<()> {
        let only: Option<HashSet<&str>> = opts.only.as_ref().map(|v| v.iter().map(|s| s.as_str()).collect());
        let all: Vec<FileRecord> = self.db.query("has_thumb = 1").into_iter().filter(|r| {
            only.as_ref().map(|o| o.contains(r.path.as_str())).unwrap_or(true)
                && (if opts.redescribe { !r.edited || only.is_some() } else { r.analysis.is_none() })
        }).collect();
        if all.is_empty() { return Ok(()); }

        let mut followers: HashMap<i64, Vec<FileRecord>> = HashMap::new();
        let mut leaders: Vec<FileRecord> = vec![];
        for r in all {
            match r.group_id {
                Some(g) if only.is_none() && r.kind != "video" && g != r.id => followers.entry(g).or_default().push(r),
                _ => leaders.push(r),
            }
        }
        // A follower whose leader is already described just inherits; one whose leader is absent leads itself.
        let leader_ids: HashSet<i64> = leaders.iter().map(|r| r.id).collect();
        let orphaned: Vec<i64> = followers.keys().filter(|g| !leader_ids.contains(g)).copied().collect();
        let mut inherited: Vec<String> = vec![];
        for gid in orphaned {
            let list = followers.remove(&gid).unwrap_or_default();
            match self.db.get_id(gid).filter(|l| l.analysis.is_some()) {
                Some(lead) => for f in list { self.inherit(&f.path, &lead); inherited.push(f.path); },
                None => leaders.extend(list),
            }
        }
        if leaders.is_empty() { (self.emit)(Progress::new("describe", 1, 1).changed(inherited)); return Ok(()); }
        leaders.sort_by(|a, b| a.path.cmp(&b.path));

        let total = leaders.len() as u64;
        (self.emit)(Progress::new("describe", 0, total).msg("Loading the model").changed(inherited));
        let mut describer = Describer::new(self.settings.clone(), find_model(&self.settings, self.settings.model_id.as_deref()), self.handle.child.clone());
        let note = self.tool_note();
        describer.start(&note)?;
        let dir = thumbs_dir(&self.root);
        let mut done = 0u64;
        let mut pacer = Pacer::new(Mode::parse(&self.settings.pace));
        let mut photo_seconds: Vec<f64> = vec![];
        for r in &leaders {
            if self.stopped() { break; }
            let started = Instant::now();
            let mut changed = vec![r.path.clone()];
            let mut speed = None;
            let frames = r.meta.get("SampledFrames").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            let images: Vec<PathBuf> = if r.kind == "video" && frames > 0 { (1..=frames).map(|i| dir.join(frame_name(r.id, i))).collect() } else { vec![dir.join(preview_name(r.id))] };
            match describer.describe(&images, r.kind == "video") {
                Ok((analysis, tokens_per_second)) => {
                    speed = tokens_per_second;
                    if r.kind != "video" { photo_seconds.push(started.elapsed().as_secs_f64()); }
                    let stamp = now_iso();
                    self.db.set_analysis(&r.path, &analysis, Some(&describer.label), Some(&stamp), None, false)?;
                    for f in followers.get(&r.id).map(|v| v.as_slice()).unwrap_or(&[]) {
                        let _ = self.db.set_analysis(&f.path, &analysis, Some(&describer.label), Some(&stamp), Some(&r.path), false);
                        changed.push(f.path.clone());
                    }
                }
                Err(e) => {
                    if self.stopped() { break; }
                    let _ = self.db.set_error(&r.path, &e.to_string().chars().take(300).collect::<String>());
                }
            }
            done += 1;
            (self.emit)(Progress::new("describe", done, total).changed(changed));
            if done % 20 == 0 { self.export(); }
            if done < total && !self.stopped() { self.pace(&mut pacer, started.elapsed(), speed, done, total); }
        }
        // What this run really cost per photo feeds the model recommendation for this machine.
        if self.settings.endpoint.trim().is_empty() && photo_seconds.len() >= speed::MIN_RUN_PHOTOS {
            if let (Some(id), Some(seconds)) = (self.settings.model_id.as_deref(), speed::median(&photo_seconds)) {
                speed::record(&self.settings, id, seconds, photo_seconds.len() as u32, "run");
            }
        }
        Ok(())
    }

    /// Rest between files as the pacer decides, telling the person why. Waits out a critical heat warning.
    fn pace(&self, pacer: &mut Pacer, work: Duration, speed: Option<f64>, done: u64, total: u64) {
        let decision = pacer.next(work, &thermal::read(), speed);
        if let Some(reason) = decision.reason { (self.emit)(Progress::new("describe", done, total).msg(reason)); }
        let sleep = |d: Duration| { let until = Instant::now() + d; while Instant::now() < until && !self.stopped() { std::thread::sleep(Duration::from_millis(100)); } };
        sleep(decision.rest);
        if decision.hold {
            // Give the machine up to ten minutes to leave the critical state, checking every few seconds.
            let give_up = Instant::now() + Duration::from_secs(600);
            while !self.stopped() && Instant::now() < give_up && thermal::read().heat == Some(thermal::Heat::Critical) { sleep(Duration::from_secs(5)); }
        }
        if decision.reason.is_some() { (self.emit)(Progress::new("describe", done, total)); }
    }

    fn inherit(&self, path: &str, lead: &FileRecord) {
        if let Some(a) = &lead.analysis { let _ = self.db.set_analysis(path, a, lead.model.as_deref(), lead.described_at.as_deref(), Some(&lead.path), false); }
    }

    pub fn export(&self) {
        let _ = write_index(&self.root, &self.db.all());
        (self.emit)(Progress::new("export", 1, 1));
    }
}

/// How often the people found so far are shown while faces are still being looked for.
const GLANCE: Duration = Duration::from_millis(1500);

/// Writes a person to every face that has none. Belongs inside a transaction.
fn group_faces(db: &IndexDb) {
    let mut all = db.face_vecs();
    if all.iter().any(|f| f.person.is_none()) {
        let before: Vec<Option<i64>> = all.iter().map(|f| f.person).collect();
        let named: HashSet<i64> = db.named_people().into_iter().collect();
        let joins = people::group(&mut all, &named, faces::LIMITS, db.next_person());
        for (face, was) in all.iter().zip(before) {
            let Some(person) = face.person else { continue };
            if was != Some(person) {
                let _ = db.add_person(person);
                let _ = db.set_face_person(face.id, person);
            }
        }
        for (gone, kept) in joins { let _ = db.join_people(gone, kept); }
    }
    let _ = db.drop_empty_people();
}

/// Who there is so far. Nothing of it is kept: the real grouping sees all faces at once and is better for it.
fn glance(db: &IndexDb) -> Vec<Person> {
    db.begin();
    group_faces(db);
    let people = db.people();
    db.rollback();
    people
}

/// The owner gave a person a name, or took it away with an empty one.
pub fn name_person(root: &Path, id: i64, name: &str) -> Result<()> {
    let db = IndexDb::open(root)?;
    db.name_person(id, name)?;
    let _ = write_index(root, &db.all());
    Ok(())
}

/// The owner says two people are one. Their word outranks the grouping, so this also joins two named people.
pub fn join_people(root: &Path, gone: i64, kept: i64) -> Result<()> {
    let db = IndexDb::open(root)?;
    if gone != kept { db.join_people(gone, kept)?; }
    let _ = write_index(root, &db.all());
    Ok(())
}

/// A person corrected a description: keep it and protect it from being overwritten.
pub fn edit(root: &Path, path: &str, analysis: &Analysis) -> Result<Option<FileRecord>> {
    let db = IndexDb::open(root)?;
    db.set_analysis(path, analysis, None, None, None, true)?;
    let _ = write_index(root, &db.all());
    Ok(db.get(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_glance_at_the_people_so_far_leaves_nothing_behind() {
        let root = std::env::temp_dir().join(format!("fa-glance-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let db = IndexDb::open(&root).unwrap();
        for name in ["a.jpg", "b.jpg"] {
            db.insert(name, name, "jpg", "image", 1, 1, name).unwrap();
            db.set_faces(db.get(name).unwrap().id, "m", &[(0, [0.1, 0.2, 0.3, 0.4], 0.9, vec![0.6, 0.8])]).unwrap();
        }
        let seen = glance(&db);
        assert_eq!((seen.len(), seen[0].files), (1, 2));
        assert_eq!((db.people().len(), db.next_person()), (0, 1), "the numbers are free again");
        let _ = fs::remove_dir_all(&root);
    }
}
