use super::layout::{Metric, Style, Widget};
use crate::telemetry::TelemetrySnapshot;
use ab_glyph::{Font, FontArc, PxScale, ScaleFont};
use image::RgbaImage;
use std::sync::OnceLock;

pub fn rate(value: Option<u64>, unit: &str) -> String {
    let Some(value) = value else {
        return "—".into();
    };
    let unit = if unit == "auto" {
        if value >= 1_000_000_000 {
            "GB/s"
        } else if value >= 1_000_000 {
            "MB/s"
        } else {
            "KB/s"
        }
    } else {
        unit
    };
    let divisor = match unit.as_bytes().first() {
        Some(b'G') => 1e9,
        Some(b'M') => 1e6,
        _ => 1e3,
    };
    let n = value as f64 * if unit.ends_with("bps") { 8. } else { 1. } / divisor;
    if n >= 100. {
        format!("{n:.0} {unit}")
    } else {
        format!("{n:.2} {unit}")
    }
}

fn blend(dst: &mut RgbaImage, x: i32, y: i32, color: [u8; 3], alpha: f32) {
    if let Some(px) = dst.get_pixel_mut_checked(x as u32, y as u32) {
        for k in 0..3 {
            px[k] = (alpha * color[k] as f32 + (1. - alpha) * px[k] as f32).round() as u8;
        }
    }
}

fn face(index: usize, fallback: &FontArc) -> &FontArc {
    static FONTS: [OnceLock<Option<FontArc>>; 3] = [const { OnceLock::new() }; 3];
    let names = ["msyh.ttc", "msyhbd.ttc", "consolab.ttf"];
    FONTS[index]
        .get_or_init(|| {
            let path = std::path::PathBuf::from(std::env::var_os("WINDIR")?)
                .join("Fonts")
                .join(names[index]);
            FontArc::try_from_vec(std::fs::read(path).ok()?).ok()
        })
        .as_ref()
        .unwrap_or(fallback)
}

impl Widget {
    pub fn draw_fitted(&mut self, dst: &mut RgbaImage, t: &TelemetrySnapshot, font: &FontArc) {
        let f = match self.font.as_str() {
            "mono" => face(2, font),
            "bold" => face(1, font),
            "yahei" => face(0, font),
            _ => font,
        };
        let measure = |ch: char| {
            let f = if f.glyph_id(ch).0 == 0 {
                face(0, font)
            } else {
                f
            };
            f.as_scaled(PxScale::from(1.)).h_advance(f.glyph_id(ch))
        };
        let units = self.caption.chars().map(measure).sum::<f32>();
        let fit = (self.width as f32 / units.max(0.01)) as u32;
        let cap = self.size.min(self.height).max(1);
        self.size = cap.min(fit.max((cap / 2).max(10)));
        if self.size > fit {
            let mut room = self.width as f32 / self.size as f32 - measure('…');
            self.caption = self
                .caption
                .chars()
                .take_while(|&ch| {
                    room -= measure(ch);
                    room >= 0.
                })
                .collect();
            self.caption.push('…');
        }
        let offset = (self.height - self.size) / 2;
        self.y += offset;
        self.height -= offset;
        self.draw(dst, t, font, 100);
        self.y -= offset;
        self.height += offset;
    }

    fn ratio(&self, t: &TelemetrySnapshot) -> Option<f32> {
        use Metric::*;
        if let Some(id) = self.sources.get(&self.metric) {
            let source = t.source(self.metric, id)?;
            let value = source.scale_value()?;
            return Some((value / self.limit.max(1) as f32).clamp(0., 1.));
        }
        let v = match self.metric {
            CpuUsage => t.cpu_usage? as f32,
            RamUsage => t.ram_usage? as f32,
            RamUsed => t.ram_used? as f32 / 1024.,
            RamTotal => t.ram_total? as f32 / 1024.,
            VramUsed => t.vram_used? as f32 / 1024.,
            VramTotal => t.vram_total? as f32 / 1024.,
            GpuUsage => t.gpu_usage? as f32,
            CpuTemp => t.cpu_temp? as f32,
            GpuTemp => t.gpu_temp? as f32,
            RamTemp => t.ram_temp? as f32,
            GpuPower => t.gpu_power_w? as f32,
            CpuPower => t.cpu_power_w? as f32,
            CpuFreq => t.cpu_freq_ghz? * 1000.,
            GpuFreq => t.gpu_freq_mhz? as f32,
            CpuFan => t.cpu_fan? as f32,
            GpuFan => t.gpu_fan.or(t.gpu_fan_percent)? as f32,
            Upload => t.upload? as f32 / 1e6,
            Download => t.download? as f32 / 1e6,
            Progress => {
                return (t.media.duration > 0)
                    .then(|| (t.media.elapsed as f32 / t.media.duration as f32).clamp(0., 1.))
            }
            Clock | ClockShort => t.second as f32,
            _ => return None,
        };
        Some((v / self.limit.max(1) as f32).clamp(0., 1.))
    }

    pub fn draw(
        &self,
        dst: &mut RgbaImage,
        t: &TelemetrySnapshot,
        default: &FontArc,
        brightness: u8,
    ) {
        if !self.parts.is_empty() {
            self.draw_group(dst, t, default);
            return;
        }
        if matches!(
            self.metric,
            Metric::Music | Metric::Volume | Metric::Brightness
        ) {
            let mut item = self.clone();
            item.metric = Metric::Text;
            item.align = "center".into();
            if self.metric == Metric::Brightness {
                item.metric = Metric::CpuUsage;
                item.show_label = false;
                item.style = Style::Bar;
                item.limit = 100;
                let data = TelemetrySnapshot {
                    cpu_usage: Some(brightness as u32),
                    ..Default::default()
                };
                item.draw(dst, &data, default, brightness);
                return;
            }
            item.style = Style::Text;
            item.width = (self.width / 3).saturating_sub(3);
            item.panel = item.panel.max(45);
            let names = if self.metric == Metric::Music {
                [
                    "上一首",
                    if t.media.title.is_empty() {
                        "播放/暂停"
                    } else if t.media.playing {
                        "暂停"
                    } else {
                        "播放"
                    },
                    "下一首",
                ]
            } else {
                ["音量 −", "静音", "音量 +"]
            };
            for (i, name) in names.iter().enumerate() {
                item.x = self.x + self.width * i as u32 / 3;
                item.caption = name.to_string();
                item.size = self.size.min(item.width / 5).max(10);
                item.y = self.y;
                item.draw(dst, t, default, brightness);
            }
            return;
        }
        if matches!(self.metric, Metric::Wheel | Metric::Shortcut) {
            let mut item = self.clone();
            item.metric = Metric::Text;
            item.style = Style::Text;
            item.caption = if !self.caption.is_empty() {
                self.caption.clone()
            } else {
                self.content(t).1
            };
            item.size = self.size.min(self.width / 4).max(10);
            item.align = "center".into();
            item.panel = 0;
            let cx = self.x + self.width / 2;
            let cy = self.y + self.height / 2;
            let radius = (self.width.min(self.height) / 2) as f32;
            for y in self.y..self.y + self.height {
                for x in self.x..self.x + self.width {
                    let d = (x.abs_diff(cx) as f32).hypot(y.abs_diff(cy) as f32);
                    if self.metric == Metric::Wheel && d > radius {
                        continue;
                    }
                    let edge = if self.metric == Metric::Wheel {
                        d > radius - 3.
                    } else {
                        y - self.y < 3
                    };
                    blend(
                        dst,
                        x as i32,
                        y as i32,
                        if edge { self.fill } else { [11, 24, 42] },
                        self.alpha as f32 / 110.,
                    );
                }
            }
            item.y = cy.saturating_sub(item.size / 2);
            item.height = item.size + 5;
            item.draw(dst, t, default, brightness);
            return;
        }
        let (label, mut value) = self.content(t);
        let label = if self.metric == Metric::Text || !self.show_label {
            ""
        } else if self.caption.is_empty() {
            label
        } else {
            &self.caption
        };
        let alpha = self.alpha as f32 / 100.;
        let (width, height) = (self.width as i32, self.height as i32);
        let (left, top) = (self.x as i32, self.y as i32);
        let r = width.min(height) as f32 * 0.49;
        let ratio = self.ratio(t).unwrap_or(0.);
        let center = self.style != Style::Text;
        let center_text =
            center || (self.metric == Metric::Text && self.panel > 0 && self.align == "center");
        if center || self.panel > 0 {
            for j in 0..height {
                for i in 0..width {
                    let dx = i as f32 - width as f32 * 0.5;
                    let dy = j as f32 - height as f32 * 0.5;
                    let (x, y) = (i + left, j + top);
                    if self.panel > 0 {
                        let ax = (dx.abs() - width as f32 / 2. + 12.).max(0.);
                        let ay = (dy.abs() - height as f32 / 2. + 12.).max(0.);
                        if ax * ax + ay * ay <= 144. {
                            blend(dst, x, y, [7, 14, 27], self.panel as f32 / 100.);
                        }
                    }
                    let fill = match self.style {
                        Style::Bar if j >= height - 12 => (i as f32) < width as f32 * ratio,
                        Style::Vertical if i < 12 => j as f32 >= height as f32 * (1. - ratio),
                        Style::Gauge | Style::Ball => {
                            let d2 = dx * dx + dy * dy;
                            if d2 > r * r {
                                continue;
                            }
                            if self.style == Style::Gauge {
                                if d2 < (r * 0.88).powi(2) {
                                    continue;
                                }
                                let angle = (dx.atan2(-dy).to_degrees() + 135.).rem_euclid(360.);
                                if angle > 270. {
                                    continue;
                                }
                                angle < ratio * 270.
                            } else {
                                let wave = if ratio > 0. && ratio < 1. {
                                    (dx * 0.07 + t.second as f32).sin() * r * 0.05
                                } else {
                                    0.
                                };
                                d2 > (r * 0.97).powi(2) || dy >= r * (1. - 2. * ratio) + wave
                            }
                        }
                        _ => continue,
                    };
                    let a = if !fill {
                        0.2
                    } else if self.style == Style::Ball {
                        0.65
                    } else {
                        1.
                    };
                    blend(dst, x, y, self.fill, a * alpha);
                }
            }
        }
        if !self.show_text {
            return;
        }
        let font = match self.font.as_str() {
            "mono" => face(2, default),
            "yahei" => face(0, default),
            "bold" => face(1, default),
            _ => default,
        };
        let draw = |dst: &mut RgbaImage, y: i32, size: u32, text: &str| {
            let scale = PxScale::from(size as f32);
            let glyphs = text
                .chars()
                .map(|ch| {
                    let face = if font.glyph_id(ch).0 == 0 {
                        face(0, default)
                    } else {
                        font
                    };
                    let f = face.as_scaled(scale);
                    (
                        face,
                        f.glyph_id(ch),
                        f.h_advance(f.glyph_id(ch)),
                        f.ascent(),
                    )
                })
                .collect::<Vec<_>>();
            let len = glyphs.iter().map(|g| g.2).sum::<f32>();
            let mut x = left as f32
                + match self.align.as_str() {
                    "right" => width as f32 - len,
                    "center" => (width as f32 - len) * 0.5,

                    _ => 0.,
                }
                .max(0.);
            for (face, id, advance, ascent) in glyphs {
                if x >= (left + width) as f32 {
                    break;
                }
                let glyph =
                    id.with_scale_and_position(scale, ab_glyph::point(x, y as f32 + ascent));
                if let Some(outline) = face.outline_glyph(glyph) {
                    let rect = outline.px_bounds();
                    outline.draw(|dx, dy, a| {
                        let i = rect.min.x as i32 + dx as i32;
                        let j = rect.min.y as i32 + dy as i32;
                        if i < left || i >= left + width || j < top || j >= top + height {
                            return;
                        }
                        if self.glow {
                            for (ox, oy) in [(-2, 0), (2, 0), (0, -2), (0, 2), (-1, 1), (1, -1)] {
                                blend(dst, i + ox, j + oy, self.color, a * alpha * 0.14);
                            }
                        }
                        blend(dst, i, j, self.color, a * alpha);
                    });
                }
                x += advance;
            }
        };
        let mut size = self.size;
        if matches!(self.metric, Metric::Track | Metric::Album | Metric::Artist) {
            let measure = |ch: char| {
                let f = if font.glyph_id(ch).0 == 0 {
                    face(0, default)
                } else {
                    font
                };
                f.as_scaled(PxScale::from(1.)).h_advance(f.glyph_id(ch))
            };
            let len = value.chars().map(measure).sum::<f32>();
            let fit = (width as f32 / len.max(0.01)).floor() as u32;
            size = size.min(fit.max((size * 2 / 3).max(14)));
            if size > fit {
                let mut remaining = width as f32 / size as f32 - measure('…');
                value = value
                    .chars()
                    .take_while(|&ch| {
                        remaining -= measure(ch);
                        remaining >= 0.
                    })
                    .collect();
                value.push('…');
            }
        }
        let tag = if label.is_empty() {
            0
        } else {
            (self.size / 3).max(14) + 2
        };
        let mut y = top
            + if center_text {
                ((height - (tag + self.size) as i32) / 2).max(0)
            } else {
                0
            };
        if tag > 0 {
            draw(dst, y, tag - 2, label);
            y += tag as i32;
        }
        draw(dst, y + (self.size - size) as i32 / 2, size, &value);
    }
}
