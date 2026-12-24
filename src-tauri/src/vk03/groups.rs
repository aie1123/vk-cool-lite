//! Composite widgets stay one layer. Only compatible, non-interactive readings
//! may be placed inside them, so there are no nested layouts or touch targets.
use super::layout::{Metric, Widget};
use crate::telemetry::TelemetrySnapshot;
use ab_glyph::FontArc;
use image::RgbaImage;
use Metric::*;

impl Metric {
    pub fn members(self) -> &'static [Metric] {
        match self {
            CpuGroup => &[CpuUsage, CpuTemp, CpuPower, CpuFreq, CpuFan],
            GpuGroup => &[
                GpuUsage, GpuTemp, GpuPower, GpuFreq, GpuFan, VramUsed, VramTotal,
            ],
            RamGroup => &[RamUsage, RamUsed, RamTotal, RamTemp],
            NetworkGroup => &[Upload, Download],
            DateGroup => &[Calendar, Weekday, Clock, ClockShort, Date],
            PlayerGroup => &[Track, Artist, Album, Progress],
            _ => &[],
        }
    }
    fn short(self) -> &'static str {
        match self {
            CpuTemp | GpuTemp | RamTemp => "温度",
            CpuUsage | GpuUsage | RamUsage => "占用",
            CpuPower | GpuPower => "功耗",
            CpuFreq | GpuFreq => "频率",
            CpuFan | GpuFan => "风扇",
            RamUsed => "已用",
            RamTotal => "总量",
            VramUsed => "显存已用",
            VramTotal => "显存总量",
            Upload => "↑ 上传",
            Download => "↓ 下载",
            Track => "歌名",
            Artist => "歌手",
            Album => "专辑",
            Progress => "进度",
            _ => "",
        }
    }
}
impl Widget {
    pub fn valid_group(&self) -> bool {
        let allowed = self.metric.members();
        self.columns <= 4
            && self.parts.is_empty() == allowed.is_empty()
            && self.parts.len() <= allowed.len()
            && self
                .parts
                .iter()
                .enumerate()
                .all(|(i, m)| allowed.contains(m) && !self.parts[..i].contains(m))
    }
    pub fn network_name<'a>(&self, metric: Metric, t: &'a TelemetrySnapshot) -> &'a str {
        match self.sources.get(&metric) {
            Some(id) => t
                .source(metric, id)
                .map_or("网卡离线", |s| s.adapter_name().unwrap_or(&s.name)),
            None if t.network_name.is_empty() => "网络未连接",
            None => &t.network_name,
        }
    }
    pub fn group_title(&self, t: &TelemetrySnapshot) -> String {
        if !self.caption.trim().is_empty() {
            return self.caption.trim().into();
        }
        match self.metric {
            CpuGroup if !t.cpu_name.is_empty() => &t.cpu_name,
            CpuGroup => "CPU",
            GpuGroup => {
                let mut models = self.parts.iter().map(|m| match self.sources.get(m) {
                    None => t.gpu_name.as_str(),
                    Some(id) => t
                        .source(*m, id)
                        .and_then(|s| s.adapter_name())
                        .unwrap_or("GPU"),
                });
                let first = models.next().unwrap_or("GPU");
                if first.is_empty() || models.any(|name| name != first) {
                    "GPU"
                } else {
                    first
                }
            }
            RamGroup => "内存",
            NetworkGroup => {
                let up = self.network_name(Upload, t);
                let down = self.network_name(Download, t);
                if !self.parts.contains(&Upload) {
                    down
                } else if !self.parts.contains(&Download) || up == down {
                    up
                } else {
                    return format!("↑ {up}  ↓ {down}");
                }
            }
            DateGroup => "日期与时间",
            PlayerGroup if t.media.playing => "正在播放",
            PlayerGroup if !t.media.title.is_empty() => "已暂停",
            PlayerGroup => "播放器",
            _ => "",
        }
        .to_owned()
    }
    pub fn group_values(&self, t: &TelemetrySnapshot) -> Vec<(&'static str, String)> {
        self.parts
            .iter()
            .map(|&metric| {
                if let Some(id) = self.sources.get(&metric) {
                    let name = if metric == CpuFan {
                        crate::telemetry::sensors::board_header(id).unwrap_or(metric.short())
                    } else {
                        metric.short()
                    };
                    return (
                        name,
                        t.source(metric, id)
                            .map_or_else(|| "—".into(), |s| s.text(metric, &self.unit)),
                    );
                }
                let item = Widget {
                    metric,
                    unit: self.unit.clone(),
                    ..Widget::default()
                };
                (metric.short(), item.content(t).1)
            })
            .collect()
    }
    pub fn draw_group(&self, dst: &mut RgbaImage, t: &TelemetrySnapshot, font: &FontArc) {
        if self.alpha == 0 || self.parts.is_empty() {
            return;
        }
        let mut text = Widget {
            metric: Text,
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
            alpha: self.alpha,
            glow: self.glow,
            color: self.color,
            align: self.align.clone(),
            font: self.font.clone(),
            panel: self.panel,
            show_text: false,
            ..Default::default()
        };
        if self.panel > 0 {
            text.draw(dst, t, font, 100);
        }
        text.panel = 0;
        text.show_text = true;
        let count = self.parts.len() as u32;
        let cols = if self.columns > 0 {
            self.columns as u32
        } else if self.width >= count * 125 && self.height <= 135 {
            count
        } else if self.width >= 240 && count > 1 {
            2
        } else {
            1
        };
        let cols = cols.min(count);
        let inset = (self.width / 24).min(12);
        let top = (self.height / 16).min(10);
        let width = self.width - inset * 2;
        let height = self.height - top * 2;
        let rows = count.div_ceil(cols);
        let head = if self.show_label {
            (height / (rows + 1)).min(self.size + 6).max(1)
        } else {
            0
        };
        if head > 0 {
            text.x = self.x + inset;
            text.y = self.y + top;
            text.width = width;
            text.height = head;
            text.size = self.size.min(head).min(36);
            text.caption = self.group_title(t);
            text.color = self.fill;
            text.font = "bold".into();
            text.draw_fitted(dst, t, font);
        }
        if !self.show_text {
            return;
        }
        let stride = (height - head) / rows;
        let cell = width / cols;
        if stride < 3 || cell < 4 {
            return;
        }
        for (i, (label, value)) in self.group_values(t).into_iter().enumerate() {
            let i = i as u32;
            text.x = self.x + inset + (i % cols) * cell;
            text.y = self.y + top + head + (i / cols) * stride;
            let gap = if cols > 1 { (cell / 9).min(14) } else { 0 };
            text.x += gap / 2;
            text.width = cell - gap;
            let label_h = if stride >= 30 && !label.is_empty() {
                (stride / 3).clamp(12, 20)
            } else {
                0
            };
            if label_h > 0 {
                text.height = label_h;
                text.color = self.color;
                text.alpha = (u16::from(self.alpha) * 78 / 100) as u8;
                text.size = label_h;
                text.font = "yahei".into();
                text.caption = label.into();
                text.draw_fitted(dst, t, font);
            }
            text.y += label_h;
            text.height = stride - label_h;
            text.size = self.size.min(text.height);
            text.color = self.color;
            text.alpha = self.alpha;
            text.font = self.font.clone();
            text.caption = if label_h == 0 && !label.is_empty() {
                format!("{label} {value}")
            } else {
                value
            };
            text.draw_fitted(dst, t, font);
        }
    }
}
