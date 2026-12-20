use super::media::Fit;
use super::*;
use crate::compositor::DisplayConfig;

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
            .frames_rgb565
    };
    assert_eq!(classic(0).len(), 1);
    assert_eq!(classic(15).len(), 6);
    assert_eq!(classic(30).len(), 12);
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
    assert_eq!(frames.frames_rgb565[0].len(), 480 * 480);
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
