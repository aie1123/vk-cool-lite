//! Classic overlays retain the original adaptive one- and two-line layouts.
//! Positions are in physical pixels. An unset position follows the theme.
use super::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Layout {
    pub cpu: Settings,
    pub gpu: Settings,
    pub ram: Settings,
    pub clock: Settings,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct Settings {
    pub position: Option<[u32; 2]>,
    pub scale: u16,
    pub alpha: u8,
    // None keeps the original theme-specific opacity exactly.
    pub panel: Option<u8>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            position: None,
            scale: 100,
            alpha: 100,
            panel: None,
        }
    }
}

fn opacity(mut color: [u8; 4], percent: Option<u8>) -> [u8; 4] {
    if let Some(value) = percent {
        color[3] = ((value.min(100) as u16 * 255 + 50) / 100) as u8;
    }
    color
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Bounds {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Settings {
    fn ink(self, mut c: [u8; 4]) -> [u8; 4] {
        c[3] = ((c[3] as u16 * self.alpha.min(100) as u16 + 50) / 100) as u8;
        c
    }

    fn place(self, x: u32, y: u32, width: u32, height: u32) -> Bounds {
        let scale = self.scale.clamp(50, 200) as u32;
        let scaled = |v: u32| (v * scale + 50) / 100;
        let (width, height) = (scaled(width).min(480), scaled(height).min(480));
        let [x, y] = self.position.unwrap_or([x, y]);
        Bounds {
            x: x.min(FRAME_WIDTH - width),
            y: y.min(FRAME_HEIGHT - height),
            width,
            height,
        }
    }
}

struct Pill<'a> {
    bounds: Bounds,
    radius: u32,
    title: &'a str,
    size: f32,
    top: f32,
    color: [u8; 4],
}

impl FrameCompositor {
    // Four little-endian [x, y, width, height] rectangles in CPU, GPU, RAM,
    // clock order, followed by the same 480² RGB565 pixels as the device.
    // The optional R/B swap is a wire calibration, never a preview effect.
    pub fn classic_preview(&mut self, cfg: &DisplayConfig, t: &TelemetrySnapshot) -> Vec<u8> {
        let mut preview = cfg.clone();
        preview.swap_rb = false;
        self.render_next_rgb565(&preview, t, false);
        let mut bytes = Vec::with_capacity(32 + FRAME_BYTES);
        for rect in self.bounds {
            for value in [rect.x, rect.y, rect.width, rect.height] {
                bytes.extend_from_slice(&(value as u16).to_le_bytes());
            }
        }
        bytes.extend_from_slice(&self.out_bytes);
        bytes
    }
    fn pill(
        &mut self,
        font: &FontArc,
        style: Settings,
        bg: [u8; 4],
        pill: Pill,
        sub: Option<(&str, [u8; 4])>,
    ) -> Bounds {
        let Bounds {
            x,
            y,
            width,
            height,
        } = pill.bounds;
        let area = style.place(x, y, width, height);
        let factor = style.scale.clamp(50, 200) as f32 / 100.;
        let radius = (pill.radius as f32 * factor).round() as u32;
        blend_rounded_rect_565(
            &mut self.work_pixels,
            area.x,
            area.y,
            area.width,
            area.height,
            radius,
            opacity(bg, style.panel),
        );
        let mut line = |text: &str, size: f32, top: f32, color: [u8; 4]| {
            let scale = PxScale::from(size * factor);
            let w = measure_text_width(font, scale, text);
            draw_text_565(
                &mut self.work_pixels,
                font,
                scale,
                text,
                area.x as f32 + (area.width as f32 - w) * 0.5,
                area.y as f32 + top * factor,
                style.ink(color),
            );
        };
        line(pill.title, pill.size, pill.top, pill.color);
        if let Some((text, color)) = sub {
            line(text, 19., 39., color);
        }
        area
    }

    pub(super) fn draw_hud(
        &mut self,
        cfg: &DisplayConfig,
        t: &TelemetrySnapshot,
        light_mode: bool,
    ) -> [Bounds; 4] {
        let mut boxes = [Bounds::default(); 4];
        let Some(font) = self.font.clone() else {
            return boxes;
        };
        let builtin = cfg.media_kind == MediaKind::Builtin;
        let layout = if builtin {
            cfg.classic_builtin
        } else {
            cfg.classic_media
        };
        let (pill_bg, cpu_col, gpu_col, ram_col, sub_col, clock_col) = if light_mode {
            (
                [255u8, 255, 255, 218],
                [2u8, 132, 199, 255],  // Sky 600
                [5u8, 150, 105, 255],  // Emerald 600
                [99u8, 102, 241, 255], // Indigo 500
                [51u8, 65, 85, 255],   // Slate 700
                [15u8, 23, 42, 255],   // Slate 900
            )
        } else {
            (
                [10u8, 15, 26, 194],
                [56u8, 189, 248, 255],  // Sky 400
                [52u8, 211, 153, 255],  // Emerald 400
                [167u8, 139, 250, 255], // Violet 400
                [203u8, 213, 225, 255], // Slate 300
                [248u8, 250, 252, 255], // Slate 50
            )
        };

        if builtin && cfg.show_clock {
            boxes[3] = self.draw_builtin_clock(&font, cfg.builtin_theme, t, layout.clock);
        }
        let reading = |n: Option<u32>, suffix: &str| {
            n.map_or_else(|| format!("--{suffix}"), |v| format!("{v}{suffix}"))
        };
        for (i, (name, style, color, temp, usage, power, freq)) in [
            (
                "CPU",
                layout.cpu,
                cpu_col,
                cfg.show_cpu_temp.then(|| reading(t.cpu_temp, "°C")),
                cfg.show_cpu_usage.then(|| reading(t.cpu_usage, "%")),
                cfg.show_cpu_power.then(|| reading(t.cpu_power_w, "W")),
                cfg.show_cpu_freq.then(|| {
                    t.cpu_freq_ghz
                        .map_or_else(|| "-- GHz".into(), |v| format!("{v:.2} GHz"))
                }),
            ),
            (
                "GPU",
                layout.gpu,
                gpu_col,
                cfg.show_gpu_temp.then(|| reading(t.gpu_temp, "°C")),
                cfg.show_gpu_usage.then(|| reading(t.gpu_usage, "%")),
                cfg.show_gpu_power.then(|| reading(t.gpu_power_w, "W")),
                cfg.show_gpu_freq.then(|| reading(t.gpu_freq_mhz, " MHz")),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let mut first = [temp, usage]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · ");
            let mut second = [power, freq]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · ");
            if first.is_empty() {
                std::mem::swap(&mut first, &mut second);
            }
            if first.is_empty() {
                continue;
            }
            let title = format!("{name} {first}");
            let full = !second.is_empty();
            let w = measure_text_width(&font, PxScale::from(22.), &title).max(measure_text_width(
                &font,
                PxScale::from(19.),
                &second,
            ));
            let width = (w.ceil() as u32 + 26).clamp(if full { 118 } else { 112 }, 216);
            let x = if i == 0 { 20 } else { FRAME_WIDTH - 20 - width };
            boxes[i] = self.pill(
                &font,
                style,
                pill_bg,
                Pill {
                    bounds: Bounds {
                        x,
                        y: if full { 20 } else { 22 },
                        width,
                        height: if full { 72 } else { 44 },
                    },
                    radius: 14,
                    title: &title,
                    size: 22.,
                    top: if full { 9. } else { 10. },
                    color,
                },
                full.then_some((second.as_str(), sub_col)),
            );
        }

        let ram = format!("RAM {}", reading(t.ram_usage, "%"));
        let pair = !builtin && cfg.show_clock && cfg.show_ram_usage;
        let measure = |text: &str, size: f32| {
            measure_text_width(&font, PxScale::from(size), text).ceil() as u32
        };
        let clock_width = if pair {
            (measure(&t.clock, 38.) + 36).clamp(138, 196)
        } else {
            (measure(&t.clock, 42.) + 44).clamp(152, 240)
        };
        let ram_width = if builtin {
            (measure(&ram, 21.) + 28).clamp(114, 196)
        } else if pair {
            (measure(&ram, 24.) + 28).clamp(118, 176)
        } else {
            (measure(&ram, 24.) + 34).clamp(128, 200)
        };
        let start = FRAME_WIDTH.saturating_sub(clock_width + 12 + ram_width) / 2;
        if cfg.show_clock && !builtin {
            let (x, y, height, radius, size, top) = if pair {
                (start, 402, 54, 16, 38., 8.)
            } else {
                ((480 - clock_width) / 2, 396, 60, 18, 42., 9.)
            };
            boxes[3] = self.pill(
                &font,
                layout.clock,
                pill_bg,
                Pill {
                    bounds: Bounds {
                        x,
                        y,
                        width: clock_width,
                        height,
                    },
                    radius,
                    title: &t.clock,
                    size,
                    top,
                    color: clock_col,
                },
                None,
            );
        }
        if cfg.show_ram_usage {
            let (x, y, height, radius, size, top) = if builtin {
                ((480 - ram_width) / 2, 424, 38, 13, 21., 8.)
            } else if pair {
                (start + clock_width + 12, 402, 54, 16, 24., 15.)
            } else {
                ((480 - ram_width) / 2, 410, 46, 15, 24., 11.)
            };
            boxes[2] = self.pill(
                &font,
                layout.ram,
                pill_bg,
                Pill {
                    bounds: Bounds {
                        x,
                        y,
                        width: ram_width,
                        height,
                    },
                    radius,
                    title: &ram,
                    size,
                    top,
                    color: ram_col,
                },
                None,
            );
        }
        boxes
    }
    // At partial opacity the rim must not darken the whole face underneath.
    fn analog_plate(&mut self, cx: f32, cy: f32, s: f32, rim: [u8; 4], face: [u8; 4]) {
        if rim[3] == 255 {
            fill_circle_565(&mut self.work_pixels, cx, cy, 160. * s, rim);
        } else if rim[3] > 0 {
            draw_ring_arc_565(
                &mut self.work_pixels,
                cx,
                cy,
                158. * s,
                2. * s,
                0.,
                std::f32::consts::TAU,
                rim,
            );
        }
        fill_circle_565(&mut self.work_pixels, cx, cy, 156. * s, face);
    }

    fn dial_base(&mut self, theme: BuiltinTheme, cx: f32, cy: f32, s: f32, style: Settings) {
        let ink = |c| style.ink(c);
        let panel = |c| opacity(c, style.panel);
        match theme {
            BuiltinTheme::Glacier => {
                // Crisp bright ice-white studio backdrop + pure white analog dial face
                // Crisp pure-white raised dial face + bold ocean-blue rim + 12 bold hour ticks
                self.analog_plate(
                    cx,
                    cy,
                    s,
                    panel([203, 213, 225, 255]),
                    panel([255, 255, 255, 255]),
                );
                draw_watch_ticks_565(
                    &mut self.work_pixels,
                    cx,
                    cy,
                    148.0 * s,
                    s,
                    ink([15, 23, 42, 240]),
                    ink([100, 116, 139, 150]),
                    ink([2, 132, 199, 255]),
                );
            }
            BuiltinTheme::Daylight => {
                // Warm Swiss gallery white + subtle precision 60s track ring
                fill_circle_565(
                    &mut self.work_pixels,
                    cx,
                    cy,
                    162.0 * s,
                    panel([255, 255, 255, 230]),
                );
                draw_ring_arc_565(
                    &mut self.work_pixels,
                    cx,
                    cy,
                    156.0 * s,
                    5.2 * s,
                    0.0,
                    std::f32::consts::TAU,
                    ink([226, 232, 240, 255]),
                );
                for i in 0..12 {
                    let a = (i as f32 / 12.0) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
                    let tx = cx + a.cos() * 138.0 * s;
                    let ty = cy + a.sin() * 138.0 * s;
                    fill_circle_565(
                        &mut self.work_pixels,
                        tx,
                        ty,
                        (if i % 3 == 0 { 3.5 } else { 2.2 }) * s,
                        ink([148, 163, 184, 220]),
                    );
                }
            }
            BuiltinTheme::Sky => {
                // Luminous sky-blue-to-white airy gradient + crisp sky track ring
                fill_circle_565(
                    &mut self.work_pixels,
                    cx,
                    cy,
                    162.0 * s,
                    panel([255, 255, 255, 236]),
                );
                draw_ring_arc_565(
                    &mut self.work_pixels,
                    cx,
                    cy,
                    156.0 * s,
                    5.2 * s,
                    0.0,
                    std::f32::consts::TAU,
                    ink([186, 230, 253, 255]),
                );
                for i in 0..12 {
                    let a = (i as f32 / 12.0) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
                    let tx = cx + a.cos() * 138.0 * s;
                    let ty = cy + a.sin() * 138.0 * s;
                    fill_circle_565(
                        &mut self.work_pixels,
                        tx,
                        ty,
                        (if i % 3 == 0 { 3.6 } else { 2.2 }) * s,
                        ink([56, 189, 248, 220]),
                    );
                }
            }
            BuiltinTheme::Mint => {
                // Fresh pale mint-ceramic bright backdrop + pure white watch face + forest-teal ticks
                self.analog_plate(
                    cx,
                    cy,
                    s,
                    panel([167, 243, 208, 255]),
                    panel([255, 255, 255, 255]),
                );
                draw_watch_ticks_565(
                    &mut self.work_pixels,
                    cx,
                    cy,
                    148.0 * s,
                    s,
                    ink([6, 78, 59, 240]),
                    ink([110, 175, 150, 160]),
                    ink([16, 185, 129, 255]),
                );
            }
            BuiltinTheme::Aurora => {
                // Smooth silk aurora ribbons on deep midnight slate + luminous track ring
                fill_circle_565(
                    &mut self.work_pixels,
                    cx,
                    cy,
                    162.0 * s,
                    panel([10, 18, 34, 150]),
                );
                draw_ring_arc_565(
                    &mut self.work_pixels,
                    cx,
                    cy,
                    156.0 * s,
                    5.2 * s,
                    0.0,
                    std::f32::consts::TAU,
                    ink([51, 65, 85, 200]),
                );
            }
            BuiltinTheme::Precision => {
                // High-contrast obsidian luxury chronograph + bold luminous watch indices
                self.analog_plate(
                    cx,
                    cy,
                    s,
                    panel([51, 65, 85, 255]),
                    panel([15, 23, 42, 255]),
                );
                draw_watch_ticks_565(
                    &mut self.work_pixels,
                    cx,
                    cy,
                    148.0 * s,
                    s,
                    ink([241, 245, 249, 245]),
                    ink([100, 116, 139, 175]),
                    ink([56, 189, 248, 255]),
                );
            }
        }
    }
    /// Draw crisp high-visibility 480x480 clock face with live ticking second hand or 60-second sweeping arc.
    fn draw_builtin_clock(
        &mut self,
        font: &FontArc,
        theme: BuiltinTheme,
        t: &TelemetrySnapshot,
        style: Settings,
    ) -> Bounds {
        let mut style = style;
        style.scale = style.scale.clamp(50, 142);
        let size = (336 * style.scale as u32 + 50) / 100;
        let area = style.place((480 - size) / 2, 256u32.saturating_sub(size / 2), 336, 336);
        let s = area.width as f32 / 336.;
        let cx = area.x as f32 + area.width as f32 / 2.;
        let cy = area.y as f32 + area.height as f32 / 2.;
        let ink = |c| style.ink(c);
        let panel = |c| opacity(c, style.panel);
        self.dial_base(theme, cx, cy, s, style);
        let sec = (t.second % 60) as f32;
        let min = (t.minute % 60) as f32 + sec / 60.0;
        let hr = (t.hour % 12) as f32 + min / 60.0;

        let sec_ang = (sec / 60.0) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
        let min_ang = (min / 60.0) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
        let hr_ang = (hr / 12.0) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;

        match theme {
            BuiltinTheme::Glacier | BuiltinTheme::Mint | BuiltinTheme::Precision => {
                // High-contrast analog watch face with bold hour/minute hands, vivid ticking second hand, and digital HH:MM:SS
                let (hr_col, min_col, sec_col, pivot_in, date_col, dig_col, dig_bg) = match theme {
                    BuiltinTheme::Glacier => (
                        [15u8, 23, 42, 255],   // Slate 900
                        [30u8, 41, 59, 255],   // Slate 800
                        [249u8, 115, 22, 255], // Vivid Orange second hand
                        [255u8, 255, 255, 255],
                        [71u8, 85, 105, 255],
                        [2u8, 132, 199, 255],
                        [241u8, 245, 249, 235],
                    ),
                    BuiltinTheme::Mint => (
                        [6u8, 78, 59, 255],    // Emerald 900
                        [15u8, 118, 110, 255], // Teal 700
                        [16u8, 185, 129, 255], // Vivid Emerald second hand
                        [255u8, 255, 255, 255],
                        [15u8, 118, 110, 220],
                        [5u8, 150, 105, 255],
                        [236u8, 253, 245, 235],
                    ),
                    _ => (
                        [248u8, 250, 252, 255], // White hour hand
                        [203u8, 213, 225, 255], // Silver minute hand
                        [239u8, 68, 68, 255],   // Racing Red second hand
                        [15u8, 23, 42, 255],
                        [148u8, 163, 184, 255],
                        [56u8, 189, 248, 255],
                        [15u8, 23, 42, 210],
                    ),
                };

                // Date label cleanly in upper half of dial (above pivot)
                let date_scale = PxScale::from(20.0 * s);
                let dw = measure_text_width(font, date_scale, &t.date_str);
                draw_text_565(
                    &mut self.work_pixels,
                    font,
                    date_scale,
                    &t.date_str,
                    cx - dw * 0.5,
                    cy - 82.0 * s,
                    ink(date_col),
                );

                // Crisp digital HH:MM:SS pill in lower half of dial
                let dig_scale = PxScale::from(24.0 * s);
                let tw = measure_text_width(font, dig_scale, &t.clock_sec);
                let pw = (tw.ceil() as u32 + (24. * s).round() as u32)
                    .clamp((116. * s) as u32, (168. * s) as u32);
                let px0 = (cx as u32).saturating_sub(pw / 2);
                let py0 = (cy + 48.0 * s) as u32;
                blend_rounded_rect_565(
                    &mut self.work_pixels,
                    px0,
                    py0,
                    pw,
                    (34. * s) as u32,
                    (10. * s) as u32,
                    panel(dig_bg),
                );
                draw_text_565(
                    &mut self.work_pixels,
                    font,
                    dig_scale,
                    &t.clock_sec,
                    cx - tw * 0.5,
                    py0 as f32 + 5. * s,
                    ink(dig_col),
                );

                // Hour hand (thick, unmistakable at 480x480)
                draw_capsule_line_565(
                    &mut self.work_pixels,
                    cx - hr_ang.cos() * 16.0 * s,
                    cy - hr_ang.sin() * 16.0 * s,
                    cx + hr_ang.cos() * 76.0 * s,
                    cy + hr_ang.sin() * 76.0 * s,
                    5.2 * s,
                    ink(hr_col),
                );
                // Minute hand
                draw_capsule_line_565(
                    &mut self.work_pixels,
                    cx - min_ang.cos() * 20.0 * s,
                    cy - min_ang.sin() * 20.0 * s,
                    cx + min_ang.cos() * 114.0 * s,
                    cy + min_ang.sin() * 114.0 * s,
                    3.6 * s,
                    ink(min_col),
                );
                // Vivid ticking second hand + counterweight tail
                draw_capsule_line_565(
                    &mut self.work_pixels,
                    cx - sec_ang.cos() * 28.0 * s,
                    cy - sec_ang.sin() * 28.0 * s,
                    cx + sec_ang.cos() * 128.0 * s,
                    cy + sec_ang.sin() * 128.0 * s,
                    1.9 * s,
                    ink(sec_col),
                );
                // Center pivot cap
                fill_circle_565(&mut self.work_pixels, cx, cy, 8.5 * s, ink(sec_col));
                fill_circle_565(&mut self.work_pixels, cx, cy, 3.6 * s, ink(pivot_in));
            }
            BuiltinTheme::Daylight | BuiltinTheme::Sky | BuiltinTheme::Aurora => {
                // High-legibility large digital clock + live 60-second sweeping ring + bold :SS readout
                let (ring_col, dot_col, clock_col, sec_col, date_col) = match theme {
                    BuiltinTheme::Daylight => (
                        [239u8, 68, 68, 255], // Swiss Red arc
                        [220u8, 38, 38, 255],
                        [15u8, 23, 42, 255],  // Deep Black digits
                        [239u8, 68, 68, 255], // Red :SS
                        [100u8, 116, 139, 255],
                    ),
                    BuiltinTheme::Sky => (
                        [2u8, 132, 199, 255], // Sky 600 arc
                        [14u8, 165, 233, 255],
                        [12u8, 74, 110, 255], // Deep Ocean digits
                        [2u8, 132, 199, 255], // Sky :SS
                        [71u8, 85, 105, 255],
                    ),
                    _ => (
                        [34u8, 211, 238, 255], // Luminous Cyan arc
                        [224u8, 242, 254, 255],
                        [248u8, 250, 252, 255], // Crisp White digits
                        [34u8, 211, 238, 255],  // Cyan :SS
                        [148u8, 163, 184, 255],
                    ),
                };

                // Sweeping 60-second progress arc along r=156 (starts at 12 o'clock)
                let sweep = ((sec + 1.0) / 60.0) * std::f32::consts::TAU;
                draw_ring_arc_565(
                    &mut self.work_pixels,
                    cx,
                    cy,
                    156.0 * s,
                    5.2 * s,
                    -std::f32::consts::FRAC_PI_2,
                    sweep,
                    ink(ring_col),
                );
                // Prominent live ticking orb at the exact current second position
                let tip_x = cx + sec_ang.cos() * 156.0 * s;
                let tip_y = cy + sec_ang.sin() * 156.0 * s;
                fill_circle_565(&mut self.work_pixels, tip_x, tip_y, 9.0 * s, ink(dot_col));
                fill_circle_565(
                    &mut self.work_pixels,
                    tip_x,
                    tip_y,
                    3.8 * s,
                    ink([255, 255, 255, 255]),
                );

                // Giant legible HH:MM
                let clock_scale = PxScale::from(88.0 * s);
                let cw = measure_text_width(font, clock_scale, &t.clock);
                draw_text_565(
                    &mut self.work_pixels,
                    font,
                    clock_scale,
                    &t.clock,
                    cx - cw * 0.5,
                    cy - 64.0 * s,
                    ink(clock_col),
                );

                // Bold live :SS readout right below HH:MM
                let sec_str = format!(":{:02}", t.second % 60);
                let sec_scale = PxScale::from(36.0 * s);
                let sw = measure_text_width(font, sec_scale, &sec_str);
                draw_text_565(
                    &mut self.work_pixels,
                    font,
                    sec_scale,
                    &sec_str,
                    cx - sw * 0.5,
                    cy + 28.0 * s,
                    ink(sec_col),
                );

                // Crisp date underneath
                let date_scale = PxScale::from(21.0 * s);
                let dw = measure_text_width(font, date_scale, &t.date_str);
                draw_text_565(
                    &mut self.work_pixels,
                    font,
                    date_scale,
                    &t.date_str,
                    cx - dw * 0.5,
                    cy + 74.0 * s,
                    ink(date_col),
                );
            }
        }
        area
    }
}
