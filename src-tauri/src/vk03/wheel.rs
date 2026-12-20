//! The highlight and release hit-test use the same polar coordinates.
use super::layout::{Metric, Style, Widget};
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

pub fn draw(
    dst: &mut RgbaImage,
    w: &Widget,
    chosen: Option<usize>,
    font: &FontArc,
    t: &TelemetrySnapshot,
) {
    let (cx, cy, step, phase) = geometry(w);
    let accent = w.fill;
    for j in -160..=160i32 {
        for i in -160..=160i32 {
            let radius = ((i * i + j * j) as f32).sqrt();
            if radius > 160. {
                continue;
            }
            let angle = ((i as f32).atan2(-(j as f32)) - phase + step / 2.).rem_euclid(TAU);
            let gap = angle.rem_euclid(step);
            let c = if radius > 157. {
                [60, 83, 104]
            } else if radius < 63. || gap < 0.025 || step - gap < 0.025 {
                [9, 19, 33]
            } else if Some((angle / step) as usize) == chosen {
                accent
            } else {
                [31, 49, 70]
            };
            let px = dst.get_pixel_mut((cx as i32 + i) as u32, (cy as i32 + j) as u32);
            for k in 0..3 {
                px[k] = c[k];
            }
        }
    }
    let text =
        |dst: &mut RgbaImage, x: f32, y: f32, size: u32, s: &str, color: [u8; 3], width: u32| {
            let item = Widget {
                metric: Metric::Text,
                style: Style::Text,
                x: x.round() as u32 - width / 2,
                y: y.round() as u32 - size / 2,
                size,
                width,
                height: size + 6,
                font: "bold".into(),
                align: "center".into(),
                caption: s.into(),
                color,
                ..Widget::default()
            };
            item.draw(dst, t, font, 100);
        };
    let white = [230, 241, 255];
    for (i, entry) in w.slots.iter().enumerate() {
        let a = phase + i as f32 * step;
        let x = cx + 110. * a.sin();
        let y = cy - 110. * a.cos();
        let active = chosen == Some(i);
        let fg = if active {
            [7, 18, 29]
        } else if entry.target.is_some() {
            white
        } else {
            [156, 176, 196]
        };
        text(
            dst,
            x,
            y - 13.,
            19,
            &format!("{:02}", i + 1),
            if active { fg } else { accent },
            54,
        );
        text(
            dst,
            x,
            y + 10.,
            15,
            &entry.name.chars().take(6).collect::<String>(),
            fg,
            78,
        );
    }
    let item = chosen.and_then(|i| w.slots.get(i));
    let label = item.map_or(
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
    text(
        dst,
        cx,
        cy - 14.,
        18,
        &label.chars().take(7).collect::<String>(),
        white,
        112,
    );
    text(dst, cx, cy + 13., 15, hint, accent, 108);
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
