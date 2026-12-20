use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub fn settings_path() -> PathBuf {
    crate::config_file_path().with_file_name("mcvkc03.json")
}

#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Metric {
    CpuUsage,
    CpuTemp,
    CpuPower,
    CpuFreq,
    GpuUsage,
    GpuTemp,
    GpuPower,
    GpuFreq,
    RamUsage,
    Clock,
    Date,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
pub struct Widget {
    pub metric: Metric,
    pub x: u32,
    pub y: u32,
    pub size: u32,
    pub color: [u8; 3],
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(default)]
pub struct FrontConfig {
    pub enabled: bool,
    pub brightness: u8,
    pub background: Option<String>,
    pub color: [u8; 3],
    pub widgets: Vec<Widget>,
}

impl Default for FrontConfig {
    fn default() -> Self {
        use Metric::*;
        let mint = [98, 232, 189];
        let blue = [126, 186, 255];
        let violet = [207, 172, 255];
        let white = [230, 240, 255];
        Self {
            enabled: false,
            brightness: 100,
            background: None,
            color: [12, 21, 35],
            widgets: vec![
                Widget {
                    metric: CpuUsage,
                    x: 34,
                    y: 115,
                    size: 86,
                    color: mint,
                },
                Widget {
                    metric: GpuUsage,
                    x: 347,
                    y: 115,
                    size: 86,
                    color: blue,
                },
                Widget {
                    metric: RamUsage,
                    x: 657,
                    y: 115,
                    size: 86,
                    color: violet,
                },
                Widget {
                    metric: CpuFreq,
                    x: 34,
                    y: 269,
                    size: 42,
                    color: white,
                },
                Widget {
                    metric: GpuTemp,
                    x: 347,
                    y: 269,
                    size: 42,
                    color: white,
                },
                Widget {
                    metric: GpuPower,
                    x: 657,
                    y: 269,
                    size: 42,
                    color: white,
                },
                Widget {
                    metric: Date,
                    x: 34,
                    y: 21,
                    size: 45,
                    color: white,
                },
                Widget {
                    metric: Clock,
                    x: 716,
                    y: 16,
                    size: 56,
                    color: white,
                },
            ],
        }
    }
}

#[cfg(test)]
#[path = "layout_tests.rs"]
mod tests;

use super::protocol::{Result, HEIGHT, WIDTH};
use crate::telemetry::TelemetrySnapshot;
use ab_glyph::{Font, FontArc, PxScale, ScaleFont};
use image::{imageops::FilterType, Rgba, RgbaImage};
use std::sync::Arc;

impl FrontConfig {
    pub fn validate(&self) -> Result<()> {
        if self.brightness > 100
            || self.widgets.len() > 24
            || self.widgets.iter().any(|w| {
                w.x >= WIDTH as u32 || w.y >= HEIGHT as u32 || !(20..=112).contains(&w.size)
            })
        {
            return Err("前屏布局无效，最多 24 个控件，字号 20–112".into());
        }
        Ok(())
    }

    pub fn save(&self) -> Result<()> {
        self.validate()?;
        let path = settings_path();
        std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
        let json = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(path, json).map_err(|e| format!("无法保存前屏配置：{e}"))
    }
}

impl Metric {
    fn content(self, t: &TelemetrySnapshot) -> (&'static str, String) {
        use Metric::*;
        let show =
            |v: Option<u32>, unit: &str| v.map_or_else(|| "—".into(), |v| format!("{v}{unit}"));
        match self {
            CpuUsage => ("CPU", format!("{}%", t.cpu_usage)),
            CpuPower => ("CPU POWER", show(t.cpu_power_w, " W")),
            CpuTemp => ("CPU TEMP", show(t.cpu_temp, "°C")),
            CpuFreq => (
                "CPU CLOCK",
                t.cpu_freq_ghz
                    .map_or_else(|| "—".into(), |v| format!("{v:.2} GHz")),
            ),
            GpuUsage => ("GPU", show(t.gpu_usage, "%")),
            GpuPower => ("GPU POWER", show(t.gpu_power_w, " W")),
            GpuTemp => ("GPU TEMP", show(t.gpu_temp, "°C")),
            GpuFreq => ("GPU CLOCK", show(t.gpu_freq_mhz, " MHz")),
            RamUsage => ("RAM", format!("{}%", t.ram_usage)),
            Clock => ("", t.clock_sec.clone()),
            Date => ("", t.date_str.clone()),
        }
    }
}

#[derive(Clone)]
pub struct Canvas {
    font: FontArc,
    background: Arc<RgbaImage>,
}

impl Canvas {
    pub fn new(cfg: &FrontConfig) -> Result<Self> {
        cfg.validate()?;
        let font = crate::compositor::load_system_font().ok_or("无法读取 Windows 字体")?;
        let (w, h) = (WIDTH as u32, HEIGHT as u32);
        let mut background = if let Some(path) = &cfg.background {
            let source = image::open(path).map_err(|e| format!("无法加载前屏图片：{e}"))?;
            source.resize_to_fill(w, h, FilterType::Triangle).to_rgba8()
        } else {
            RgbaImage::from_pixel(w, h, Rgba([0, 0, 0, 0]))
        };
        for px in background.pixels_mut() {
            let alpha = px[3] as u32;
            for k in 0..3 {
                px[k] = ((alpha * px[k] as u32 + (255 - alpha) * cfg.color[k] as u32) / 255) as u8;
            }
            px[3] = 255;
        }
        Ok(Self {
            font,
            background: Arc::new(background),
        })
    }

    pub fn render(&self, cfg: &FrontConfig, t: &TelemetrySnapshot) -> Vec<u8> {
        let mut rgba = (*self.background).clone();
        for w in &cfg.widgets {
            let (label, value) = w.metric.content(t);
            let draw = |dst: &mut RgbaImage, y: u32, size: u32, text: &str| {
                let scale = PxScale::from(size as f32);
                let font = self.font.as_scaled(scale);
                let mut x = w.x as f32;
                for ch in text.chars() {
                    let id = font.glyph_id(ch);
                    let glyph = id.with_scale_and_position(
                        scale,
                        ab_glyph::point(x, y as f32 + font.ascent()),
                    );
                    if let Some(outline) = self.font.outline_glyph(glyph) {
                        let rect = outline.px_bounds();
                        outline.draw(|dx, dy, a| {
                            let i = rect.min.x as i32 + dx as i32;
                            let j = rect.min.y as i32 + dy as i32;
                            if let Some(pixel) = dst.get_pixel_mut_checked(i as u32, j as u32) {
                                for c in 0..3 {
                                    pixel[c] = (a * w.color[c] as f32 + (1. - a) * pixel[c] as f32)
                                        .round()
                                        as u8;
                                }
                            }
                        });
                    }
                    x += font.h_advance(id);
                }
            };
            let mut y = w.y;
            if !label.is_empty() {
                let size = (w.size / 3).max(16);
                draw(&mut rgba, y, size, label);
                y += size + 2;
            }
            draw(&mut rgba, y, w.size, &value);
        }
        if cfg.brightness < 100 {
            for px in rgba.pixels_mut() {
                for c in 0..3 {
                    px[c] = (px[c] as u16 * cfg.brightness as u16 / 100) as u8;
                }
            }
        }
        rgba.into_raw()
    }
}
