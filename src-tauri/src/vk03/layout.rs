use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub fn settings_path() -> PathBuf {
    crate::config_file_path().with_file_name("mcvkc03.json")
}

#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Metric {
    CpuGroup,
    GpuGroup,
    RamGroup,
    NetworkGroup,
    DateGroup,
    PlayerGroup,
    RamUsed,
    RamTotal,
    VramUsed,
    VramTotal,
    CpuUsage,
    CpuTemp,
    CpuPower,
    CpuFreq,
    GpuUsage,
    GpuTemp,
    GpuPower,
    GpuFreq,
    RamUsage,
    Track,
    Artist,
    Album,
    Progress,
    Shortcut,
    Wheel,
    Music,
    Volume,
    Brightness,
    SystemKeys,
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
    Thin,
    Vertical,
    Gauge,
    Arc,
    Needle,
    Pointer,
    Keys,
    Stripes,
    Spectrum,
    Slanted,
    Steps,
    Segments,
    Ball,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
pub struct Widget {
    #[serde(default)]
    pub sources: crate::telemetry::sensors::Bindings,
    #[serde(default)]
    pub parts: Vec<Metric>,
    #[serde(default)]
    pub columns: u8,
    #[serde(default)]
    pub slots: Vec<super::launch::Slot>,
    pub style: Style,
    /// Start in degrees clockwise from twelve o'clock, signed sweep, width in pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arc: Option<[i16; 3]>,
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
    #[serde(default)]
    pub square: bool,
    #[serde(default)]
    pub sleep_off: bool,
    pub enabled: bool,
    pub touch: bool,
    pub reconnect: bool,
    pub brightness: u8,
    pub fps: u8,
    pub view: media::View,
    pub opacity: u8,
    pub background_only: bool,
    pub background: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    #[serde(default = "motion_default")]
    pub theme_motion: bool,
    #[serde(default = "full_opacity")]
    pub frame_opacity: u8,
    pub color: [u8; 3],
    pub widgets: Vec<Widget>,
}

fn full_opacity() -> u8 {
    100
}
fn motion_default() -> bool {
    true
}

impl Default for Widget {
    fn default() -> Self {
        Self {
            sources: Default::default(),
            parts: Vec::new(),
            columns: 0,
            slots: Vec::new(),
            metric: Metric::Clock,
            x: 0,
            y: 0,
            size: 44,
            color: [255; 3],
            style: Style::Text,
            arc: None,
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
            square: false,
            sleep_off: false,
            enabled: false,
            touch: false,
            reconnect: false,
            brightness: 100,
            fps: 15,
            view: Default::default(),
            opacity: 100,
            background_only: false,
            background: None,
            theme: None,
            theme_motion: true,
            frame_opacity: full_opacity(),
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
    pub fn dimensions(&self) -> (u32, u32) {
        if self.square {
            (480, 480)
        } else {
            (WIDTH as u32, HEIGHT as u32)
        }
    }

    pub fn path(&self) -> PathBuf {
        if self.square {
            settings_path().with_file_name("a005-studio.json")
        } else {
            settings_path()
        }
    }

    pub fn square() -> Self {
        use Metric::*;
        let mut cfg = Self {
            square: true,
            ..Default::default()
        };
        cfg.widgets = vec![
            Widget {
                metric: CpuUsage,
                x: 20,
                y: 143,
                width: 209,
                height: 197,
                size: 53,
                style: Style::Gauge,
                align: "center".into(),
                ..Default::default()
            },
            Widget {
                metric: GpuUsage,
                x: 250,
                y: 143,
                width: 209,
                height: 197,
                size: 53,
                style: Style::Gauge,
                fill: [122, 178, 255],
                align: "center".into(),
                ..Default::default()
            },
            Widget {
                metric: RamUsage,
                x: 37,
                y: 361,
                width: 406,
                height: 88,
                size: 34,
                style: Style::Bar,
                fill: [203, 165, 255],
                align: "center".into(),
                ..Default::default()
            },
            Widget {
                metric: Clock,
                x: 28,
                y: 24,
                width: 424,
                height: 100,
                size: 89,
                font: "mono".into(),
                align: "center".into(),
                ..Default::default()
            },
        ];
        cfg
    }

    pub fn retry_delay(&self, attempts: usize) -> Option<Duration> {
        if !self.enabled || !self.reconnect {
            return None;
        }
        [2, 5, 15].get(attempts).copied().map(Duration::from_secs)
    }

    pub fn validate(&self) -> Result<()> {
        let (width, height) = self.dimensions();
        if self.square && (self.touch || self.widgets.iter().any(|w| w.interactive())) {
            return Err("方屏没有触摸接口，请使用显示控件".into());
        }
        if !self.view.valid()
            || self.opacity > 100
            || self.frame_opacity > 100
            || !matches!(self.fps, 2 | 8 | 12 | 15 | 30)
        {
            return Err("背景取景或帧率无效".into());
        }
        if !(10..=100).contains(&self.brightness)
            || self.widgets.len() > 80
            || self.widgets.iter().any(|w| {
                !w.valid_group()
                    || (w.metric == Metric::SystemKeys && (w.width < 200 || w.height < 36))
                    || w.arc.is_some_and(|[start, sweep, stroke]| {
                        !(-360..=360).contains(&start)
                            || !(-360..=360).contains(&sweep)
                            || sweep == 0
                            || !(1..=160).contains(&stroke)
                    })
                    || !crate::telemetry::sensors::valid(&w.sources)
                    || w.sources
                        .keys()
                        .any(|m| *m != w.metric && !w.metric.members().contains(m))
                    || w.x >= width
                    || w.y >= height
                    || !(10..=160).contains(&w.size)
                    || !(32..=960).contains(&w.width)
                    || !(20..=480).contains(&w.height)
                    || w.x + w.width > width
                    || w.y + w.height > height
                    || w.slots.len()
                        > match w.metric {
                            Metric::Wheel => 8,
                            Metric::Shortcut => 1,
                            _ => 0,
                        }
                    || w.slots.iter().any(|s| !s.valid())
                    || w.alpha > 100
                    || w.panel > 100
                    || !(1..=100000).contains(&w.limit)
                    || w.caption.chars().count() > 120
                    || (!matches!(w.font.as_str(), "system" | "bold" | "yahei" | "mono")
                        && super::themes::digit_face(&w.font).is_none())
                    || !matches!(w.align.as_str(), "left" | "center" | "right")
                    || !match w.unit.as_str() {
                        "auto" | "KB/s" | "MB/s" | "GB/s" | "Kbps" | "Mbps" | "Gbps" => true,
                        "percent" => w.metric == Metric::VramUsed,
                        "capacity" => matches!(w.metric, Metric::RamUsed | Metric::VramUsed),
                        "slash" | "slash_day" | "chinese" => w.metric == Metric::Calendar,
                        "MHz" | "GHz" => matches!(
                            w.metric,
                            Metric::CpuFreq | Metric::GpuFreq | Metric::CpuGroup | Metric::GpuGroup
                        ),
                        "digits" => matches!(
                            w.metric,
                            Metric::CpuFreq
                                | Metric::GpuFreq
                                | Metric::CpuTemp
                                | Metric::GpuTemp
                                | Metric::CpuUsage
                                | Metric::GpuUsage
                                | Metric::CpuPower
                                | Metric::GpuPower
                                | Metric::CpuFan
                                | Metric::GpuFan
                                | Metric::RamUsage
                                | Metric::RamTemp
                        ),
                        _ => false,
                    }
            })
        {
            return Err("布局无效，最多 80 个控件，字号 10–160".into());
        }
        Ok(())
    }

    pub fn save(&self) -> Result<()> {
        self.validate()?;
        let path = self.path();
        let json = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        super::projects::atomic_write(&path, &json)
    }
}

impl Widget {
    pub(super) fn vram_percent(&self, t: &TelemetrySnapshot) -> Option<f32> {
        let used = match self.sources.get(&Metric::VramUsed) {
            Some(id) => t.source(Metric::VramUsed, id)?.value? as f32,
            None => t.vram_used? as f32,
        };
        let total = t.vram_total? as f32;
        (total > 0.).then(|| (100. * used / total).clamp(0., 100.))
    }
    pub fn interactive(&self) -> bool {
        matches!(
            self.metric,
            Metric::Shortcut
                | Metric::Wheel
                | Metric::Music
                | Metric::Volume
                | Metric::Brightness
                | Metric::SystemKeys
        )
    }
    pub fn content(&self, t: &TelemetrySnapshot) -> (String, String) {
        let (name, auto) = self.auto_content(t);
        let mut value = match self.sources.get(&self.metric) {
            Some(id) => t
                .source(self.metric, id)
                .map_or_else(|| "—".into(), |s| s.text(self.metric, &self.unit)),
            None => auto,
        };
        if self.metric == Metric::VramUsed && self.unit == "percent" {
            value = self
                .vram_percent(t)
                .map_or_else(|| "—".into(), |v| format!("{v:.0}%"));
        }
        if self.unit == "capacity" {
            let (used, total) = if self.metric == Metric::RamUsed {
                (t.ram_used, t.ram_total)
            } else {
                (t.vram_used, t.vram_total)
            };
            let used = match self.sources.get(&self.metric) {
                Some(id) => t.source(self.metric, id).and_then(|s| s.value),
                None => used.map(|v| v as f64),
            };
            value = match (used, total) {
                (Some(n), Some(max)) if max > 0 => {
                    let total = if max % 1024 == 0 {
                        (max / 1024).to_string()
                    } else {
                        format!("{:.1}", max as f64 / 1024.)
                    };
                    format!("{:.1}/{total}GiB", n / 1024.)
                }
                _ => "—".into(),
            };
        }
        if self.unit == "digits" && value != "—" {
            // A fixed RPM label must never receive a fan percentage.
            if matches!(self.metric, Metric::CpuFan | Metric::GpuFan) && value.ends_with('%') {
                value = "—".into();
            } else if let Some(end) =
                value.find(|c: char| !c.is_ascii_digit() && !matches!(c, '.' | '-'))
            {
                value.truncate(end);
            }
        }
        let label = if matches!(self.metric, Metric::Upload | Metric::Download) {
            format!("{name} · {}", self.network_name(self.metric, t))
        } else {
            name.to_owned()
        };
        (label, value)
    }
    fn auto_content(&self, t: &TelemetrySnapshot) -> (&'static str, String) {
        use Metric::*;
        let show =
            |v: Option<u32>, unit: &str| v.map_or_else(|| "—".into(), |v| format!("{v}{unit}"));
        match self.metric {
            CpuGroup | GpuGroup | RamGroup | NetworkGroup | DateGroup | PlayerGroup => {
                ("", self.group_title(t))
            }
            RamUsed | RamTotal | VramUsed | VramTotal => {
                let (label, value) = match self.metric {
                    RamUsed => ("内存已用", t.ram_used),
                    RamTotal => ("内存总量", t.ram_total),
                    VramUsed => ("显存已用", t.vram_used),
                    _ => ("显存总量", t.vram_total),
                };
                (
                    label,
                    value.map_or_else(|| "—".into(), |v| format!("{:.1} GiB", v as f64 / 1024.)),
                )
            }
            CpuUsage => ("CPU", show(t.cpu_usage, "%")),
            CpuPower => ("CPU POWER", show(t.cpu_power_w, " W")),
            CpuTemp => ("CPU TEMP", show(t.cpu_temp, "°C")),
            CpuFreq if matches!(self.unit.as_str(), "MHz" | "digits") => (
                "CPU CLOCK",
                t.cpu_freq_ghz
                    .map_or_else(|| "—".into(), |v| format!("{:.0} MHz", v * 1000.)),
            ),
            CpuFreq => (
                "CPU CLOCK",
                t.cpu_freq_ghz
                    .map_or_else(|| "—".into(), |v| format!("{v:.2} GHz")),
            ),
            GpuUsage => ("GPU", show(t.gpu_usage, "%")),
            GpuPower => ("GPU POWER", show(t.gpu_power_w, " W")),
            GpuTemp => ("GPU TEMP", show(t.gpu_temp, "°C")),
            GpuFreq if self.unit == "GHz" => (
                "GPU CLOCK",
                t.gpu_freq_mhz
                    .map_or_else(|| "—".into(), |v| format!("{:.2} GHz", v as f64 / 1000.)),
            ),
            GpuFreq => ("GPU CLOCK", show(t.gpu_freq_mhz, " MHz")),
            RamUsage => ("RAM", show(t.ram_usage, "%")),
            Track => (
                if t.media.title.is_empty() {
                    ""
                } else if t.media.playing {
                    "正在播放"
                } else {
                    "已暂停"
                },
                if t.media.title.is_empty() {
                    "暂无播放".into()
                } else {
                    t.media.title.clone()
                },
            ),
            Artist => (
                "歌手",
                if t.media.artist.is_empty() {
                    "—".into()
                } else {
                    t.media.artist.clone()
                },
            ),
            Album => (
                "专辑",
                if t.media.album.is_empty() {
                    "—".into()
                } else {
                    t.media.album.clone()
                },
            ),
            Progress => (
                "",
                if t.media.duration == 0 {
                    "--:-- / --:--".into()
                } else {
                    let clock = |n: u64| format!("{:02}:{:02}", n / 60, n % 60);
                    format!("{} / {}", clock(t.media.elapsed), clock(t.media.duration))
                },
            ),
            Shortcut => (
                "",
                self.slots
                    .first()
                    .map_or("选择应用", |s| s.name.as_str())
                    .to_owned(),
            ),
            Wheel => (
                "",
                if self.caption.is_empty() {
                    "快捷轮盘".into()
                } else {
                    self.caption.clone()
                },
            ),
            Music | Volume | Brightness | SystemKeys => ("", String::new()),
            Clock => ("", t.clock_sec.clone()),
            Date => ("", t.date_str.clone()),
            ClockShort => ("", t.clock.clone()),
            Calendar => {
                let fmt = match self.unit.as_str() {
                    "slash_day" => "%Y/%m/%d %a",
                    "slash" => "%Y/%m/%d",
                    "chinese" => "%Y年%m月%d日",
                    _ => "%Y-%m-%d",
                };
                let date = t
                    .captured_date
                    .unwrap_or_else(|| chrono::Local::now().date_naive());
                ("", date.format(fmt).to_string().to_ascii_uppercase())
            }
            Weekday => (
                "",
                format!(
                    "星期{}",
                    ["一", "二", "三", "四", "五", "六", "日"][chrono::Datelike::weekday(
                        &t.captured_date
                            .unwrap_or_else(|| chrono::Local::now().date_naive())
                    )
                    .num_days_from_monday()
                        as usize]
                ),
            ),
            Text => ("", self.caption.clone()),
            Upload => ("↑ 上传", super::widgets::rate(t.upload, &self.unit)),
            Download => ("↓ 下载", super::widgets::rate(t.download, &self.unit)),
            CpuFan => (
                self.sources
                    .get(&CpuFan)
                    .and_then(|id| crate::telemetry::sensors::board_header(id))
                    .unwrap_or("CPU FAN"),
                show(t.cpu_fan, " RPM"),
            ),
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
    motion: super::motion::Motion,
    font: FontArc,
    pub(super) icons: super::icons::Icons,
    background: RgbaImage,
    frame_layer: Option<RgbaImage>,
    fans: Option<super::themes::FanIcons>,
    pub(super) progress: Option<super::touch::TapProgress>,
    pub(super) flash: Option<super::touch::Feedback>,
    player: Option<Player>,
}

impl Canvas {
    pub fn new(cfg: &FrontConfig) -> Result<Self> {
        cfg.validate()?;
        let font = crate::compositor::load_system_font().ok_or("无法读取 Windows 字体")?;
        let (w, h) = cfg.dimensions();
        let mut player = None;
        let background =
            if let Some(path) = cfg.background.as_deref().filter(|p| media::animated(p)) {
                let decoder = Player::open(path, cfg.view, cfg.fps, (w, h), cfg.enabled)?;
                let frame = decoder
                    .next(Duration::from_secs(6))?
                    .ok_or("读取首帧超时")?;
                if cfg.enabled {
                    player = Some(decoder);
                }
                frame
            } else if let Some(path) = &cfg.background {
                cfg.view.still(path, (w, h))?
            } else {
                RgbaImage::from_pixel(w, h, Rgba([0, 0, 0, 0]))
            };
        Ok(Self {
            motion: Default::default(),
            font,
            icons: super::icons::Icons::load(cfg),
            background,
            frame_layer: super::themes::frame_layer(cfg)?,
            fans: super::themes::FanIcons::load(cfg),
            progress: None,
            flash: None,
            player,
        })
    }

    pub fn animated(&self) -> bool {
        self.player.is_some()
    }

    pub fn period(&self, cfg: &FrontConfig, now: std::time::Instant) -> Duration {
        if self.animated()
            || (cfg.enabled && !cfg.background_only && cfg.theme_motion && self.motion.active(now))
        {
            Duration::from_secs_f64(1. / cfg.fps as f64)
        } else {
            Duration::from_secs(1)
        }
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

    #[cfg(test)]
    pub fn render(&self, cfg: &FrontConfig, t: &TelemetrySnapshot) -> Vec<u8> {
        self.compose(cfg, t, None)
    }
    pub fn output_frame(
        &mut self,
        cfg: &FrontConfig,
        t: &TelemetrySnapshot,
        overlay: Option<super::wheel::Overlay>,
        now: std::time::Instant,
    ) -> Vec<u8> {
        let fps = if self.animated() { cfg.fps } else { 1 };
        if let Some(fans) = &mut self.fans {
            fans.advance(cfg, t, now, fps);
        }
        let mut motion = std::mem::take(&mut self.motion);
        let frame = self.compose_at(self.background.clone(), cfg, t, overlay, &mut motion, now);
        self.motion = motion;
        frame
    }
    pub fn compose(
        &self,
        cfg: &FrontConfig,
        t: &TelemetrySnapshot,
        overlay: Option<super::wheel::Overlay>,
    ) -> Vec<u8> {
        self.compose_background(self.background.clone(), cfg, t, overlay)
    }
    pub(super) fn compose_background(
        &self,
        background: RgbaImage,
        cfg: &FrontConfig,
        t: &TelemetrySnapshot,
        overlay: Option<super::wheel::Overlay>,
    ) -> Vec<u8> {
        self.compose_at(
            background,
            cfg,
            t,
            overlay,
            &mut Default::default(),
            std::time::Instant::now(),
        )
    }
    fn compose_at(
        &self,
        mut rgba: RgbaImage,
        cfg: &FrontConfig,
        t: &TelemetrySnapshot,
        overlay: Option<super::wheel::Overlay>,
        motion: &mut super::motion::Motion,
        now: std::time::Instant,
    ) -> Vec<u8> {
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
            if let Some(layer) = self.frame_layer.as_ref().filter(|_| cfg.frame_opacity > 0) {
                for (dst, src) in rgba.pixels_mut().zip(layer.pixels()) {
                    if src[3] == 0 {
                        continue;
                    }
                    let a = (u32::from(src[3]) * u32::from(cfg.frame_opacity) + 50) / 100;
                    for k in 0..3 {
                        dst[k] = ((a * u32::from(src[k]) + (255 - a) * u32::from(dst[k]) + 127)
                            / 255) as u8;
                    }
                }
            }
            if let Some(fans) = &self.fans {
                fans.draw(&mut rgba, cfg);
            }
            motion.begin(&mut rgba, cfg, t, now);
            let dial = overlay.filter(|_| !cfg.square).filter(|o| {
                cfg.widgets
                    .get(o.index)
                    .is_some_and(|w| w.metric == Metric::Wheel && w.alpha > 0 && w.show_text)
            });
            for (i, w) in cfg.widgets.iter().enumerate() {
                if w.metric == Metric::SystemKeys {
                    super::system_keys::draw(
                        &mut rgba,
                        cfg,
                        w,
                        t,
                        &self.font,
                        self.progress.filter(|p| p.index == i),
                    );
                } else if matches!(w.metric, Metric::Wheel | Metric::Shortcut) {
                    if dial.is_none_or(|o| o.index != i) {
                        super::wheel::tile(&mut rgba, w, &self.font, t, &self.icons);
                        if let Some(flash) = self.flash.filter(|f| {
                            f.index == i && w.metric == Metric::Shortcut && cfg.touch && !cfg.square
                        }) {
                            super::wheel::feedback(&mut rgba, w, flash.kind);
                        }
                    }
                } else {
                    if !motion.draw(&mut rgba, cfg, w, i, t, &self.font) {
                        w.draw(&mut rgba, t, &self.font, cfg.brightness);
                    }
                }
            }
            if let Some(dial) = dial {
                super::wheel::draw(
                    &mut rgba,
                    &cfg.widgets[dial.index],
                    dial.chosen,
                    &self.font,
                    t,
                    &self.icons,
                );
            }
        }
        let mut pixels = rgba.into_raw();
        apply_brightness(&mut pixels, cfg.brightness);
        pixels
    }
}

pub(super) fn apply_brightness(rgba: &mut [u8], percent: u8) {
    if percent >= 100 {
        return;
    }
    for px in rgba.chunks_exact_mut(4) {
        for channel in &mut px[..3] {
            *channel = (*channel as u16 * percent as u16 / 100) as u8;
        }
    }
}
