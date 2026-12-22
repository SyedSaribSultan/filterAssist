//! How fast each model really is on this machine, so the recommendation rests on a measurement
//! instead of a guess.
//!
//! Two sources feed one small file in the per-user data folder: a one-photo check right after a
//! model is downloaded, and the real pace of every describe run. Figures belong to the machine
//! they were taken on, so a data folder carried to another computer starts fresh there.
use crate::llm::{ChildSlot, Describer};
use crate::media::PREVIEW_PX;
use crate::models::{hardware, Hardware};
use crate::paths::speeds_file;
use crate::tools::{ensure_ffmpeg, resolve_variant, ToolProgress};
use crate::types::{ModelEntry, Settings};
use crate::util::{now_iso, run};
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::time::{Duration, Instant};

/// A describe run needs at least this many photos before its pace replaces the stored figure.
pub const MIN_RUN_PHOTOS: usize = 3;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Speed {
    pub seconds_per_photo: f64,
    /// How many photos the figure comes from.
    pub photos: u32,
    /// "check" (the one-photo check after download) | "run" (a real describe run).
    pub source: String,
    pub measured_at: String,
}

/// Measured speed by model id.
pub type Speeds = BTreeMap<String, Speed>;

#[derive(Default, Serialize, Deserialize)]
struct Stored {
    machine: String,
    models: Speeds,
}

/// Names the hardware and runtime build a set of figures applies to.
pub fn machine_key(hw: &Hardware, backend: &str) -> String {
    format!("{} | {} GB | {}", hw.cpu, hw.ram_gb, resolve_variant(backend))
}

fn parse(text: &str, machine: &str) -> Speeds {
    serde_json::from_str::<Stored>(text).ok().filter(|s| s.machine == machine).map(|s| s.models).unwrap_or_default()
}

pub fn load(settings: &Settings) -> Speeds {
    fs::read_to_string(speeds_file()).map(|text| parse(&text, &machine_key(&hardware(), &settings.backend))).unwrap_or_default()
}

/// Store a figure for a model. The newest measurement wins.
pub fn record(settings: &Settings, model_id: &str, seconds_per_photo: f64, photos: u32, source: &str) -> Speed {
    let speed = Speed { seconds_per_photo, photos, source: source.into(), measured_at: now_iso() };
    let mut models = load(settings);
    models.insert(model_id.to_string(), speed.clone());
    let stored = Stored { machine: machine_key(&hardware(), &settings.backend), models };
    if let Ok(text) = serde_json::to_string_pretty(&stored) { let _ = fs::write(speeds_file(), text); }
    speed
}

/// The middle value, which one slow first photo (the model warming up) cannot drag upwards.
pub fn median(values: &[f64]) -> Option<f64> {
    let mut sorted: Vec<f64> = values.iter().copied().filter(|v| v.is_finite()).collect();
    if sorted.is_empty() { return None; }
    sorted.sort_by(|a, b| a.total_cmp(b));
    let mid = sorted.len() / 2;
    Some(if sorted.len() % 2 == 1 { sorted[mid] } else { (sorted[mid - 1] + sorted[mid]) / 2.0 })
}

/// Describe one generated test picture with `model`, time it and store the result.
/// It loads the model, so it takes as long as the model does on this machine.
pub fn measure(settings: &Settings, model: &ModelEntry, child: ChildSlot, progress: ToolProgress) -> Result<Speed> {
    let ffmpeg = ensure_ffmpeg(progress)?;
    // A test card the size of a real preview: the model reads as many image tokens as it would for a photo.
    let picture = std::env::temp_dir().join(format!("filterassist-speed-check-{}.jpg", std::process::id()));
    let source = format!("testsrc2=size={}x{}:rate=1", PREVIEW_PX, PREVIEW_PX * 2 / 3);
    let mut args: Vec<OsString> = ["-v", "error", "-y", "-f", "lavfi", "-i", &source, "-frames:v", "1", "-q:v", "3"].iter().map(|s| s.into()).collect();
    args.push(picture.clone().into_os_string());
    run(&ffmpeg, &args, Duration::from_secs(60));
    if !picture.exists() { bail!("Could not make the test picture for the speed check"); }

    let mut own = settings.clone();
    own.endpoint.clear();
    own.model_id = Some(model.id.clone());
    let mut describer = Describer::new(own, Some(model.clone()), child);
    let outcome = describer.start(progress).and_then(|_| {
        let started = Instant::now();
        describer.describe(&[picture.clone()], false).map(|_| started.elapsed().as_secs_f64())
    });
    describer.stop();
    let _ = fs::remove_file(&picture);
    Ok(record(settings, &model.id, outcome?, 1, "check"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn figures_from_another_machine_are_ignored() {
        let text = r#"{ "machine": "Apple M5 | 16 GB | metal", "models": { "qwen3.5-4b": { "secondsPerPhoto": 9.5, "photos": 1, "source": "check", "measuredAt": "2026-12-22T10:00:00Z" } } }"#;
        assert_eq!(parse(text, "Apple M5 | 16 GB | metal").get("qwen3.5-4b").map(|s| s.seconds_per_photo), Some(9.5));
        assert!(parse(text, "Apple M3 Max | 64 GB | metal").is_empty());
        assert!(parse("not json", "Apple M5 | 16 GB | metal").is_empty());
    }

    #[test]
    fn a_change_of_runtime_build_counts_as_another_machine() {
        let hw = Hardware { ram_gb: 16, cores: 8, platform: "windows".into(), arch: "x86_64".into(), cpu: "Intel Core Ultra".into() };
        if !cfg!(target_os = "macos") { assert_ne!(machine_key(&hw, "auto"), machine_key(&hw, "cpu")); }
        assert!(machine_key(&hw, "auto").starts_with("Intel Core Ultra | 16 GB | "));
    }

    #[test]
    fn median_ignores_one_slow_first_photo() {
        assert_eq!(median(&[11.0, 2.0, 3.0, 2.5]), Some(2.75));
        assert_eq!(median(&[4.0, 2.0, 3.0]), Some(3.0));
        assert_eq!(median(&[]), None);
    }
}
