//! The highlight and release hit-test use the same polar coordinates.
use super::{
    icons::Icons,
    launch::Slot,
    layout::{Metric, Style, Widget},
    widgets::blend,
};
use crate::telemetry::TelemetrySnapshot;
use ab_glyph::FontArc;
use image::RgbaImage;
use std::f32::consts::TAU;

pub type Point = (u32, u32);
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Overlay {
    pub index: usize,
    pub chosen: Option<usize>,
}

fn center(w: &Widget) -> (f32, f32) {
    ((w.x + w.width / 2) as f32, (w.y + w.height / 2) as f32)
}
pub fn hub(w: &Widget, p: Point) -> bool {
    let (cx, cy) = center(w);
    (p.0 as f32 - cx).hypot(p.1 as f32 - cy) <= w.width.min(w.height) as f32 * 0.5
}
fn geometry(w: &Widget) -> (f32, f32, f32, f32) {
    let (x, y) = center(w);
    let (cx, cy) = (x.clamp(166., 794.), y.clamp(166., 194.));
    let step = TAU / w.slots.len().max(1) as f32;
    let phase = if (x - cx).hypot(y - cy) > 58. {
        (x - cx).atan2(cy - y).rem_euclid(step) - step / 2.
    } else {
        0.
    };
    (cx, cy, step, phase)
}
pub fn pick(w: &Widget, start: Point, last: Point) -> Option<usize> {
    let (x, y) = (last.0 as f32, last.1 as f32);
    let (cx, cy, step, phase) = geometry(w);
    let (hx, hy) = center(w);
    if w.slots.is_empty()
        || (x - start.0 as f32).hypot(y - start.1 as f32) < 24.
        || (x - hx).hypot(y - hy) < 30.
        || !(63.0..=157.0).contains(&(x - cx).hypot(y - cy))
    {
        return None;
    }
    let a = ((x - cx).atan2(cy - y) - phase + step / 2.).rem_euclid(TAU);
    let offset = a.rem_euclid(step);
    if offset < 0.025 || step - offset < 0.025 {
        return None;
    }
    Some(((a / step) as usize).min(w.slots.len() - 1))
}

fn label(
    dst: &mut RgbaImage,
    w: &Widget,
    font: &FontArc,
    t: &TelemetrySnapshot,
    center: (i32, i32),
    size: u32,
    width: u32,
    name: &str,
    color: [u8; 3],
) {
    let mut text = Widget {
        metric: Metric::Text,
        style: Style::Text,
        x: (center.0 - width as i32 / 2).max(0) as u32,
        y: (center.1 - size as i32 / 2).max(0) as u32,
        size,
        width,
        height: size + 3,
        align: "center".into(),
        font: w.font.clone(),
        caption: name.into(),
        color,
        alpha: w.alpha,
        glow: w.glow,
        ..Widget::default()
    };
    let mut shadow = text.clone();
    shadow.y += 1;
    shadow.color = [0, 4, 14];
    shadow.glow = false;
    shadow.alpha = (w.alpha as u16 * 85 / 100) as u8;
    shadow.draw_fitted(dst, t, font);
    text.draw_fitted(dst, t, font);
}

fn artwork(
    dst: &mut RgbaImage,
    w: &Widget,
    icons: &Icons,
    slot: Option<&Slot>,
    center: (i32, i32),
    side: u32,
    dial: bool,
) {
    let opacity = w.alpha as f32 / 100.;
    let (x, y) = (center.0 - side as i32 / 2, center.1 - side as i32 / 2);
    if let Some(icon) = slot
        .and_then(|s| s.target.as_deref())
        .and_then(|p| icons.scaled(p, side))
    {
        for (i, j, pixel) in icon.enumerate_pixels() {
            let a = opacity * pixel[3] as f32 / 255.;
            if a > 0. {
                blend(
                    dst,
                    x + i as i32,
                    y + j as i32,
                    [pixel[0], pixel[1], pixel[2]],
                    a,
                );
            }
        }
        return;
    }
    // Wheel, unavailable app and empty position have distinct vector glyphs.
    let bound = slot.is_some_and(|s| s.target.is_some());
    let r = side as f32 * 0.5;
    for j in 0..side {
        for i in 0..side {
            let dx = (i as f32 + 0.5 - r) / r;
            let dy = (j as f32 + 0.5 - r) / r;
            let d = dx.hypot(dy);
            let (color, sdf) = if dial {
                let a = dx.atan2(-dy);
                let step = TAU / 6.;
                let spoke = (a / step).round() * step;
                let dot = (dx - spoke.sin() * 0.7).hypot(dy + spoke.cos() * 0.7);
                if d < 0.38 {
                    (w.color, d - 0.235)
                } else {
                    (w.fill, dot - 0.18)
                }
            } else if bound {
                let a = (dx.abs() - 0.42).abs();
                let b = (dy.abs() - 0.42).abs();
                (w.fill, (a - 0.18).max(0.).hypot((b - 0.18).max(0.)) - 0.14)
            } else if d > 0.58 {
                (w.fill, (d - 0.84).abs() - 0.05)
            } else {
                (
                    w.color,
                    dx.abs().max(dy.abs()).max(dx.abs().min(dy.abs()) + 0.38) - 0.46,
                )
            };
            let coverage = (0.5 - sdf * r).clamp(0., 1.);
            if coverage > 0. {
                blend(dst, x + i as i32, y + j as i32, color, opacity * coverage);
            }
        }
    }
}

pub fn tile(dst: &mut RgbaImage, w: &Widget, font: &FontArc, t: &TelemetrySnapshot, icons: &Icons) {
    if w.alpha == 0 || !w.show_text {
        return;
    }
    let dial = w.metric == Metric::Wheel;
    let (cx, cy) = center(w);
    let span = w.width.min(w.height);
    let (width, height) = if dial {
        (span, span)
    } else {
        (w.width, w.height)
    };
    let panel = w.alpha as f32 * w.panel as f32 / 10000.;
    if panel > 0. {
        let (rx, ry) = (width as f32 / 2., height as f32 / 2.);
        let radius = if dial {
            rx
        } else {
            (span as f32 * 0.2).min(22.)
        };
        for j in 0..height {
            for i in 0..width {
                let dx = ((i as f32 + 0.5 - rx).abs() - rx + radius).max(0.);
                let dy = ((j as f32 + 0.5 - ry).abs() - ry + radius).max(0.);
                let inset = radius - dx.hypot(dy);
                if inset <= -0.5 {
                    continue;
                }
                let (color, a) = if inset < 1. {
                    (w.fill, panel.min(0.55))
                } else {
                    ([7, 16, 32], panel)
                };
                blend(
                    dst,
                    cx as i32 + i as i32 - width as i32 / 2,
                    cy as i32 + j as i32 - height as i32 / 2,
                    color,
                    a * (inset + 0.5).min(1.),
                );
            }
        }
    }
    let name = if dial && !w.caption.trim().is_empty() {
        w.caption.clone()
    } else {
        w.content(t).1
    };
    let name_h = if w.show_label {
        w.size.min((height / 4).max(9)).min(32)
    } else {
        0
    };
    let gap = if name_h > 0 {
        (height / 22).clamp(1, 5)
    } else {
        0
    };
    let side = (height.saturating_sub(name_h + gap + (height / 6)))
        .min(width * 4 / 5)
        .clamp(6, 64);
    let y = cy as i32 - (side + name_h + gap) as i32 / 2;
    artwork(
        dst,
        w,
        icons,
        if dial { None } else { w.slots.first() },
        (cx as i32, y + side as i32 / 2),
        side,
        dial,
    );
    if name_h > 0 {
        label(
            dst,
            w,
            font,
            t,
            (cx as i32, y + (side + gap + name_h / 2) as i32 - 1),
            name_h,
            if dial { width * 4 / 5 } else { width - 8 },
            &name,
            w.color,
        );
    }
}

/// Transient feedback is painted last, without replacing the user's icon.
pub(super) fn feedback(dst: &mut RgbaImage, w: &Widget, kind: super::touch::FeedbackKind) {
    use super::touch::FeedbackKind::*;
    if !w.show_text || w.alpha == 0 {
        return;
    }
    let color = match kind {
        Pressed => [58, 184, 255],
        Sent => [0, 156, 106],
        Failed => [219, 47, 73],
        Unbound => [204, 119, 10],
    };
    let radius = (w.width.min(w.height) as f32 * 0.2).min(22.);
    let badge = (w.width.min(w.height) as f32 * 0.26).min(16.);
    for j in 0..w.height {
        for i in 0..w.width {
            let dx = (radius - i.min(w.width - 1 - i) as f32 - 0.5).max(0.);
            let dy = (radius - j.min(w.height - 1 - j) as f32 - 0.5).max(0.);
            let inset = radius - dx.hypot(dy);
            let px = (w.x + i) as i32;
            let py = (w.y + j) as i32;
            if inset >= 0. {
                blend(
                    dst,
                    px,
                    py,
                    color,
                    if inset < 2.5 {
                        1.
                    } else if kind == Pressed {
                        0.48
                    } else {
                        0.16
                    },
                );
            }
            if kind == Pressed {
                continue;
            }
            let x = (i as f32 + badge + 1.5 - w.width as f32) / badge;
            let y = (j as f32 + badge + 1.5 - w.height as f32) / badge;
            let d = x.hypot(y);
            if d > 1. {
                continue;
            }
            let mark = match kind {
                Sent => (y - 0.36 + (x + 0.18).abs()).abs() < 0.17 && (-0.55..0.55).contains(&x),
                Failed => (x.abs() - y.abs()).abs() < 0.17 && d < 0.64,
                Unbound => x.abs().min(y.abs()) < 0.12 && d < 0.56,
                Pressed => false,
            };
            blend(
                dst,
                px,
                py,
                if mark || d > 0.88 { [255; 3] } else { color },
                1.,
            );
        }
    }
}

pub fn draw(
    dst: &mut RgbaImage,
    w: &Widget,
    chosen: Option<usize>,
    font: &FontArc,
    t: &TelemetrySnapshot,
    icons: &Icons,
) {
    let (cx, cy, step, phase) = geometry(w);
    let accent = w.fill;
    let opacity = w.alpha as f32 / 100.;
    let tint = w.panel as f32 / 100.;
    let (mx, my) = (cx as i32, cy as i32);
    // Soften text and video beneath the open menu, leaving the rest of the LCD untouched.
    let area = image::imageops::crop_imm(dst, mx as u32 - 160, my as u32 - 160, 320, 320);
    let small = image::imageops::thumbnail(&*area, 24, 24);
    let glass = image::imageops::resize(&small, 320, 320, image::imageops::FilterType::Triangle);
    for j in -160..=160i32 {
        for i in -160..=160i32 {
            let radius = ((i * i + j * j) as f32).sqrt();
            if radius > 158. {
                continue;
            }
            let angle = ((i as f32).atan2(-(j as f32)) - phase + step / 2.).rem_euclid(TAU);
            let gap = angle.rem_euclid(step);
            let active = Some((angle / step) as usize) == chosen;
            let backdrop = glass.get_pixel((160 + i) as u32, (160 + j) as u32);
            blend(
                dst,
                mx + i,
                my + j,
                [backdrop[0], backdrop[1], backdrop[2]],
                opacity,
            );
            let (color, a) = if radius < 58. {
                ([5, 14, 28], 0.49 + 0.47 * tint)
            } else if radius <= 62. || gap < 0.025 || step - gap < 0.025 {
                continue;
            } else if radius >= 156. {
                (
                    if active { accent } else { [211, 236, 255] },
                    if active { 1. } else { 0.30 },
                )
            } else if active {
                (accent, 0.46 + 0.40 * tint)
            } else {
                ([8, 19, 36], 0.32 + 0.65 * tint)
            };
            blend(dst, mx + i, my + j, color, a * opacity);
        }
    }
    for (i, slot) in w.slots.iter().enumerate() {
        let a = phase + i as f32 * step;
        let x = mx + (110. * a.sin()).round() as i32;
        let y = my - (110. * a.cos()).round() as i32;
        artwork(dst, w, icons, Some(slot), (x, y - 10), 36, false);
        let fg = if chosen == Some(i) {
            [255, 255, 255]
        } else {
            w.color
        };
        label(
            dst,
            w,
            font,
            t,
            (x, y + 19),
            17,
            if w.slots.len() > 6 { 68 } else { 80 },
            &slot.name,
            fg,
        );
    }
    let item = chosen.and_then(|i| w.slots.get(i));
    let name = item.map_or(
        if w.slots.is_empty() {
            "暂无应用"
        } else {
            "滑向应用"
        },
        |s| s.name.as_str(),
    );
    let hint = match item {
        None => "松开取消",
        Some(s) if s.target.is_none() => "未绑定",
        _ => "松开启动",
    };
    label(dst, w, font, t, (mx, my - 13), 20, 100, name, w.color);
    label(dst, w, font, t, (mx, my + 13), 16, 94, hint, accent);
}

#[test]
fn eight_sectors_match_the_clockwise_order_and_skip_gaps_and_outer_edges() {
    use super::launch::Slot;
    let w = Widget {
        metric: Metric::Wheel,
        x: 432,
        y: 132,
        width: 96,
        height: 96,
        slots: vec![
            Slot {
                name: "示例".into(),
                target: None
            };
            8
        ],
        ..Default::default()
    };
    let origin = (480, 180);
    let point = |angle: f32| {
        (
            (480. + 110. * angle.sin()).round() as u32,
            (180. - 110. * angle.cos()).round() as u32,
        )
    };
    for index in 0..8 {
        let a = index as f32 * TAU / 8.;
        assert_eq!(pick(&w, origin, point(a)), Some(index));
        assert_eq!(pick(&w, origin, point(a + TAU / 16.)), None);
    }
    for outside in [origin, (480, 18), (479, 359), (250, 180), (540, 180)] {
        assert_eq!(pick(&w, origin, outside), None);
    }
}
