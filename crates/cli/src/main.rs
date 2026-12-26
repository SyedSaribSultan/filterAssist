use anyhow::{anyhow, bail, Result};
use filterassist_core::models::{advice, catalog, download_model, find_model, hardware, is_installed, seconds_text};
use filterassist_core::db::IndexDb;
use filterassist_core::pipeline::{self, Indexer, RunOptions};
use filterassist_core::paths::{app_home, tools_dir};
use filterassist_core::settings;
use filterassist_core::speed;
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
            let pick = advice(&s);
            let speeds = speed::load(&s);
            println!("Machine: {}, {} GB RAM.\nRecommended: {}. {}\n", hw.cpu, hw.ram_gb, pick.id, pick.reason);
            for m in catalog() {
                let measured = speeds.get(&m.id).map(|v| format!("  [{} per photo here]", seconds_text(v.seconds_per_photo))).unwrap_or_default();
                println!("{} {:<15} {:>4.1} GB  {}{}{}", if is_installed(&m) { "[installed]" } else { "[         ]" }, m.id, m.size_mb as f64 / 1000.0, m.blurb, measured, if s.model_id.as_deref() == Some(&m.id) { "  (selected)" } else { "" });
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
            let pick = advice(&s);
            println!("Recommended:    {} ({})", pick.id, pick.reason);
            let speeds = speed::load(&s);
            println!("Measured speed: {}", if speeds.is_empty() { "nothing measured yet".to_string() } else { speeds.iter().map(|(id, v)| format!("{id} {} per photo ({}, {} photo{})", seconds_text(v.seconds_per_photo), if v.source == "run" { "last run" } else { "speed check" }, v.photos, if v.photos == 1 { "" } else { "s" })).collect::<Vec<_>>().join("; ") });
            println!("Selected model: {}", s.model_id.as_deref().unwrap_or("none"));
            println!("Installed:      {}", { let v: Vec<String> = catalog().into_iter().filter(is_installed).map(|m| m.id).collect(); if v.is_empty() { "none".to_string() } else { v.join(", ") } });
            println!("Data folder:    {}", app_home().display());
        }
        "pull" => {
            let mut s = settings::load();
            let id = rest.first().cloned().unwrap_or_else(|| advice(&s).id);
            let m = find_model(&s, Some(&id)).ok_or_else(|| anyhow!("Unknown model. Run: filterassist-cli models"))?;
            download_model(&m, &|r, t| { print!("\rDownloading {}: {}   ", m.name, pct(r, t)); let _ = std::io::stdout().flush(); }, &never)?;
            s.model_id = Some(m.id.clone());
            settings::save(&s);
            println!("\n{} is ready and selected. To time it on this machine: filterassist-cli speed {}", m.name, m.id);
        }
        "speed" => {
            let s = settings::load();
            let id = rest.first().cloned().or_else(|| s.model_id.clone()).unwrap_or_else(|| advice(&s).id);
            let m = find_model(&s, Some(&id)).ok_or_else(|| anyhow!("Unknown model. Run: filterassist-cli models"))?;
            if !is_installed(&m) { bail!("{} is not downloaded yet. Run: filterassist-cli pull {}", m.name, m.id); }
            println!("Timing {} on one test picture...", m.name);
            let measured = speed::measure(&s, &m, Default::default(), &|name, r, t| { print!("\rDownloading {name}: {}   ", pct(r, t)); let _ = std::io::stdout().flush(); })?;
            let pick = advice(&s);
            println!("{}: {} per photo on this machine.\nRecommended: {}. {}", m.name, seconds_text(measured.seconds_per_photo), pick.id, pick.reason);
        }
        "index" => {
            let model_flag = flag("model");
            let pace_flag = flag("pace");
            let folder = rest.iter().find(|a| !a.starts_with("--") && Some(*a) != model_flag.as_ref() && Some(*a) != pace_flag.as_ref()).ok_or_else(|| anyhow!("Usage: filterassist-cli index <folder> [--no-describe] [--no-faces] [--model id] [--pace auto|cool|fast] [--redo]"))?;
            let root = PathBuf::from(folder).canonicalize().map_err(|_| anyhow!("Folder not found: {folder}"))?;
            if !root.is_dir() { bail!("Not a folder: {folder}"); }
            let mut s = settings::load();
            if model_flag.is_some() { s.model_id = model_flag; }
            if s.model_id.is_none() { s.model_id = Some(advice(&s).id); }
            if let Some(p) = flag("pace") { s.pace = p; }
            if has("fast") { s.pace = "fast".into(); }
            if has("no-faces") { s.faces = false; }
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
                if p.stage == "export" || p.stage == "no-faces" { return; }
                let count = if p.total > 1 { if p.stage == "tools" { pct(p.done, p.total) } else { format!("{}/{}", p.done, p.total) } } else { String::new() };
                let line = format!("{}: {} {}", p.stage, p.message.unwrap_or_default(), count).trim().to_string();
                let mut l = last.lock().unwrap();
                if *l != line { println!("{line}"); *l = line; }
            });
            let started = Instant::now();
            let ix = Indexer::new(&root, s, emit)?;
            ix.run(&RunOptions { describe, redescribe: has("redo"), only: None })?;
            let recs = ix.records();
            let seen = IndexDb::open(&root)?.people();
            if !seen.is_empty() { println!("\n{} people found, {} of them in more than one file. List them: filterassist-cli people {}", seen.len(), seen.iter().filter(|p| p.files > 1).count(), root.display()); }
            println!("\nDone in {}s. {}/{} described. Wrote INDEX.md and index.jsonl in {}", started.elapsed().as_secs(), recs.iter().filter(|r| r.analysis.is_some()).count(), recs.len(), root.display());
        }
        "people" | "name" | "same" => {
            let usage = "Usage:\n  filterassist-cli people <folder>\n  filterassist-cli name <folder> <person number> <name>\n  filterassist-cli same <folder> <person number> <person number>";
            let root = PathBuf::from(rest.first().ok_or_else(|| anyhow!(usage))?).canonicalize().map_err(|_| anyhow!("Folder not found"))?;
            let number = |at: usize| rest.get(at).and_then(|n| n.parse::<i64>().ok()).ok_or_else(|| anyhow!(usage));
            match cmd {
                "name" => pipeline::name_person(&root, number(1)?, &rest.get(2..).unwrap_or_default().join(" "))?,
                // The second one stays, and takes the first one's files.
                "same" => pipeline::join_people(&root, number(1)?, number(2)?)?,
                _ => {}
            }
            let seen = IndexDb::open(&root)?.people();
            if seen.is_empty() { println!("No people found yet. Index the folder first: filterassist-cli index <folder>"); }
            for p in seen { println!("{:>5}  {:<28} {} file{}", p.id, p.label, p.files, if p.files == 1 { "" } else { "s" }); }
        }
        _ => println!("filterAssist command line\n  filterassist-cli models                 list models\n  filterassist-cli pull [model]           download a model\n  filterassist-cli speed [model]          time a downloaded model on this machine\n  filterassist-cli index <folder>         index a folder (--no-describe, --no-faces, --model <id>, --pace auto|cool|fast, --redo)\n  filterassist-cli people <folder>        list the people found by face, with their numbers\n  filterassist-cli name <folder> <number> <name>   give a person a name (no name takes it away)\n  filterassist-cli same <folder> <a> <b>  say that two people are one\n  filterassist-cli doctor                 show what this machine reports (for bug reports)"),
    }
    Ok(())
}
