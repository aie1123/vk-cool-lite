//! Sensor-driven artwork in the 480 × 480 Ripple and Comic themes.
use super::layout::{FrontConfig, Metric};
use super::widgets::blend;
use crate::telemetry::TelemetrySnapshot;
use image::{GrayAlphaImage, RgbaImage};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Meters {
    mask: Option<(bool, GrayAlphaImage)>,
    bars: [Option<Transition>; 2],
}

const INTERVAL: Duration = Duration::from_millis(500);
struct Transition {
    start: Instant,
    from: f32,
    to: f32,
}

impl Transition {
    fn value(&self, now: Instant) -> f32 {
        let phase =
            now.saturating_duration_since(self.start).as_secs_f32() / INTERVAL.as_secs_f32();
        self.from + (self.to - self.from) * phase.min(1.)
    }
}

fn reading(cfg: &FrontConfig, t: &TelemetrySnapshot, metric: Metric) -> Option<f32> {
    let w = cfg.widgets.iter().find(|w| w.metric == metric)?;
    let value = match w.sources.get(&metric) {
        Some(id) => t.source(metric, id)?.scale_value()?,
        None if metric == Metric::CpuTemp => t.cpu_temp? as f32,
        None => t.cpu_usage? as f32,
    };
    value.is_finite().then(|| value.clamp(0., 100.))
}

impl Meters {
    pub(super) fn draw(
        &mut self,
        dst: &mut RgbaImage,
        cfg: &FrontConfig,
        t: &TelemetrySnapshot,
        now: Instant,
        motion: bool,
    ) {
        let comic = match cfg.theme.as_deref() {
            Some("A005-13") => false,
            Some("A005-27") => true,
            _ => return,
        };
        if !cfg.square || cfg.background_only {
            return;
        }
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
        let load = reading(cfg, t, Metric::CpuUsage);
        let (left, top, color, levels) = if comic {
            let temp = reading(cfg, t, Metric::CpuTemp);
            let mut levels = [0; 2];
            for (i, target) in [load, temp].into_iter().enumerate() {
                let Some(to) = target else {
                    self.bars[i] = None;
                    continue;
                };
                let bar = self.bars[i].get_or_insert(Transition {
                    start: now,
                    from: to,
                    to,
                });
                if !motion || bar.to != to {
                    bar.from = if motion { bar.value(now) } else { to };
                    bar.start = now;
                    bar.to = to;
                }
                levels[i] = bar.value(now).round() as u8;
            }
            (92, 196, [255; 3], levels)
        } else {
            let level = (load.unwrap_or_default() / 4.).ceil() as u8 * 4;
            (214, 188, [213, 53, 149], [level, 0])
        };
        if levels == [0, 0] {
            return;
        }
        // Grey encodes the first illuminated percentage, alpha the coverage.
        // The spiral combines 25 source images into one mask (4..100). Comic
        // uses 1..100 for load and 101..200 for the opposing temperature bar.
        if self.mask.as_ref().is_some_and(|(kind, _)| *kind != comic) {
            self.mask = None;
        }
        let (_, mask) = self.mask.get_or_insert_with(|| {
            let bytes: &[u8] = if comic {
                include_bytes!("../../resources/themes/A005-27.meter.png")
            } else {
                include_bytes!("../../resources/themes/A005-13.meter.png")
            };
            (
                comic,
                image::load_from_memory(bytes)
                    .expect("embedded meter mask")
                    .into_luma_alpha8(),
            )
        });
        let scale = f32::from(opacity) / 25500.;
        for (x, y, p) in mask.enumerate_pixels() {
            let lit = if p[0] > 100 {
                p[0] - 100 <= levels[1]
            } else {
                p[0] <= levels[0]
            };
            if p[1] > 0 && lit {
                blend(
                    dst,
                    left + x as i32,
                    top + y as i32,
                    color,
                    f32::from(p[1]) * scale,
                );
            }
        }
    }

    pub(super) fn active(&self, now: Instant) -> bool {
        self.bars
            .iter()
            .flatten()
            .any(|bar| bar.from != bar.to && now.saturating_duration_since(bar.start) < INTERVAL)
    }
}

#[cfg(test)]
mod tests {
    use super::super::themes::builtin_scene;
    use super::*;

    #[test]
    fn ripple_lights_progressively_with_cpu_load_and_clears_on_loss() {
        let cfg = builtin_scene(true, "A005-13".into(), false).unwrap();
        let bg = image::load_from_memory(include_bytes!("../../resources/themes/A005-13.png"))
            .unwrap()
            .to_rgba8();
        let now = Instant::now();
        let mut meter = Meters::default();
        let mut lit = |cpu_usage| {
            let mut frame = bg.clone();
            let t = TelemetrySnapshot {
                cpu_usage,
                ..Default::default()
            };
            meter.draw(&mut frame, &cfg, &t, now, true);
            assert!(!meter.active(now));
            image::imageops::crop_imm(&frame, 216, 187, 162, 164)
                .to_image()
                .pixels()
                .filter(|p| p[0] > 165)
                .count()
        };
        let empty = lit(Some(0));
        let mid = lit(Some(50));
        let full = lit(Some(100));
        assert!(
            empty + 500 < mid && mid + 500 < full,
            "{empty}, {mid}, {full}"
        );
        assert_eq!(lit(None), empty);
    }

    #[test]
    fn comic_load_and_temperature_are_independent_and_settle_after_half_a_second() {
        let cfg = builtin_scene(true, "A005-27".into(), true).unwrap();
        let bg = image::load_from_memory(include_bytes!("../../resources/themes/A005-27.png"))
            .unwrap()
            .to_rgba8();
        let now = Instant::now();
        let mut meter = Meters::default();
        let mut render = |ms, cpu_usage, cpu_temp, motion| {
            let mut frame = bg.clone();
            let t = TelemetrySnapshot {
                cpu_usage,
                cpu_temp,
                ..Default::default()
            };
            let at = now + std::time::Duration::from_millis(ms);
            meter.draw(&mut frame, &cfg, &t, at, motion);
            let lit = |x, y| {
                image::imageops::crop_imm(&frame, x, y, 85, 45)
                    .to_image()
                    .pixels()
                    .filter(|p| p[0] > 210)
                    .count()
            };
            (lit(120, 198), lit(275, 236), meter.active(at))
        };
        let empty = render(0, Some(0), Some(0), true);
        assert!(!empty.2);
        assert!(render(100, Some(100), Some(0), true).2);
        let mid = render(350, Some(100), Some(0), true);
        let full = render(600, Some(100), Some(0), true);
        assert!(empty.0 < mid.0 && mid.0 < full.0 && !full.2);
        assert_eq!(empty.1, full.1);
        let hot = render(610, Some(0), Some(100), false);
        assert!(hot.1 > full.1 && hot.0 == empty.0 && !hot.2);
        assert_eq!(render(620, None, None, true), empty);
    }
}
