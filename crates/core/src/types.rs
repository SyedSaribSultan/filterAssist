use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Analysis {
    pub caption: String,
    pub description: String,
    pub tags: Vec<String>,
    pub visible_text: String,
    pub shot_type: String,
    pub setting: String,
    pub lighting: String,
    pub colors: Vec<String>,
    pub people: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct FileRecord {
    pub id: i64,
    /// Relative to the folder, forward slashes.
    pub path: String,
    pub name: String,
    pub ext: String,
    /// "image" | "raw" | "video"
    pub kind: String,
    pub size: i64,
    pub mtime: i64,
    pub qhash: String,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub duration: Option<f64>,
    pub taken_at: Option<String>,
    pub camera: Option<String>,
    pub lens: Option<String>,
    pub meta: Value,
    pub meta_done: bool,
    pub has_thumb: bool,
    pub preview_done: bool,
    pub phash: Option<String>,
    pub group_id: Option<i64>,
    pub status: String,
    pub analysis: Option<Analysis>,
    pub inherited_from: Option<String>,
    pub edited: bool,
    pub model: Option<String>,
    pub described_at: Option<String>,
    pub error: Option<String>,
    /// The faces found in it, largest first.
    pub faces: Vec<FaceTag>,
}

/// One face in a picture or a video frame, and the person it belongs to.
#[derive(Clone, Debug, Serialize)]
pub struct FaceTag {
    pub id: i64,
    pub person_id: i64,
    /// The name the owner gave, or "Person 7".
    pub person: String,
    /// The picture in the thumbs folder the box is measured on.
    pub image: String,
    /// The box as fractions of that picture: left, top, width, height.
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// Everybody found in a folder. A person without a name is still a person.
#[derive(Clone, Debug, Serialize)]
pub struct Person {
    pub id: i64,
    pub name: Option<String>,
    pub label: String,
    /// How many files show this person.
    pub files: i64,
    /// Their clearest face, to show as a small round picture.
    pub cover: FaceTag,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Progress {
    pub stage: String,
    pub done: u64,
    pub total: u64,
    pub message: Option<String>,
    /// Relative paths whose records changed since the last event ("*" means all).
    pub changed: Vec<String>,
    /// Everybody seen so far, while faces are still being looked for. Numbers and groups may change until the end.
    pub people: Vec<Person>,
}

impl Progress {
    pub fn new(stage: &str, done: u64, total: u64) -> Self {
        Progress { stage: stage.into(), done, total, message: None, changed: vec![], people: vec![] }
    }
    pub fn msg(mut self, m: impl Into<String>) -> Self { self.message = Some(m.into()); self }
    pub fn changed(mut self, c: Vec<String>) -> Self { self.changed = c; self }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelEntry {
    pub id: String,
    pub name: String,
    pub family: String,
    pub repo: String,
    pub file: String,
    pub mmproj: String,
    #[serde(rename = "sizeMB")]
    pub size_mb: u64,
    #[serde(rename = "minRamGB")]
    pub min_ram_gb: u64,
    pub license: String,
    pub video: bool,
    pub blurb: String,
    pub tier: String,
    #[serde(default)]
    pub custom: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub model_id: Option<String>,
    /// "auto" | "cuda" | "cpu"
    pub backend: String,
    /// Use an already-running OpenAI-compatible server instead of the built-in runtime.
    pub endpoint: String,
    pub endpoint_model: String,
    /// "brief" | "standard" | "rich"
    pub detail: String,
    pub language: String,
    pub group_bursts: bool,
    /// Find faces and group them into people.
    pub faces: bool,
    /// How hard to work the machine: "auto" (adapts to heat and power) | "cool" | "fast".
    pub pace: String,
    pub custom_models: Vec<ModelEntry>,
    pub recent_folders: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            model_id: None,
            backend: "auto".into(),
            endpoint: String::new(),
            endpoint_model: String::new(),
            detail: "standard".into(),
            language: "English".into(),
            group_bursts: true,
            faces: true,
            pace: "auto".into(),
            custom_models: vec![],
            recent_folders: vec![],
        }
    }
}
