//! Only the selected built-in background is decoded. Embedded paths survive
//! moves of the executable, and exporting a scene still embeds its media.
use super::{layout::FrontConfig, protocol::Result};

struct Theme {
    id: &'static str,
    name: &'static str,
    square: bool,
    json: &'static [u8],
    thumbnail: &'static [u8],
    png: &'static [u8],
    overlay: &'static [u8],
    fans: &'static [u8],
    gif: Option<&'static [u8]>,
}

static THEMES: &[Theme] = include!(concat!(env!("OUT_DIR"), "/themes.rs"));
static DIGITS: &[u8] = include!(concat!(env!("OUT_DIR"), "/digits.rs"));

// Numeric fields use precomputed masks. Only a few additional faces are
// needed for captions and dates. None of them is installed in Windows.
type LabelFace = (
    &'static str,
    &'static [u8],
    std::sync::OnceLock<Option<ab_glyph::FontArc>>,
);
include!(concat!(env!("OUT_DIR"), "/label_faces.rs"));

pub(super) fn label_face(name: &str) -> Option<&'static ab_glyph::FontArc> {
    let (_, bytes, cache) = LABELS.iter().find(|entry| entry.0 == name)?;
    cache
        .get_or_init(|| ab_glyph::FontArc::try_from_slice(bytes).ok())
        .as_ref()
}

pub(super) fn digit_face(name: &str) -> Option<usize> {
    let index = name.strip_prefix("dial")?.parse::<usize>().ok()?;
    (1..=23).contains(&index).then_some(index)
}

// These two counters use the bounds of the visible digits, independent
// of the font's side bearings and the separate, smaller percent sign.
fn centered_usage(dst: &mut image::RgbaImage, w: &super::Widget, text: &str) -> bool {
    use super::widgets::blend;
    use ab_glyph::{point, Font};
    let Some(font) = label_face(&w.font) else {
        return false;
    };
    let height = w.size.min(w.height).min(w.width * 10 / 35);
    let alpha = f32::from(w.alpha) / 100.;
    if text == "—" {
        let width = height * 2 / 3;
        let thick = (height / 11).max(1);
        for y in 0..thick {
            for x in 0..width {
                blend(
                    dst,
                    (w.x + (w.width - width) / 2 + x) as i32,
                    (w.y + (w.height - thick) / 2 + y) as i32,
                    w.color,
                    alpha,
                );
            }
        }
        return true;
    }
    let Some(number) = text
        .strip_suffix('%')
        .filter(|n| !n.is_empty() && n.len() <= 3 && n.bytes().all(|b| b.is_ascii_digit()))
    else {
        return false;
    };
    let Some(zero) = font.outline(font.glyph_id('0')) else {
        return false;
    };
    let scale = height as f32 * font.height_unscaled() / zero.bounds.height().abs();
    let outline = |ch, size: f32| {
        font.outline_glyph(
            font.glyph_id(ch)
                .with_scale_and_position(size, point(0., 0.)),
        )
    };
    let Some(digits) = number
        .chars()
        .map(|ch| outline(ch, scale))
        .collect::<Option<Vec<_>>>()
    else {
        return false;
    };
    let Some(percent) = outline('%', scale * 0.39) else {
        return false;
    };
    let gap = (height / 10).max(2);
    let width = digits
        .iter()
        .map(|g| g.px_bounds().width() as u32)
        .sum::<u32>()
        + gap * (digits.len() as u32 - 1);
    let mut left = w.x + w.width.saturating_sub(width) / 2;
    let bottom = w.y + (w.height + height) / 2;
    for glyph in digits.iter().chain([&percent]) {
        let top = bottom
            .saturating_sub(glyph.px_bounds().height() as u32)
            .max(w.y);
        glyph.draw(|i, j, a| {
            let (x, y) = (left + i, top + j);
            if x >= w.x + w.width || y >= w.y + w.height {
                return;
            }
            let color = if w.glow {
                let t = (y - w.y) as f32 / w.height as f32;
                std::array::from_fn(|k| (w.color[k] as f32 * (1. - t) + w.fill[k] as f32 * t) as u8)
            } else {
                w.color
            };
            blend(dst, x as i32, y as i32, color, alpha * a);
        });
        left += glyph.px_bounds().width() as u32 + gap;
    }
    true
}

pub(super) fn draw_digits(dst: &mut image::RgbaImage, w: &super::Widget, text: &str) -> bool {
    const CELL: usize = 56 * 80;
    let Some(face) = digit_face(&w.font) else {
        return false;
    };
    if face == 13
        && w.align == "center"
        && w.unit == "auto"
        && matches!(w.metric, super::Metric::CpuUsage | super::Metric::GpuUsage)
    {
        return centered_usage(dst, w, text);
    }
    let Some(masks) = DIGITS.get((face - 1) * 12 * CELL..face * 12 * CELL) else {
        return false;
    };
    if text.is_empty()
        || !text
            .bytes()
            .all(|ch| ch.is_ascii_digit() || ch == b':' || ch == b'.')
    {
        return false;
    }
    let h = w.size.min(w.height);
    let weight = |b: u8| if b.is_ascii_digit() { 10u32 } else { 4 };
    let count = text.bytes().map(weight).sum::<u32>();
    let fixed = matches!(face, 3 | 21);
    let units = if fixed { 40.max(count) } else { count };
    // A one-digit sensor reading must not expand across a three-digit scale.
    // The flip counter has four fixed slots. Other faces have different advances.
    let aspect = match face {
        1 | 16 => 165,
        2 | 4 | 18 | 21 => 75,
        5 => 48,
        10 => 64,
        6..=8 | 11 | 22 => 105,
        9 => 125,
        14 | 17 | 19 => 124,
        _ => 86,
    };
    let span = if fixed {
        w.width
    } else {
        w.width.min((h * aspect * units / 1000).max(1))
    };
    let offset = match w.align.as_str() {
        "right" => w.width - span,
        "center" => (w.width - span) / 2,
        _ => 0,
    };
    let mut used = units - count;
    for ch in text.bytes() {
        let idx = match ch {
            b':' => 10,
            b'.' => 11,
            _ => (ch - b'0') as usize,
        };
        let cell = &masks[idx * CELL..(idx + 1) * CELL];
        let l = span * used / units;
        used += weight(ch);
        let width = span * used / units - l;
        let pad = match face {
            3 => width / 4,
            5 => width / 9,
            21 => width / 11,
            _ => (width / 14).max(1),
        };
        let gw = width.saturating_sub(pad * 2);
        let l = offset + l + pad;
        let gh = match ch {
            b'.' => (h / 6).max(1),
            b':' => h * 2 / 3,
            _ => h,
        };
        let top = w.y + (w.height - h) / 2 + if ch == b'.' { h - gh } else { (h - gh) / 2 };
        if gw == 0 || gh == 0 {
            continue;
        }
        let sample = |i: u32, j: u32| {
            let x = ((2 * i + 1) * 56 * 128 / gw)
                .saturating_sub(128)
                .min(55 * 256);
            let y = ((2 * j + 1) * 80 * 128 / gh)
                .saturating_sub(128)
                .min(79 * 256);
            let (a, b) = (x / 256, y / 256);
            let (u, v) = (x % 256, y % 256);
            let row = |r: u32| {
                let at = |col: u32| u32::from(cell[(r * 56 + col) as usize]);
                at(a) * (256 - u) + at((a + 1).min(55)) * u
            };
            ((row(b) * (256 - v) + row((b + 1).min(79)) * v + 32768) >> 16) as u8
        };
        let outline = match face {
            5 => Some(([36, 17, 15], 1.)),
            21 => Some((w.color, 0.26)),
            _ if w.glow
                && matches!(
                    w.metric,
                    super::layout::Metric::Clock | super::layout::Metric::ClockShort
                ) =>
            {
                Some(([58, 24, 68], 0.39))
            }
            _ => None,
        };
        if let Some((tint, opacity)) = outline {
            for j in 0..gh {
                for i in 0..gw {
                    let a = sample(i, j);
                    if a == 0 {
                        continue;
                    }
                    let px = (w.x + l + i) as i32;
                    let py = (top + j) as i32;
                    for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1), (0, 2)] {
                        if px + dx >= w.x as i32
                            && px + dx < (w.x + w.width) as i32
                            && py + dy >= w.y as i32
                            && py + dy < (w.y + w.height) as i32
                        {
                            super::widgets::blend(
                                dst,
                                px + dx,
                                py + dy,
                                tint,
                                opacity * f32::from(a) * f32::from(w.alpha) / 25500.,
                            );
                        }
                    }
                }
            }
        }
        for j in 0..gh {
            let mut color = w.color;
            if w.glow {
                for (c, end) in color.iter_mut().zip(w.fill) {
                    *c = ((u32::from(*c) * (gh - j) + u32::from(end) * j) / gh) as u8;
                }
            }
            for i in 0..gw {
                let a = sample(i, j);
                if a > 0 {
                    super::widgets::blend(
                        dst,
                        (w.x + l + i) as i32,
                        (top + j) as i32,
                        color,
                        f32::from(a) * f32::from(w.alpha) / 25500.,
                    );
                }
            }
        }
    }
    true
}

// One mask cycle spans the angle between adjacent blades. Only a real
// output frame advances it. Repeated previews never accelerate the fans.
pub(super) struct FanIcons {
    masks: &'static [u8],
    phases: [f32; 2],
    last: Option<std::time::Instant>,
}

impl FanIcons {
    const FRAMES: usize = 48;
    const METRICS: [super::Metric; 2] = [super::Metric::CpuFan, super::Metric::GpuFan];

    pub fn load(cfg: &FrontConfig) -> Option<Self> {
        let masks = find(cfg.square, cfg.theme.as_deref()?).ok()?.fans;
        (!masks.is_empty()).then_some(Self {
            masks,
            phases: [0.; 2],
            last: None,
        })
    }

    pub fn advance(
        &mut self,
        cfg: &FrontConfig,
        t: &crate::TelemetrySnapshot,
        now: std::time::Instant,
        fps: u8,
    ) {
        let Some(last) = self.last.replace(now) else {
            return;
        };
        if cfg.background_only {
            return;
        }
        let dt = now.saturating_duration_since(last).as_secs_f32();
        for (phase, metric) in self.phases.iter_mut().zip(Self::METRICS) {
            let Some(w) = cfg.widgets.iter().find(|w| w.metric == metric) else {
                continue;
            };
            let rpm = match w.sources.get(&metric) {
                Some(id) => t
                    .source(metric, id)
                    .filter(|s| s.unit == crate::telemetry::sensors::Unit::Rpm)
                    .and_then(|s| s.value)
                    .map(|v| v as f32),
                None if metric == super::Metric::CpuFan => t.cpu_fan.map(|v| v as f32),
                None => t.gpu_fan.map(|v| v as f32),
            };
            if let Some(n) = rpm.filter(|v| *v > 0. && v.is_finite()) {
                // Visual speed only. Less than half a blade interval per
                // frame prevents apparent reversal on a slow USB display.
                let cycles_per_second = f32::from(fps.min(8)) * 0.38 * (n / (n + 1500.));
                *phase = (*phase + (dt * cycles_per_second).min(0.40)).fract();
            }
        }
    }

    pub fn draw(&self, dst: &mut image::RgbaImage, cfg: &FrontConfig) {
        let opacity = if cfg
            .background
            .as_deref()
            .is_some_and(|p| p.starts_with("builtin://"))
        {
            cfg.opacity
        } else {
            cfg.frame_opacity
        };
        if opacity == 0 {
            return;
        }
        let side: usize = if cfg.square { 40 } else { 32 };
        for (phase, metric) in self.phases.into_iter().zip(Self::METRICS) {
            let Some(w) = cfg.widgets.iter().find(|w| w.metric == metric) else {
                continue;
            };
            if w.alpha == 0 {
                continue;
            }
            let left = w.x as i32 - side as i32 - i32::from(cfg.square);
            let center_y = w.y as i32 + (w.size.min(w.height) / 2) as i32 + 1;
            let top = center_y - side as i32 / 2;
            let start = (phase * Self::FRAMES as f32) as usize * side * side;
            let alpha = f32::from(opacity) * f32::from(w.alpha) / (255. * 10000.);
            for (i, &mask) in self.masks[start..start + side * side].iter().enumerate() {
                if mask != 0 {
                    super::widgets::blend(
                        dst,
                        left + (i % side) as i32,
                        top + (i / side) as i32,
                        [255; 3],
                        alpha * f32::from(mask),
                    );
                }
            }
        }
    }
}

#[derive(serde::Serialize)]
pub struct Card {
    pub id: String,
    name: &'static str,
    pub animated: bool,
    pub widget_motion: bool,
}

fn find(square: bool, id: &str) -> Result<&'static Theme> {
    THEMES
        .iter()
        .find(|t| t.square == square && t.id == id)
        .ok_or_else(|| "当前设备没有此主题".to_owned())
}

pub(super) fn media(path: &str) -> Option<&'static [u8]> {
    let (id, ext) = path.strip_prefix("builtin://")?.split_once('.')?;
    let theme = THEMES.iter().find(|t| t.id == id)?;
    match ext {
        "png" => Some(theme.png),
        "gif" => theme.gif,
        _ => None,
    }
}

// Older local scenes identified the dial by its wallpaper alone. A replaced
// wallpaper is recoverable only if the entire layout uniquely identifies it.
pub(super) fn recover_theme(cfg: &mut FrontConfig) {
    if cfg.theme.is_some() || THEMES.is_empty() {
        return;
    }
    if let Some(path) = cfg
        .background
        .as_deref()
        .and_then(|p| p.strip_prefix("builtin://"))
    {
        if let Some((id, "gif" | "png")) = path.split_once('.') {
            if find(cfg.square, id).is_ok() {
                cfg.theme = Some(id.into());
            }
        }
        return;
    }
    if cfg.widgets.is_empty() {
        return;
    }
    let mut matches = THEMES.iter().filter(|t| {
        t.square == cfg.square
            && serde_json::from_slice::<FrontConfig>(t.json)
                .is_ok_and(|original| original.widgets == cfg.widgets)
    });
    if let (Some(t), None) = (matches.next(), matches.next()) {
        cfg.theme = Some(t.id.into());
    }
}

// Built-in media already includes the artwork. Only a replacement image,
// video or solid colour needs the independent, screen-space layer.
pub(super) fn frame_layer(cfg: &FrontConfig) -> Result<Option<image::RgbaImage>> {
    let Some(theme) = cfg
        .theme
        .as_deref()
        .and_then(|id| find(cfg.square, id).ok())
    else {
        return Ok(None);
    };
    if cfg
        .background
        .as_deref()
        .is_some_and(|p| p.starts_with("builtin://"))
    {
        return Ok(None);
    }
    let layer = image::load_from_memory(theme.overlay)
        .map_err(|e| format!("无法读取主题组件框：{e}"))?
        .into_rgba8();
    if layer.dimensions() != cfg.dimensions() {
        return Err("主题组件框与屏幕尺寸不匹配".into());
    }
    Ok(Some(layer))
}

#[tauri::command]
pub fn builtin_themes(square: bool) -> Vec<Card> {
    THEMES
        .iter()
        .filter(|t| t.square == square)
        .map(|t| Card {
            id: t.id.into(),
            name: t.name,
            animated: t.gif.is_some(),
            widget_motion: super::motion::supported(t.id),
        })
        .collect()
}

#[tauri::command]
pub fn builtin_thumbnail(square: bool, id: String) -> Result<tauri::ipc::Response> {
    Ok(tauri::ipc::Response::new(
        find(square, &id)?.thumbnail.to_vec(),
    ))
}

#[tauri::command]
pub fn builtin_scene(square: bool, id: String, animated: bool) -> Result<FrontConfig> {
    let theme = find(square, &id)?;
    let mut cfg: FrontConfig = serde_json::from_slice(theme.json).map_err(|e| e.to_string())?;
    if cfg.square != square {
        return Err("主题与屏幕尺寸不匹配".into());
    }
    let ext = if animated && theme.gif.is_some() {
        "gif"
    } else {
        "png"
    };
    cfg.background = Some(format!("builtin://{id}.{ext}"));
    cfg.theme = Some(id);
    cfg.theme_motion = animated;
    cfg.enabled = false;
    cfg.touch = false;
    cfg.sleep_off = false;
    cfg.reconnect = false;
    super::launch::clear_targets(&mut cfg);
    cfg.validate()?;
    Ok(cfg)
}
