//! A single bounded decoder feeds both the LCD and its preview.
use super::protocol::Result;
use image::{imageops, RgbaImage};
use serde::{Deserialize, Serialize};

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
    fn anchor(self) -> (f64, f64) {
        (
            (100 + self.pan_x) as f64 / 200.,
            (100 + self.pan_y) as f64 / 200.,
        )
    }

    pub fn still(self, path: &str, (width, height): (u32, u32)) -> Result<RgbaImage> {
        let src = image::open(path).map_err(|e| format!("无法加载图片：{e}"))?;
        let (sx, sy) = (
            width as f64 / src.width() as f64,
            height as f64 / src.height() as f64,
        );
        let scale = match self.fit {
            Fit::Cover => sx.max(sy),
            Fit::Contain => sx.min(sy),
        } * self.zoom as f64
            / 100.;
        let w = (src.width() as f64 * scale).round().max(1.) as u32;
        let h = (src.height() as f64 * scale).round().max(1.) as u32;
        if w as u64 * h as u64 > 32_000_000 {
            return Err("图片比例过大，请缩小或使用完整模式".into());
        }
        let mut out = RgbaImage::new(width, height);
        let (ax, ay) = self.anchor();
        let x = ((width as f64 - w as f64) * ax).round() as i64;
        let y = ((height as f64 - h as f64) * ay).round() as i64;
        let resized = src
            .resize_exact(w, h, imageops::FilterType::Triangle)
            .to_rgba8();
        imageops::replace(&mut out, &resized, x, y);
        Ok(out)
    }

    fn filter(self, fps: u8, (width, height): (u32, u32)) -> String {
        let op = if self.fit == Fit::Cover { "max" } else { "min" };
        let scale = format!("{op}({width}/iw,{height}/ih)*{}/100", self.zoom);
        let (ax, ay) = self.anchor();
        format!("fps={fps},scale='max(1,min(8192,round(iw*{scale})))':'max(1,min(8192,round(ih*{scale})))':flags=bilinear,format=rgba,crop='min(iw,{width})':'min(ih,{height})':round((iw-ow)*{ax}):round((ih-oh)*{ay}),pad={width}:{height}:round((ow-iw)*{ax}):round((oh-ih)*{ay}):black@0")
    }
}
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError};
use std::time::Duration;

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
    child: Child,
    frames: Receiver<RgbaImage>,
}

impl Player {
    pub fn open(path: &str, view: View, fps: u8, (width, height): (u32, u32)) -> Result<Self> {
        let vf = view.filter(fps, (width, height));
        let mut child = Command::new(crate::compositor::ffmpeg_bin())
            .creation_flags(0x08000000)
            .args([
                "-nostdin",
                "-v",
                "error",
                "-protocol_whitelist",
                "file",
                "-format_whitelist",
                "mov,mp4,m4a,3gp,3g2,mj2,matroska,webm,avi,gif,asf,flv,mpegts",
                "-stream_loop",
                "-1",
                "-threads",
                "2",
                "-i",
                path,
                "-map",
                "0:v:0",
                "-an",
                "-sn",
                "-dn",
                "-filter_threads",
                "2",
                "-vf",
                &vf,
                "-threads",
                "1",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgba",
                "pipe:1",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("无法启动 FFmpeg，请将 ffmpeg.exe 放在程序旁：{e}"))?;
        let mut stream = child.stdout.take().unwrap();
        let (tx, frames) = sync_channel(2);
        let player = Self { child, frames };
        std::thread::Builder::new()
            .name("vk03-video".into())
            .spawn(move || loop {
                let mut frame = RgbaImage::new(width, height);
                if stream.read_exact(frame.as_mut()).is_err() || tx.send(frame).is_err() {
                    break;
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(player)
    }

    pub fn next(&self, wait: Duration) -> Result<Option<RgbaImage>> {
        match self.frames.recv_timeout(wait) {
            Ok(frame) => Ok(Some(frame)),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(_) => Err("视频或 GIF 解码中断，请检查文件或更换素材".into()),
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
