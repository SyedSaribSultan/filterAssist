use anyhow::{anyhow, bail, Result};
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// When set, helper programs (ffmpeg, exiftool) run at background priority to keep the machine cool and responsive.
pub static LOW_PRIORITY: AtomicBool = AtomicBool::new(false);

pub struct RunResult { pub code: i32, pub stdout: Vec<u8>, pub stderr: String }

/// Build a command that never flashes a console window on Windows.
pub fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    c
}

/// Run a program and collect its output. No shell is involved, so odd file names are safe.
pub fn run<S: AsRef<std::ffi::OsStr>>(program: impl AsRef<std::ffi::OsStr>, args: &[S], timeout: Duration) -> RunResult {
    let low = LOW_PRIORITY.load(Ordering::Relaxed);
    // macOS: background quality-of-service moves the work to the efficiency cores. Linux: plain niceness.
    let mut cmd = if low && cfg!(target_os = "macos") { let mut c = command("taskpolicy"); c.arg("-b").arg(program.as_ref()); c }
        else if low && cfg!(target_os = "linux") { let mut c = command("nice"); c.args(["-n", "10"]).arg(program.as_ref()); c }
        else { command(program.as_ref()) };
    #[cfg(windows)]
    if low {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000 | 0x0000_4000); // CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS
    }
    cmd.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return RunResult { code: -1, stdout: vec![], stderr: e.to_string() },
    };
    let mut out = child.stdout.take().unwrap();
    let mut err = child.stderr.take().unwrap();
    let t_out = std::thread::spawn(move || { let mut b = Vec::new(); let _ = out.read_to_end(&mut b); b });
    let t_err = std::thread::spawn(move || { let mut b = Vec::new(); let _ = err.read_to_end(&mut b); b });
    let deadline = Instant::now() + timeout;
    let code = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.code().unwrap_or(-1),
            Ok(None) if Instant::now() > deadline => { let _ = child.kill(); let _ = child.wait(); break -1; }
            Ok(None) => std::thread::sleep(Duration::from_millis(15)),
            Err(_) => break -1,
        }
    };
    let stdout = t_out.join().unwrap_or_default();
    let stderr = String::from_utf8_lossy(&t_err.join().unwrap_or_default()).into_owned();
    RunResult { code, stdout, stderr }
}

fn http() -> Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder()
        .user_agent("curl/8.0 filterAssist")
        .connect_timeout(Duration::from_secs(20))
        .timeout(None)
        .build()?)
}

/// Download with resume: a partial file is continued, not restarted. Stalled connections are retried.
pub fn download(url: &str, dest: &Path, progress: &dyn Fn(u64, u64), cancel: &AtomicBool) -> Result<()> {
    let mut last = anyhow!("download failed");
    for attempt in 0..6u64 {
        match download_once(url, dest, progress, cancel) {
            Ok(()) => return Ok(()),
            Err(e) => {
                if cancel.load(Ordering::Relaxed) { bail!("Paused"); }
                last = e;
                std::thread::sleep(Duration::from_millis(1500 * (attempt + 1)));
            }
        }
    }
    Err(last)
}

fn download_once(url: &str, dest: &Path, progress: &dyn Fn(u64, u64), cancel: &AtomicBool) -> Result<()> {
    if let Some(parent) = dest.parent() { fs::create_dir_all(parent)?; }
    let part = PathBuf::from(format!("{}.part", dest.display()));
    let mut have = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    let client = http()?;
    let mut req = client.get(url);
    if have > 0 { req = req.header("Range", format!("bytes={have}-")); }
    let mut res = req.send()?;
    if res.status().as_u16() == 416 {
        let _ = fs::remove_file(&part);
        have = 0;
        res = client.get(url).send()?;
    }
    if !res.status().is_success() { bail!("Download failed ({}) for {url}", res.status().as_u16()); }
    let resumed = res.status().as_u16() == 206;
    if !resumed { have = 0; }
    let total = res.content_length().unwrap_or(0) + have;
    let mut file = OpenOptions::new().create(true).write(true).append(resumed).truncate(!resumed).open(&part)?;
    let mut received = have;
    let mut buf = vec![0u8; 256 * 1024];
    let mut last_report = Instant::now();
    // A reader thread would be needed to time out a silent socket; instead we rely on the OS
    // keepalive plus the outer retry loop, and check for cancellation between chunks.
    loop {
        if cancel.load(Ordering::Relaxed) { bail!("Paused"); }
        let n = res.read(&mut buf)?;
        if n == 0 { break; }
        file.write_all(&buf[..n])?;
        received += n as u64;
        if last_report.elapsed() > Duration::from_millis(200) { last_report = Instant::now(); progress(received, total); }
    }
    file.flush()?;
    drop(file);
    if total > 0 && received < total { bail!("Download ended early"); }
    progress(received, if total > 0 { total } else { received });
    fs::rename(&part, dest)?;
    Ok(())
}

pub fn get_json(url: &str) -> Result<serde_json::Value> {
    let res = http()?.get(url).timeout(Duration::from_secs(30)).send()?;
    if !res.status().is_success() { bail!("Request failed ({})", res.status().as_u16()); }
    Ok(res.json()?)
}

/// Every file under a directory, recursively.
pub fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = fs::read_dir(&d) else { continue };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() { stack.push(p) } else { out.push(p) }
        }
    }
    out
}

pub fn find(dir: &Path, name: &str) -> Option<PathBuf> {
    walk(dir).into_iter().find(|f| f.file_name().map(|n| n.to_string_lossy().eq_ignore_ascii_case(name)).unwrap_or(false))
}

// --- Small date helpers, so the engine needs no date library. ---

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// Seconds since 1970 for "YYYY-MM-DDTHH:MM:SS" (treated as UTC; only differences matter).
pub fn iso_seconds(s: &str) -> Option<i64> {
    let n = |a: usize, b: usize| s.get(a..b)?.parse::<i64>().ok();
    Some(days_from_civil(n(0, 4)?, n(5, 7)?, n(8, 10)?) * 86400 + n(11, 13)? * 3600 + n(14, 16)? * 60 + n(17, 19)?)
}

pub fn now_iso() -> String {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let (days, rem) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}
