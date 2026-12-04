//! Helper programs (llama.cpp, ffmpeg, exiftool). Pinned versions, fetched on first use
//! from their own publishers so the installer stays small.
use crate::paths::tools_dir;
use crate::util::{download, find, run, walk};
use anyhow::{anyhow, bail, Result};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

pub const LLAMA_TAG: &str = "b12977";
pub const EXIFTOOL_VERSION: &str = "13.65";
const FFMPEG_MAC_TAG: &str = "b6.1.1";
const FFMPEG_BTBN: &str = "ffmpeg-n8.1-latest";

const ARCH: &str = if cfg!(target_arch = "aarch64") { "arm64" } else { "x64" };
const EXE: &str = if cfg!(windows) { ".exe" } else { "" };

/// (label, received bytes, total bytes)
pub type ToolProgress<'a> = &'a (dyn Fn(&str, u64, u64) + Sync);

/// Which llama.cpp build to use: "metal" | "vulkan" | "cpu" | "cuda".
pub fn resolve_variant(backend: &str) -> &'static str {
    if cfg!(target_os = "macos") { return "metal"; }
    match backend {
        "cpu" => "cpu",
        "cuda" if ARCH == "x64" => "cuda",
        _ => "vulkan",
    }
}

fn llama_assets(variant: &str) -> Vec<String> {
    let p = format!("llama-{LLAMA_TAG}-bin-");
    if cfg!(target_os = "macos") { return vec![format!("{p}macos-{ARCH}.tar.gz")]; }
    if cfg!(windows) {
        if variant == "cuda" { return vec![format!("{p}win-cuda-13.5-x64.zip"), "cudart-llama-bin-win-cuda-13.5-x64.zip".into()]; }
        return vec![format!("{p}win-{}-{ARCH}.zip", if variant == "vulkan" { "vulkan" } else { "cpu" })];
    }
    if variant == "cuda" { return vec![format!("{p}ubuntu-cuda-13.5-{ARCH}.tar.gz"), format!("cudart-llama-{LLAMA_TAG}-bin-ubuntu-cuda-13.5-{ARCH}.tar.gz")]; }
    vec![format!("{p}ubuntu-{}{ARCH}.tar.gz", if variant == "vulkan" { "vulkan-" } else { "" })]
}

fn extract(archive: &Path, dest: &Path) -> Result<()> {
    fs::create_dir_all(dest)?;
    // bsdtar (macOS, Windows 10+) reads zip and tar; GNU tar on Linux reads the tar archives used there.
    let tar: PathBuf = if cfg!(windows) {
        PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into())).join("System32").join("tar.exe")
    } else { PathBuf::from("tar") };
    let r = run(&tar, &["-xf".as_ref(), archive.as_os_str(), "-C".as_ref(), dest.as_os_str()], Duration::from_secs(900));
    if r.code != 0 { bail!("Could not unpack {}: {}", archive.display(), r.stderr.chars().take(300).collect::<String>()); }
    Ok(())
}

#[cfg(unix)]
fn make_executable(p: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(p, fs::Permissions::from_mode(0o755));
}
#[cfg(not(unix))]
fn make_executable(_p: &Path) {}

pub fn ensure_llama(backend: &str, progress: ToolProgress) -> Result<(PathBuf, &'static str)> {
    let variant = resolve_variant(backend);
    let dir = tools_dir().join(format!("llama-{LLAMA_TAG}-{variant}"));
    let name = format!("llama-server{EXE}");
    if let Some(bin) = find(&dir, &name) { return Ok((bin, variant)); }
    let tmp = tools_dir().join(format!("llama-{LLAMA_TAG}-{variant}.tmp"));
    let _ = fs::remove_dir_all(&tmp);
    let never = AtomicBool::new(false);
    for asset in llama_assets(variant) {
        let file = tools_dir().join(&asset);
        download(&format!("https://github.com/ggml-org/llama.cpp/releases/download/{LLAMA_TAG}/{asset}"), &file, &|r, t| progress("AI runtime", r, t), &never)?;
        extract(&file, &tmp)?;
        let _ = fs::remove_file(&file);
    }
    fs::rename(&tmp, &dir)?;
    for f in walk(&dir) { if f.extension().is_none() { make_executable(&f); } }
    let bin = find(&dir, &name).ok_or_else(|| anyhow!("AI runtime download did not contain llama-server"))?;
    Ok((bin, variant))
}

pub fn ensure_ffmpeg(progress: ToolProgress) -> Result<PathBuf> {
    let dir = tools_dir().join("ffmpeg");
    let name = format!("ffmpeg{EXE}");
    if let Some(bin) = find(&dir, &name) { return Ok(bin); }
    let tmp = tools_dir().join("ffmpeg.tmp");
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp)?;
    let never = AtomicBool::new(false);
    let report = |r: u64, t: u64| progress("Media decoder", r, t);
    if cfg!(target_os = "macos") {
        let gz = tools_dir().join("ffmpeg.gz");
        download(&format!("https://github.com/eugeneware/ffmpeg-static/releases/download/{FFMPEG_MAC_TAG}/ffmpeg-darwin-{ARCH}.gz"), &gz, &report, &never)?;
        let mut input = flate2::read::GzDecoder::new(fs::File::open(&gz)?);
        let mut output = fs::File::create(tmp.join("ffmpeg"))?;
        std::io::copy(&mut input, &mut output)?;
        make_executable(&tmp.join("ffmpeg"));
        let _ = fs::remove_file(&gz);
    } else {
        // Windows: the build with DLLs beside the exe (smaller). Linux: fully static, no library path setup.
        let file_name = if cfg!(windows) {
            format!("{FFMPEG_BTBN}-{}-lgpl-shared-8.1.zip", if ARCH == "arm64" { "winarm64" } else { "win64" })
        } else {
            format!("{FFMPEG_BTBN}-{}-lgpl-8.1.tar.xz", if ARCH == "arm64" { "linuxarm64" } else { "linux64" })
        };
        let file = tools_dir().join(&file_name);
        download(&format!("https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/{file_name}"), &file, &report, &never)?;
        extract(&file, &tmp)?;
        let _ = fs::remove_file(&file);
    }
    fs::rename(&tmp, &dir)?;
    find(&dir, &name).ok_or_else(|| anyhow!("Media decoder download did not contain ffmpeg"))
}

/// How to invoke exiftool: a program plus leading arguments.
#[derive(Clone)]
pub struct ExifTool { pub cmd: PathBuf, pub pre: Vec<PathBuf> }

pub fn ensure_exiftool(progress: ToolProgress) -> Result<ExifTool> {
    let dir = tools_dir().join(format!("exiftool-{EXIFTOOL_VERSION}"));
    let locate = |dir: &Path| -> Option<ExifTool> {
        if cfg!(windows) { find(dir, "exiftool.exe").map(|cmd| ExifTool { cmd, pre: vec![] }) }
        else { find(dir, "exiftool").map(|script| ExifTool { cmd: PathBuf::from("perl"), pre: vec![script] }) }
    };
    if let Some(t) = locate(&dir) { return Ok(t); }
    // Windows needs the packaged build (it carries its own Perl); elsewhere the plain script runs on the system Perl.
    let (name, url) = if cfg!(windows) {
        let n = format!("exiftool-{EXIFTOOL_VERSION}_64.zip");
        let u = format!("https://sourceforge.net/projects/exiftool/files/{n}/download");
        (n, u)
    } else {
        (format!("exiftool-{EXIFTOOL_VERSION}.tar.gz"), format!("https://github.com/exiftool/exiftool/archive/refs/tags/{EXIFTOOL_VERSION}.tar.gz"))
    };
    let file = tools_dir().join(&name);
    let never = AtomicBool::new(false);
    download(&url, &file, &|r, t| progress("Metadata reader", r, t), &never)?;
    let tmp = tools_dir().join(format!("exiftool-{EXIFTOOL_VERSION}.tmp"));
    let _ = fs::remove_dir_all(&tmp);
    extract(&file, &tmp)?;
    let _ = fs::remove_file(&file);
    if cfg!(windows) {
        if let Some(k) = walk(&tmp).into_iter().find(|f| f.file_name().map(|n| n.to_string_lossy().eq_ignore_ascii_case("exiftool(-k).exe")).unwrap_or(false)) {
            let _ = fs::rename(&k, k.with_file_name("exiftool.exe"));
        }
    }
    fs::rename(&tmp, &dir)?;
    locate(&dir).ok_or_else(|| anyhow!("Metadata reader download did not contain exiftool"))
}
