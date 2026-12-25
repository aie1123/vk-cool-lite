//! A single bounded decoder feeds both the LCD and its preview.
use super::protocol::Result;
use image::{imageops, RgbaImage};
use serde::{Deserialize, Serialize};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError};
use std::time::Duration;

mod draft;
pub(super) use draft::Draft;

#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Fit {
    Cover,
    Contain,
}

#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
pub struct View {
    pub fit: Fit,
    pub zoom: u16,
    pub pan_x: i16,
    pub pan_y: i16,
}

impl Default for View {
    fn default() -> Self {
        Self {
            fit: Fit::Cover,
            zoom: 100,
            pan_x: 0,
            pan_y: 0,
        }
    }
}

impl View {
    pub fn valid(self) -> bool {
        (25..=400).contains(&self.zoom)
            && (-100..=100).contains(&self.pan_x)
            && (-100..=100).contains(&self.pan_y)
    }

    // Pan runs from the left/top edge to the right/bottom edge of the available slack.
    fn placement(self, (sw, sh): (u32, u32), (width, height): (u32, u32)) -> (u32, u32, i64, i64) {
        let sx = width as f64 / sw as f64;
        let sy = height as f64 / sh as f64;
        let scale = match self.fit {
            Fit::Cover => sx.max(sy),
            Fit::Contain => sx.min(sy),
        } * self.zoom as f64
            / 100.;
        let w = (sw as f64 * scale).round().max(1.) as u32;
        let h = (sh as f64 * scale).round().max(1.) as u32;
        let offset = |size: u32, scaled: u32, pan: i16| {
            ((size as f64 - scaled as f64) * (100 + pan) as f64 / 200.).round() as i64
        };
        (
            w,
            h,
            offset(width, w, self.pan_x),
            offset(height, h, self.pan_y),
        )
    }

    pub fn still(self, path: &str, size: (u32, u32)) -> Result<RgbaImage> {
        let src = load_still(path)?;
        self.place_still(&src, size, &mut None)
    }

    fn place_still(
        self,
        src: &image::DynamicImage,
        size: (u32, u32),
        cached: &mut Option<RgbaImage>,
    ) -> Result<RgbaImage> {
        let (w, h, x, y) = self.placement((src.width(), src.height()), size);
        if w as u64 * h as u64 > 32_000_000 {
            return Err("图片比例过大，请缩小或使用完整模式".into());
        }
        let mut out = RgbaImage::new(size.0, size.1);
        if cached
            .as_ref()
            .is_none_or(|image| image.dimensions() != (w, h))
        {
            cached.take();
            *cached = Some(
                src.resize_exact(w, h, imageops::FilterType::Triangle)
                    .into_rgba8(),
            );
        }
        imageops::replace(&mut out, cached.as_ref().unwrap(), x, y);
        Ok(out)
    }

    fn project(self, src: RgbaImage, size: (u32, u32)) -> RgbaImage {
        if src.dimensions() == size && self.zoom == 100 {
            return src;
        }
        self.project_ref(&src, size)
    }

    fn project_ref(self, src: &RgbaImage, size: (u32, u32)) -> RgbaImage {
        let (w, h, x, y) = self.placement(src.dimensions(), size);
        let mut out = RgbaImage::new(size.0, size.1);
        if src.dimensions() == (w, h) {
            imageops::replace(&mut out, src, x, y);
            return out;
        }

        // Sample only the visible rectangle. Zooming a 4K frame to 400% should
        // never allocate or resize the entire off-screen image.
        let xs = samples(src.width(), w, x, size.0);
        let ys = samples(src.height(), h, y, size.1);
        for (dy, top, bottom, v) in ys {
            for &(dx, left, right, u) in &xs {
                let a = src.get_pixel(left, top);
                let b = src.get_pixel(right, top);
                let c = src.get_pixel(left, bottom);
                let d = src.get_pixel(right, bottom);
                let pixel = out.get_pixel_mut(dx, dy);
                for k in 0..4 {
                    let upper = a[k] as u32 * (256 - u) + b[k] as u32 * u;
                    let lower = c[k] as u32 * (256 - u) + d[k] as u32 * u;
                    pixel[k] = ((upper * (256 - v) + lower * v + 32768) >> 16) as u8;
                }
            }
        }
        out
    }
}

fn load_still(path: &str) -> Result<image::DynamicImage> {
    match super::themes::media(path) {
        Some(bytes) => image::load_from_memory(bytes),
        None => image::open(path),
    }
    .map_err(|e| format!("无法加载图片：{e}"))
}

// Output coordinate, two source coordinates and the fractional bilinear weight.
fn samples(src: u32, scaled: u32, offset: i64, size: u32) -> Vec<(u32, u32, u32, u32)> {
    let last = src - 1;
    (offset.max(0)..(offset + scaled as i64).min(size as i64))
        .map(|i| {
            let p = (((i - offset) as f64 + 0.5) * src as f64 / scaled as f64 - 0.5)
                .clamp(0., last as f64);
            let lo = p as u32;
            (
                i as u32,
                lo,
                (lo + 1).min(last),
                (p.fract() * 256.).round() as u32,
            )
        })
        .collect()
}

pub fn animated(path: &str) -> bool {
    matches!(
        path.rsplit('.')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str(),
        "gif" | "mp4" | "m4v" | "mkv" | "webm" | "avi" | "mov" | "wmv" | "flv" | "ts"
    )
}

pub struct Player {
    frames: Option<Receiver<Result<RgbaImage>>>,
    stopped: Receiver<()>,
}

impl Player {
    pub fn open(path: &str, view: View, fps: u8, size: (u32, u32), playing: bool) -> Result<Self> {
        Self::open_source(path, Some((view, size)), fps, playing)
    }

    fn open_source(
        path: &str,
        projection: Option<(View, (u32, u32))>,
        fps: u8,
        playing: bool,
    ) -> Result<Self> {
        let (tx, frames) = sync_channel(2);
        let (done, stopped) = sync_channel(1);
        let path = path.to_owned();
        std::thread::Builder::new()
            .name("lcd-video".into())
            .spawn(move || {
                let emit = |image, count| {
                    let frame = match projection {
                        Some((view, size)) => view.project(image, size),
                        None => image,
                    };
                    if !playing {
                        let _ = tx.send(Ok(frame));
                        return false;
                    }
                    for _ in 1..count {
                        if tx.send(Ok(frame.clone())).is_err() {
                            return false;
                        }
                    }
                    tx.send(Ok(frame)).is_ok()
                };
                let result = match super::themes::media(&path) {
                    Some(bytes) => {
                        crate::decoder::gif(std::io::Cursor::new(bytes), fps.into(), playing, emit)
                    }
                    None => crate::decoder::decode(&path, fps.into(), playing, emit),
                };
                if let Err(err) = result {
                    let _ = tx.send(Err(err));
                }
                let _ = done.send(());
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            frames: Some(frames),
            stopped,
        })
    }

    pub fn next(&self, wait: Duration) -> Result<Option<RgbaImage>> {
        match self.frames.as_ref().unwrap().recv_timeout(wait) {
            Ok(frame) => frame.map(Some),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(_) => Err("视频或 GIF 解码中断，请检查文件或更换素材".into()),
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        // Disconnect first to unblock a full queue. Bound the wait in case the
        // system decoder itself is stalled on an unresponsive file.
        self.frames.take();
        let _ = self.stopped.recv_timeout(Duration::from_millis(150));
    }
}
