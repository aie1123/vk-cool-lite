//! The visible buttons and physical touch targets share the same gutters.
use super::{
    layout::{FrontConfig, Widget},
    touch::TapProgress,
    widgets::blend,
    Metric,
};
use crate::TelemetrySnapshot;
use ab_glyph::FontArc;
use image::{GrayImage, RgbaImage};
use std::sync::OnceLock;

pub(super) fn bounds(w: &Widget, key: u32) -> (u32, u32, u32, u32) {
    (
        w.x + w.width * key / 5 + 3,
        w.y + 2,
        w.x + w.width * (key + 1) / 5 - 3,
        w.y + w.height - 2,
    )
}

// Keep the painted symbol, mute state and release action on the same key.
pub(super) fn command_index(cfg: &FrontConfig, position: usize) -> usize {
    if cfg.theme.as_deref() == Some("VK03-30") {
        [2, 3, 4, 1, 0][position]
    } else {
        position
    }
}

pub(super) fn draw(
    dst: &mut RgbaImage,
    cfg: &FrontConfig,
    w: &Widget,
    t: &TelemetrySnapshot,
    font: &FontArc,
    tap: Option<TapProgress>,
) {
    if w.alpha == 0 || !w.show_text {
        return;
    }
    static GLYPHS: OnceLock<GrayImage> = OnceLock::new();
    let glyphs = GLYPHS.get_or_init(|| {
        image::load_from_memory(include_bytes!("../../resources/system-keys.png"))
            .expect("built-in system key glyphs")
            .into_luma8()
    });
    let opacity = f32::from(w.alpha) / 100.;
    let [mic, speaker] = t.audio_muted;
    let icons = [
        u32::from(mic == Some(true)),
        2 + u32::from(speaker == Some(true)),
        4,
        5,
        6,
    ];
    for key in 0..5 {
        let command = command_index(cfg, key);
        let icon = icons[command];
        let (left, top, right, bottom) = bounds(w, key as u32);
        let (width, height) = (right - left, bottom - top);
        let pending = tap.filter(|p| p.key == key);
        let panel = match (command, pending) {
            (_, Some(_)) => [172, 56, 86],
            (0 | 1, _) if t.audio_muted[command] == Some(true) => [185, 77, 126],
            (0 | 1, _) if t.audio_muted[command].is_none() => [108, 108, 148],
            (4, _) => [184, 81, 127],
            _ => w.fill,
        };
        let radius = 8.;
        for j in 0..height {
            let y = j as f32 + 0.5;
            let dy = (radius - y.min(height as f32 - y)).max(0.);
            let a = opacity * f32::from(w.panel) / 100.;
            let tint = 0.22 * (1. - y / height as f32);
            let bg = panel.map(|c| (f32::from(c) + (255. - f32::from(c)) * tint) as u8);
            for i in 0..width {
                let x = i as f32 + 0.5;
                let dx = (radius - x.min(width as f32 - x)).max(0.);
                let cover = (radius + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0., 1.);
                if cover > 0. {
                    blend(dst, (left + i) as i32, (top + j) as i32, bg, cover * a);
                }
            }
        }
        if let Some(p) = pending {
            let mut counter = Widget {
                metric: Metric::Text,
                x: left,
                y: top + height / 2,
                width,
                height: height / 2,
                caption: format!("{}/3", p.count),
                size: 17,
                alpha: w.alpha,
                align: "center".into(),
                font: "bold".into(),
                ..Default::default()
            };
            counter.draw_fitted(dst, t, font);
        }
        let side = if pending.is_some() {
            (height / 2 - 2).min(18)
        } else {
            w.size.clamp(16, width.min(height) - 6)
        };
        let x = left + (width - side) / 2;
        let y = if pending.is_some() {
            top + (height / 2 - side) / 2 + 2
        } else {
            top + (height - side) / 2
        };
        for j in 0..side {
            for i in 0..side {
                let mask =
                    glyphs.get_pixel(icon * 24 + (i * 24 + 12) / side, (j * 24 + 12) / side)[0];
                if mask > 0 {
                    blend(
                        dst,
                        (x + i) as i32,
                        (y + j) as i32,
                        w.color,
                        opacity * f32::from(mask) / 255.,
                    );
                }
            }
        }
    }
}
