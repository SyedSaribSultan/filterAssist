use crate::tools::ExifTool;
use crate::util::run;
use serde_json::{Map, Value};
use sha1::{Digest, Sha1};
use std::collections::HashMap;
use std::ffi::OsString;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Duration;

const IMAGE: &str = "jpg jpeg jpe png webp gif bmp tif tiff heic heif avif psd jp2 j2k exr tga dpx hdr jxl";
const RAW: &str = "cr2 cr3 crw nef nrw arw srf sr2 raf orf ori rw2 pef dng x3f 3fr fff iiq erf mef mos mrw srw rwl kdc dcr gpr";
const VIDEO: &str = "mp4 mov m4v avi mkv webm mts m2ts mxf mpg mpeg wmv 3gp flv ogv ts vob braw r3d";

pub fn kind_of(file: &Path) -> Option<&'static str> {
    let ext = file.extension()?.to_string_lossy().to_lowercase();
    let has = |list: &str| list.split(' ').any(|e| e == ext);
    if has(IMAGE) { Some("image") } else if has(RAW) { Some("raw") } else if has(VIDEO) { Some("video") } else { None }
}

/// Cheap fingerprint: size plus the first and last 64 KB. Spots renamed or moved files without reading gigabytes.
pub fn quick_hash(file: &Path, size: u64) -> std::io::Result<String> {
    let mut h = Sha1::new();
    h.update(size.to_string().as_bytes());
    let mut f = fs::File::open(file)?;
    let n = size.min(65536) as usize;
    let mut buf = vec![0u8; n];
    f.read_exact(&mut buf)?;
    h.update(&buf);
    if size > n as u64 {
        f.seek(SeekFrom::Start(size - n as u64))?;
        f.read_exact(&mut buf)?;
        h.update(&buf);
    }
    Ok(h.finalize().iter().take(10).map(|b| format!("{b:02x}")).collect())
}

const TAGS: &[&str] = &["FileType", "MIMEType", "ImageWidth", "ImageHeight", "Orientation", "Rotation", "DateTimeOriginal", "CreateDate", "MediaCreateDate", "OffsetTimeOriginal",
    "Make", "Model", "LensModel", "Lens", "FocalLength", "FocalLengthIn35mmFormat", "FNumber", "ExposureTime", "ISO", "ExposureCompensation", "Flash", "WhiteBalance",
    "GPSLatitude", "GPSLongitude", "GPSAltitude", "Duration", "VideoFrameRate", "CompressorID", "CompressorName", "VideoCodec", "AudioFormat", "AudioChannels", "AvgBitrate",
    "ColorSpace", "ProfileDescription", "BitsPerSample", "Artist", "Copyright", "Title", "Description", "Keywords", "Subject", "Rating", "Software"];

fn exif_args(exif: &ExifTool) -> Vec<OsString> { exif.pre.iter().map(|p| p.clone().into_os_string()).collect() }

/// Read facts for many files in one exiftool call. Results come back in the order the files were given.
pub fn read_metadata(exif: &ExifTool, files: &[PathBuf]) -> Vec<Map<String, Value>> {
    let argfile = std::env::temp_dir().join(format!("fa-args-{}-{}.txt", std::process::id(), files.len()));
    let list: Vec<String> = files.iter().map(|f| f.to_string_lossy().into_owned()).collect();
    let _ = fs::write(&argfile, list.join("\n"));
    let mut args = exif_args(exif);
    for a in ["-json", "-n", "-fast2", "-charset", "filename=utf8", "-api", "largefilesupport=1"] { args.push(a.into()); }
    for t in TAGS { args.push(format!("-{t}").into()); }
    args.push("-@".into());
    args.push(argfile.clone().into_os_string());
    let r = run(&exif.cmd, &args, Duration::from_secs(300));
    let _ = fs::remove_file(&argfile);
    // exiftool echoes each file as SourceFile; match on a normalised form so slashes and case never matter.
    let norm = |s: &str| s.replace('\\', "/").to_lowercase();
    let mut by_source: HashMap<String, Map<String, Value>> = HashMap::new();
    if let Ok(Value::Array(items)) = serde_json::from_slice::<Value>(&r.stdout) {
        for item in items {
            if let Value::Object(mut m) = item {
                if let Some(Value::String(src)) = m.remove("SourceFile") { by_source.insert(norm(&src), m); }
            }
        }
    }
    list.iter().map(|f| by_source.remove(&norm(f)).unwrap_or_default()).collect()
}

/// "2026:11:02 14:03:10" -> "2026-11-02T14:03:10"
pub fn exif_date(v: Option<&Value>) -> Option<String> {
    let s = v?.as_str()?;
    let b = s.as_bytes();
    if b.len() < 19 || b[4] != b':' || b[7] != b':' || s.starts_with("0000") { return None; }
    Some(format!("{}-{}-{}T{}", &s[0..4], &s[5..7], &s[8..10], &s[11..19]))
}

/// Pull the JPEG a camera embeds in a RAW file. Far faster than developing the RAW, and it shows the camera's own rendering.
fn embedded_preview(exif: &ExifTool, file: &Path, dest: &Path) -> bool {
    let mut best: Vec<u8> = vec![];
    for tag in ["JpgFromRaw", "PreviewImage", "OtherImage", "ThumbnailImage"] {
        let mut args = exif_args(exif);
        for a in ["-b", &format!("-{tag}"), "-charset", "filename=utf8"] { args.push(a.into()); }
        args.push(file.as_os_str().to_os_string());
        let r = run(&exif.cmd, &args, Duration::from_secs(60));
        if r.stdout.len() > best.len().max(2000) { best = r.stdout; }
        if best.len() > 300_000 { break; }
    }
    !best.is_empty() && fs::write(dest, best).is_ok()
}

fn rotate_filter(orientation: i64) -> &'static str {
    match orientation { 2 => "hflip,", 3 => "hflip,vflip,", 4 => "vflip,", 5 => "transpose=0,", 6 => "transpose=1,", 7 => "transpose=3,", 8 => "transpose=2,", _ => "" }
}
pub const PREVIEW_PX: u32 = 1280;
fn fit(n: u32) -> String { format!("scale='min({n},iw)':'min({n},ih)':force_original_aspect_ratio=decrease:flags=bicubic") }

pub struct PreviewResult { pub ok: bool, pub phash: Option<String>, pub frames: u32, pub error: Option<String> }
pub fn thumb_name(id: i64) -> String { format!("{id}.jpg") }
pub fn preview_name(id: i64) -> String { format!("{id}_p.jpg") }
pub fn frame_name(id: i64, i: u32) -> String { format!("{id}_f{i}.jpg") }

/// One ffmpeg pass makes three things from a still: the viewer preview, the grid thumbnail,
/// and a 9x8 grey image used as a perceptual fingerprint for grouping near-identical frames.
fn still_previews(ffmpeg: &Path, src: &Path, dir: &Path, id: i64, orientation: i64) -> PreviewResult {
    let graph = format!("[0:v:0]{}format=rgb24,split=3[a][b][c];[a]{}[p];[b]{}[t];[c]scale=9:8:flags=area,format=gray[h]", rotate_filter(orientation), fit(PREVIEW_PX), fit(420));
    let (preview, thumb) = (dir.join(preview_name(id)), dir.join(thumb_name(id)));
    let mut args: Vec<OsString> = ["-v", "error", "-y", "-noautorotate", "-i"].iter().map(|s| s.into()).collect();
    args.push(src.as_os_str().to_os_string());
    for a in ["-filter_complex", &graph, "-map", "[p]", "-frames:v", "1", "-q:v", "3"] { args.push(a.into()); }
    args.push(preview.clone().into_os_string());
    for a in ["-map", "[t]", "-frames:v", "1", "-q:v", "5"] { args.push(a.into()); }
    args.push(thumb.clone().into_os_string());
    for a in ["-map", "[h]", "-frames:v", "1", "-f", "rawvideo", "pipe:1"] { args.push(a.into()); }
    let r = run(ffmpeg, &args, Duration::from_secs(120));
    let ok = thumb.exists() && preview.exists();
    PreviewResult {
        ok,
        phash: if ok && r.stdout.len() >= 72 { Some(dhash(&r.stdout)) } else { None },
        frames: 0,
        error: if ok { None } else { r.stderr.trim().lines().last().map(|s| s.to_string()) },
    }
}

/// Difference hash: each bit says whether a pixel is brighter than its right-hand neighbour.
fn dhash(gray: &[u8]) -> String {
    let mut bits: u64 = 0;
    for y in 0..8 { for x in 0..8 { bits = (bits << 1) | (gray[y * 9 + x] > gray[y * 9 + x + 1]) as u64; } }
    format!("{bits:016x}")
}
pub fn hamming(a: &str, b: &str) -> u32 {
    match (u64::from_str_radix(a, 16), u64::from_str_radix(b, 16)) { (Ok(x), Ok(y)) => (x ^ y).count_ones(), _ => 64 }
}

pub fn make_image_previews(ffmpeg: &Path, exif: &ExifTool, file: &Path, kind: &str, dir: &Path, id: i64, orientation: i64) -> PreviewResult {
    let tmp = dir.join(format!("{id}_src.jpg"));
    let result = (|| {
        if kind == "raw" && embedded_preview(exif, file, &tmp) {
            let r = still_previews(ffmpeg, &tmp, dir, id, orientation);
            if r.ok { return r; }
        }
        let r = still_previews(ffmpeg, file, dir, id, orientation);
        if r.ok { return r; }
        // macOS can decode almost anything Finder can show (HEIC, most RAW, PSD); use it as the fallback.
        if cfg!(target_os = "macos") {
            let args: Vec<OsString> = vec!["-s".into(), "format".into(), "jpeg".into(), "-Z".into(), "2000".into(), file.as_os_str().to_os_string(), "--out".into(), tmp.clone().into_os_string()];
            let s = run("sips", &args, Duration::from_secs(120));
            if s.code == 0 && tmp.exists() {
                let r2 = still_previews(ffmpeg, &tmp, dir, id, 1);
                if r2.ok { return r2; }
            }
        }
        r
    })();
    let _ = fs::remove_file(&tmp);
    result
}

/// Evenly spaced frames: cheap (seeks, no full decode) and the standard baseline for small vision models.
pub fn frame_times(duration: f64) -> Vec<f64> {
    if duration < 1.0 { return vec![0.0]; }
    let n = if duration < 8.0 { 3 } else { (((duration / 15.0).ceil() as usize) + 2).min(6) };
    (0..n).map(|i| (((i as f64 + 0.5) / n as f64) * duration * 100.0).round() / 100.0).collect()
}

pub fn make_video_previews(ffmpeg: &Path, file: &Path, dir: &Path, id: i64, duration: f64) -> PreviewResult {
    let mut frames = 0u32;
    let mut last_err: Option<String> = None;
    for t in frame_times(duration) {
        let dest = dir.join(frame_name(id, frames + 1));
        let mut args: Vec<OsString> = vec!["-v".into(), "error".into(), "-y".into(), "-ss".into(), t.to_string().into(), "-i".into(), file.as_os_str().to_os_string()];
        for a in ["-frames:v", "1", "-vf", &format!("{},format=yuvj420p", fit(896)), "-q:v", "4"] { args.push(a.into()); }
        args.push(dest.clone().into_os_string());
        let r = run(ffmpeg, &args, Duration::from_secs(120));
        if fs::metadata(&dest).map(|m| m.len() > 0).unwrap_or(false) { frames += 1; }
        else { last_err = r.stderr.trim().lines().last().map(|s| s.to_string()).or(last_err); }
    }
    if frames == 0 { return PreviewResult { ok: false, phash: None, frames: 0, error: last_err.or(Some("Could not decode this video".into())) }; }
    let poster = dir.join(frame_name(id, frames.min(2)));
    let mut r = still_previews(ffmpeg, &poster, dir, id, 1);
    r.frames = frames;
    r
}
