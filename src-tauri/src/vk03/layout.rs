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
    Music,
    Volume,
    Brightness,
    Clock,
    Date,
    ClockShort,
    Weekday,
    Calendar,
    Upload,
    Download,
    Text,
    CpuFan,
    GpuFan,
    RamTemp,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    Text,
    Bar,
    Vertical,
    Gauge,
    Ball,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
pub struct Widget {
    pub style: Style,
    pub width: u32,
    pub height: u32,
    pub limit: u32,
    pub caption: String,
    pub unit: String,
    pub font: String,
    pub align: String,
    pub glow: bool,
    pub show_label: bool,
    pub show_text: bool,
    pub alpha: u8,
    pub panel: u8,
    pub fill: [u8; 3],
    pub metric: Metric,
    pub x: u32,
    pub y: u32,
    pub size: u32,
    pub color: [u8; 3],
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
pub struct FrontConfig {
    pub enabled: bool,
    pub touch: bool,
    pub reconnect: bool,
    pub brightness: u8,
    pub fps: u8,
    pub view: media::View,
    pub opacity: u8,
    pub background_only: bool,
    pub background: Option<String>,
    pub color: [u8; 3],
    pub widgets: Vec<Widget>,
}

impl Default for Widget {
    fn default() -> Self {
        Self {
            metric: Metric::Clock,
            x: 0,
            y: 0,
            size: 44,
            color: [255; 3],
            style: Style::Text,
            width: 280,
            height: 80,
            limit: 100,
            caption: String::new(),
            unit: "auto".into(),
            font: "system".into(),
            align: "left".into(),
            glow: false,
            show_label: true,
            show_text: true,
            alpha: 100,
            panel: 0,
            fill: [98, 232, 189],
        }
    }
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
            touch: false,
            reconnect: false,
            brightness: 100,
            fps: 15,
            view: Default::default(),
            opacity: 100,
            background_only: false,
            background: None,
            color: [12, 21, 35],
            widgets: vec![
                Widget {
                    metric: CpuUsage,
                    x: 34,
                    y: 115,
                    size: 86,
                    color: mint,
                    height: 122,
                    fill: mint,
                    ..Default::default()
                },
                Widget {
                    metric: GpuUsage,
                    x: 347,
                    y: 115,
                    size: 86,
                    color: blue,
                    height: 122,
                    fill: blue,
                    ..Default::default()
                },
                Widget {
                    metric: RamUsage,
                    x: 657,
                    y: 115,
                    size: 86,
                    color: violet,
                    height: 122,
                    fill: violet,
                    ..Default::default()
                },
                Widget {
                    metric: CpuFreq,
                    x: 34,
                    y: 269,
                    size: 42,
                    color: white,
                    height: 73,
                    fill: white,
                    ..Default::default()
                },
                Widget {
                    metric: GpuTemp,
                    x: 347,
                    y: 269,
                    size: 42,
                    color: white,
                    height: 73,
                    fill: white,
                    ..Default::default()
                },
                Widget {
                    metric: GpuPower,
                    x: 657,
                    y: 269,
                    size: 42,
                    color: white,
                    height: 73,
                    fill: white,
                    ..Default::default()
                },
                Widget {
                    metric: Date,
                    x: 34,
                    y: 21,
                    size: 45,
                    color: white,
                    height: 73,
                    fill: white,
                    ..Default::default()
                },
                Widget {
                    metric: Clock,
                    x: 716,
                    y: 16,
                    width: 240,
                    size: 56,
                    color: white,
                    height: 73,
                    fill: white,
                    ..Default::default()
                },
            ],
        }
    }
}

#[cfg(test)]
#[path = "layout_tests.rs"]
mod tests;

use super::media::{self, Player};
use super::protocol::{Result, HEIGHT, WIDTH};
use crate::telemetry::TelemetrySnapshot;
use ab_glyph::FontArc;
use image::{Rgba, RgbaImage};
use std::time::Duration;

impl FrontConfig {
    pub fn retry_delay(&self, attempts: usize) -> Option<Duration> {
        if !self.enabled || !self.reconnect {
            return None;
        }
        [2, 5, 15].get(attempts).copied().map(Duration::from_secs)
    }

    pub fn validate(&self) -> Result<()> {
        if !self.view.valid() || self.opacity > 100 || !matches!(self.fps, 15 | 30) {
            return Err("背景取景或帧率无效".into());
        }
        if !(10..=100).contains(&self.brightness)
            || self.widgets.len() > 80
            || self.widgets.iter().any(|w| {
                w.x >= WIDTH as u32
                    || w.y >= HEIGHT as u32
                    || !(10..=160).contains(&w.size)
                    || !(32..=960).contains(&w.width)
                    || !(20..=360).contains(&w.height)
                    || w.x + w.width > WIDTH as u32
                    || w.y + w.height > HEIGHT as u32
                    || w.alpha > 100
                    || w.panel > 100
                    || !(1..=100000).contains(&w.limit)
                    || w.caption.chars().count() > 120
                    || !matches!(w.font.as_str(), "system" | "bold" | "yahei" | "mono")
                    || !matches!(w.align.as_str(), "left" | "center" | "right")
                    || !matches!(
                        w.unit.as_str(),
                        "auto" | "KB/s" | "MB/s" | "GB/s" | "Kbps" | "Mbps" | "Gbps"
                    )
            })
        {
            return Err("前屏布局无效，最多 80 个控件，字号 10–160".into());
        }
        Ok(())
    }

    pub fn save(&self) -> Result<()> {
        self.validate()?;
        let path = settings_path();
        let json = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        super::projects::atomic_write(&path, &json)
    }
}

impl Widget {
    pub fn content(&self, t: &TelemetrySnapshot) -> (&'static str, String) {
        use Metric::*;
        let show =
            |v: Option<u32>, unit: &str| v.map_or_else(|| "—".into(), |v| format!("{v}{unit}"));
        match self.metric {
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
            Music | Volume | Brightness => ("", String::new()),
            Clock => ("", t.clock_sec.clone()),
            Date => ("", t.date_str.clone()),
            ClockShort => ("", t.clock.clone()),
            Calendar => ("", chrono::Local::now().format("%Y-%m-%d").to_string()),
            Weekday => (
                "",
                format!(
                    "星期{}",
                    ["一", "二", "三", "四", "五", "六", "日"][chrono::Datelike::weekday(
                        &chrono::Local::now()
                    )
                    .num_days_from_monday()
                        as usize]
                ),
            ),
            Text => ("", self.caption.clone()),
            Upload => ("UPLOAD", super::widgets::rate(t.upload, &self.unit)),
            Download => ("DOWNLOAD", super::widgets::rate(t.download, &self.unit)),
            CpuFan => ("CPU FAN", show(t.cpu_fan, " RPM")),
            GpuFan => (
                "GPU FAN",
                if t.gpu_fan.is_some() {
                    show(t.gpu_fan, " RPM")
                } else {
                    show(t.gpu_fan_percent, "%")
                },
            ),
            RamTemp => ("RAM TEMP", show(t.ram_temp, "°C")),
        }
    }
}

pub struct Canvas {
    font: FontArc,
    background: RgbaImage,
    player: Option<Player>,
}

impl Canvas {
    pub fn new(cfg: &FrontConfig) -> Result<Self> {
        cfg.validate()?;
        let font = crate::compositor::load_system_font().ok_or("无法读取 Windows 字体")?;
        let (w, h) = (WIDTH as u32, HEIGHT as u32);
        let mut player = None;
        let background =
            if let Some(path) = cfg.background.as_deref().filter(|p| media::animated(p)) {
                let decoder = Player::open(path, cfg.view, cfg.fps)?;
                let frame = decoder
                    .next(Duration::from_secs(6))?
                    .ok_or("读取首帧超时")?;
                if cfg.enabled {
                    player = Some(decoder);
                }
                frame
            } else if let Some(path) = &cfg.background {
                cfg.view.still(path)?
            } else {
                RgbaImage::from_pixel(w, h, Rgba([0, 0, 0, 0]))
            };
        Ok(Self {
            font,
            background,
            player,
        })
    }

    pub fn animated(&self) -> bool {
        self.player.is_some()
    }

    pub fn pause(&mut self) {
        self.player.take();
    }

    pub fn advance(&mut self, wait: Duration) -> Result<bool> {
        let Some(player) = &self.player else {
            return Ok(false);
        };
        if let Some(frame) = player.next(wait)? {
            self.background = frame;
            return Ok(true);
        }
        Ok(false)
    }

    pub fn render(&self, cfg: &FrontConfig, t: &TelemetrySnapshot) -> Vec<u8> {
        let mut rgba = self.background.clone();
        for px in rgba.pixels_mut() {
            let alpha = px[3] as u32 * cfg.opacity as u32 / 100;
            if alpha == 255 {
                continue;
            }
            for k in 0..3 {
                px[k] = ((alpha * px[k] as u32 + (255 - alpha) * cfg.color[k] as u32) / 255) as u8;
            }
            px[3] = 255;
        }
        if !cfg.background_only {
            for w in &cfg.widgets {
                w.draw(&mut rgba, t, &self.font, cfg.brightness);
            }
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
