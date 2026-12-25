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

pub(super) fn blend(dst: &mut RgbaImage, x: i32, y: i32, color: [u8; 3], alpha: f32) {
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

    pub(super) fn ratio(&self, t: &TelemetrySnapshot) -> Option<f32> {
        use Metric::*;
        if self.metric == VramUsed && self.unit == "percent" {
            return self.vram_percent(t).map(|v| v / 100.);
        }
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
        self.draw_at(dst, t, default, brightness, None);
    }
    pub(super) fn draw_at(
        &self,
        dst: &mut RgbaImage,
        t: &TelemetrySnapshot,
        default: &FontArc,
        brightness: u8,
        phase: Option<f32>,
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
            if self.style == Style::Keys {
                let size = (self.width / 3).min(self.height);
                let radius = size as f32 / 2.;
                for k in 0..3 {
                    let cx = self.x + (2 * k + 1) * self.width / 6;
                    let cy = self.y + self.height / 2;
                    for y in 0..size {
                        for x in 0..size {
                            let u = (x as f32 + 0.5) / radius - 1.;
                            let v = (y as f32 + 0.5) / radius - 1.;
                            if (u.abs() - 0.77).max(0.).powi(2) + (v.abs() - 0.77).max(0.).powi(2)
                                > 0.05
                            {
                                continue;
                            }
                            let mark = if self.metric == Metric::Volume {
                                let speaker = (-0.64..-0.38).contains(&u) && v.abs() < 0.22
                                    || (-0.38..-0.06).contains(&u) && v.abs() < u + 0.62;
                                let sign = (u - 0.34).abs();
                                speaker
                                    || if k == 1 {
                                        sign < 0.24
                                            && v.abs() < 0.24
                                            && (sign - v.abs()).abs() < 0.095
                                    } else {
                                        (sign < 0.26 && v.abs() < 0.070)
                                            || (k == 2 && v.abs() < 0.26 && sign < 0.070)
                                    }
                            } else if k == 1 && t.media.playing {
                                (u.abs() - 0.19).abs() < 0.093 && v.abs() < 0.44
                            } else {
                                let u = if k == 0 { -u } else { u };
                                (u > -0.36 && u < 0.4 && v.abs() < (0.4 - u) * 0.64)
                                    || (k != 1 && (u - 0.42).abs() < 0.067 && v.abs() < 0.46)
                            };
                            let color = if mark { self.color } else { self.fill };
                            blend(
                                dst,
                                (cx + x - size / 2) as i32,
                                (cy + y - size / 2) as i32,
                                color,
                                self.alpha as f32 / 100. * if mark { 1. } else { 0.92 },
                            );
                        }
                    }
                }
                return;
            }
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
        let (label, mut value) = self.content(t);
        let label = if self.metric == Metric::Text || !self.show_label {
            ""
        } else if self.caption.is_empty() {
            label.as_str()
        } else {
            &self.caption
        };
        let alpha = self.alpha as f32 / 100.;
        let (width, height) = (self.width as i32, self.height as i32);
        let (left, top) = (self.x as i32, self.y as i32);
        let r = width.min(height) as f32 * 0.49;
        let reading = self.ratio(t);
        let ratio = reading.unwrap_or(0.);
        // Compute each of the three water surfaces once per column.
        let waves: Option<Vec<_>> = phase
            .filter(|_| self.style == Style::Ball && ratio > 0. && ratio < 1.)
            .map(|s| {
                (0..width)
                    .map(|x| {
                        let u = x as f32 / width as f32;
                        let level = r * (1. - 2. * ratio);
                        [(1., -s / 2.), (1.25, s / 3.), (1.6, -s / 3.)].map(|(freq, shift)| {
                            level + ((u * freq + shift) * std::f32::consts::TAU).sin() * r * 0.095
                        })
                    })
                    .collect()
            });
        let needle = (matches!(self.style, Style::Needle | Style::Pointer) && reading.is_some())
            .then(|| (ratio * std::f32::consts::PI).sin_cos());
        let center = self.style != Style::Text;
        let center_text =
            center || (self.metric == Metric::Text && self.panel > 0 && self.align == "center");
        if (center && self.style != Style::Arc) || self.panel > 0 {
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
                    let mut ink = self.fill;
                    let fill = match self.style {
                        Style::Bar if j >= height - 12 => (i as f32) < width as f32 * ratio,
                        Style::Thin if (-2..2).contains(&(j - height / 2)) => {
                            (i as f32) < width as f32 * ratio
                        }
                        Style::Thin if self.glow && (i as f32) < width as f32 * ratio => {
                            let falloff = 1. - dy.abs() / (height as f32 / 2.);
                            blend(dst, x, y, self.fill, alpha * falloff * falloff);
                            continue;
                        }
                        Style::Vertical if !self.show_text && i < self.size as i32 * 3 / 2 => {
                            if (height - j) % 14 < 2 {
                                continue;
                            }
                            j as f32 >= height as f32 * (1. - ratio)
                        }
                        Style::Vertical if i < 12 => j as f32 >= height as f32 * (1. - ratio),
                        Style::Slanted => {
                            let slant = (height / 2).min(width / 3);
                            let u = i - (height - 1 - j) * slant / height;
                            if u < 0 || u >= width - slant || u % ((width - slant) / 8).max(6) < 3 {
                                continue;
                            }
                            let lit = (u as f32) < (width - slant) as f32 * ratio;
                            blend(
                                dst,
                                x,
                                y,
                                if lit { self.color } else { self.fill },
                                if lit { alpha } else { 0.55 * alpha },
                            );
                            continue;
                        }
                        Style::Steps => {
                            let step = (width / 10).max(3);
                            if i % step < 2 || j < height - (i / step + 1) * height / 10 {
                                continue;
                            }
                            (i as f32) < width as f32 * ratio
                        }
                        Style::Stripes | Style::Spectrum => {
                            if self.style == Style::Stripes && !self.show_text {
                                let h = (self.size as i32).min(height);
                                if j < (height - h) / 2
                                    || j >= (height - h) / 2 + h
                                    || i % (width / 24).max(6) < 3
                                {
                                    continue;
                                }
                            } else if i % (width / 24).max(4) < 2 {
                                continue;
                            }
                            if self.style == Style::Spectrum {
                                let t = i as f32 / width as f32;
                                ink = if t < 0.5 {
                                    [(100. + 310. * t) as u8, 206, 56]
                                } else {
                                    [255, (206. - 280. * (t - 0.5)) as u8, 76]
                                };
                            }
                            (i as f32) < width as f32 * ratio
                        }
                        Style::Needle | Style::Pointer => {
                            let d2 = dx * dx + dy * dy;
                            if let Some((sin, cos)) = needle {
                                let along = -dx * cos - dy * sin;
                                let across = (dx * sin - dy * cos).abs();
                                if d2 < (r * 0.056).powi(2)
                                    || (along >= 0.
                                        && along < r * 0.94
                                        && across <= (r - along) * 0.028 + 0.8)
                                {
                                    blend(dst, x, y, self.fill, alpha);
                                    continue;
                                }
                            }
                            if self.style == Style::Pointer
                                || dy > 0.
                                || d2 > r * r
                                || d2 < (r * 0.89).powi(2)
                            {
                                continue;
                            }
                            dx.atan2(-dy).to_degrees() + 90. < ratio * 180.
                        }
                        Style::Gauge | Style::Segments | Style::Ball => {
                            let d2 = dx * dx + dy * dy;
                            if d2 > r * r {
                                continue;
                            }
                            if self.style != Style::Ball {
                                if d2 < (r * 0.88).powi(2) {
                                    continue;
                                }
                                let angle = (dx.atan2(-dy).to_degrees() + 135.).rem_euclid(360.);
                                if angle > 270.
                                    || (self.style == Style::Segments && angle % 9. >= 7.)
                                {
                                    continue;
                                }
                                angle < ratio * 270.
                            } else {
                                if let Some(waves) = &waves {
                                    let cover = waves[i as usize]
                                        .iter()
                                        .map(|y| (dy - y + 0.5).clamp(0., 1.))
                                        .sum::<f32>();
                                    let a = if d2 > (r * 0.97).powi(2) {
                                        0.65
                                    } else {
                                        0.2 + cover * 0.15
                                    };
                                    blend(dst, x, y, ink, a * alpha);
                                    continue;
                                }
                                let wave = if phase.is_none() && ratio > 0. && ratio < 1. {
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
                    blend(dst, x, y, ink, a * alpha);
                }
            }
        }
        if self.style == Style::Arc {
            self.draw_arc(dst, ratio, alpha);
        }
        if !self.show_text {
            return;
        }
        if label.is_empty() && super::themes::draw_digits(dst, self, &value) {
            return;
        }
        let font = match self.font.as_str() {
            "mono" => face(2, default),
            "yahei" => face(0, default),
            "bold" => face(1, default),
            _ => super::themes::label_face(&self.font).unwrap_or(default),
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
                        if self.glow && !self.font.starts_with("dial") {
                            for (ox, oy) in [(-2, 0), (2, 0), (0, -2), (0, 2), (-1, 1), (1, -1)] {
                                blend(dst, i + ox, j + oy, self.color, a * alpha * 0.14);
                            }
                        }
                        if self.glow && self.font.starts_with("dial") {
                            blend(dst, i + 1, j + 2, [42, 27, 68], a * alpha * 0.42);
                        }
                        blend(dst, i, j, self.color, a * alpha);
                    });
                }
                x += advance;
            }
        };
        let mut size = self.size;
        let themed = self.font.starts_with("dial") || self.unit == "capacity";
        if themed || matches!(self.metric, Metric::Track | Metric::Album | Metric::Artist) {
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
            size = size.min(fit.max(if themed { 9 } else { (size * 2 / 3).max(14) }));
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
            + if self.style == Style::Needle {
                (height / 2 + 6).min((height - (tag + self.size) as i32).max(0))
            } else if center_text {
                ((height - (tag + self.size) as i32) / 2).max(0)
            } else {
                0
            };
        if tag > 0 {
            if matches!(self.metric, Metric::Upload | Metric::Download) {
                let mut heading = Widget {
                    metric: Metric::Text,
                    caption: label.into(),
                    x: self.x,
                    y: y as u32,
                    width: self.width,
                    height: (tag - 2).min(self.height),
                    size: tag - 2,
                    color: self.color,
                    align: self.align.clone(),
                    font: self.font.clone(),
                    glow: self.glow,
                    alpha: self.alpha,
                    ..Default::default()
                };
                heading.draw_fitted(dst, t, default);
            } else {
                draw(dst, y, tag - 2, label);
            }
            y += tag as i32;
        }
        draw(dst, y + (self.size - size) as i32 / 2, size, &value);
    }

    fn draw_arc(&self, dst: &mut RgbaImage, ratio: f32, alpha: f32) {
        let [start, sweep, width] = self.arc.unwrap_or([-135, 270, 12]).map(f32::from);
        let outer = self.width.min(self.height) as f32 * 0.5;
        let stroke = width.min(outer);
        let inner = outer - stroke;
        let radius = (inner + outer) * 0.5;
        let tip = |fraction: f32| {
            let (sin, cos) = (start + fraction * sweep).to_radians().sin_cos();
            (radius * sin, -radius * cos)
        };
        let (first, last, level) = (tip(0.), tip(1.), tip(ratio));
        let cx = self.width as f32 / 2.;
        let cy = self.height as f32 / 2.;
        for j in 0..self.height {
            for i in 0..self.width {
                let (dx, dy) = (i as f32 + 0.5 - cx, j as f32 + 0.5 - cy);
                let d2 = dx * dx + dy * dy;
                if d2 > (outer + 0.5).powi(2) || d2 < (inner - 0.5).max(0.).powi(2) {
                    continue;
                }
                let cap = |(x, y): (f32, f32)| {
                    (stroke * 0.5 + 0.5 - ((dx - x).powi(2) + (dy - y).powi(2)).sqrt())
                        .clamp(0., 1.)
                };
                let edge = (stroke * 0.5 + 0.5 - (d2.sqrt() - radius).abs()).clamp(0., 1.);
                let angle =
                    ((dx.atan2(-dy).to_degrees() - start) * sweep.signum()).rem_euclid(360.);
                let progress = angle / sweep.abs();
                let track = if progress <= 1. {
                    edge
                } else {
                    cap(first).max(cap(last))
                };
                if track <= 0. {
                    continue;
                }
                let lit = if ratio == 0. {
                    0.
                } else if progress < ratio {
                    edge
                } else {
                    cap(level).max(cap(first))
                };
                let mut ink = self.fill;
                if self.glow {
                    let f = if progress > 1. && cap(first) > 0. {
                        0.
                    } else {
                        progress.min(1.)
                    };
                    for (v, to) in ink.iter_mut().zip(self.color) {
                        *v = (*v as f32 * (1. - f) + to as f32 * f) as u8;
                    }
                }
                blend(
                    dst,
                    (self.x + i) as i32,
                    (self.y + j) as i32,
                    ink,
                    alpha * (0.24 * track + 0.76 * lit),
                );
            }
        }
    }
}
