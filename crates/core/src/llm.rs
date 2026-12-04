use crate::models::model_files;
use crate::tools::{ensure_llama, ToolProgress};
use crate::types::{Analysis, ModelEntry, Settings};
use crate::util::command;
use anyhow::{anyhow, bail, Result};
use base64::Engine;
use serde_json::{json, Value};
use std::io::Read;
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "caption": { "type": "string" },
            "description": { "type": "string" },
            "tags": { "type": "array", "items": { "type": "string" }, "maxItems": 14 },
            "visible_text": { "type": "string" },
            "shot_type": { "type": "string" },
            "setting": { "type": "string" },
            "lighting": { "type": "string" },
            "colors": { "type": "array", "items": { "type": "string" }, "maxItems": 5 },
            "people": { "type": "integer" }
        },
        "required": ["caption", "description", "tags", "visible_text", "shot_type", "setting", "lighting", "colors", "people"],
        "additionalProperties": false
    })
}

fn prompt(s: &Settings, is_video: bool, frames: usize) -> String {
    let length = match s.detail.as_str() { "brief" => "1 to 2 sentences", "rich" => "6 to 10 sentences", _ => "3 to 5 sentences" };
    let subject = if is_video { format!("These are {frames} frames sampled in order from one video clip. Treat them as a single clip") } else { "Look at this photograph".to_string() };
    format!("{subject} and fill in the JSON fields. Write in {lang}.
- caption: one plain sentence, under 20 words.
- description: {length} covering the subject, what is happening{across}, the surroundings, composition and notable details. Describe only what is visible. Do not guess names, brands or places you cannot see.
- tags: 5 to 12 lowercase search keywords.
- visible_text: any readable text in frame, or \"\" if none.
- shot_type: e.g. close-up, portrait, wide, aerial, macro, product, detail.
- setting: where it is, e.g. studio, street at night, beach, office interior.
- lighting: e.g. soft daylight, hard flash, golden hour, low light.
- colors: up to 5 dominant colour names.
- people: number of people visible (0 if none).", lang = s.language, across = if is_video { " across the clip" } else { "" })
}

/// Shared handle to the runtime process, so "Stop" can end it from another thread.
pub type ChildSlot = Arc<Mutex<Option<Child>>>;

pub fn kill(slot: &ChildSlot) {
    if let Ok(mut guard) = slot.lock() {
        if let Some(mut child) = guard.take() { let _ = child.kill(); let _ = child.wait(); }
    }
}

/// Talks to a vision model: either our own llama-server child process or any OpenAI-compatible endpoint.
pub struct Describer {
    settings: Settings,
    model: Option<ModelEntry>,
    child: ChildSlot,
    base: String,
    model_name: String,
    log: Arc<Mutex<String>>,
    pub label: String,
    client: reqwest::blocking::Client,
}

impl Describer {
    pub fn new(settings: Settings, model: Option<ModelEntry>, child: ChildSlot) -> Self {
        let client = reqwest::blocking::Client::builder().timeout(Duration::from_secs(600)).build().expect("http client");
        Describer { settings, model, child, base: String::new(), model_name: String::new(), log: Default::default(), label: String::new(), client }
    }

    pub fn start(&mut self, progress: ToolProgress) -> Result<()> {
        if !self.settings.endpoint.trim().is_empty() {
            self.base = self.settings.endpoint.trim().trim_end_matches('/').trim_end_matches("/v1").to_string();
            self.model_name = self.settings.endpoint_model.clone();
            self.label = if self.model_name.is_empty() { self.base.clone() } else { self.model_name.clone() };
            return Ok(());
        }
        let model = self.model.clone().ok_or_else(|| anyhow!("No model selected"))?;
        let files = model_files(&model);
        if !files.model.exists() || !files.mmproj.exists() { bail!("{} is not downloaded yet", model.name); }
        self.label = model.name.clone();
        let backend = self.settings.backend.clone();
        match self.launch(&backend, &files.model, &files.mmproj, progress) {
            Ok(()) => Ok(()),
            // GPU drivers are the usual reason a start fails (old Vulkan, shared-memory caps). The CPU build runs everywhere.
            Err(e) if cfg!(target_os = "macos") || backend == "cpu" => Err(e),
            Err(_) => { kill(&self.child); self.launch("cpu", &files.model, &files.mmproj, progress) }
        }
    }

    fn launch(&mut self, backend: &str, model: &PathBuf, mmproj: &PathBuf, progress: ToolProgress) -> Result<()> {
        let (bin, variant) = ensure_llama(backend, progress)?;
        let port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
        let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
        // On a graphics chip the thread count barely matters; on the CPU it sets both speed and heat.
        let threads = match (variant, self.settings.pace.as_str()) {
            ("cpu", "fast") => cores * 3 / 4,
            ("cpu", "cool") => cores / 4,
            ("cpu", _) => cores / 2,
            _ => cores / 4,
        }.max(2);
        let mut cmd = command(&bin);
        cmd.arg("-m").arg(model).arg("--mmproj").arg(mmproj)
            .args(["--host", "127.0.0.1", "--port", &port.to_string(), "-c", "8192", "-np", "1"])
            .args(["-ngl", if variant == "cpu" { "0" } else { "99" }, "-t", &threads.to_string()])
            .args(["--jinja", "--reasoning", "off", "--reasoning-budget", "0", "--image-max-tokens", "1024", "--no-webui"])
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
        if let Some(dir) = bin.parent() { cmd.current_dir(dir); }
        let mut child = cmd.spawn().map_err(|e| anyhow!("Could not start the AI runtime: {e}"))?;
        // Keep the tail of the runtime's log for error messages, and keep its pipe drained.
        let log = self.log.clone();
        if let Some(mut err) = child.stderr.take() {
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                while let Ok(n) = err.read(&mut buf) {
                    if n == 0 { break; }
                    if let Ok(mut l) = log.lock() {
                        l.push_str(&String::from_utf8_lossy(&buf[..n]));
                        if l.len() > 8000 { let cut = l.len() - 6000; let cut = (cut..l.len()).find(|i| l.is_char_boundary(*i)).unwrap_or(0); *l = l[cut..].to_string(); }
                    }
                }
            });
        }
        *self.child.lock().unwrap() = Some(child);
        self.base = format!("http://127.0.0.1:{port}");
        let deadline = Instant::now() + Duration::from_secs(180);
        let probe = reqwest::blocking::Client::builder().timeout(Duration::from_secs(2)).build()?;
        while Instant::now() < deadline {
            let exited = match self.child.lock().unwrap().as_mut() { Some(c) => c.try_wait().map(|s| s.is_some()).unwrap_or(true), None => true };
            if exited {
                let tail: String = self.log.lock().map(|l| l.chars().rev().take(800).collect::<String>().chars().rev().collect()).unwrap_or_default();
                bail!("The AI runtime stopped while loading the model.\n{tail}");
            }
            if probe.get(format!("{}/health", self.base)).send().map(|r| r.status().is_success()).unwrap_or(false) { return Ok(()); }
            std::thread::sleep(Duration::from_millis(400));
        }
        bail!("The AI runtime took too long to load the model.")
    }

    /// Returns the description and the model's generation speed in tokens per second, when reported.
    pub fn describe(&self, images: &[PathBuf], is_video: bool) -> Result<(Analysis, Option<f64>)> {
        let mut content: Vec<Value> = vec![];
        for file in images {
            let data = base64::engine::general_purpose::STANDARD.encode(std::fs::read(file)?);
            content.push(json!({ "type": "image_url", "image_url": { "url": format!("data:image/jpeg;base64,{data}") } }));
        }
        content.push(json!({ "type": "text", "text": prompt(&self.settings, is_video, images.len()) }));
        let mut body = json!({
            "messages": [{ "role": "user", "content": content }],
            "temperature": 0.2,
            "max_tokens": 900,
            "response_format": { "type": "json_schema", "json_schema": { "name": "analysis", "strict": true, "schema": schema() } }
        });
        if !self.model_name.is_empty() { body["model"] = json!(self.model_name); }
        let res = self.client.post(format!("{}/v1/chat/completions", self.base)).json(&body).send()?;
        let status = res.status();
        let text = res.text()?;
        if !status.is_success() { bail!("Model error {}: {}", status.as_u16(), text.chars().take(300).collect::<String>()); }
        let reply: Value = serde_json::from_str(&text)?;
        let out = reply["choices"][0]["message"]["content"].as_str().unwrap_or("");
        let (start, end) = (out.find('{').ok_or_else(|| anyhow!("The model did not return a description"))?, out.rfind('}').ok_or_else(|| anyhow!("The model reply was cut off"))?);
        let speed = reply["timings"]["predicted_per_second"].as_f64();
        Ok((normalise(&serde_json::from_str::<Value>(&out[start..=end])?), speed))
    }

    pub fn stop(&self) { kill(&self.child); }
}

impl Drop for Describer { fn drop(&mut self) { self.stop(); } }

fn normalise(a: &Value) -> Analysis {
    let text = |k: &str| a[k].as_str().unwrap_or("").trim().to_string();
    let list = |k: &str| {
        let mut seen: Vec<String> = vec![];
        for v in a[k].as_array().map(|v| v.as_slice()).unwrap_or(&[]) {
            let s = v.as_str().map(|s| s.to_string()).unwrap_or_else(|| v.to_string()).trim().to_lowercase();
            if !s.is_empty() && !seen.contains(&s) { seen.push(s); }
        }
        seen
    };
    Analysis {
        caption: text("caption"), description: text("description"), tags: list("tags"), visible_text: text("visible_text"),
        shot_type: text("shot_type").to_lowercase(), setting: text("setting"), lighting: text("lighting"), colors: list("colors"),
        people: a["people"].as_f64().map(|n| n.round().max(0.0) as i64).unwrap_or(0),
    }
}
