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
    data.cpu_usage = 77;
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
#[ignore = "Requires ffmpeg.exe in PATH. Generates local fixtures, never touches USB."]
fn video_and_gif_loop_even_without_widgets() {
    use std::process::Command;
    for ext in ["mp4", "gif"] {
        let file = std::env::temp_dir().join(format!("vk03-双色-{}.{}", std::process::id(), ext));
        let ok=Command::new("ffmpeg").args(["-v","error","-y","-f","lavfi","-i",
        "color=red:s=64x36:r=15:d=0.2[r];color=blue:s=64x36:r=15:d=0.2[b];[r][b]concat=n=2:v=1:a=0"])
        .arg(&file).status().unwrap();
        assert!(ok.success());
        let cfg = FrontConfig {
            enabled: true,
            widgets: vec![],
            background: Some(file.to_string_lossy().into_owned()),
            ..Default::default()
        };
        let mut canvas = Canvas::new(&cfg).unwrap();
        let mut changes = Vec::new();
        for _ in 0..16 {
            let frame = canvas.render(&cfg, &Default::default());
            let red = frame[0] > 180 && frame[2] < 60;
            assert!(red || frame[2] > 180 && frame[0] < 60);
            if changes.last() != Some(&red) {
                changes.push(red);
            }
            assert!(canvas.advance(std::time::Duration::from_secs(2)).unwrap());
        }
        assert!(
            changes.starts_with(&[true, false, true, false]),
            "{ext}: {changes:?}"
        );
        drop(canvas);
        std::fs::write(&file, b"bad video").unwrap();
        assert!(Canvas::new(&cfg).is_err());
        std::fs::remove_file(file).unwrap();
    }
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
        t.cpu_usage = 0;
        let a = canvas.render(&cfg, &t);
        t.cpu_usage = 90;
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
fn studio_archive_restores_graphs_and_skips_launchers() {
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
            {"type":"shortcut","target":"ignored"},{"type":"shutdown"},{"type":"brightness","x":400,"y":180,"w":210,"h":60,"size":30}]
    })).unwrap().as_bytes()).unwrap();
    archive.finish().unwrap();
    let result = super::super::projects::import(&path, &dir).unwrap();
    std::fs::remove_file(path).unwrap();
    assert!(!result.touch && !result.enabled);
    assert_eq!(result.widgets.len(), 2);
    assert_eq!(result.widgets[0].style, Style::Gauge);
    assert_eq!(result.widgets[0].align, "center");
    assert_eq!(result.widgets[1].metric, Metric::Brightness);
    assert_eq!(result.view.zoom, 175);
    assert_eq!(result.color, [2, 15, 128]);
}
