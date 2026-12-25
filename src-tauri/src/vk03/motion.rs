//! Widget animation belongs to a single canvas. No global timer, no media
//! decoder for a static theme and no synthetic sensor values between samples.
use super::layout::{FrontConfig, Metric, Style, Widget};
use crate::TelemetrySnapshot;
use ab_glyph::FontArc;
use image::RgbaImage;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

pub(super) fn supported(id: &str) -> bool {
    matches!(id, "VK03-30" | "A005-21" | "A005-26" | "A005-27")
}

#[derive(Default)]
pub(super) struct Motion {
    meters: super::meters::Meters,
    origin: Option<Instant>,
    elapsed: Duration,
    moving: bool,
    counters: HashMap<usize, Counter>,
}

#[derive(Default)]
struct Counter {
    previous: String,
    current: String,
    changed: Duration,
}

impl Motion {
    pub fn begin(
        &mut self,
        dst: &mut RgbaImage,
        cfg: &FrontConfig,
        t: &TelemetrySnapshot,
        now: Instant,
    ) {
        self.meters
            .draw(dst, cfg, t, now, cfg.enabled && cfg.theme_motion);
        self.elapsed = if cfg.enabled && cfg.theme_motion {
            now.saturating_duration_since(*self.origin.get_or_insert(now))
        } else {
            Duration::ZERO
        };
        self.moving = false;
    }

    pub fn active(&self, now: Instant) -> bool {
        self.moving || self.meters.active(now)
    }

    pub fn draw(
        &mut self,
        dst: &mut RgbaImage,
        cfg: &FrontConfig,
        w: &Widget,
        index: usize,
        t: &TelemetrySnapshot,
        font: &FontArc,
    ) -> bool {
        let enabled = cfg.enabled && cfg.theme_motion;
        match cfg.theme.as_deref() {
            Some("VK03-30") if w.style == Style::Ball => {
                self.moving |=
                    enabled && w.alpha > 0 && w.ratio(t).is_some_and(|v| v > 0. && v < 1.);
                let seconds = (self.elapsed.as_millis() % 6000) as f32 / 1000.;
                w.draw_at(dst, t, font, cfg.brightness, Some(seconds));
                true
            }
            Some("A005-21")
                if enabled
                    && w.metric == Metric::CpuGroup
                    && w.show_label
                    && !w.show_text
                    && w.alpha > 0 =>
            {
                self.moving = true;
                let ms = (self.elapsed.as_millis() + 3200) % 4000;
                let mut label = w.clone();
                label.alpha = (u128::from(w.alpha) * ms.min(4000 - ms).min(800) / 800) as u8;
                label.draw(dst, t, font, cfg.brightness);
                true
            }
            Some("A005-26")
                if enabled
                    && w.font == "dial03"
                    && w.unit == "digits"
                    && w.style == Style::Text
                    && w.show_text
                    && !w.show_label
                    && w.alpha > 0
                    && w.panel == 0 =>
            {
                let value = w.content(t).1;
                if value.is_empty() || value.len() > 4 || !value.bytes().all(|c| c.is_ascii_digit())
                {
                    self.counters.remove(&index);
                    return false;
                }
                let row = self.counters.entry(index).or_default();
                if row.current != value {
                    row.previous = std::mem::replace(&mut row.current, value);
                    row.changed = self.elapsed;
                }
                let delta = self.elapsed.saturating_sub(row.changed);
                if row.previous.is_empty() || delta >= Duration::from_millis(600) {
                    return false;
                }
                self.moving = true;
                row.paint(dst, w, delta.as_secs_f32() / 0.6);
                true
            }
            _ => false,
        }
    }
}

impl Counter {
    // Rotate only the changed leaves around the horizontal seam. The stationary
    // half always contains either the next top or the previous bottom.
    fn paint(&self, dst: &mut RgbaImage, w: &Widget, progress: f32) {
        let mut old = image::imageops::crop_imm(dst, w.x, w.y, w.width, w.height).to_image();
        let mut new = old.clone();
        let local = Widget {
            x: 0,
            y: 0,
            ..w.clone()
        };
        super::themes::draw_digits(&mut old, &local, &self.previous);
        super::themes::draw_digits(&mut new, &local, &self.current);
        let mid = w.height as f32 * 0.5;
        let eased = (1. - (std::f32::consts::PI * progress).cos()) * 0.5;
        let cosine = (std::f32::consts::PI * eased).cos();
        for col in 0..4 {
            let changed =
                self.current.bytes().rev().nth(3 - col) != self.previous.bytes().rev().nth(3 - col);
            let l = w.width * col as u32 / 4;
            let r = w.width * (col + 1) as u32 / 4;
            for j in 0..w.height {
                let offset = j as f32 + 0.5 - mid;
                let leaf = changed
                    && cosine.abs() > 0.001
                    && offset * cosine < 0.
                    && offset.abs() < mid * cosine.abs();
                let (src, y) = if leaf {
                    (
                        if cosine > 0. { &old } else { &new },
                        (mid + offset / cosine.abs()) as u32,
                    )
                } else if offset >= 0. {
                    (&old, j)
                } else {
                    (&new, j)
                };
                for i in l..r {
                    let mut p = *src.get_pixel(i, y.min(w.height - 1));
                    if leaf {
                        for c in &mut p.0[..3] {
                            *c = (*c as f32 * (0.42 + 0.58 * cosine.abs())) as u8;
                        }
                    }
                    dst.put_pixel(w.x + i, w.y + j, p);
                }
            }
        }
    }
}
