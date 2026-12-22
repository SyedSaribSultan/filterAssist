use crate::paths::models_dir;
use crate::speed::{self, Speeds};
use crate::types::{ModelEntry, Settings};
use crate::util::{download, get_json};
use anyhow::{anyhow, bail, Result};
use serde::Serialize;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

fn entry(id: &str, name: &str, family: &str, tier: &str, repo: &str, file: &str, mmproj: &str, size_mb: u64, min_ram_gb: u64, blurb: &str) -> ModelEntry {
    ModelEntry { id: id.into(), name: name.into(), family: family.into(), tier: tier.into(), repo: repo.into(), file: file.into(), mmproj: mmproj.into(), size_mb, min_ram_gb, license: "Apache-2.0".into(), video: true, blurb: blurb.into(), custom: false }
}

/// Curated models. All Apache-2.0, all verified to ship a GGUF build with a vision projector.
pub fn catalog() -> Vec<ModelEntry> {
    vec![
        entry("smolvlm2-500m", "SmolVLM2 500M", "SmolVLM2", "tiny", "ggml-org/SmolVLM2-500M-Video-Instruct-GGUF", "SmolVLM2-500M-Video-Instruct-Q8_0.gguf", "mmproj-SmolVLM2-500M-Video-Instruct-Q8_0.gguf", 545, 4, "Smallest option. Short, basic captions; runs on almost anything."),
        entry("qwen3.5-0.8b", "Qwen3.5 0.8B", "Qwen3.5", "tiny", "ggml-org/Qwen3.5-0.8B-GGUF", "Qwen3.5-0.8B-Q8_0.gguf", "mmproj-Qwen3.5-0.8B-Q8_0.gguf", 950, 4, "Very light. Decent descriptions for older or low-memory machines."),
        entry("qwen3.5-2b", "Qwen3.5 2B", "Qwen3.5", "light", "unsloth/Qwen3.5-2B-GGUF", "Qwen3.5-2B-Q4_K_M.gguf", "mmproj-F16.gguf", 1950, 8, "Lightest model that still writes properly detailed descriptions."),
        entry("qwen3.5-4b", "Qwen3.5 4B", "Qwen3.5", "balanced", "ggml-org/Qwen3.5-4B-GGUF", "Qwen3.5-4B-Q4_K_M.gguf", "mmproj-Qwen3.5-4B-Q8_0.gguf", 3400, 12, "Best quality for its size."),
        entry("gemma-4-e2b", "Gemma 4 E2B", "Gemma 4", "light", "ggml-org/gemma-4-E2B-it-GGUF", "gemma-4-E2B-it-Q4_0.gguf", "mmproj-gemma-4-E2B-it-Q8_0.gguf", 3400, 8, "Google\u{2019}s compact model. A good second opinion to Qwen."),
        entry("gemma-4-e4b", "Gemma 4 E4B", "Gemma 4", "quality", "ggml-org/gemma-4-E4B-it-GGUF", "gemma-4-E4B-it-Q4_0.gguf", "mmproj-gemma-4-E4B-it-Q8_0.gguf", 5150, 16, "Largest in the list. Richest scene understanding."),
    ]
}

pub fn all_models(s: &Settings) -> Vec<ModelEntry> { let mut v = catalog(); v.extend(s.custom_models.iter().cloned()); v }
pub fn find_model(s: &Settings, id: Option<&str>) -> Option<ModelEntry> { let id = id?; all_models(s).into_iter().find(|m| m.id == id) }

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hardware {
    #[serde(rename = "ramGB")]
    pub ram_gb: u64,
    pub cores: usize,
    pub platform: String,
    pub arch: String,
    pub cpu: String,
}

pub fn hardware() -> Hardware {
    let mut sys = sysinfo::System::new();
    sys.refresh_memory();
    sys.refresh_cpu();
    Hardware {
        ram_gb: ((sys.total_memory() as f64) / (1u64 << 30) as f64).round() as u64,
        cores: std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4),
        platform: std::env::consts::OS.into(),
        arch: std::env::consts::ARCH.into(),
        cpu: sys.cpus().first().map(|c| c.brand().trim().to_string()).unwrap_or_default(),
    }
}

/// The quick models the recommendation chooses from, largest first. It never goes above the
/// first one: describing a folder needs pace more than polish.
const LADDER: [&str; 3] = ["qwen3.5-4b", "qwen3.5-2b", "qwen3.5-0.8b"];

/// A model counts as quick on a machine when a photo takes no longer than this. A first guess.
pub const QUICK_SECONDS: f64 = 8.0;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Advice {
    pub id: String,
    /// Why this model, in words that are true for this machine.
    pub reason: String,
}

pub fn seconds_text(seconds: f64) -> String {
    if seconds < 10.0 { format!("{seconds:.1} seconds") } else { format!("{seconds:.0} seconds") }
}

/// Pick a model for a machine: the largest quick model that fits its memory, stepping down
/// to a lighter one when a measurement shows the larger one is slow there.
pub fn recommend(ram_gb: u64, speeds: &Speeds) -> Advice {
    let catalog = catalog();
    let rungs: Vec<&ModelEntry> = LADDER.iter().filter_map(|id| catalog.iter().find(|m| m.id == *id)).collect();
    let fitting: Vec<&ModelEntry> = rungs.iter().copied().filter(|m| m.min_ram_gb <= ram_gb).collect();
    if fitting.is_empty() {
        let lightest = rungs.last().expect("the ladder is never empty");
        return Advice { id: lightest.id.clone(), reason: format!("The lightest model. This computer has {ram_gb} GB of memory, less than any model is sized for.") };
    }
    let measured = |m: &ModelEntry| speeds.get(&m.id).map(|s| s.seconds_per_photo);
    let mut slow: Option<(&ModelEntry, f64)> = None;
    for &m in &fitting {
        if let Some(seconds) = measured(m).filter(|s| *s > QUICK_SECONDS) { slow = Some((m, seconds)); continue; }
        let reason = match (slow, measured(m)) {
            (Some((larger, seconds)), _) => format!("{} is slow on this computer ({} per photo), so this lighter model is the quicker choice.", larger.name, seconds_text(seconds)),
            (None, Some(_)) => format!("The largest quick model that fits this computer's {ram_gb} GB of memory. Measured: it is quick here."),
            (None, None) => format!("The largest quick model that fits this computer's {ram_gb} GB of memory. Its speed here is measured after download."),
        };
        return Advice { id: m.id.clone(), reason };
    }
    // Every model that fits measured slow: recommend whichever was quickest.
    let quickest = fitting.iter().copied().min_by(|a, b| measured(a).unwrap_or(f64::MAX).total_cmp(&measured(b).unwrap_or(f64::MAX))).expect("checked above");
    Advice { id: quickest.id.clone(), reason: "Every model is slow on this computer. This one is the quickest of them.".into() }
}

/// The recommendation for this machine, from its memory and whatever has been measured on it.
pub fn advice(settings: &Settings) -> Advice { recommend(hardware().ram_gb, &speed::load(settings)) }

pub struct ModelFiles { pub model: PathBuf, pub mmproj: PathBuf }
pub fn model_files(m: &ModelEntry) -> ModelFiles {
    let dir = models_dir().join(m.repo.replace('/', "__"));
    ModelFiles { model: dir.join(&m.file), mmproj: dir.join(&m.mmproj) }
}
pub fn is_installed(m: &ModelEntry) -> bool { let f = model_files(m); f.model.exists() && f.mmproj.exists() }

pub fn download_model(m: &ModelEntry, progress: &dyn Fn(u64, u64), cancel: &AtomicBool) -> Result<()> {
    let f = model_files(m);
    let guess = m.size_mb * 1_000_000;
    let mut base = 0u64;
    for (file, dest) in [(&m.mmproj, &f.mmproj), (&m.file, &f.model)] {
        if dest.exists() { base += fs::metadata(dest)?.len(); continue; }
        download(&format!("https://huggingface.co/{}/resolve/main/{}", m.repo, file), dest, &|r, t| progress(base + r, guess.max(base + t)), cancel)?;
        base += fs::metadata(dest)?.len();
    }
    progress(base, base);
    Ok(())
}

pub fn remove_model(m: &ModelEntry) {
    if let Some(dir) = model_files(m).model.parent() { let _ = fs::remove_dir_all(dir); }
}

/// Build a catalog entry from any Hugging Face GGUF repo: picks a ~4-bit model file and its projector.
pub fn inspect_repo(repo: &str) -> Result<ModelEntry> {
    let repo = repo.trim().trim_start_matches("https://huggingface.co/").trim_start_matches("http://huggingface.co/").trim_end_matches('/').to_string();
    if repo.split('/').count() != 2 { bail!("Enter the repository as owner/name, for example ggml-org/SmolVLM2-2.2B-Instruct-GGUF."); }
    let tree = get_json(&format!("https://huggingface.co/api/models/{repo}/tree/main")).map_err(|e| anyhow!("Could not read {repo} on Hugging Face: {e}"))?;
    let files: Vec<(String, u64)> = tree.as_array().map(|a| a.iter().filter_map(|f| Some((f.get("path")?.as_str()?.to_string(), f.get("size")?.as_u64().unwrap_or(0)))).filter(|(p, _)| p.ends_with(".gguf")).collect()).unwrap_or_default();
    let lower = |p: &str| p.to_lowercase();
    let projectors: Vec<_> = files.iter().filter(|(p, _)| lower(p).contains("mmproj")).cloned().collect();
    let weights: Vec<_> = files.iter().filter(|(p, _)| !lower(p).contains("mmproj") && !lower(p).starts_with("mtp-")).cloned().collect();
    if projectors.is_empty() { bail!("This repository has no vision projector (mmproj) file, so it cannot read images."); }
    let pick = |list: &[(String, u64)], prefs: &[&str]| -> Option<(String, u64)> {
        prefs.iter().find_map(|p| list.iter().find(|(f, _)| lower(f).contains(p)).cloned()).or_else(|| list.first().cloned())
    };
    let w = pick(&weights, &["q4_k_m", "q4_0", "q5", "q8_0"]).ok_or_else(|| anyhow!("No model file found in this repository."))?;
    let p = pick(&projectors, &["q8_0", "f16"]).unwrap();
    let size_mb = (w.1 + p.1) / 1_000_000;
    let short = repo.split('/').nth(1).unwrap_or(&repo).trim_end_matches("-GGUF").trim_end_matches("-gguf").to_string();
    Ok(ModelEntry { id: format!("custom:{repo}"), name: short, family: "Custom".into(), tier: "balanced".into(), repo: repo.clone(), file: w.0, mmproj: p.0, size_mb, min_ram_gb: ((size_mb as f64 / 1000.0) * 2.5).ceil() as u64, license: "See model page".into(), video: false, blurb: format!("Custom model from {repo}."), custom: true })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::speed::Speed;

    fn measured(pairs: &[(&str, f64)]) -> Speeds {
        pairs.iter().map(|(id, seconds)| (id.to_string(), Speed { seconds_per_photo: *seconds, photos: 5, source: "run".into(), measured_at: String::new() })).collect()
    }

    #[test]
    fn memory_alone_picks_the_largest_quick_model_that_fits() {
        assert_eq!(recommend(64, &Speeds::new()).id, "qwen3.5-4b");
        assert_eq!(recommend(16, &Speeds::new()).id, "qwen3.5-4b");
        assert_eq!(recommend(8, &Speeds::new()).id, "qwen3.5-2b");
        assert_eq!(recommend(4, &Speeds::new()).id, "qwen3.5-0.8b");
        assert_eq!(recommend(2, &Speeds::new()).id, "qwen3.5-0.8b");
    }

    #[test]
    fn it_never_recommends_above_the_ladder_however_large_the_machine() {
        let top = recommend(512, &Speeds::new());
        assert_eq!(top.id, LADDER[0]);
        assert!(catalog().iter().any(|m| m.size_mb > catalog().iter().find(|c| c.id == LADDER[0]).unwrap().size_mb), "the list holds larger models that stay unrecommended");
    }

    #[test]
    fn the_reason_names_this_machine_and_admits_what_is_not_measured_yet() {
        let before = recommend(64, &Speeds::new());
        assert!(before.reason.contains("64 GB") && before.reason.contains("measured after download"));
        let after = recommend(64, &measured(&[("qwen3.5-4b", 2.4)]));
        assert_eq!(after.id, "qwen3.5-4b");
        assert!(after.reason.contains("64 GB") && after.reason.contains("Measured"));
    }

    #[test]
    fn a_slow_measurement_steps_down_to_a_lighter_model() {
        let advice = recommend(16, &measured(&[("qwen3.5-4b", 14.2)]));
        assert_eq!(advice.id, "qwen3.5-2b");
        assert!(advice.reason.contains("Qwen3.5 4B is slow on this computer (14 seconds per photo)"));
        assert_eq!(recommend(16, &measured(&[("qwen3.5-4b", 14.2), ("qwen3.5-2b", 9.0)])).id, "qwen3.5-0.8b");
    }

    #[test]
    fn when_everything_is_slow_the_quickest_measured_model_wins() {
        let advice = recommend(16, &measured(&[("qwen3.5-4b", 30.0), ("qwen3.5-2b", 12.0), ("qwen3.5-0.8b", 15.0)]));
        assert_eq!(advice.id, "qwen3.5-2b");
        assert!(advice.reason.contains("Every model is slow"));
    }

    #[test]
    fn the_threshold_itself_still_counts_as_quick() {
        assert_eq!(recommend(16, &measured(&[("qwen3.5-4b", QUICK_SECONDS)])).id, "qwen3.5-4b");
    }
}
