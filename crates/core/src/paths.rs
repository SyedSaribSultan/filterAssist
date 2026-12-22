use std::fs;
use std::path::{Path, PathBuf};

/// Where tools and models live. One folder, deletable, overridable for portable use.
pub fn app_home() -> PathBuf {
    if let Ok(p) = std::env::var("FILTERASSIST_HOME") {
        if !p.is_empty() { return PathBuf::from(p); }
    }
    let base = if cfg!(target_os = "windows") { dirs::data_local_dir() } else { dirs::data_dir() };
    base.unwrap_or_else(|| PathBuf::from(".")).join("filterAssist")
}

pub fn ensure(dir: PathBuf) -> PathBuf { let _ = fs::create_dir_all(&dir); dir }
pub fn tools_dir() -> PathBuf { ensure(app_home().join("tools")) }
pub fn models_dir() -> PathBuf { ensure(app_home().join("models")) }
pub fn settings_file() -> PathBuf { ensure(app_home()).join("settings.json") }
pub fn speeds_file() -> PathBuf { ensure(app_home()).join("speeds.json") }

/// Per-folder index location. Travels with the folder.
pub const INDEX_DIR: &str = ".filterassist";
pub fn index_dir(root: &Path) -> PathBuf { ensure(root.join(INDEX_DIR)) }
pub fn thumbs_dir(root: &Path) -> PathBuf { ensure(root.join(INDEX_DIR).join("thumbs")) }

/// Turn a stored relative path ("a/b.jpg") into a real path under the folder.
pub fn abs(root: &Path, rel: &str) -> PathBuf { rel.split('/').fold(root.to_path_buf(), |p, part| p.join(part)) }
