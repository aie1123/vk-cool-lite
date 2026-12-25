use super::media::Fit;
use super::*;
use crate::compositor::DisplayConfig;

#[test]
fn shortcuts_flash_locally_and_restore_the_original_pixels() {
    use super::super::{
        themes,
        touch::{Feedback, FeedbackKind::*},
    };
    for id in ["VK03-29", "VK03-30"] {
        let mut cfg = themes::builtin_scene(false, id.into(), false).unwrap();
        cfg.touch = true;
        let mut canvas = Canvas::new(&cfg).unwrap();
        let t = sample_readings();
        let index = cfg
            .widgets
            .iter()
            .position(|w| w.metric == Metric::Shortcut)
            .unwrap();
        let mut frames = vec![];
        for kind in [Pressed, Sent, Failed, Unbound] {
            // A synthetic binding exercises the fallback glyph without asking
            // Windows for a local file, an icon or a launch.
            cfg.widgets[index].slots[0].target =
                (kind != Unbound).then(|| r"C:\Example\demo.exe".into());
            let w = &cfg.widgets[index];
            let first = canvas.render(&cfg, &t);
            canvas.flash = Some(Feedback { index, kind });
            let frame = canvas.render(&cfg, &t);
            assert!(frame != first);
            assert!(!frames.contains(&frame));
            for (i, (a, b)) in first.chunks_exact(4).zip(frame.chunks_exact(4)).enumerate() {
                if a != b {
                    assert!((w.x..w.x + w.width).contains(&(i as u32 % 960)));
                    assert!((w.y..w.y + w.height).contains(&(i as u32 / 960)));
                }
            }
            if let Some(root) = std::env::var_os("VKLITE_PREVIEWS") {
                std::fs::create_dir_all(&root).unwrap();
                image::save_buffer(
                    std::path::PathBuf::from(root).join(format!("{id}-{kind:?}.png")),
                    &frame,
                    960,
                    360,
                    image::ColorType::Rgba8,
                )
                .unwrap();
            }
            frames.push(frame);
            canvas.flash = None;
            assert!(canvas.render(&cfg, &t) == first);
        }
    }
}

#[test]
fn native_motion_follows_the_panel_clock_and_an_independent_toggle() {
    use super::super::themes;
    for (square, id, period) in [(false, "VK03-30", 6000), (true, "A005-21", 4000)] {
        let mut t = sample_readings();
        t.cpu_usage = Some(43);
        t.gpu_usage = Some(66);
        t.cpu_name = "Ryzen 9".into();
        let mut cfg = themes::builtin_scene(square, id.into(), true).unwrap();
        cfg.enabled = true;
        assert!(cfg.theme_motion);
        assert!(cfg.background.as_ref().unwrap().ends_with(".png"));
        let mut c = Canvas::new(&cfg).unwrap();
        let start = std::time::Instant::now();
        let first = c.output_frame(&cfg, &t, None, start);
        assert!(c.period(&cfg, start) < Duration::from_secs(1));
        let mid = c.output_frame(&cfg, &t, None, start + Duration::from_millis(520));
        assert!(mid != first, "{id}");
        assert!(first == c.output_frame(&cfg, &t, None, start + Duration::from_millis(period)));
        cfg.theme_motion = false;
        let mut paused = Canvas::new(&cfg).unwrap();
        assert_eq!(paused.period(&cfg, start), Duration::from_secs(1));
        assert!(
            paused.output_frame(&cfg, &t, None, start)
                == paused.output_frame(&cfg, &t, None, start + Duration::from_millis(600))
        );
        if !square {
            cfg.theme_motion = true;
            for value in [None, Some(0), Some(100)] {
                t.cpu_usage = value;
                t.gpu_usage = value;
                let mut idle = Canvas::new(&cfg).unwrap();
                assert!(
                    idle.output_frame(&cfg, &t, None, start)
                        == idle.output_frame(&cfg, &t, None, start + Duration::from_millis(300))
                );
                assert_eq!(idle.period(&cfg, start), Duration::from_secs(1));
            }
        }
    }
}

#[test]
fn flip_only_changed_digits_and_idle_after_six_tenths() {
    use super::super::themes;
    let mut cfg = themes::builtin_scene(true, "A005-26".into(), true).unwrap();
    cfg.enabled = true;
    let mut t = sample_readings();
    t.cpu_temp = Some(51);
    let mut c = Canvas::new(&cfg).unwrap();
    let start = std::time::Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let old = c.output_frame(&cfg, &t, None, start);
    assert_eq!(c.period(&cfg, start), Duration::from_secs(1));
    t.cpu_temp = Some(58);
    c.output_frame(&cfg, &t, None, at(1000));
    assert!(c.period(&cfg, at(1000)) < Duration::from_secs(1));
    let mid = c.output_frame(&cfg, &t, None, at(1230));
    let end = c.output_frame(&cfg, &t, None, at(1600));
    assert!(old != mid && end != mid && old != end);
    assert!(c.render(&cfg, &t) == end);
    assert_eq!(c.period(&cfg, at(1600)), Duration::from_secs(1));
    for (i, (a, b)) in old.chunks_exact(4).zip(mid.chunks_exact(4)).enumerate() {
        if a != b {
            assert!((255..309).contains(&(i % 480)) && (282..354).contains(&(i / 480)));
        }
    }
    t.cpu_temp = None;
    assert!(c.render(&cfg, &t) == c.output_frame(&cfg, &t, None, at(1800)));
}

#[test]
fn simultaneous_widget_motion_updates_only_the_expected_areas() {
    use super::super::themes;
    let mut front = themes::builtin_scene(false, "VK03-30".into(), true).unwrap();
    let mut cooler = themes::builtin_scene(true, "A005-26".into(), true).unwrap();
    front.enabled = true;
    cooler.enabled = true;
    let (mut a, mut b) = (Canvas::new(&front).unwrap(), Canvas::new(&cooler).unwrap());
    let start = std::time::Instant::now();
    let mut t = sample_readings();
    t.cpu_usage = Some(50);
    let first = a.output_frame(&front, &t, None, start);
    let mut prior = None;
    let dir = std::env::var_os("VKLITE_PREVIEWS")
        .map(|root| std::path::PathBuf::from(root).join("motion"));
    if let Some(root) = &dir {
        std::fs::create_dir_all(root).unwrap();
    }
    for frame in 0..30 {
        let now = start + Duration::from_millis(frame * 1000 / 15);
        t.cpu_temp = Some(if (6..21).contains(&frame) { 58 } else { 49 });
        let wide = a.output_frame(&front, &t, None, now);
        let square = b.output_frame(&cooler, &t, None, now);
        let crop =
            |data: &[u8], stride: usize, x: usize, y: usize, w: usize, h: usize| -> Vec<u8> {
                (y..y + h)
                    .flat_map(|j| {
                        let i = (j * stride + x) * 4;
                        data[i..i + w * 4].iter().copied()
                    })
                    .collect()
            };
        let ball = crop(&wide, 960, 180, 167, 93, 93);
        let digits = crop(&square, 480, 90, 278, 300, 80);
        assert!(prior.as_ref() != Some(&ball));
        assert!(crop(&first, 960, 665, 240, 260, 100) == crop(&wide, 960, 665, 240, 260, 100));
        if let Some(root) = &dir {
            image::save_buffer(
                root.join(format!("ball-{frame}.png")),
                &ball,
                93,
                93,
                image::ColorType::Rgba8,
            )
            .unwrap();
            image::save_buffer(
                root.join(format!("flip-{frame}.png")),
                &digits,
                300,
                80,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
        prior = Some(ball);
    }
}

#[test]
fn ms7e49_fans_keep_separate_bindings_zero_and_fallback() {
    use Metric::*;
    let mut t = TelemetrySnapshot {
        cpu_fan: Some(820),
        ..Default::default()
    };
    t.apply_board_fans([
        Some(1220),
        Some(2400),
        Some(0),
        Some(1060),
        None,
        None,
        None,
    ]);
    let catalog = t.catalog(&[CpuFan, GpuFan], "auto");
    assert_eq!(catalog["automatic"]["cpu_fan"], "1220 RPM");
    assert_eq!(catalog["choices"]["cpu_fan"].as_array().unwrap().len(), 7);
    assert!(catalog["choices"]["gpu_fan"].as_array().unwrap().is_empty());
    let mut front = FrontConfig {
        widgets: vec![Widget {
            metric: CpuFan,
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut square = FrontConfig {
        square: true,
        widgets: vec![Widget {
            metric: CpuGroup,
            parts: vec![CpuFan],
            ..Default::default()
        }],
        ..Default::default()
    };
    assert_eq!(front.widgets[0].content(&t).1, "1220 RPM");
    front.widgets[0]
        .sources
        .insert(CpuFan, "pawn:ms7e49:PUMP_SYS1".into());
    square.widgets[0]
        .sources
        .insert(CpuFan, "pawn:ms7e49:SYS_FAN2".into());
    let restore = |cfg: &FrontConfig| {
        let saved = serde_json::to_vec(cfg).unwrap();
        let restored: FrontConfig = serde_json::from_slice(&saved).unwrap();
        restored.validate().unwrap();
        restored.widgets[0].clone()
    };
    let mut pump = restore(&front);
    let group = restore(&square);
    assert_eq!(pump.content(&t), ("PUMP_SYS1".into(), "2400 RPM".into()));
    assert_eq!(
        group.group_values(&t),
        vec![("SYS_FAN2", "1060 RPM".into())]
    );
    assert_eq!(t.cpu_fan, Some(1220));
    let mut missing = TelemetrySnapshot {
        cpu_fan: Some(820),
        ..Default::default()
    };
    assert_eq!(pump.content(&missing).1, "—");
    missing.apply_board_fans([None, Some(2000), None, None, None, None, None]);
    assert_eq!(missing.cpu_fan, Some(820));
    assert_eq!(group.group_values(&missing)[0].1, "—");
    pump.sources.insert(CpuFan, "pawn:ms7e49:SYS_FAN1".into());
    assert_eq!(pump.content(&t).1, "0 RPM");
    let mut stopped = TelemetrySnapshot {
        cpu_fan: Some(820),
        ..Default::default()
    };
    stopped.apply_board_fans([Some(0); 7]);
    assert_eq!(stopped.cpu_fan, Some(0));
}

#[test]
#[ignore = "offline fan replay with VKLITE_CURRENT, VKLITE_FAN_SAMPLE and VKLITE_COMPARISON"]
fn ms7e49_replay_dreamland_on_both_displays() {
    use super::super::themes;
    let read = |key| std::fs::read(std::env::var_os(key).unwrap()).unwrap();
    let mut saved: FrontConfig = serde_json::from_slice(&read("VKLITE_CURRENT")).unwrap();
    themes::recover_theme(&mut saved);
    assert_eq!(saved.theme.as_deref(), Some("VK03-29"));
    let square = themes::builtin_scene(true, "A005-29".into(), false).unwrap();
    let rpm: std::collections::BTreeMap<String, u32> =
        serde_json::from_slice(&read("VKLITE_FAN_SAMPLE")).unwrap();
    let dir = std::path::PathBuf::from(std::env::var_os("VKLITE_COMPARISON").unwrap());
    std::fs::create_dir_all(&dir).unwrap();
    let mut before = sample_readings();
    before.cpu_fan = None;
    before.audio_muted = [Some(false), Some(false)];
    before.sources = vec![crate::telemetry::sensors::Source::new(
        "win:freq:min",
        "min",
        crate::telemetry::sensors::Unit::Mhz,
        Some(Metric::CpuFreq),
        Some(3009.),
    )]
    .into();
    let mut after = before.clone();
    after.apply_board_fans(crate::pawnio::board_fans::HEADERS.map(|(key, _)| Some(rpm[key])));
    for (mut cfg, name) in [(saved, "front"), (square, "square")] {
        cfg.enabled = false;
        let index = cfg
            .widgets
            .iter()
            .position(|w| w.metric == Metric::CpuFan)
            .unwrap();
        let fan = &cfg.widgets[index];
        assert_eq!(fan.content(&before).1, "—");
        assert_eq!(fan.content(&after).1, format!("{} RPM", rpm["CPU_FAN1"]));
        let canvas = Canvas::new(&cfg).unwrap();
        let old = canvas.render(&cfg, &before);
        let new = canvas.render(&cfg, &after);
        let (width, height) = cfg.dimensions();
        let mut changed = 0;
        for (idx, (p, q)) in old.chunks_exact(4).zip(new.chunks_exact(4)).enumerate() {
            if p == q {
                continue;
            }
            changed += 1;
            let (x, y) = (idx as u32 % width, idx as u32 / width);
            assert!(
                (fan.x..fan.x + fan.width).contains(&x) && (fan.y..fan.y + fan.height).contains(&y)
            );
        }
        assert!(changed > 18, "missing fan digits on {name}");
        eprintln!(
            "{name} {} changed pixels, {}",
            changed,
            fan.content(&after).1
        );
        for (suffix, pixels) in [("missing", old), ("cpu", new)] {
            image::save_buffer(
                dir.join(format!("{name}-{suffix}.png")),
                &pixels,
                width,
                height,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
        if !cfg.square && cfg.widgets.iter().any(|w| w.metric == Metric::SystemKeys) {
            cfg.enabled = true;
            let mut video = Canvas::new(&cfg).unwrap();
            let mut time = std::time::Instant::now();
            let mut total = Duration::ZERO;
            for i in 0..24 {
                if i > 0 {
                    assert!(video.advance(Duration::from_secs(3)).unwrap());
                }
                let begin = std::time::Instant::now();
                let pixels = video.output_frame(&cfg, &after, None, time);
                total += begin.elapsed();
                time += Duration::from_secs_f64(1. / cfg.fps as f64);
                image::save_buffer(
                    dir.join(format!("motion-{i:02}.png")),
                    &pixels,
                    width,
                    height,
                    image::ColorType::Rgba8,
                )
                .unwrap();
            }
            eprintln!(
                "24 frames with live icons and system keys, average compose {:?}",
                total / 24
            );
        }
        cfg.widgets[index]
            .sources
            .insert(Metric::CpuFan, "pawn:ms7e49:PUMP_SYS1".into());
        assert_eq!(
            cfg.widgets[index].content(&after).1,
            format!("{} RPM", rpm["PUMP_SYS1"])
        );
    }
}

#[test]
fn dreamland_square_uses_one_full_height_cpu_panel() {
    use super::super::themes;
    for animated in [false, true] {
        let mut cfg = themes::builtin_scene(true, "A005-29".into(), animated).unwrap();
        cfg.enabled = true;
        let data = sample_readings();
        let canvas = Canvas::new(&cfg).unwrap();
        assert_eq!(cfg.dimensions(), (480, 480));
        let frame = canvas.render(&cfg, &data);
        for y in [8, 471] {
            let row = &frame[y * 480 * 4..(y + 1) * 480 * 4];
            let lit = row.chunks_exact(4).filter(|p| p[2] > 25).count();
            assert!(lit > 400, "letterbox on row {y}: only {lit} lit pixels");
        }
        let mut gpu = data.clone();
        gpu.gpu_usage = Some(0);
        gpu.gpu_temp = Some(99);
        gpu.gpu_fan = Some(3400);
        assert!(frame == canvas.render(&cfg, &gpu), "GPU column on CPU dial");
        assert!(cfg.widgets.iter().all(|w| !w.interactive()));
        cfg.background = None;
        cfg.color = [9, 23, 38];
        cfg.widgets.clear();
        let layer = Canvas::new(&cfg).unwrap().render(&cfg, &data);
        let blue = |x: usize, y: usize| layer[(y * 480 + x) * 4 + 2];
        assert_eq!(blue(12, 14), 38);
        assert!(blue(240, 120) > 50, "missing triangle apex");
        assert!(blue(70, 410) > 120 && blue(410, 410) > 120, "missing base");
        assert_eq!(blue(240, 472), 38);
    }
}

#[test]
fn dreamland_rotors_follow_individual_readings_without_changing_the_background() {
    use super::super::themes;
    use std::time::Instant;
    for (square, id) in [(false, "VK03-29"), (true, "A005-29")] {
        for custom in [false, true] {
            let mut cfg = themes::builtin_scene(square, id.into(), false).unwrap();
            if custom {
                cfg.background = None;
                cfg.color = [18, 36, 60];
            }
            cfg.enabled = true;
            let mut canvas = Canvas::new(&cfg).unwrap();
            let (width, _) = cfg.dimensions();
            let mut now = Instant::now();
            let mut frame = |c: &mut Canvas, cfg: &FrontConfig, t: &TelemetrySnapshot| {
                now += Duration::from_secs(1);
                c.output_frame(cfg, t, None, now)
            };
            let mut data = TelemetrySnapshot {
                cpu_fan: Some(1200),
                gpu_fan: Some(0),
                ..Default::default()
            };
            let check = |a: &[u8], b: &[u8], cpu: bool| {
                let (cx, cy, r) = match (square, cpu) {
                    (false, true) => (120, 308, 17),
                    (false, false) => (438, 51, 17),
                    (true, true) => (174, 412, 22),
                    (true, false) => unreachable!("CPU-only square dial"),
                };
                let mut changes = 0;
                for (idx, (p, q)) in a.chunks_exact(4).zip(b.chunks_exact(4)).enumerate() {
                    if p == q {
                        continue;
                    }
                    let (x, y) = ((idx as u32 % width) as i32, (idx as u32 / width) as i32);
                    assert!(
                        (x - cx).abs() <= r && (y - cy).abs() <= r,
                        "outside fan at {x},{y}"
                    );
                    changes += 1;
                }
                assert!(
                    changes > 24,
                    "{id} custom={custom} cpu={cpu}: rotor is still"
                );
            };
            let a = frame(&mut canvas, &cfg, &data);
            let b = frame(&mut canvas, &cfg, &data);
            check(&a, &b, true);
            assert!(
                canvas.render(&cfg, &data) == b,
                "preview must not advance rotors"
            );
            data.cpu_fan = None;
            data.gpu_fan = Some(1900);
            let a = frame(&mut canvas, &cfg, &data);
            let b = frame(&mut canvas, &cfg, &data);
            if square {
                assert!(a == b, "GPU RPM must not animate the square CPU dial");
            } else {
                check(&a, &b, false);
            }
            data.gpu_fan = None;
            data.cpu_fan = Some(0);
            assert!(frame(&mut canvas, &cfg, &data) == frame(&mut canvas, &cfg, &data));
            data.apply_board_fans([Some(0), Some(2500), None, None, None, None, None]);
            cfg.widgets
                .iter_mut()
                .find(|w| w.metric == Metric::CpuFan)
                .unwrap()
                .sources
                .insert(Metric::CpuFan, "pawn:ms7e49:PUMP_SYS1".into());
            check(
                &frame(&mut canvas, &cfg, &data),
                &frame(&mut canvas, &cfg, &data),
                true,
            );
            cfg.widgets
                .iter_mut()
                .find(|w| w.metric == Metric::CpuFan)
                .unwrap()
                .sources
                .insert(Metric::CpuFan, "pawn:ms7e49:SYS_FAN5".into());
            data.cpu_fan = Some(1600);
            assert!(frame(&mut canvas, &cfg, &data) == frame(&mut canvas, &cfg, &data));
            cfg.widgets
                .iter_mut()
                .find(|w| w.metric == Metric::CpuFan)
                .unwrap()
                .sources
                .clear();
            cfg.background_only = true;
            assert!(frame(&mut canvas, &cfg, &data) == frame(&mut canvas, &cfg, &data));
            if custom {
                cfg.background_only = false;
                cfg.frame_opacity = 0;
                assert!(frame(&mut canvas, &cfg, &data) == frame(&mut canvas, &cfg, &data));
            }
        }
    }
}

#[test]
fn dreamland_min_clock_apps_and_system_keys_preserve_their_bindings() {
    use super::super::{themes, touch::TapProgress};
    use crate::telemetry::sensors::{Source, Unit};
    use Metric::*;
    let mut data = sample_readings();
    data.audio_muted = [Some(false), Some(false)];
    data.sources = vec![
        Source::new("win:freq:min", "min", Unit::Mhz, Some(CpuFreq), Some(2754.)),
        Source::new("win:freq:max", "max", Unit::Mhz, Some(CpuFreq), Some(5698.)),
    ]
    .into();
    for (square, id) in [(false, "VK03-29"), (true, "A005-29")] {
        let mut cfg = themes::builtin_scene(square, id.into(), false).unwrap();
        assert_eq!(cfg.widgets[2].content(&data).1, "5580 MHz");
        let clock = &mut cfg.widgets[3];
        assert_eq!(clock.content(&data).1, "2754 MHz");
        clock.sources.insert(CpuFreq, "win:freq:max".into());
        assert_eq!(clock.content(&data).1, "5698 MHz");
        if square {
            assert!(cfg.widgets.iter().all(|w| !w.interactive()));
            continue;
        }
        let mut slots = cfg
            .widgets
            .iter_mut()
            .filter(|w| w.metric == Shortcut)
            .collect::<Vec<_>>();
        assert_eq!(slots.len(), 5);
        for (i, w) in slots.iter_mut().enumerate() {
            assert!(w.slots[0].target.is_none());
            w.slots[0].target = Some(format!("app:Example!Slot{i}"));
        }
        let restored: FrontConfig =
            serde_json::from_slice(&serde_json::to_vec(&cfg).unwrap()).unwrap();
        restored.validate().unwrap();
        assert_eq!(restored.widgets, cfg.widgets);
        let keys = cfg
            .widgets
            .iter()
            .position(|w| w.metric == SystemKeys)
            .unwrap();
        let mut canvas = Canvas::new(&cfg).unwrap();
        let normal = canvas.render(&cfg, &data);
        data.audio_muted[0] = Some(true);
        let muted = canvas.render(&cfg, &data);
        data.audio_muted[1] = Some(true);
        let silent = canvas.render(&cfg, &data);
        canvas.progress = Some(TapProgress {
            index: keys,
            key: 4,
            count: 1,
        });
        let first = canvas.render(&cfg, &data);
        canvas.progress = Some(TapProgress {
            index: keys,
            key: 4,
            count: 2,
        });
        let second = canvas.render(&cfg, &data);
        if let Some(dir) = std::env::var_os("VKLITE_COMPARISON") {
            let dir = std::path::PathBuf::from(dir);
            std::fs::create_dir_all(&dir).unwrap();
            for (name, pixels) in [("stock", &normal), ("muted", &silent), ("confirm", &second)] {
                image::save_buffer(
                    dir.join(format!("keys-{name}.png")),
                    pixels,
                    960,
                    360,
                    image::ColorType::Rgba8,
                )
                .unwrap();
            }
        }
        let w = &cfg.widgets[keys];
        for (a, b, k) in [
            (&normal, &muted, 0),
            (&muted, &silent, 1),
            (&silent, &first, 4),
            (&first, &second, 4),
        ] {
            let mut count = 0;
            for (i, (p, q)) in a.chunks_exact(4).zip(b.chunks_exact(4)).enumerate() {
                if p == q {
                    continue;
                }
                let (x, y) = (i as u32 % 960, i as u32 / 960);
                assert!((w.y..w.y + w.height).contains(&y));
                assert_eq!((x - w.x) * 5 / w.width, k);
                count += 1;
            }
            assert!(count > 20);
        }
        cfg.widgets[keys].width = 190;
        assert!(cfg.validate().is_err());
    }
}

#[test]
fn dreamland_numbers_keep_their_own_center_and_the_percent_tracks_the_ink() {
    use super::super::themes;
    for (square, id, axes) in [
        (false, "VK03-29", &[(6, 163i32), (11, 479)][..]),
        (true, "A005-29", &[(6, 240)][..]),
    ] {
        let mut cfg = themes::builtin_scene(square, id.into(), false).unwrap();
        let mut backgrounds = vec![("stock", cfg.background.clone()), ("custom", None)];
        if !square {
            if let Some(path) = std::env::var_os("VKLITE_CURRENT") {
                let saved: FrontConfig =
                    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
                backgrounds.push(("video", saved.background));
            }
        }
        for (custom, background) in backgrounds {
            cfg.background = background;
            cfg.color = [25, 33, 47];
            let c = Canvas::new(&cfg).unwrap();
            let (width, height) = cfg.dimensions();
            let mut base = cfg.clone();
            for &(index, _) in axes {
                base.widgets[index].alpha = 0;
            }
            let mut sample = sample_readings();
            sample.audio_muted = [Some(false), Some(false)];
            sample.sources = vec![crate::telemetry::sensors::Source::new(
                "win:freq:min",
                "min",
                crate::telemetry::sensors::Unit::Mhz,
                Some(Metric::CpuFreq),
                Some(3009.),
            )]
            .into();
            for n in [
                Some(0),
                Some(1),
                Some(8),
                Some(11),
                Some(56),
                Some(100),
                None,
            ] {
                sample.cpu_usage = n;
                sample.gpu_usage = n;
                let plain = c.render(&base, &sample);
                let frame = c.render(&cfg, &sample);
                if let Some(dir) = std::env::var_os("VKLITE_COMPARISON") {
                    let dir = std::path::PathBuf::from(dir);
                    std::fs::create_dir_all(&dir).unwrap();
                    image::save_buffer(
                        dir.join(format!("{id}-{custom}-{}.png", n.unwrap_or(999))),
                        &frame,
                        width,
                        height,
                        image::ColorType::Rgba8,
                    )
                    .unwrap();
                }
                for &(index, axis) in axes {
                    let w = &cfg.widgets[index];
                    let changed = |x: u32, y: u32| {
                        let k = ((y * width + x) * 4) as usize;
                        (k..k + 3).any(|p| plain[p].abs_diff(frame[p]) > 18)
                    };
                    // The smaller suffix starts below the midline. Measure
                    // the number independently using its upper half.
                    let columns: Vec<_> = (w.x..w.x + w.width)
                        .filter(|&x| (w.y..w.y + w.height / 2 + 1).any(|y| changed(x, y)))
                        .collect();
                    let left = *columns.first().expect("no digits");
                    let right = *columns.last().unwrap();
                    let center = (left + right + 1) as i32;
                    assert!(
                        (center - 2 * axis).abs() <= 3,
                        "{id} {index} {n:?} center {} expected {axis}",
                        center as f32 * 0.5
                    );
                    let suffix = (right + 2..w.x + w.width)
                        .filter(|&x| {
                            (w.y + w.height / 2 + 1..w.y + w.height).any(|y| changed(x, y))
                        })
                        .count();
                    assert_eq!(
                        suffix >= 5,
                        n.is_some(),
                        "{id} {index} {n:?} suffix {suffix}"
                    );
                }
            }
        }
    }
}

#[test]
fn dreamland_panels_survive_background_replacement() {
    use super::super::themes;
    let mut scene = themes::builtin_scene(false, "VK03-29".into(), true).unwrap();
    scene.background = None;
    scene.color = [9, 23, 38];
    let data = sample_readings();
    let frame = Canvas::new(&scene).unwrap().render(&scene, &data);
    let pixel = |x: usize, y: usize| &frame[(y * 960 + x) * 4..(y * 960 + x) * 4 + 3];
    assert_eq!(pixel(2, 2), &[9, 23, 38]);
    assert!(
        pixel(64, 248)[2] > 68,
        "missing CPU panel on replacement background: {:?}",
        pixel(64, 248)
    );
    assert!(pixel(468, 83)[2] > 68, "missing GPU panel");
    // Sample the gutters between controls, at matching heights along
    // the CPU triangle and the shortcut panel's vertical gradient.
    for (y, triangle_y) in [(232, 64), (272, 167), (319, 289)] {
        let panel = pixel(653, y);
        let glass = pixel(160, triangle_y);
        assert!(
            panel[2] > 40 && panel.iter().zip(glass).all(|(a, b)| a.abs_diff(*b) <= 12),
            "mismatched panel at y={y}: {panel:?} vs {glass:?}"
        );
    }
    assert!(
        (30..53).any(|y| (660..696).any(|x| pixel(x, y)[0] > 175)),
        "missing DRAM label"
    );
    // The percent sign now travels with the live reading. It must vanish
    // when the reading is hidden instead of remaining on the glass.
    scene.widgets[6].alpha = 0;
    let hidden = Canvas::new(&scene).unwrap().render(&scene, &data);
    assert!((198..222).all(|y| (201..224).all(|x| hidden[(y * 960 + x) * 4] < 175)));
}

#[test]
fn transparent_frames_are_independent_of_media_opacity_and_background_only() {
    let mut cfg = FrontConfig {
        color: [0, 0, 0],
        opacity: 0,
        widgets: vec![],
        ..Default::default()
    };
    let mut c = Canvas::new(&cfg).unwrap();
    let mut layer = RgbaImage::new(960, 360);
    layer.put_pixel(0, 0, Rgba([255, 0, 0, 128]));
    c.frame_layer = Some(layer);
    let data = sample_readings();
    assert_eq!(&c.render(&cfg, &data)[..8], &[128, 0, 0, 255, 0, 0, 0, 255]);
    cfg.frame_opacity = 50;
    assert_eq!(c.render(&cfg, &data)[0], 64);
    cfg.background_only = true;
    assert_eq!(c.render(&cfg, &data)[0], 0);
    cfg.background_only = false;
    cfg.frame_opacity = 0;
    assert_eq!(c.render(&cfg, &data)[0], 0);
    cfg.frame_opacity = 101;
    assert!(cfg.validate().is_err());
}

#[test]
fn builtin_replaced_media_keeps_frames_across_layout_edits_and_portable_scenes() {
    use super::super::{projects, themes};
    let dir = std::env::temp_dir().join(format!("vk-panels-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("custom.png");
    RgbaImage::from_pixel(64, 64, Rgba([9, 23, 38, 255]))
        .save(&path)
        .unwrap();
    let data = sample_readings();
    for (square, count) in [(true, 32), (false, 3)] {
        let cards = themes::builtin_themes(square);
        assert_eq!(cards.len(), count);
        for card in cards {
            let mut scene = themes::builtin_scene(square, card.id.clone(), false).unwrap();
            assert_eq!(scene.theme.as_ref(), Some(&card.id));
            assert!(Canvas::new(&scene).unwrap().frame_layer.is_none());
            scene.theme = None;
            scene.background = Some(path.to_string_lossy().into_owned());
            themes::recover_theme(&mut scene);
            assert_eq!(
                scene.theme.as_ref(),
                Some(&card.id),
                "pre-layer config {}",
                card.id
            );
            let mut custom = scene.clone();
            custom.widgets[0].alpha = 47;
            custom.theme = None;
            themes::recover_theme(&mut custom);
            assert!(custom.theme.is_none(), "unrelated layouts must stay plain");
            scene.widgets[0].alpha = 47;
            scene.frame_opacity = 78;
            let canvas = Canvas::new(&scene).unwrap();
            let frame = canvas.render(&scene, &data);
            let file = dir.join(format!("{}.vklite", card.id));
            projects::export(&file, &scene).unwrap();
            let restored = projects::import_for(&file, &dir, square).unwrap();
            assert_eq!(restored.theme, scene.theme);
            assert_eq!(restored.frame_opacity, 78);
            assert!(
                Canvas::new(&restored).unwrap().render(&restored, &data) == frame,
                "round trip {}",
                card.id
            );
            scene.widgets.clear();
            let layered = canvas.render(&scene, &data);
            scene.background_only = true;
            let plain = canvas.render(&scene, &data);
            assert!(plain.chunks_exact(4).all(|p| p == [9, 23, 38, 255]));
            let changed = layered
                .chunks_exact(4)
                .filter(|p| *p != [9, 23, 38, 255])
                .count();
            assert!(
                changed > 300 && changed < plain.len() / 4,
                "frame transparency {}",
                card.id
            );
            scene.background_only = false;
            scene.view.zoom = 150;
            scene.view.pan_y = 51;
            assert!(
                Canvas::new(&scene).unwrap().render(&scene, &data) == layered,
                "screen-space panels {}",
                card.id
            );
            scene.frame_opacity = 0;
            assert!(canvas.render(&scene, &data) == plain);
            scene.square = !square;
            assert!(themes::frame_layer(&scene).unwrap().is_none());
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "read-only saved Dreamland MP4, no USB, uses VKLITE_CURRENT and VKLITE_COMPARISON"]
fn dreamland_saved_video_recovers_frames_on_startup() {
    use super::super::Front;
    let input = std::env::var_os("VKLITE_CURRENT").unwrap();
    let dir = std::path::PathBuf::from(std::env::var_os("VKLITE_COMPARISON").unwrap());
    std::fs::create_dir_all(&dir).unwrap();
    let original: FrontConfig = serde_json::from_slice(&std::fs::read(&input).unwrap()).unwrap();
    let front = Front::from_config(original.clone(), false, false);
    let mut cfg = front.scene.lock().status.cfg.clone();
    assert_eq!(cfg.theme.as_deref(), Some("VK03-29"));
    assert_eq!(cfg.widgets, original.widgets);
    assert_eq!(cfg.background, original.background);
    assert_eq!(cfg.frame_opacity, 100);
    cfg.enabled = true;
    let mut c = Canvas::new(&cfg).unwrap();
    assert!(c.animated());
    let t = sample_readings();
    let mut no_frames = cfg.clone();
    no_frames.frame_opacity = 0;
    let mut frames = 0;
    let first = c.background.clone();
    let mut moved = false;
    let mut cost = Duration::ZERO;
    let mut baseline = Duration::ZERO;
    for i in 0..48 {
        let now = std::time::Instant::now();
        let before = c.render(&no_frames, &t);
        baseline += now.elapsed();
        let now = std::time::Instant::now();
        let after = c.render(&cfg, &t);
        cost += now.elapsed();
        for (x, y) in [(64, 248), (468, 83), (653, 272)] {
            let k = (y * 960 + x) * 4;
            assert_ne!(&before[k..k + 3], &after[k..k + 3], "frame {i} at {x},{y}");
        }
        if i == 0 {
            for (name, rgba) in [("before.png", before), ("after.png", after)] {
                image::save_buffer(dir.join(name), &rgba, 960, 360, image::ColorType::Rgba8)
                    .unwrap();
            }
        }
        frames += 1;
        assert!(c.advance(Duration::from_secs(3)).unwrap());
        moved |= c.background != first;
    }
    assert!(moved);
    eprintln!("same-frame CPU, GPU and controls: {frames} frames at {} fps; average compose without layer {:?}, with layer {:?}",cfg.fps,baseline/frames,cost/frames);
}

#[test]
fn theme_labels_use_the_selected_calendar_and_memory_formats() {
    let mut w = Widget {
        metric: Metric::Calendar,
        unit: "slash_day".into(),
        ..Default::default()
    };
    let mut t = sample_readings();
    t.captured_date = chrono::NaiveDate::from_ymd_opt(2024, 9, 5);
    assert_eq!(w.content(&t).1, "2024/09/05 THU");
    w.unit = "chinese".into();
    assert_eq!(w.content(&t).1, "2024年09月05日");
    w.metric = Metric::VramUsed;
    w.unit = "capacity".into();
    assert_eq!(w.content(&t).1, "6.2/12GiB");
    t.vram_total = None;
    assert_eq!(w.content(&t).1, "—");
    w.metric = Metric::RamUsed;
    assert_eq!(w.content(&t).1, "21.3/32GiB");
}

#[test]
fn theme_vram_percentage_tracks_capacity_and_handles_missing_totals() {
    let w = Widget {
        metric: Metric::VramUsed,
        unit: "percent".into(),
        ..Default::default()
    };
    let mut t = sample_readings();
    assert_eq!(w.content(&t).1, "52%");
    t.vram_total = Some(0);
    assert_eq!(w.content(&t).1, "—");
    t.vram_total = None;
    assert_eq!(w.content(&t).1, "—");
}

#[test]
fn builtin_type_on_a_painted_scale_tracks_the_number_and_preserves_its_bounds() {
    let mut scene = FrontConfig::square();
    scene.widgets = vec![Widget {
        metric: Metric::CpuTemp,
        unit: "digits".into(),
        font: "dial09".into(),
        x: 40,
        y: 30,
        width: 82,
        height: 48,
        size: 48,
        show_label: false,
        ..Default::default()
    }];
    let canvas = Canvas::new(&scene).unwrap();
    let frame = canvas.render(&scene, &sample_readings());
    let mut hot = sample_readings();
    hot.cpu_temp = Some(100);
    assert!(frame != canvas.render(&scene, &hot));
    let mut ink = 0;
    for (i, px) in frame.chunks_exact(4).enumerate() {
        if px[0] > 100 {
            assert!((40..122).contains(&(i % 480)) && (30..78).contains(&(i / 480)));
            ink += 1;
        }
    }
    assert!(ink > 300);
    hot.cpu_temp = Some(7);
    let single = canvas.render(&scene, &hot);
    let xs: Vec<_> = single
        .chunks_exact(4)
        .enumerate()
        .filter_map(|(i, p)| (p[0] > 100).then_some(i % 480))
        .collect();
    assert!(
        xs.iter().max().unwrap() - xs.iter().min().unwrap() < 54,
        "a single digit should keep its aspect ratio"
    );
    scene.widgets[0] = Widget {
        metric: Metric::Calendar,
        unit: "slash_day".into(),
        font: "dial02".into(),
        width: 360,
        height: 46,
        size: 37,
        show_label: false,
        ..Default::default()
    };
    let handwritten = canvas.render(&scene, &hot);
    scene.widgets[0].font = "system".into();
    assert!(
        handwritten != canvas.render(&scene, &hot),
        "the themed date retains its handwritten lettering"
    );
}

#[test]
fn painted_units_show_only_live_digits_and_dashes_instead_of_sample_values() {
    let mut cfg = FrontConfig::square();
    cfg.widgets[0].unit = "digits".into();
    let t = sample_readings();
    for (metric, expected) in [
        (Metric::CpuTemp, "49"),
        (Metric::CpuUsage, "25"),
        (Metric::CpuFreq, "5580"),
        (Metric::GpuFreq, "2805"),
        (Metric::CpuFan, "1570"),
    ] {
        cfg.widgets[0].metric = metric;
        assert_eq!(cfg.widgets[0].content(&t).1, expected);
        assert_eq!(cfg.widgets[0].content(&Default::default()).1, "—");
    }
    cfg.validate().unwrap();
}

#[test]
#[ignore = "35 second local measurement of two displays, no USB or desktop"]
fn measure_builtin_rendering() {
    use super::super::{protocol, square_frame, themes};
    let setting = std::env::var("VKLITE_MEASURE").unwrap_or_default();
    let (left, right) = match setting.as_str() {
        "still" => ("A005-01", "VK03-30"),
        "widgets" => ("A005-26", "VK03-30"),
        "slow" => ("A005-17", "VK03-29"),
        _ => ("A005-23", "VK03-31"),
    };
    println!("bench {} pid={}", setting, std::process::id());
    let animated = setting != "still";
    let worker = move |name: &'static str| {
        std::thread::spawn(move || {
            let square = name.starts_with("A005");
            let mut cfg = themes::builtin_scene(square, name.into(), animated).unwrap();
            cfg.enabled = true;
            let mut c = Canvas::new(&cfg).unwrap();
            let mut t = sample_readings();
            let mut times = Vec::new();
            let start = std::time::Instant::now();
            let mut next = start;
            let mut late = 0;
            while next < start + Duration::from_secs(35) {
                let now = std::time::Instant::now();
                if !times.is_empty() && c.animated() {
                    assert!(c.advance(Duration::from_secs(1)).unwrap());
                }
                let seconds = now.duration_since(start).as_secs();
                t.cpu_usage = Some((seconds % 99) as u32);
                t.cpu_temp = Some((45 + seconds % 35) as u32);
                let scene = cfg.clone();
                let data = t.clone();
                let rgba = c.output_frame(&scene, &data, None, now);
                let bytes = if square {
                    square_frame(&rgba, true)
                } else {
                    protocol::encode_uyvy(&rgba)
                }
                .unwrap();
                std::hint::black_box(bytes);
                times.push(now.elapsed().as_micros());
                next += c.period(&scene, now);
                if next < std::time::Instant::now() {
                    late += 1;
                } else {
                    std::thread::sleep(next.saturating_duration_since(std::time::Instant::now()));
                }
            }
            times.sort_unstable();
            println!(
                "{name} frames={} missed={} p95_us={} elapsed={:.3}",
                times.len(),
                late,
                times[times.len() * 95 / 100],
                start.elapsed().as_secs_f64()
            );
        })
    };
    let jobs = [worker(left), worker(right)];
    for job in jobs {
        job.join().unwrap();
    }
}

fn sample_readings() -> TelemetrySnapshot {
    TelemetrySnapshot {
        ram_temp: Some(39),
        cpu_name: "AMD Ryzen 7".into(),
        gpu_name: "NVIDIA GeForce RTX".into(),
        cpu_temp: Some(49),
        gpu_temp: Some(57),
        cpu_usage: Some(25),
        gpu_usage: Some(96),
        ram_usage: Some(66),
        cpu_power_w: Some(102),
        gpu_power_w: Some(183),
        cpu_freq_ghz: Some(5.58),
        gpu_freq_mhz: Some(2805),
        cpu_fan: Some(1570),
        gpu_fan: Some(1860),
        ram_used: Some(21856),
        ram_total: Some(32768),
        vram_used: Some(6391),
        vram_total: Some(12288),
        clock: "22:17".into(),
        clock_sec: "22:17:12".into(),
        date_str: "12/22 TUE".into(),
        captured_date: chrono::NaiveDate::from_ymd_opt(2026, 12, 22),
        second: 12,
        download: Some(15_200_000),
        upload: Some(890_000),
        ..Default::default()
    }
}

// Approximate the readings in the vendor's static catalog, using the same
// production renderer and units. The regular previews keep a common sample.
fn catalog_readings(id: &str) -> TelemetrySnapshot {
    let mut t = sample_readings();
    let n = id[5..].parse::<u8>().unwrap();
    let (temp, usage, clock) = match n {
        5 => (70, 100, 5250),
        6 => (42, 33, 4200),
        7 => (35, 50, 5250),
        8 => (30, 20, 5250),
        17..=20 => (64, 78, 1346),
        21 => (59, 72, 4200),
        24 | 26 => (999, 99, 9999),
        25 => (64, 50, 2400),
        27 => (99, 99, 9999),
        28 => (64, 100, 9999),
        29 => (68, 100, 4652),
        30 => (50, 67, 9999),
        31 => (149, 64, 4556),
        32 => (59, 47, 9999),
        _ => (100, 100, 55624),
    };
    t.cpu_usage = Some(usage);
    t.cpu_temp = Some(temp);
    t.cpu_freq_ghz = Some(clock as f32 / 1000.);
    t.gpu_temp = Some(match n {
        5 => 70,
        7 => 25,
        8 => 30,
        29 => 68,
        30 => 50,
        31 => 149,
        _ => 100,
    });
    t.gpu_usage = Some(match n {
        8 => 20,
        30 => 67,
        31 => 89,
        32 => 42,
        _ => 100,
    });
    t.gpu_freq_mhz = Some(match n {
        29 => 4652,
        30 => 9999,
        31 => 4556,
        _ => 2333,
    });
    t.cpu_power_w = Some(match n {
        29 => 75,
        30 => 28,
        31 => 238,
        _ => 114,
    });
    t.gpu_power_w = t.cpu_power_w;
    t.cpu_fan = Some(if matches!(n, 29 | 31) {
        5400
    } else if n == 24 {
        999
    } else {
        9999
    });
    t.gpu_fan = t.cpu_fan;
    t.ram_usage = Some(match n {
        29 => 75,
        30 => 40,
        31 => 59,
        _ => 50,
    });
    let (vram, cap, ram) = match n {
        29 => (7741, 8192, 12288),
        30 => (9114, 16384, 6554),
        31 => (9667, 16384, 9667),
        _ => (14514, 18192, 14514),
    };
    t.vram_used = Some(vram);
    t.vram_total = Some(cap);
    t.ram_used = Some(ram);
    t.ram_total = Some(cap);
    let (date, time) = match n {
        2 => ((2023, 6, 1), "16:44:00"),
        3 => ((2023, 6, 1), "14:20:00"),
        4 => ((2023, 6, 1), "17:53:00"),
        22 => ((2023, 9, 22), "24:59:00"),
        23 => ((2023, 9, 26), "23:59:59"),
        29 => ((2024, 3, 18), "18:24:55"),
        30 => ((2023, 5, 20), "20:59:18"),
        _ => ((2024, 9, 5), "18:30:49"),
    };
    t.captured_date = chrono::NaiveDate::from_ymd_opt(date.0, date.1, date.2);
    t.clock_sec = time.into();
    t.clock = time[..5].into();
    let (up, down) = match n {
        29 => (28_930_000, 32_750_000),
        30 => (1_000_400, 1_020_400),
        _ => (1_000_400, 10_940_000),
    };
    t.upload = Some(up);
    t.download = Some(down);
    t.cpu_name = match n {
        5 => "14900K",
        6 => "I5-13450",
        21 => "CORE I5 13600K",
        25 => "Core i5 13600k",
        _ => "Intel Core i5-13600K",
    }
    .into();
    t.gpu_name = if n == 5 {
        "GTX3060"
    } else {
        "AMD Radeon RX 6600 XT"
    }
    .into();
    t
}

#[test]
fn builtin_themes_are_panel_specific_editable_and_play_without_the_vendor_client() {
    use super::super::{projects, themes};
    let dir = std::env::temp_dir().join(format!("vk-dials-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (square, count) in [(false, 3), (true, 32)] {
        let cards = themes::builtin_themes(square);
        assert_eq!(cards.len(), count);
        for card in cards {
            assert!(themes::builtin_scene(!square, card.id.clone(), true).is_err());
            let mut scene = themes::builtin_scene(square, card.id.clone(), false).unwrap();
            assert_eq!(scene.square, square);
            assert!(!scene.touch && !scene.enabled && !scene.widgets.is_empty());
            let slots: Vec<_> = scene.widgets.iter().flat_map(|w| &w.slots).collect();
            assert_eq!(
                slots.len(),
                if matches!(card.id.as_str(), "VK03-29" | "VK03-30") {
                    5
                } else {
                    0
                }
            );
            assert!(slots.iter().all(|slot| slot.target.is_none()));
            scene.enabled = true;
            let paused = Canvas::new(&scene).unwrap();
            assert!(!paused.animated());
            let t = TelemetrySnapshot::default();
            let before = paused.render(&scene, &t);
            if let Some(root) = std::env::var_os("VKLITE_PREVIEWS") {
                let (w, h) = scene.dimensions();
                let comparison = std::path::PathBuf::from(&root).join("catalog");
                std::fs::create_dir_all(&comparison).unwrap();
                image::save_buffer(
                    comparison.join(format!("{}.png", card.id)),
                    &paused.render(&scene, &catalog_readings(&card.id)),
                    w,
                    h,
                    image::ColorType::Rgba8,
                )
                .unwrap();
                let missing = std::path::PathBuf::from(&root).join("missing");
                std::fs::create_dir_all(&missing).unwrap();
                image::save_buffer(
                    missing.join(format!("{}.png", card.id)),
                    &before,
                    w,
                    h,
                    image::ColorType::Rgba8,
                )
                .unwrap();
                image::save_buffer(
                    std::path::PathBuf::from(root).join(format!("{}.png", card.id)),
                    &paused.render(&scene, &sample_readings()),
                    w,
                    h,
                    image::ColorType::Rgba8,
                )
                .unwrap();
            }
            let data = TelemetrySnapshot {
                cpu_temp: Some(77),
                cpu_usage: Some(67),
                gpu_temp: Some(49),
                gpu_usage: Some(40),
                cpu_freq_ghz: Some(4.25),
                ..Default::default()
            };
            assert_ne!(before, paused.render(&scene, &data), "{}", card.id);
            let mut active = themes::builtin_scene(square, card.id.clone(), true).unwrap();
            active.enabled = true;
            let mut canvas = Canvas::new(&active).unwrap();
            assert_eq!(canvas.animated(), card.animated);
            let first = canvas.render(&active, &t);
            // A GIF can quantize the still image. Keep the full-colour PNG
            // and require that re-import preserves the actual frame exactly.
            if card.id == "A005-25" {
                let error: usize = first
                    .iter()
                    .zip(&before)
                    .map(|(a, b)| a.abs_diff(*b) as usize)
                    .sum();
                assert!(error < 2 * 480 * 480 * 3);
            } else {
                assert!(first == before, "{} first frame", card.id);
            }
            if card.animated {
                let mut moved = false;
                let mut wrapped = false;
                for _ in 0..100 {
                    assert!(canvas.advance(Duration::from_secs(2)).unwrap());
                    if canvas.render(&active, &t) != first {
                        moved = true;
                    } else if moved {
                        wrapped = true;
                        break;
                    }
                }
                assert!(moved && wrapped, "{}", card.id);
            }
            let file = dir.join(format!("{}.vklite", card.id));
            projects::export(&file, &active).unwrap();
            let restored = projects::import_for(&file, &dir, square).unwrap();
            assert_eq!(restored.widgets, active.widgets);
            assert!(!restored.enabled && !restored.touch);
            assert_eq!(restored.theme_motion, active.theme_motion);
            assert!(
                Canvas::new(&restored).unwrap().render(&restored, &t) == first,
                "{} restored",
                card.id
            );
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_quarter_dial_follows_its_own_source_range_and_sweep() {
    let mut cfg = FrontConfig::square();
    cfg.widgets = vec![Widget {
        metric: Metric::CpuTemp,
        style: Style::Arc,
        arc: Some([0, 90, 16]),
        width: 200,
        height: 200,
        limit: 80,
        show_text: false,
        fill: [255, 0, 0],
        ..Default::default()
    }];
    let c = Canvas::new(&cfg).unwrap();
    let t = TelemetrySnapshot {
        cpu_temp: Some(40),
        ..Default::default()
    };
    let pixels = c.render(&cfg, &t);
    let red = |img: &[u8], x: usize, y: usize| img[4 * (y * 480 + x)];
    assert!(red(&pixels, 132, 14) > 225);
    assert!(red(&pixels, 186, 68) < 110);
    assert!(red(&pixels, 68, 14) < 50);
    assert!(red(&c.render(&cfg, &Default::default()), 132, 14) < 110);
    cfg.widgets[0].arc = Some([0, -90, 16]);
    let saved: FrontConfig = serde_json::from_slice(&serde_json::to_vec(&cfg).unwrap()).unwrap();
    assert!(red(&c.render(&saved, &t), 68, 14) > 225);
}

#[test]
fn native_dials_track_load_and_leave_missing_readings_unlit() {
    let mut cfg = FrontConfig::square();
    cfg.widgets.truncate(1);
    cfg.widgets[0] = Widget {
        metric: Metric::CpuUsage,
        show_text: false,
        width: 200,
        height: 200,
        fill: [255, 0, 0],
        ..Default::default()
    };
    let canvas = Canvas::new(&cfg).unwrap();
    let lit = |style: &str, cpu_usage| {
        let mut scene = cfg.clone();
        scene.widgets[0].style = serde_json::from_str(&format!("\"{style}\"")).unwrap();
        let rgba = canvas.render(
            &scene,
            &TelemetrySnapshot {
                cpu_usage,
                ..Default::default()
            },
        );
        rgba.chunks_exact(4)
            .map(|p| p[0] > 220 || p[1] > 160)
            .collect::<Vec<_>>()
    };
    for style in [
        "needle", "segments", "slanted", "steps", "spectrum", "thin", "stripes", "vertical",
    ] {
        assert!(!lit(style, None).contains(&true));
        assert_ne!(lit(style, Some(0)), lit(style, Some(100)));
        assert_eq!(lit(style, Some(100)), lit(style, Some(130)));
    }
    let half = lit("needle", Some(50));
    assert_eq!(lit("thin", Some(100)).iter().filter(|&&v| v).count(), 800);
    assert!(half[32 * 480 + 100]);
    assert!(!half[100 * 480 + 34]);
    let ring = lit("segments", Some(100));
    assert!(
        ring[100 * 480..100 * 480 + 200]
            .iter()
            .filter(|&&v| v)
            .count()
            < 40
    );
    assert!(ring.iter().filter(|&&v| v).count() > 1000);
}

#[test]
fn dial_clock_units_follow_the_selected_reading_and_survive_a_save() {
    let mut cfg = FrontConfig::square();
    let w = &mut cfg.widgets[0];
    w.metric = Metric::CpuFreq;
    w.unit = "MHz".into();
    let mut data = TelemetrySnapshot {
        cpu_freq_ghz: Some(5.375),
        gpu_freq_mhz: Some(2500),
        ..Default::default()
    };
    assert_eq!(w.content(&data).1, "5375 MHz");
    w.sources.insert(Metric::CpuFreq, "offline".into());
    assert_eq!(w.content(&data).1, "—");
    use crate::telemetry::sensors::{Source, Unit};
    data.sources = std::sync::Arc::new(vec![Source::new(
        "offline",
        "Test",
        Unit::Mhz,
        Some(Metric::CpuFreq),
        Some(4250.),
    )]);
    assert_eq!(w.content(&data).1, "4250 MHz");
    w.sources.clear();
    w.metric = Metric::GpuFreq;
    w.unit = "GHz".into();
    cfg.validate().unwrap();
    let saved: FrontConfig = serde_json::from_slice(&serde_json::to_vec(&cfg).unwrap()).unwrap();
    assert_eq!(saved.widgets[0].content(&data).1, "2.50 GHz");
    assert_eq!(saved.widgets[0].content(&Default::default()).1, "—");
}

#[test]
fn changing_front_layout_does_not_change_a005_or_its_saved_settings() {
    let cooler = DisplayConfig::default();
    let old = serde_json::to_vec(&cooler).unwrap();
    let mut front = FrontConfig::default();
    assert!(!front.enabled);
    assert!(cooler.pushing);
    assert_ne!(settings_path(), crate::config_file_path());
    front.enabled = true;
    front.brightness = 42;
    front.widgets[0].x = 117;
    front.widgets[0].y = 82;
    let json = serde_json::to_vec(&front).unwrap();
    let saved: FrontConfig = serde_json::from_slice(&json).unwrap();
    assert_eq!(saved, front);
    assert_eq!(serde_json::to_vec(&cooler).unwrap(), old);
}

#[test]
fn empty_front_canvas_uses_its_own_color_and_brightness() {
    let mut cfg = FrontConfig::default();
    cfg.widgets.clear();
    cfg.color = [100, 180, 220];
    cfg.brightness = 50;
    let frame = Canvas::new(&cfg).unwrap().render(&cfg, &Default::default());
    assert_eq!(frame.len(), 960 * 360 * 4);
    assert_eq!(&frame[..4], &[50, 90, 110, 255]);
    assert_eq!(&frame[frame.len() - 4..], &[50, 90, 110, 255]);
}

#[test]
fn independent_widgets_render_at_arbitrary_coordinates_and_follow_the_sensor() {
    let mut cfg = FrontConfig::default();
    cfg.widgets.truncate(1);
    cfg.widgets[0].x = 330;
    cfg.widgets[0].y = 166;
    cfg.widgets[0].color = [255, 0, 0];
    let canvas = Canvas::new(&cfg).unwrap();
    let mut data = TelemetrySnapshot::default();
    let first = canvas.render(&cfg, &data);
    data.cpu_usage = Some(77);
    let next = canvas.render(&cfg, &data);
    assert_ne!(first, next);
    for (i, pixel) in next.chunks_exact(4).enumerate() {
        if pixel[0] > 100 {
            assert!(i % 960 >= 330 && i / 960 >= 166);
        }
    }
    cfg.widgets[0].size = 0;
    assert!(cfg.validate().is_err());
}

#[test]
fn playback_mp4_loops_on_independent_panels() {
    let file = std::env::temp_dir().join(format!("vk03 双色-{}.mp4", std::process::id()));
    std::fs::write(&file, include_bytes!("../../tests/fixtures/bands.mp4")).unwrap();
    let mut cfg = FrontConfig {
        enabled: true,
        widgets: vec![],
        background: Some(file.to_string_lossy().into_owned()),
        ..Default::default()
    };
    let mut square = cfg.clone();
    square.square = true;
    square.fps = 30;
    let mut front = Canvas::new(&cfg).unwrap();
    let mut cooler = Canvas::new(&square).unwrap();
    let wait = Duration::from_secs(3);
    for i in 0..16 {
        for (panel, settings, red) in [
            (&mut front, &cfg, i % 6 < 3),
            (&mut cooler, &square, i % 12 < 6),
        ] {
            let (w, h) = settings.dimensions();
            let frame = panel.render(settings, &Default::default());
            assert_eq!(frame.len(), (w * h * 4) as usize);
            let last = frame.len() - 4;
            let (r, b) = if red { (0, last) } else { (last, 0) };
            assert!(frame[r] > 180 && frame[r + 2] < 60, "red at {i}");
            assert!(frame[b + 2] > 180 && frame[b] < 60, "blue at {i}");
            assert!(panel.advance(wait).unwrap());
        }
    }
    front.pause();
    assert!(!front.advance(wait).unwrap());
    assert!(cooler.advance(wait).unwrap());
    cooler.pause();

    cfg.enabled = false;
    let preview = |cfg: &FrontConfig| Canvas::new(cfg).unwrap().render(cfg, &Default::default());
    cfg.view.pan_y = 100;
    assert!(preview(&cfg)[4 * 960 * 50 + 2] > 180);
    cfg.view.pan_y = -100;
    assert!(preview(&cfg)[0] > 180);
    cfg.view.fit = Fit::Contain;
    cfg.view.zoom = 50;
    cfg.view.pan_y = 0;
    let plain = preview(&cfg);
    assert_eq!(&plain[..3], &cfg.color);
    assert!(plain[4 * (120 * 960 + 480)] > 180);
    cfg.widgets.push(Widget {
        metric: Metric::Text,
        caption: "LCD".into(),
        ..Default::default()
    });
    assert_ne!(preview(&cfg), plain);

    std::fs::write(&file, b"bad video").unwrap();
    assert!(Canvas::new(&cfg).is_err());
    std::fs::remove_file(file).unwrap();
}

#[test]
fn playback_keeps_the_first_and_last_four_rows_of_a_960x360_video() {
    // The encoded H.264 frame has eight padding lines after the visible image.
    // The source has four red lines at the top and four blue lines at the bottom.
    let cfg = FrontConfig {
        enabled: true,
        widgets: vec![],
        background: Some(
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/fixtures/edges-960x360.mp4"
            )
            .into(),
        ),
        ..Default::default()
    };
    let mut canvas = Canvas::new(&cfg).unwrap();
    for _ in 0..3 {
        let frame = canvas.render(&cfg, &Default::default());
        assert_eq!(frame.len(), 960 * 360 * 4);
        for y in [0, 1, 2, 3, 4, 355, 356, 357, 358, 359] {
            let row = &frame[y * 960 * 4..(y + 1) * 960 * 4];
            let correct = row.chunks_exact(4).all(|p| match y {
                0..=3 => p[0] > 180 && p[1] < 75 && p[2] < 75,
                356.. => p[2] > 180 && p[0] < 75 && p[1] < 75,
                _ => p[..3].iter().all(|&v| (25..=75).contains(&v)),
            });
            assert!(correct, "wrong video row {y}, first pixel {:?}", &row[..4]);
        }
        assert!(canvas.advance(Duration::from_secs(2)).unwrap());
    }
}

#[test]
fn playback_preserves_gif_delays_transparency_and_loops() {
    use image::{codecs::gif::GifEncoder, Delay, Frame};
    let file = std::env::temp_dir().join(format!("vk03 透明-{}.GIF", std::process::id()));
    {
        let mut gif = GifEncoder::new(std::fs::File::create(&file).unwrap());
        for (color, ms) in [([255, 0, 0, 255], 100), ([0, 0, 255, 255], 300)] {
            let image = RgbaImage::from_fn(
                64,
                64,
                |x, _| if x < 32 { Rgba([0; 4]) } else { Rgba(color) },
            );
            gif.encode_frame(Frame::from_parts(
                image,
                0,
                0,
                Delay::from_numer_denom_ms(ms, 1),
            ))
            .unwrap();
        }
    }
    let path = file.to_str().unwrap();
    let classic = |fps| {
        crate::decode_media_frames(&crate::MediaKind::Gif, &Default::default(), Some(path), fps)
            .unwrap()
    };
    assert!(!classic(0).advance(Duration::ZERO).unwrap());
    for (fps, red, period) in [(15, 2, 6), (30, 3, 12)] {
        let mut stream = classic(fps);
        for i in 0..=period {
            if i != 0 {
                assert!(stream.advance(Duration::from_secs(2)).unwrap());
            }
            let expected = if i % period < red { 0xf800 } else { 0x001f };
            assert_eq!(stream.pixels().last(), Some(&expected), "classic frame {i} at {fps}");
        }
    }
    for (square, fps, red, period) in [(false, 15, 2, 6), (true, 30, 3, 12)] {
        let cfg = FrontConfig {
            square,
            enabled: true,
            fps,
            background: Some(path.to_owned()),
            widgets: vec![],
            ..Default::default()
        };
        let mut canvas = Canvas::new(&cfg).unwrap();
        for i in 0..period + 2 {
            let frame = canvas.render(&cfg, &Default::default());
            assert_eq!(&frame[..3], &cfg.color);
            let expected = if i % period < red {
                [255, 0, 0, 255]
            } else {
                [0, 0, 255, 255]
            };
            assert_eq!(
                &frame[frame.len() - 4..],
                &expected,
                "frame {i} at {fps} fps"
            );
            assert!(canvas.advance(Duration::from_secs(2)).unwrap());
        }
    }
    std::fs::remove_file(file).unwrap();
}

#[test]
#[ignore = "Read-only: use saved classic and front backgrounds, no USB or config writes"]
fn saved_backgrounds_play_without_hardware() {
    let period: usize = std::env::var("VK03_LOOP_FRAMES").unwrap().parse().unwrap();
    assert!(period > 1);
    let classic = crate::load_persisted_config();
    assert!(!classic.studio && classic.media_path.is_some());
    let cfg: FrontConfig =
        serde_json::from_slice(&std::fs::read(settings_path()).unwrap()).unwrap();
    assert!(cfg.enabled && !cfg.square);
    let mut front = Canvas::new(&cfg).unwrap();
    assert!(front.animated());
    let frames = crate::decode_media_frames(
        &classic.media_kind,
        &classic.builtin_theme,
        classic.media_path.as_deref(),
        classic.fps,
    )
    .unwrap();
    assert_eq!(frames.pixels().len(), 480 * 480);
    let first = front.background.clone();
    assert_eq!(first.dimensions(), (960, 360));
    let mut changes = 0;
    let start = std::time::Instant::now();
    for _ in 0..period {
        assert!(front.advance(Duration::from_secs(3)).unwrap());
        if front.background != first {
            changes += 1;
        }
        assert_eq!(front.render(&cfg, &Default::default()).len(), 960 * 360 * 4);
    }
    assert!(changes > 0);
    assert!(
        front.background == first,
        "loop did not return to its first frame"
    );
    front.pause();
    eprintln!("classic {:?}, front {} fps, {changes}/{period} frames differ from the first, processed in {:?}",classic.media_kind,cfg.fps,start.elapsed());
}

#[test]
fn crop_pan_and_overlay_share_the_preview_coordinates() {
    let path = std::env::temp_dir().join(format!("vk03-pan-{}.png", std::process::id()));
    RgbaImage::from_fn(120, 120, |_, y| {
        if y < 60 {
            Rgba([210, 0, 0, 255])
        } else {
            Rgba([0, 0, 210, 255])
        }
    })
    .save(&path)
    .unwrap();
    let mut cfg = FrontConfig {
        background: Some(path.to_string_lossy().into_owned()),
        background_only: true,
        ..Default::default()
    };
    let render = |cfg: &FrontConfig| Canvas::new(cfg).unwrap().render(cfg, &Default::default());
    cfg.view.pan_y = 100;
    assert_eq!(&render(&cfg)[..4], &[0, 0, 210, 255]);
    cfg.view.pan_y = -100;
    assert_eq!(&render(&cfg)[..4], &[210, 0, 0, 255]);
    cfg.view.fit = Fit::Contain;
    assert_eq!(&render(&cfg)[..3], &cfg.color);
    cfg.view.zoom = 50;
    cfg.view.pan_y = 0;
    let plain = render(&cfg);
    assert_eq!(&plain[4 * 480..4 * 480 + 3], &cfg.color);
    cfg.background_only = false;
    assert_ne!(render(&cfg), plain);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn overlay_styles_follow_telemetry_and_custom_text() {
    let mut cfg = FrontConfig::default();
    cfg.widgets.truncate(1);
    let mut t = TelemetrySnapshot::default();
    let canvas = Canvas::new(&cfg).unwrap();
    for style in [Style::Bar, Style::Vertical, Style::Gauge, Style::Ball] {
        cfg.widgets[0].style = style;
        cfg.widgets[0].show_text = false;
        t.cpu_usage = Some(0);
        let a = canvas.render(&cfg, &t);
        t.cpu_usage = Some(90);
        assert_ne!(a, canvas.render(&cfg, &t));
    }
    cfg.widgets[0].style = Style::Text;
    cfg.widgets[0].metric = Metric::Text;
    cfg.widgets[0].show_text = true;
    cfg.widgets[0].caption = "你好".into();
    let a = canvas.render(&cfg, &t);
    cfg.widgets[0].caption = "机箱".into();
    assert_ne!(a, canvas.render(&cfg, &t));
    cfg.widgets[0].metric = Metric::Download;
    cfg.widgets[0].unit = "Mbps".into();
    t.download = Some(1_250_000);
    assert_eq!(cfg.widgets[0].content(&t).1, "10.00 Mbps");
}

#[test]
fn sharing_a_scene_restores_its_media_and_widgets_but_never_enables_output() {
    use super::super::projects;
    let dir = std::env::temp_dir().join(format!("vk03-bundle-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let media = dir.join("私人名字.png");
    RgbaImage::from_pixel(96, 36, Rgba([22, 66, 99, 255]))
        .save(&media)
        .unwrap();
    let mut cfg = FrontConfig {
        enabled: true,
        background: Some(media.to_string_lossy().into_owned()),
        ..Default::default()
    };
    cfg.widgets[0].style = Style::Gauge;
    cfg.view.zoom = 125;
    let file = dir.join("theme.vklite");
    projects::export(&file, &cfg).unwrap();
    std::fs::remove_file(media).unwrap();
    let saved = projects::import(&file, &dir).unwrap();
    assert!(!saved.enabled);
    assert_eq!(saved.widgets, cfg.widgets);
    assert_eq!(saved.view, cfg.view);
    assert_eq!(
        &Canvas::new(&saved)
            .unwrap()
            .render(&saved, &Default::default())[..3],
        &[22, 66, 99]
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn studio_archive_restores_wheel_labels_without_executable_paths() {
    use std::io::Write;
    let dir = std::env::temp_dir();
    let path = dir.join(format!("vk03-studio-{}.vk03", std::process::id()));
    let mut archive = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    archive
        .start_file(
            "scene.json",
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored),
        )
        .unwrap();
    archive.write_all(serde_json::to_string(&serde_json::json!({
        "version":1,"fit":"contain","zoom":175,"pan_x":-20,"pan_y":0,"fps":30,"brightness":65,
        "background":"#020f80","media":"","background_only":false,
        "widgets":[{"type":"memory_gauge","name":"内存","x":10,"y":38,"w":210,"h":155,"size":36,"color":"#abcdef"},
            {"type":"shortcut","target":"ignored"},
            {"type":"shortcut","id":"one","name":"记事本","x":30,"y":40,"w":80,"h":65,"size":20,"target":"ignored"},
            {"type":"wheel","wheel_only":true,"slots":["one"],"x":432,"y":132,"w":96,"h":96,"size":20},
            {"type":"shortcut","id":"two","name":"画图","x":130,"y":40,"w":80,"h":65,"size":20,"target":"ignored"},{"type":"shutdown"},{"type":"brightness","x":400,"y":180,"w":210,"h":60,"size":30}]
    })).unwrap().as_bytes()).unwrap();
    archive.finish().unwrap();
    let result = super::super::projects::import(&path, &dir).unwrap();
    std::fs::remove_file(path).unwrap();
    assert!(!result.touch && !result.enabled);
    assert_eq!(result.widgets.len(), 4);
    assert_eq!(result.widgets[1].metric, Metric::Wheel);
    assert_eq!(result.widgets[1].slots[0].name, "记事本");
    assert!(result.widgets[1].slots[0].target.is_none());
    assert_eq!(result.widgets[2].metric, Metric::Shortcut);
    assert!(result.widgets[2].slots[0].target.is_none());
    assert_eq!(result.widgets[0].style, Style::Gauge);
    assert_eq!(result.widgets[0].align, "center");
    assert_eq!(result.widgets[3].metric, Metric::Brightness);
    assert_eq!(result.view.zoom, 175);
    assert_eq!(result.color, [2, 15, 128]);
}

#[test]
fn track_widgets_follow_the_active_session_and_clear_stale_titles() {
    let mut t = TelemetrySnapshot::default();
    let mut w = Widget {
        metric: Metric::Track,
        ..Default::default()
    };
    assert_eq!(w.content(&t).1, "暂无播放");
    t.media.title = "远山".into();
    t.media.artist = "艺术家".into();
    t.media.playing = true;
    assert_eq!(w.content(&t).1, "远山");
    assert_eq!(w.content(&t).0, "正在播放");
    w.metric = Metric::Artist;
    assert_eq!(w.content(&t).1, "艺术家");
    w.metric = Metric::Album;
    t.media.album = "月光".into();
    assert_eq!(w.content(&t).1, "月光");
    w.metric = Metric::Progress;
    t.media.elapsed = 74;
    t.media.duration = 311;
    assert_eq!(w.content(&t).1, "01:14 / 05:11");
    w.metric = Metric::Artist;
    t.media.playing = false;
    assert_eq!(
        Widget {
            metric: Metric::Track,
            ..Default::default()
        }
        .content(&t)
        .0,
        "已暂停"
    );
    t.media = Default::default();
    assert_eq!(w.content(&t).1, "—");
}

#[test]
fn square_and_landscape_scenes_use_independent_sizes_and_colors() {
    let mut cfg = FrontConfig::square();
    assert!(cfg.validate().is_ok());
    let wide = FrontConfig::default();
    assert_ne!(cfg.path(), wide.path());
    assert_ne!(cfg.path(), crate::config_file_path());
    let mut t = TelemetrySnapshot::default();
    let canvas = Canvas::new(&cfg).unwrap();
    let first = canvas.render(&cfg, &t);
    assert_eq!(first.len(), 480 * 480 * 4);
    t.cpu_usage = Some(98);
    assert_ne!(first, canvas.render(&cfg, &t));
    cfg.widgets.clear();
    cfg.color = [255, 0, 0];
    let pixels = canvas.render(&cfg, &t);
    let normal = super::super::square_frame(&pixels, false).unwrap();
    let swapped = super::super::square_frame(&pixels, true).unwrap();
    assert_eq!(normal.len(), 460800);
    assert_eq!(&normal[..2], &[0, 248]);
    assert_eq!(&swapped[..2], &[31, 0]);
    assert!(super::super::square_frame(&vec![0; 960 * 360 * 4], true).is_err());
    assert_eq!(
        Canvas::new(&wide).unwrap().render(&wide, &t).len(),
        960 * 360 * 4
    );
    cfg.touch = true;
    assert!(cfg.validate().is_err());
    cfg.touch = false;
    for metric in [
        Metric::Shortcut,
        Metric::Wheel,
        Metric::Music,
        Metric::Volume,
        Metric::Brightness,
    ] {
        cfg.widgets = vec![Widget {
            metric,
            ..Default::default()
        }];
        assert!(cfg.validate().is_err());
    }
    cfg.widgets = vec![Widget {
        metric: Metric::Track,
        ..Default::default()
    }];
    assert!(cfg.validate().is_ok());
}

#[test]
fn shortcut_bindings_are_local_and_cannot_travel_in_a_scene() {
    use super::super::{launch::Slot, projects};
    let mut cfg = FrontConfig::default();
    cfg.widgets.truncate(1);
    cfg.widgets[0].metric = Metric::Shortcut;
    cfg.widgets[0].slots = vec![Slot {
        name: "我的应用".into(),
        target: Some(r"C:\Example\private.exe".into()),
    }];
    let path = std::env::temp_dir().join(format!("vk-launch-{}.vklite", std::process::id()));
    projects::export(&path, &cfg).unwrap();
    assert!(!String::from_utf8_lossy(&std::fs::read(&path).unwrap()).contains("private.exe"));
    let imported = projects::import(&path, &std::env::temp_dir()).unwrap();
    std::fs::remove_file(path).unwrap();
    assert_eq!(imported.widgets[0].slots[0].name, "我的应用");
    assert!(imported.widgets[0].slots[0].target.is_none());
    assert!(cfg.widgets[0].slots[0].target.is_some());
    cfg.widgets[0].slots[0].target = Some("start bad.cmd".into());
    assert!(cfg.validate().is_err());
}

#[test]
fn installed_app_bindings_round_trip_locally_but_never_travel_in_a_scene() {
    use super::super::{launch::Slot, projects};
    let id = "app:Microsoft.WindowsCalculator_8wekyb3d8bbwe!App";
    let mut cfg = FrontConfig::default();
    cfg.widgets.truncate(2);
    for (widget, kind) in cfg
        .widgets
        .iter_mut()
        .zip([Metric::Shortcut, Metric::Wheel])
    {
        widget.metric = kind;
        widget.slots = vec![Slot {
            name: "计算器".into(),
            target: Some(id.into()),
        }];
    }
    let restored: FrontConfig = serde_json::from_slice(&serde_json::to_vec(&cfg).unwrap()).unwrap();
    restored
        .validate()
        .expect("both launchers should accept an installed app");
    assert_eq!(restored.widgets, cfg.widgets);
    let dir = std::env::temp_dir();
    let path = dir.join(format!("vk-installed-{}.vklite", std::process::id()));
    projects::export(&path, &cfg).unwrap();
    let imported = projects::import(&path, &dir).unwrap();
    std::fs::remove_file(path).unwrap();
    for widget in imported.widgets {
        assert_eq!(widget.slots[0].name, "计算器");
        assert_eq!(widget.slots[0].target, None);
    }
    for invalid in [
        "app:",
        "app:foo\nbar",
        "app:bad\"id",
        "app:shell:foo",
        "app:..\\foo",
        "app:/select,foo",
    ] {
        cfg.widgets[0].slots[0].target = Some(invalid.into());
        assert!(cfg.validate().is_err(), "{invalid:?}");
    }
}

#[test]
fn launchers_place_the_icon_above_the_name_and_respect_transparent_panels() {
    use super::super::launch::Slot;
    for metric in [Metric::Shortcut, Metric::Wheel] {
        let mut cfg = FrontConfig {
            color: [43, 78, 91],
            widgets: vec![Widget {
                metric,
                width: 112,
                height: 112,
                size: 22,
                slots: vec![Slot {
                    name: "应用".into(),
                    target: None,
                }],
                panel: 0,
                ..Default::default()
            }],
            ..Default::default()
        };
        let canvas = Canvas::new(&cfg).unwrap();
        let draw = |c: &FrontConfig| canvas.render(c, &Default::default());
        let normal = draw(&cfg);
        let pixel = |x, y| 4usize * (960usize * y + x);
        let side = pixel(14, 56);
        assert_eq!(&normal[side..side + 3], &cfg.color);
        let changed = |image: &[u8], band: std::ops::Range<usize>| {
            band.map(|y| {
                image[pixel(15, y)..pixel(97, y)]
                    .chunks_exact(4)
                    .filter(|p| p[..3] != [43, 78, 91])
                    .count()
            })
            .sum::<usize>()
        };
        assert!(changed(&normal, 10..62) > 180, "missing icon");
        assert!(changed(&normal, 75..106) > 30, "missing name");
        cfg.widgets[0].show_label = false;
        assert_ne!(draw(&cfg), normal);
        cfg.widgets[0].panel = 24;
        let panel = draw(&cfg);
        assert!(
            panel[side] < 43 && panel[side] > 26,
            "must transmit background"
        );
        cfg.widgets[0].alpha = 0;
        assert_eq!(changed(&draw(&cfg), 0..112), 0);
    }
}

#[test]
#[ignore = "Read-only: checks icons of previously approved local applications without launching them"]
fn local_application_icons_are_visible_in_the_picker_and_on_the_canvas() {
    use super::super::launch::{self, Slot};
    let mut checked = 0;
    for target in launch::approved()
        .into_iter()
        .filter(|p| {
            launch::allowed(p) && (launch::app_id(p).is_some() || std::path::Path::new(p).is_file())
        })
        .take(8)
    {
        let mut cfg = FrontConfig {
            widgets: vec![Widget {
                metric: Metric::Shortcut,
                width: 120,
                height: 112,
                size: 22,
                slots: vec![Slot {
                    name: "示例".into(),
                    target: Some(target.clone()),
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let canvas = Canvas::new(&cfg).unwrap();
        let icon = canvas.icons.get(&target).expect("missing local icon");
        assert_eq!(icon.dimensions(), (64, 64));
        assert!(icon.pixels().any(|p| p[3] > 128));
        let output = canvas.render(&cfg, &Default::default());
        cfg.widgets[0].slots[0].target = None;
        assert_ne!(output, canvas.render(&cfg, &Default::default()));
        checked += 1;
    }
    assert!(
        checked > 0,
        "requires at least one available application binding"
    );
}

#[test]
#[ignore = "Simulate approval and reload in a fresh isolated LOCALAPPDATA directory, never launch"]
fn isolated_installed_binding_restores_both_icons_and_rejects_unknown_ids() {
    use super::super::{installed, launch};
    let dir = std::env::var("VK_TEST_EMPTY_PROFILE").unwrap();
    assert_eq!(std::env::var("LOCALAPPDATA").unwrap(), dir);
    assert!(std::path::Path::new(&dir)
        .read_dir()
        .unwrap()
        .next()
        .is_none());
    let id = format!("app:{}", std::env::var("VK_TEST_APP_ID").unwrap());
    let local = std::env::var("VK_TEST_SHORTCUT").unwrap();
    assert!(launch::allowed(&local) && std::path::Path::new(&local).is_file());
    let file_slot = launch::approve(local.clone(), "快捷方式").unwrap();
    let app_slot = tauri::async_runtime::block_on(async {
        let entries = installed::installed_apps().await.unwrap();
        assert!(!entries.is_empty());
        assert!(installed::approve_installed_application("app:bogus".into())
            .await
            .is_err());
        assert!(installed::installed_icon("app:bogus".into()).await.is_err());
        installed::approve_installed_application(id.clone())
            .await
            .unwrap()
    });
    assert_eq!(app_slot.target.as_ref(), Some(&id));
    let cfg = FrontConfig {
        widgets: vec![
            Widget {
                metric: Metric::Wheel,
                width: 112,
                height: 112,
                slots: vec![file_slot, app_slot.clone()],
                ..Default::default()
            },
            Widget {
                metric: Metric::Shortcut,
                x: 160,
                width: 124,
                height: 112,
                slots: vec![app_slot],
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    cfg.save().unwrap();
    let reload: FrontConfig = serde_json::from_slice(&std::fs::read(cfg.path()).unwrap()).unwrap();
    assert_eq!(reload.widgets, cfg.widgets);
    let canvas = Canvas::new(&reload).unwrap();
    for target in [id, local] {
        let icon = canvas
            .icons
            .get(&target)
            .expect("saved binding has a visible icon");
        assert!(icon.pixels().any(|p| p[3] > 128));
    }
}

#[test]
fn wheel_overlay_keeps_all_items_inside_the_canvas_and_leaves_the_layout_unchanged() {
    use super::super::{launch::Slot, wheel};
    let mut cfg = FrontConfig::default();
    let t = TelemetrySnapshot::default();
    cfg.widgets = vec![Widget {
        metric: Metric::Wheel,
        width: 96,
        height: 96,
        size: 24,
        slots: (0..8)
            .map(|i| Slot {
                name: format!("应用 {i}"),
                target: None,
            })
            .collect(),
        ..Default::default()
    }];
    let canvas = Canvas::new(&cfg).unwrap();
    for (x, y) in [(0, 0), (864, 264), (432, 132)] {
        cfg.widgets[0].x = x;
        cfg.widgets[0].y = y;
        let saved = canvas.render(&cfg, &t);
        let open = canvas.compose(
            &cfg,
            &t,
            Some(wheel::Overlay {
                index: 0,
                chosen: None,
            }),
        );
        let selected = canvas.compose(
            &cfg,
            &t,
            Some(wheel::Overlay {
                index: 0,
                chosen: Some(0),
            }),
        );
        assert_ne!(saved, open);
        assert_ne!(open, selected);
        assert_eq!(saved, canvas.render(&cfg, &t));
    }
}

#[test]
fn square_projects_never_load_in_the_landscape_library() {
    use super::super::projects;
    let dir = std::env::temp_dir();
    let path = dir.join(format!("square-{}.vklite", std::process::id()));
    let mut cfg = FrontConfig::square();
    cfg.enabled = true;
    cfg.sleep_off = true;
    projects::export(&path, &cfg).unwrap();
    assert!(projects::import(&path, &dir).is_err());
    let read = projects::import_for(&path, &dir, true).unwrap();
    std::fs::remove_file(path).unwrap();
    assert!(read.square && !read.enabled && !read.touch && !read.sleep_off);
    assert_eq!(read.widgets, cfg.widgets);
}

#[test]
fn network_labels_match_each_pinned_adapter_and_do_not_mask_disconnection() {
    use crate::telemetry::sensors::{Source, Unit};
    use Metric::*;
    let mut t = TelemetrySnapshot::default();
    t.sources = vec![
        Source::network("nic:a:up".into(), "以太网", "Wired", Upload, Some(2000.)),
        Source::network(
            "nic:a:down".into(),
            "以太网",
            "Wired",
            Download,
            Some(3500.),
        ),
        Source::network("nic:b:down".into(), "WLAN", "Wireless", Download, Some(0.)),
        Source::new(
            "win:upload",
            "Windows · 所有活动网卡",
            Unit::BytesPerSec,
            Some(Upload),
            Some(4500.),
        ),
    ]
    .into();
    let mut w = Widget {
        metric: NetworkGroup,
        parts: vec![Upload, Download],
        sources: [(Upload, "nic:a:up".into()), (Download, "nic:a:down".into())].into(),
        ..Default::default()
    };
    t.network_name = "自动网卡".into();
    t.upload = Some(1200);
    t.download = Some(5600);
    for mut cfg in [FrontConfig::default(), FrontConfig::square()] {
        let mut auto = w.clone();
        auto.sources.clear();
        cfg.widgets = vec![auto];
        let canvas = Canvas::new(&cfg).unwrap();
        let a = canvas.render(&cfg, &t);
        t.network_name = "以太网".into();
        assert_ne!(a, canvas.render(&cfg, &t));
        cfg.widgets[0].caption = "我的网络".into();
        let named = canvas.render(&cfg, &t);
        t.network_name = "自动网卡".into();
        assert_eq!(named, canvas.render(&cfg, &t));
    }
    assert_eq!(w.group_title(&t), "以太网");
    w.sources.insert(Download, "nic:b:down".into());
    assert_eq!(w.group_title(&t), "↑ 以太网  ↓ WLAN");
    assert_eq!(w.group_values(&t)[1].1, "0.00 KB/s");
    w.parts.clear();
    w.metric = Download;
    assert_eq!(w.content(&t).0, "↓ 下载 · WLAN");
    w.sources.insert(Download, "nic:gone:down".into());
    assert_eq!(w.content(&t).0, "↓ 下载 · 网卡离线");
    assert_eq!(w.content(&t).1, "—");
    w.metric = Upload;
    w.sources.insert(Upload, "win:upload".into());
    assert_eq!(w.content(&t).0, "↑ 上传 · 所有活动网卡");
    let data = t.catalog(&[Upload], "auto");
    assert!(data["choices"]["upload"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["adapter"] == "以太网" && r["name"].as_str().unwrap().contains("Wired")));
}

#[test]
fn gpu_group_titles_follow_the_selected_adapter_and_custom_labels_win() {
    use crate::telemetry::sensors::{Source, Unit};
    let mut t = TelemetrySnapshot::default();
    t.gpu_name = "主显卡".into();
    t.sources = vec![Source::new(
        "adl:1",
        "ADL · 核显",
        Unit::Usage,
        Some(Metric::GpuUsage),
        Some(0.),
    )]
    .into();
    let mut card = Widget {
        metric: Metric::GpuGroup,
        parts: vec![Metric::GpuUsage],
        ..Default::default()
    };
    card.sources.insert(Metric::GpuUsage, "adl:1".into());
    assert_eq!(card.group_title(&t), "核显");
    card.parts.push(Metric::GpuTemp);
    assert_eq!(card.group_title(&t), "GPU");
    card.caption = "工作负载".into();
    assert_eq!(card.group_title(&t), "工作负载");
}

#[test]
fn processor_cards_are_single_widgets_with_a_model_name_and_ordered_readings() {
    let mut t = TelemetrySnapshot::default();
    t.cpu_name = "Example Processor 16-Core".into();
    t.gpu_name = "Example Graphics".into();
    t.cpu_usage = Some(24);
    t.cpu_temp = Some(55);
    t.gpu_power_w = Some(130);
    for mut cfg in [FrontConfig::default(), FrontConfig::square()] {
        let mut card = Widget {
            metric: Metric::CpuGroup,
            parts: vec![Metric::CpuTemp, Metric::CpuUsage],
            x: 40,
            y: 28,
            width: 350,
            height: 144,
            ..Widget::default()
        };
        assert_eq!(card.group_title(&t), "Example Processor 16-Core");
        assert_eq!(
            card.group_values(&t),
            [("温度", "55°C".to_owned()), ("占用", "24%".to_owned())]
        );
        cfg.widgets = vec![card.clone()];
        cfg.validate().unwrap();
        let canvas = Canvas::new(&cfg).unwrap();
        let original = canvas.render(&cfg, &t);
        cfg.widgets[0].caption = "主处理器".into();
        assert_ne!(canvas.render(&cfg, &t), original);
        card.metric = Metric::GpuGroup;
        card.parts = vec![Metric::GpuPower];
        assert_eq!(card.group_title(&t), "Example Graphics");
        assert_eq!(card.group_values(&t), [("功耗", "130 W".to_owned())]);
        cfg.widgets[0] = card;
        cfg.validate().unwrap();
        cfg.widgets[0].parts.push(Metric::CpuTemp);
        assert!(cfg.validate().is_err());
    }
}

#[test]
fn date_network_memory_and_media_groups_round_trip_on_either_screen() {
    let mut t = TelemetrySnapshot::default();
    t.clock = "16:20".into();
    t.upload = Some(1_250_000);
    t.download = Some(2_500_000);
    t.ram_used = Some(8192);
    t.media.artist = "测试歌手".into();
    let mut card = Widget {
        width: 380,
        height: 150,
        columns: 2,
        unit: "Mbps".into(),
        ..Default::default()
    };
    for (group, parts, first) in [
        (
            Metric::NetworkGroup,
            vec![Metric::Download, Metric::Upload],
            "20.00 Mbps",
        ),
        (
            Metric::DateGroup,
            vec![Metric::ClockShort, Metric::Calendar, Metric::Weekday],
            "16:20",
        ),
        (
            Metric::RamGroup,
            vec![Metric::RamUsed, Metric::RamTotal, Metric::RamTemp],
            "8.0 GiB",
        ),
        (
            Metric::PlayerGroup,
            vec![Metric::Artist, Metric::Track, Metric::Progress],
            "测试歌手",
        ),
    ] {
        card.metric = group;
        card.parts = parts;
        assert_eq!(card.group_values(&t)[0].1, first);
        for mut cfg in [FrontConfig::default(), FrontConfig::square()] {
            cfg.widgets = vec![card.clone()];
            cfg.validate().unwrap();
            let json = serde_json::to_vec(&cfg).unwrap();
            let read: FrontConfig = serde_json::from_slice(&json).unwrap();
            assert_eq!(read, cfg);
            cfg.widgets[0].parts.push(card.parts[0]);
            assert!(cfg.validate().is_err());
        }
    }
}

#[test]
fn pinned_sources_stay_local_to_each_layer_and_never_substitute_an_offline_reading() {
    use crate::telemetry::sensors::{Source, Unit};
    let mut t = TelemetrySnapshot::default();
    t.gpu_temp = Some(33);
    t.sources = vec![
        Source::new("hotspot", "GPU 热点", Unit::Temperature, None, Some(65.0)),
        Source::new(
            "load",
            "GPU 占用",
            Unit::Usage,
            Some(Metric::GpuUsage),
            Some(88.),
        ),
    ]
    .into();
    let mut card = Widget {
        metric: Metric::GpuGroup,
        parts: vec![Metric::GpuTemp, Metric::GpuUsage],
        ..Default::default()
    };
    let single = Widget {
        metric: Metric::GpuTemp,
        ..Default::default()
    };
    card.sources.insert(Metric::GpuTemp, "hotspot".into());
    assert_eq!(single.content(&t).1, "33°C");
    assert_eq!(card.group_values(&t)[0].1, "65°C");
    let saved = serde_json::to_vec(&card).unwrap();
    let restored: Widget = serde_json::from_slice(&saved).unwrap();
    assert_eq!(restored.group_values(&t)[0].1, "65°C");
    card.sources.insert(Metric::GpuTemp, "load".into());
    assert_eq!(card.group_values(&t)[0].1, "—");
    t.sources = Default::default();
    assert_eq!(restored.group_values(&t)[0].1, "—");
    assert_eq!(single.content(&t).1, "33°C");
}
