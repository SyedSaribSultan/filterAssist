// Hide the console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use filterassist_core::db::IndexDb;
use filterassist_core::llm::{kill, ChildSlot};
use filterassist_core::models::{advice, all_models, download_model, find_model, hardware, inspect_repo, is_installed, remove_model};
use filterassist_core::paths::{abs, thumbs_dir};
use filterassist_core::pipeline::{self, Indexer, RunOptions, StopHandle};
use filterassist_core::settings;
use filterassist_core::speed;
use filterassist_core::types::{Analysis, FileRecord, Person, Progress};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

#[derive(Default)]
struct Shared {
    root: Mutex<Option<PathBuf>>,
    running: AtomicBool,
    handle: Mutex<Option<StopHandle>>,
    downloads: Mutex<HashMap<String, Arc<AtomicBool>>>,
    /// The model process of a speed check in progress, so a describe run or closing the window can end it.
    checking: ChildSlot,
}

type CmdResult<T> = Result<T, String>;

/// Run blocking work (disk, network, child processes) off the UI thread.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> CmdResult<T> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())
}

fn current_root(app: &AppHandle) -> Option<PathBuf> { app.state::<Shared>().root.lock().unwrap().clone() }

fn build_state(app: &AppHandle) -> Value {
    let shared = app.state::<Shared>();
    let s = settings::load();
    let speeds = speed::load(&s);
    let models: Vec<Value> = all_models(&s).into_iter().map(|m| {
        let mut v = serde_json::to_value(&m).unwrap_or(Value::Null);
        v["installed"] = json!(is_installed(&m));
        v["speed"] = json!(speeds.get(&m.id));
        v
    }).collect();
    let advice = advice(&s);
    json!({
        "settings": s,
        "hardware": hardware(),
        "recommended": advice.id,
        "recommendedReason": advice.reason,
        "root": current_root(app).map(|p| p.to_string_lossy().into_owned()),
        "running": shared.running.load(Ordering::Relaxed),
        "debug": std::env::var("FILTERASSIST_DEBUG").is_ok(),
        "models": models,
        // A folder on a drive that is not connected stays in the list, and says so.
        "recents": s.recent_folders.iter().map(|f| json!({ "path": f, "here": Path::new(f).is_dir() })).collect::<Vec<_>>(),
    })
}

fn stop_current(app: &AppHandle) {
    if let Some(h) = app.state::<Shared>().handle.lock().unwrap().as_ref() { h.stop(); }
}

fn open(app: &AppHandle, dir: &Path) -> Option<Value> {
    let dir = dir.canonicalize().ok().filter(|d| d.is_dir())?;
    // Windows canonical paths start with \\?\ which other programs dislike; strip it.
    let dir = PathBuf::from(dir.to_string_lossy().trim_start_matches(r"\\?\").to_string());
    let text = dir.to_string_lossy().into_owned();
    let _ = app.emit("opening", &text);
    // The run for the old folder ends first. Otherwise the one for this folder would be turned away.
    while app.state::<Shared>().running.load(Ordering::SeqCst) {
        stop_current(app);
        std::thread::sleep(Duration::from_millis(30));
    }
    let mut s = settings::load();
    s.recent_folders.retain(|f| f != &text);
    s.recent_folders.insert(0, text.clone());
    s.recent_folders.truncate(8);
    settings::save(&s);
    // The window may load images only from the folder that is open.
    let scope = app.asset_protocol_scope();
    let _ = scope.allow_directory(&dir, true);
    let _ = scope.allow_directory(thumbs_dir(&dir), true);
    let records = IndexDb::open(&dir).map(|db| db.all()).unwrap_or_default();
    *app.state::<Shared>().root.lock().unwrap() = Some(dir);
    Some(json!({ "root": text, "records": records }))
}

#[tauri::command]
async fn state(app: AppHandle) -> CmdResult<Value> { blocking(move || build_state(&app)).await }

/// A folder passed on the command line opens straight away.
#[tauri::command]
async fn initial(app: AppHandle) -> CmdResult<Option<Value>> {
    blocking(move || std::env::args().skip(1).map(PathBuf::from).find(|p| p.is_dir()).and_then(|p| open(&app, &p))).await
}

#[tauri::command]
async fn pick_folder(app: AppHandle) -> CmdResult<Option<Value>> {
    blocking(move || {
        let picked = app.dialog().file().blocking_pick_folder()?;
        open(&app, &picked.into_path().ok()?)
    }).await
}

#[tauri::command]
async fn open_folder(app: AppHandle, dir: String) -> CmdResult<Option<Value>> { blocking(move || open(&app, Path::new(&dir))).await }

#[tauri::command]
async fn records(app: AppHandle, paths: Option<Vec<String>>) -> CmdResult<Vec<FileRecord>> {
    blocking(move || {
        let Some(root) = current_root(&app) else { return vec![] };
        let Ok(db) = IndexDb::open(&root) else { return vec![] };
        match paths { Some(list) => list.iter().filter_map(|p| db.get(p)).collect(), None => db.all() }
    }).await
}

#[tauri::command]
fn run(app: AppHandle, opts: RunOptions) {
    let shared = app.state::<Shared>();
    let Some(root) = current_root(&app) else { return };
    if shared.running.swap(true, Ordering::SeqCst) { return; }
    // A describe run takes priority over a speed check; two models at once would skew both.
    kill(&shared.checking);
    let handle = StopHandle::default();
    *shared.handle.lock().unwrap() = Some(handle.clone());
    let _ = app.emit("running", true);
    let app2 = app.clone();
    std::thread::spawn(move || {
        let emitter = app2.clone();
        let emit = Arc::new(move |p: Progress| { let _ = emitter.emit("progress", p); });
        let result = Indexer::new(&root, settings::load(), emit).and_then(|mut ix| { ix.handle = handle.clone(); ix.run(&opts) });
        if let Err(e) = result {
            if !handle.flag.load(Ordering::Relaxed) { let _ = app2.emit("error", e.to_string()); }
        }
        app2.state::<Shared>().running.store(false, Ordering::SeqCst);
        let _ = app2.emit("running", false);
    });
}

#[tauri::command]
fn stop(app: AppHandle) { stop_current(&app); }

#[tauri::command]
async fn edit(app: AppHandle, path: String, analysis: Analysis) -> CmdResult<Option<FileRecord>> {
    blocking(move || {
        let root = current_root(&app).ok_or("No folder is open")?;
        pipeline::edit(&root, &path, &analysis).map_err(|e| e.to_string())
    }).await?
}

#[tauri::command]
async fn people(app: AppHandle) -> CmdResult<Vec<Person>> {
    blocking(move || current_root(&app).and_then(|root| IndexDb::open(&root).ok()).map(|db| db.people()).unwrap_or_default()).await
}

#[tauri::command]
async fn name_person(app: AppHandle, id: i64, name: String) -> CmdResult<()> {
    blocking(move || {
        let root = current_root(&app).ok_or("No folder is open")?;
        pipeline::name_person(&root, id, &name).map_err(|e| e.to_string())
    }).await?
}

#[tauri::command]
async fn join_people(app: AppHandle, gone: i64, kept: i64) -> CmdResult<()> {
    blocking(move || {
        let root = current_root(&app).ok_or("No folder is open")?;
        pipeline::join_people(&root, gone, kept).map_err(|e| e.to_string())
    }).await?
}

#[tauri::command(rename = "settings")]
async fn settings_cmd(app: AppHandle, patch: Value) -> CmdResult<Value> {
    blocking(move || { settings::patch(&patch); build_state(&app) }).await
}

#[tauri::command]
fn model_download(app: AppHandle, id: String) {
    let s = settings::load();
    let Some(model) = find_model(&s, Some(&id)) else { return };
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let shared = app.state::<Shared>();
        let mut downloads = shared.downloads.lock().unwrap();
        if downloads.contains_key(&id) { return; }
        downloads.insert(id.clone(), cancel.clone());
    }
    std::thread::spawn(move || {
        let progress_app = app.clone();
        let progress_id = id.clone();
        let result = download_model(&model, &move |received, total| { let _ = progress_app.emit("model-progress", json!({ "id": progress_id, "received": received, "total": total })); }, &cancel);
        app.state::<Shared>().downloads.lock().unwrap().remove(&id);
        match result {
            Ok(()) => {
                let mut s = settings::load();
                if s.model_id.is_none() { s.model_id = Some(id.clone()); settings::save(&s); }
                // Time one photo with the new model so the recommendation rests on this machine's real speed.
                let shared = app.state::<Shared>();
                if !shared.running.load(Ordering::Relaxed) {
                    let _ = app.emit("model-progress", json!({ "id": id, "checking": true }));
                    let _ = speed::measure(&s, &model, shared.checking.clone(), &|_, _, _| {});
                }
                let _ = app.emit("model-progress", json!({ "id": id, "done": true }));
            }
            Err(e) => { let _ = app.emit("model-progress", json!({ "id": id, "error": if cancel.load(Ordering::Relaxed) { "Paused".to_string() } else { e.to_string() } })); }
        }
    });
}

#[tauri::command]
fn model_cancel(app: AppHandle, id: String) {
    if let Some(c) = app.state::<Shared>().downloads.lock().unwrap().get(&id) { c.store(true, Ordering::Relaxed); }
}

#[tauri::command]
async fn model_remove(app: AppHandle, id: String) -> CmdResult<Value> {
    blocking(move || {
        let mut s = settings::load();
        if let Some(m) = find_model(&s, Some(&id)) { remove_model(&m); }
        s.custom_models.retain(|c| c.id != id);
        if s.model_id.as_deref() == Some(&id) { s.model_id = None; }
        settings::save(&s);
        build_state(&app)
    }).await
}

#[tauri::command]
async fn model_add(app: AppHandle, repo: String) -> CmdResult<Value> {
    blocking(move || {
        let entry = inspect_repo(&repo).map_err(|e| e.to_string())?;
        let mut s = settings::load();
        s.custom_models.retain(|c| c.id != entry.id);
        s.custom_models.push(entry);
        settings::save(&s);
        Ok(build_state(&app))
    }).await?
}

#[tauri::command]
fn reveal(app: AppHandle, path: String) {
    if let Some(root) = current_root(&app) { let _ = app.opener().reveal_item_in_dir(abs(&root, &path)); }
}

#[tauri::command]
fn open_file(app: AppHandle, path: String) {
    if let Some(root) = current_root(&app) { let _ = app.opener().open_path(abs(&root, &path).to_string_lossy(), None::<&str>); }
}

#[tauri::command]
fn open_url(app: AppHandle, url: String) {
    if url.starts_with("https://") { let _ = app.opener().open_url(url, None::<&str>); }
}

/// Development aid: with FILTERASSIST_DEBUG=<file>, the window reports what it is showing.
#[tauri::command]
fn debug(text: String) {
    if let Ok(file) = std::env::var("FILTERASSIST_DEBUG") { let _ = std::fs::write(file, text); }
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(Shared::default())
        .invoke_handler(tauri::generate_handler![
            state, initial, pick_folder, open_folder, records, people, name_person, join_people, run, stop, edit, settings_cmd,
            model_download, model_cancel, model_remove, model_add, reveal, open_file, open_url, debug
        ])
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::Destroyed = event {
                stop_current(window.app_handle());
                kill(&window.app_handle().state::<Shared>().checking);
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running filterAssist");
}
