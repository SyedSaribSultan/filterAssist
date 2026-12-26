//! Finding faces in a picture and turning each into a vector that says whose face it is.
//! Grouping the vectors into people is `people.rs`.
//!
//! Two small models from OpenCV Zoo do the work, run in pure Rust: YuNet finds faces and their eyes, nose
//! and mouth (MIT), SFace turns a straightened face into 128 numbers (Apache-2.0). Both are downloaded on
//! first use, like the other helpers.
use crate::paths::{ensure, models_dir};
use crate::people::Limits;
use crate::tools::ToolProgress;
use crate::util::download;
use anyhow::{anyhow, bail, Result};
use rten::{Model, NodeId, RunOptions, ThreadPool};
use rten_tensor::prelude::*;
use rten_tensor::Tensor;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

/// Stored with every look at a file. Vectors of another model cannot be compared with these.
pub const MODEL: &str = "yunet-2023mar+sface-2021dec";
/// How alike two faces must be for SFace vectors. Its authors call 0.363 the same person for one pair.
/// These are higher because one wrong join is worse than one person shown twice. Measured on 831 labelled
/// press photos of 245 people (docs/TESTING.md): lower values mixed people up, higher ones split them.
pub const LIMITS: Limits = Limits { join: 0.46, merge: 0.58 };

/// (file name, bytes, address). Pinned to a revision, so the bytes never change.
const FILES: [(&str, u64, &str); 2] = [
    ("face_detection_yunet_2023mar.onnx", 232_589, "https://huggingface.co/opencv/face_detection_yunet/resolve/3cc26e7f1014a5ee5d74a42acee58bafc9d0a310/face_detection_yunet_2023mar.onnx"),
    ("face_recognition_sface_2021dec.onnx", 38_696_353, "https://huggingface.co/opencv/face_recognition_sface/resolve/3d7082438a6e4551e840c9b2bb60b71e8da4b524/face_recognition_sface_2021dec.onnx"),
];
/// The detector looks at a square of this side; the picture is shrunk to fit and the rest stays black.
const LOOK: usize = 640;
const OUTPUTS: [&str; 12] = ["cls_8", "cls_16", "cls_32", "obj_8", "obj_16", "obj_32", "bbox_8", "bbox_16", "bbox_32", "kps_8", "kps_16", "kps_32"];
/// Below this the detector is guessing, and a smaller face has too few pixels to tell people apart.
const SURE: f32 = 0.75;
const SMALLEST: f32 = 40.0;
/// Two boxes that share this much are one face.
const SAME_BOX: f32 = 0.3;

fn folder() -> PathBuf { ensure(models_dir().join("faces")) }
pub fn is_ready() -> bool { FILES.iter().all(|(name, bytes, _)| std::fs::metadata(folder().join(name)).map(|m| m.len() == *bytes).unwrap_or(false)) }

/// One face in a picture.
pub struct Found {
    /// Left, top, width, height as fractions of the picture.
    pub rect: [f64; 4],
    pub score: f64,
    /// Length 1, ready to compare.
    pub vec: Vec<f32>,
}

struct Spot { score: f32, rect: [f32; 4], marks: [[f32; 2]; 5] }

pub struct Finder { detect: Model, embed: Model, input: NodeId, outputs: Vec<NodeId>, threads: Arc<ThreadPool> }

impl Finder {
    /// Downloads the two models when they are missing, then loads them. The models are small: spread over
    /// every core they finish no sooner and only heat the machine, so `threads` stays low.
    pub fn load(progress: ToolProgress, threads: usize) -> Result<Finder> {
        let never = AtomicBool::new(false);
        let total: u64 = FILES.iter().map(|f| f.1).sum();
        let mut before = 0u64;
        for (name, bytes, url) in FILES {
            let file = folder().join(name);
            if std::fs::metadata(&file).map(|m| m.len() != bytes).unwrap_or(true) {
                let _ = std::fs::remove_file(&file);
                download(url, &file, &|r, _| progress("Face models", before + r, total), &never)?;
                if std::fs::metadata(&file)?.len() != bytes { let _ = std::fs::remove_file(&file); bail!("The face model download was not complete"); }
            }
            before += bytes;
        }
        let detect = Model::load_file(folder().join(FILES[0].0))?;
        let embed = Model::load_file(folder().join(FILES[1].0))?;
        let input = *detect.input_ids().first().ok_or_else(|| anyhow!("The face detector has no input"))?;
        let outputs = OUTPUTS.iter().map(|name| detect.node_id(name)).collect::<Result<Vec<_>, _>>()?;
        Ok(Finder { detect, embed, input, outputs, threads: Arc::new(ThreadPool::with_num_threads(threads.max(1))) })
    }

    fn options(&self) -> Option<RunOptions> {
        let mut options = RunOptions::default();
        options.thread_pool = Some(self.threads.clone());
        Some(options)
    }

    /// Every clear face in a JPEG picture.
    pub fn look(&self, picture: &Path) -> Result<Vec<Found>> {
        let decoded = image::open(picture)?.to_rgb8();
        let img = Rgb { w: decoded.width() as usize, h: decoded.height() as usize, px: decoded.into_raw() };
        if img.w == 0 || img.h == 0 { return Ok(vec![]); }
        let mut found = vec![];
        for spot in self.spots(&img)? {
            if spot.score < SURE || spot.rect[2].min(spot.rect[3]) < SMALLEST { continue; }
            let cut = align(&img, &spot.marks);
            // The model takes red, green and blue as three planes, values 0 to 255.
            let mut planes = vec![0f32; 3 * CUT * CUT];
            for (i, px) in cut.chunks_exact(3).enumerate() { for c in 0..3 { planes[c * CUT * CUT + i] = px[c] as f32; } }
            let out: Tensor<f32> = self.embed.run_one(Tensor::from_data(&[1, 3, CUT, CUT], planes).view().into(), self.options())?.try_into()?;
            let vec = out.to_vec();
            let length = vec.iter().map(|v| v * v).sum::<f32>().sqrt();
            if length <= 0.0 { continue; }
            let [x, y, w, h] = spot.rect;
            let (left, top) = (x.max(0.0), y.max(0.0));
            let (right, bottom) = ((x + w).min(img.w as f32), (y + h).min(img.h as f32));
            found.push(Found {
                rect: [(left / img.w as f32) as f64, (top / img.h as f32) as f64, ((right - left) / img.w as f32) as f64, ((bottom - top) / img.h as f32) as f64],
                score: spot.score as f64,
                vec: vec.iter().map(|v| v / length).collect(),
            });
        }
        Ok(found)
    }

    /// Where the faces are, in pixels of the picture, surest first.
    fn spots(&self, img: &Rgb) -> Result<Vec<Spot>> {
        let scale = (LOOK as f32 / img.w as f32).min(LOOK as f32 / img.h as f32);
        let (w, h) = (((img.w as f32 * scale).round() as usize).clamp(1, LOOK), ((img.h as f32 * scale).round() as usize).clamp(1, LOOK));
        // The model takes blue, green and red as three planes, values 0 to 255.
        let mut planes = vec![0f32; 3 * LOOK * LOOK];
        for y in 0..h {
            for x in 0..w {
                let px = sample(img, (x as f32 + 0.5) / scale - 0.5, (y as f32 + 0.5) / scale - 0.5);
                for c in 0..3 { planes[c * LOOK * LOOK + y * LOOK + x] = px[2 - c] as f32; }
            }
        }
        let input = Tensor::from_data(&[1, 3, LOOK, LOOK], planes);
        let raw = self.detect.run(vec![(self.input, input.view().into())], &self.outputs, self.options())?;
        let out: Vec<Vec<f32>> = raw.into_iter().map(|o| { let t: Tensor<f32> = o.try_into()?; Ok(t.to_vec()) }).collect::<Result<_>>()?;
        let mut spots = vec![];
        for (i, step) in [8usize, 16, 32].into_iter().enumerate() {
            let (cols, rows) = (LOOK / step, LOOK / step);
            let (cls, obj, boxes, points) = (&out[i], &out[i + 3], &out[i + 6], &out[i + 9]);
            let step = step as f32;
            for r in 0..rows {
                for c in 0..cols {
                    let at = r * cols + c;
                    let score = (cls[at].clamp(0.0, 1.0) * obj[at].clamp(0.0, 1.0)).sqrt();
                    if score < SURE { continue; }
                    let (cx, cy) = ((c as f32 + boxes[at * 4]) * step, (r as f32 + boxes[at * 4 + 1]) * step);
                    let (bw, bh) = (boxes[at * 4 + 2].exp() * step, boxes[at * 4 + 3].exp() * step);
                    let mut marks = [[0f32; 2]; 5];
                    for (n, m) in marks.iter_mut().enumerate() { *m = [(points[at * 10 + 2 * n] + c as f32) * step / scale, (points[at * 10 + 2 * n + 1] + r as f32) * step / scale]; }
                    spots.push(Spot { score, rect: [(cx - bw / 2.0) / scale, (cy - bh / 2.0) / scale, bw / scale, bh / scale], marks });
                }
            }
        }
        spots.sort_by(|a, b| b.score.total_cmp(&a.score));
        let mut kept: Vec<Spot> = vec![];
        for spot in spots { if kept.iter().all(|k| overlap(&k.rect, &spot.rect) < SAME_BOX) { kept.push(spot); } }
        Ok(kept)
    }
}

/// The shared part of two boxes as a share of the area they cover together.
fn overlap(a: &[f32; 4], b: &[f32; 4]) -> f32 {
    let w = (a[0] + a[2]).min(b[0] + b[2]) - a[0].max(b[0]);
    let h = (a[1] + a[3]).min(b[1] + b[3]) - a[1].max(b[1]);
    if w <= 0.0 || h <= 0.0 { 0.0 } else { w * h / (a[2] * a[3] + b[2] * b[3] - w * h) }
}

/// A decoded picture: `px` holds red, green, blue for each pixel, row by row.
pub struct Rgb { pub w: usize, pub h: usize, pub px: Vec<u8> }

/// The side of the square a face is cut to, and where the two eyes, the nose tip and the two mouth
/// corners sit in it. Face models are trained on faces placed exactly like this.
pub const CUT: usize = 112;
const PLACES: [[f32; 2]; 5] = [[38.2946, 51.6963], [73.5318, 51.5014], [56.0252, 71.7366], [41.5493, 92.3655], [70.7299, 92.2041]];

/// Turn, scale and move the picture so the five points of a face land on their places, and cut the square.
/// The best fit has a closed form when points are read as complex numbers: place = a * point + t.
pub fn align(img: &Rgb, marks: &[[f32; 2]; 5]) -> Vec<u8> {
    let mean = |p: &[[f32; 2]; 5]| p.iter().fold([0.0, 0.0], |m, q| [m[0] + q[0] / 5.0, m[1] + q[1] / 5.0]);
    let (pm, qm) = (mean(marks), mean(&PLACES));
    let (mut re, mut im, mut spread) = (0.0f32, 0.0f32, 0.0f32);
    for (p, q) in marks.iter().zip(&PLACES) {
        let (px, py, qx, qy) = (p[0] - pm[0], p[1] - pm[1], q[0] - qm[0], q[1] - qm[1]);
        re += px * qx + py * qy;
        im += px * qy - py * qx;
        spread += px * px + py * py;
    }
    let (ar, ai) = (re / spread.max(1e-6), im / spread.max(1e-6));
    let size = (ar * ar + ai * ai).max(1e-12);
    let mut out = vec![0u8; CUT * CUT * 3];
    for y in 0..CUT {
        for x in 0..CUT {
            // Back from the square into the picture: point = (place - t) / a.
            let (dx, dy) = (x as f32 - qm[0], y as f32 - qm[1]);
            let sx = (dx * ar + dy * ai) / size + pm[0];
            let sy = (dy * ar - dx * ai) / size + pm[1];
            let px = sample(img, sx, sy);
            out[(y * CUT + x) * 3..][..3].copy_from_slice(&px);
        }
    }
    out
}

/// The colour at a point between pixels, mixed from its four neighbours. Outside the picture is black.
fn sample(img: &Rgb, x: f32, y: f32) -> [u8; 3] {
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let at = |xi: f32, yi: f32, c: usize| -> f32 {
        if xi < 0.0 || yi < 0.0 || xi >= img.w as f32 || yi >= img.h as f32 { return 0.0; }
        img.px[(yi as usize * img.w + xi as usize) * 3 + c] as f32
    };
    let mut out = [0u8; 3];
    for (c, slot) in out.iter_mut().enumerate() {
        let top = at(x0, y0, c) * (1.0 - fx) + at(x0 + 1.0, y0, c) * fx;
        let bottom = at(x0, y0 + 1.0, c) * (1.0 - fx) + at(x0 + 1.0, y0 + 1.0, c) * fx;
        *slot = (top * (1.0 - fy) + bottom * fy).round() as u8;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A grey picture with one bright dot per face point, the face twice as large as the cut and turned.
    #[test]
    fn a_large_turned_face_lands_on_its_places() {
        let (w, h) = (640usize, 480usize);
        let (turn, scale, shift) = (0.5f32, 2.0f32, [300.0f32, 200.0f32]);
        let mut marks = [[0.0f32; 2]; 5];
        for (m, p) in marks.iter_mut().zip(&PLACES) {
            let (x, y) = (p[0] - 56.0, p[1] - 56.0);
            *m = [scale * (x * turn.cos() - y * turn.sin()) + shift[0], scale * (x * turn.sin() + y * turn.cos()) + shift[1]];
        }
        let mut img = Rgb { w, h, px: vec![40; w * h * 3] };
        for (i, m) in marks.iter().enumerate() {
            for dy in -3i32..=3 { for dx in -3i32..=3 {
                let (x, y) = ((m[0].round() as i32 + dx) as usize, (m[1].round() as i32 + dy) as usize);
                img.px[(y * w + x) * 3 + i % 3] = 255;
            } }
        }
        let cut = align(&img, &marks);
        for (i, p) in PLACES.iter().enumerate() {
            let (x, y) = (p[0].round() as usize, p[1].round() as usize);
            assert!(cut[(y * CUT + x) * 3 + i % 3] > 200, "point {i} is not where it belongs");
        }
        assert_eq!(cut[0], 40, "a corner away from every point stays grey");
    }
}
