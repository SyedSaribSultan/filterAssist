use anyhow::{anyhow, bail, Result};
use filterassist_core::models::{catalog, download_model, find_model, hardware, is_installed, recommended_model_id};
use filterassist_core::pipeline::{Indexer, RunOptions};
use filterassist_core::paths::{app_home, tools_dir};
use filterassist_core::settings;
use filterassist_core::thermal;
use filterassist_core::tools::{resolve_variant, EXIFTOOL_VERSION, LLAMA_TAG};
use filterassist_core::types::Progress;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Instant;

fn pct(r: u64, t: u64) -> String { if t > 0 { format!("{}%", r * 100 / t) } else { format!("{} MB", r / 1_000_000) } }

fn main() {
    if let Err(e) = real_main() { eprintln!("\n{e}"); std::process::exit(1); }
}

fn real_main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(|s| s.as_str()).unwrap_or("");
    let rest = &args[args.len().min(1)..];
    let has = |name: &str| rest.iter().any(|a| a == &format!("--{name}"));
    let flag = |name: &str| rest.iter().position(|a| a == &format!("--{name}")).and_then(|i| rest.get(i + 1)).cloned();
    let never = AtomicBool::new(false);

    match cmd {
        "models" => {
            let s = settings::load();
            let hw = hardware();
            println!("Machine: {}, {} GB RAM. Recommended: {}\n", hw.cpu, hw.ram_gb, recommended_model_id());
            for m in catalog() {
                println!("{} {:<15} {:>4.1} GB  {}{}", if is_installed(&m) { "[installed]" } else { "[         ]" }, m.id, m.size_mb as f64 / 1000.0, m.blurb, if s.model_id.as_deref() == Some(&m.id) { "  (selected)" } else { "" });
            }
        }
        "doctor" => {
            let hw = hardware();
            let t = thermal::read();
            let s = settings::load();
            println!("filterAssist {} on {} {}", env!("CARGO_PKG_VERSION"), hw.platform, hw.arch);
            println!("Processor:      {} ({} threads)", hw.cpu, hw.cores);
            println!("Memory:         {} GB", hw.ram_gb);
            println!("Heat reading:   {} (source: {})", t.heat.map(|h| h.label()).unwrap_or("not available"), t.source);
            println!("Power:          {}{}", if t.on_battery { "on battery" } else { "plugged in" }, if t.low_power { ", low-power mode" } else { "" });
            println!("Pace setting:   {}", s.pace);
            println!("AI runtime:     {} build, {}", resolve_variant(&s.backend), if tools_dir().join(format!("llama-{LLAMA_TAG}-{}", resolve_variant(&s.backend))).exists() { "downloaded" } else { "not downloaded yet" });
            println!("Media decoder:  {}", if tools_dir().join("ffmpeg").exists() { "downloaded" } else { "not downloaded yet" });
            println!("Metadata tool:  {}", if tools_dir().join(format!("exiftool-{EXIFTOOL_VERSION}")).exists() { "downloaded" } else { "not downloaded yet" });
            println!("Recommended:    {}", recommended_model_id());
            println!("Selected model: {}", s.model_id.as_deref().unwrap_or("none"));
            println!("Installed:      {}", { let v: Vec<String> = catalog().into_iter().filter(is_installed).map(|m| m.id).collect(); if v.is_empty() { "none".to_string() } else { v.join(", ") } });
            println!("Data folder:    {}", app_home().display());
        }
        "pull" => {
            let mut s = settings::load();
            let id = rest.first().cloned().unwrap_or_else(|| recommended_model_id().to_string());
            let m = find_model(&s, Some(&id)).ok_or_else(|| anyhow!("Unknown model. Run: filterassist-cli models"))?;
            download_model(&m, &|r, t| { print!("\rDownloading {}: {}   ", m.name, pct(r, t)); let _ = std::io::stdout().flush(); }, &never)?;
            s.model_id = Some(m.id.clone());
            settings::save(&s);
            println!("\n{} is ready and selected.", m.name);
        }
        "index" => {
            let model_flag = flag("model");
            let pace_flag = flag("pace");
            let folder = rest.iter().find(|a| !a.starts_with("--") && Some(*a) != model_flag.as_ref() && Some(*a) != pace_flag.as_ref()).ok_or_else(|| anyhow!("Usage: filterassist-cli index <folder> [--no-describe] [--model id] [--pace auto|cool|fast] [--redo]"))?;
            let root = PathBuf::from(folder).canonicalize().map_err(|_| anyhow!("Folder not found: {folder}"))?;
            if !root.is_dir() { bail!("Not a folder: {folder}"); }
            let mut s = settings::load();
            if model_flag.is_some() { s.model_id = model_flag; }
            if s.model_id.is_none() { s.model_id = Some(recommended_model_id().to_string()); }
            if let Some(p) = flag("pace") { s.pace = p; }
            if has("fast") { s.pace = "fast".into(); }
            let describe = !has("no-describe");
            if describe && s.endpoint.is_empty() {
                let m = find_model(&s, s.model_id.as_deref()).ok_or_else(|| anyhow!("Unknown model. Run: filterassist-cli models"))?;
                if !is_installed(&m) {
                    download_model(&m, &|r, t| { print!("\rDownloading {}: {}   ", m.name, pct(r, t)); let _ = std::io::stdout().flush(); }, &never)?;
                    println!();
                }
            }
            let last = Mutex::new(String::new());
            let emit = Arc::new(move |p: Progress| {
                if p.stage == "export" { return; }
                let count = if p.total > 1 { if p.stage == "tools" { pct(p.done, p.total) } else { format!("{}/{}", p.done, p.total) } } else { String::new() };
                let line = format!("{}: {} {}", p.stage, p.message.unwrap_or_default(), count).trim().to_string();
                let mut l = last.lock().unwrap();
                if *l != line { println!("{line}"); *l = line; }
            });
            let started = Instant::now();
            let ix = Indexer::new(&root, s, emit)?;
            ix.run(&RunOptions { describe, redescribe: has("redo"), only: None })?;
            let recs = ix.records();
            println!("\nDone in {}s. {}/{} described. Wrote INDEX.md and index.jsonl in {}", started.elapsed().as_secs(), recs.iter().filter(|r| r.analysis.is_some()).count(), recs.len(), root.display());
        }
        _ => println!("filterAssist command line\n  filterassist-cli models                 list models\n  filterassist-cli pull [model]           download a model\n  filterassist-cli index <folder>         index a folder (--no-describe, --model <id>, --pace auto|cool|fast, --redo)\n  filterassist-cli doctor                 show what this machine reports (for bug reports)"),
    }
    Ok(())
}
