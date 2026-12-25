use super::*;

#[test]
fn classic_mp4_preserves_top_bottom_colors_duration_and_still_frame_without_helpers() {
    // Six 15 fps H.264 frames, red over blue, then blue over red after 200 ms.
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/bands.mp4");
    let load = |fps| {
        decode_media_frames(&MediaKind::Video, &BuiltinTheme::Glacier, Some(path), fps).unwrap()
    };
    let mut still = load(0);
    assert!(!still.advance(Duration::ZERO).unwrap());
    for (fps, period) in [(15, 6), (30, 12)] {
        let mut video = load(fps);
        assert_eq!(video.pixels(), still.pixels());
        for index in 0..=period {
            if index > 0 {
                assert!(video.advance(Duration::from_secs(2)).unwrap());
            }
            let frame = video.pixels();
            assert_eq!(frame.len(), 480 * 480);
            let top = frame[480 * 30 + 240];
            let bottom = frame[480 * 450 + 240];
            let (red, blue) = if index % period < period / 2 {
                (top, bottom)
            } else {
                (bottom, top)
            };
            assert!(red >> 11 >= 27 && red & 31 < 4, "red: {red:04x}");
            assert!(blue & 31 >= 27 && blue >> 11 < 4, "blue: {blue:04x}");
        }
    }
}

fn sample() -> TelemetrySnapshot {
    TelemetrySnapshot {
        cpu_temp: Some(58),
        cpu_usage: Some(32),
        cpu_power_w: Some(96),
        cpu_freq_ghz: Some(4.87),
        gpu_temp: Some(52),
        gpu_usage: Some(28),
        gpu_power_w: Some(114),
        gpu_freq_mhz: Some(2475),
        ram_usage: Some(47),
        clock: "10:08".into(),
        clock_sec: "10:08:35".into(),
        hour: 10,
        minute: 8,
        second: 35,
        date_str: "12/20 SUN".into(),
        ..Default::default()
    }
}
fn media_config() -> DisplayConfig {
    DisplayConfig {
        media_kind: MediaKind::Image,
        swap_rb: false,
        brightness: 100,
        show_cpu_freq: true,
        show_cpu_power: true,
        show_gpu_usage: true,
        show_gpu_freq: true,
        show_gpu_power: true,
        show_ram_usage: true,
        ..Default::default()
    }
}
fn solid() -> FrameCompositor {
    let mut comp = FrameCompositor::new(&BuiltinTheme::Glacier);
    comp.replace_media(DecodedMedia::still(vec![0; PIXEL_COUNT]));
    comp
}

#[test]
fn classic_frequencies_fit_both_edges_in_preview_and_output() {
    let mut cfg = media_config();
    cfg.classic_media.cpu.position = Some([0, 0]);
    cfg.classic_media.cpu.panel = Some(0);
    cfg.classic_media.gpu.position = Some([342, 0]);
    cfg.classic_media.gpu.panel = Some(0);
    let mut comp = solid();
    let font = load_system_font().unwrap();
    let mut t = sample();
    t.cpu_power_w = Some(102);
    t.gpu_power_w = Some(49);
    for (cpu, gpu, cpu_label, gpu_label) in [
        (Some(5.58), Some(2640), "102W · 5.58 GHz", "49W · 2640 MHz"),
        (None, None, "102W · -- GHz", "49W · -- MHz"),
    ] {
        t.cpu_freq_ghz = cpu;
        t.gpu_freq_mhz = gpu;
        let preview = comp.classic_preview(&cfg, &t);
        let wire = comp.render_next_rgb565(&cfg, &t, false);
        assert!(wire == &preview[32..]);

        // Measure visible ink on the lower line of each group.
        for (half, label) in [(0..240, cpu_label), (240..480, gpu_label)] {
            let columns = half.filter(|&x| {
                (36..72).any(|y| {
                    let offset = (y * 480 + x) * 2;
                    wire[offset..offset + 2] != [0, 0]
                })
            });
            let left = columns.clone().next().unwrap();
            let right = columns.last().unwrap();
            let expected = measure_text_width(&font, PxScale::from(19.), label);
            assert!(
                ((right - left + 1) as f32 - expected).abs() <= 4.,
                "{label}"
            );
            assert!(left > 0 && right < 479, "clipped {label}");
        }
    }
}

#[test]
fn media_pills_move_as_intact_groups_and_restore_without_affecting_their_neighbors() {
    let mut cfg = media_config();
    let mut comp = solid();
    let old = comp.render_next_rgb565(&cfg, &sample(), false).to_vec();
    for (key, x, y, orig) in [
        ("cpu", 32, 115, 20),
        ("gpu", 242, 200, 20),
        ("ram", 59, 290, 402),
        ("clock", 265, 310, 402),
    ] {
        let mut json = serde_json::to_value(&cfg).unwrap();
        json["classic_media"][key]["position"] = serde_json::json!([x, y]);
        cfg = serde_json::from_value(json).unwrap();
        let restored: DisplayConfig =
            serde_json::from_slice(&serde_json::to_vec(&cfg).unwrap()).unwrap();
        let moved = comp.render_next_rgb565(&restored, &sample(), false);
        let pixel = |bytes: &[u8], x: usize, y: usize| &bytes[(y * 480 + x) * 2..][..2] != [0, 0];
        assert!(
            pixel(moved, x + 35, y + 4),
            "missing {key} at its saved position"
        );
        if key == "cpu" {
            assert!(pixel(&old, 55, orig + 4));
            assert!(!pixel(moved, 55, orig + 4));
            assert_eq!(&old[402 * 960..], &moved[402 * 960..]);
            for row in 0..72 {
                let src = (20 + row) * 960 + 40;
                let dst = (y + row) * 960 + x * 2;
                assert_eq!(
                    &old[src..src + 400],
                    &moved[dst..dst + 400],
                    "CPU row {row}"
                );
            }
        }
    }
}

#[test]
fn each_classic_pill_scales_and_fades_text_and_panel_independently() {
    for key in ["cpu", "gpu", "ram", "clock"] {
        let mut cfg = media_config();
        cfg.show_cpu_temp = key == "cpu";
        cfg.show_cpu_usage = cfg.show_cpu_temp;
        cfg.show_cpu_power = cfg.show_cpu_temp;
        cfg.show_cpu_freq = cfg.show_cpu_temp;
        cfg.show_gpu_temp = key == "gpu";
        cfg.show_gpu_usage = cfg.show_gpu_temp;
        cfg.show_gpu_power = cfg.show_gpu_temp;
        cfg.show_gpu_freq = cfg.show_gpu_temp;
        cfg.show_clock = key == "clock";
        cfg.show_ram_usage = key == "ram";
        let mut comp = solid();
        let mut frame = |alpha, panel, scale| {
            let mut v = serde_json::to_value(&cfg).unwrap();
            v["classic_media"][key] =
                serde_json::json!({"position":[4,4],"alpha":alpha,"panel":panel,"scale":scale});
            let cfg: DisplayConfig = serde_json::from_value(v).unwrap();
            comp.render_next_rgb565(&cfg, &sample(), false).to_vec()
        };
        let hidden = frame(0, 0, 100);
        assert!(hidden.iter().all(|b| *b == 0), "hidden {key}");
        let text = frame(100, 0, 100);
        let bg = frame(0, 100, 100);
        assert!(text != hidden && bg != hidden && text != bg);
        assert!(text != frame(40, 0, 100) && bg != frame(0, 40, 100));
        let count = |bytes: &[u8]| bytes.chunks_exact(2).filter(|p| *p != [0, 0]).count();
        assert!(count(&frame(0, 100, 150)) > count(&bg) * 2);
        assert!(count(&frame(0, 100, 60)) < count(&bg) / 2);
    }
}

#[test]
fn the_whole_builtin_clock_moves_together_without_leaving_ticks_or_a_second_dial() {
    use BuiltinTheme::*;
    for theme in [Glacier, Daylight, Sky, Mint, Aurora, Precision] {
        let mut comp = FrameCompositor::new(&theme);
        let mut cfg = DisplayConfig {
            builtin_theme: theme,
            show_cpu_temp: false,
            show_cpu_usage: false,
            show_gpu_temp: false,
            show_clock: false,
            ..Default::default()
        };
        let base = comp.render_next_rgb565(&cfg, &sample(), false).to_vec();
        let mut json = serde_json::to_value(&cfg).unwrap();
        json["show_clock"] = true.into();
        let mut render = |alpha, panel| {
            json["classic_builtin"]["clock"] =
                serde_json::json!({"position":[22,8],"scale":50,"alpha":alpha,"panel":panel});
            let cfg: DisplayConfig = serde_json::from_value(json.clone()).unwrap();
            comp.render_next_rgb565(&cfg, &sample(), false).to_vec()
        };
        let moved = render(100, 90);
        assert!(moved != base);
        for (i, (a, b)) in moved.chunks_exact(2).zip(base.chunks_exact(2)).enumerate() {
            if a != b {
                assert!(
                    (22..190).contains(&(i % 480)) && (8..176).contains(&(i / 480)),
                    "old face left behind on {theme:?} at {i}"
                );
            }
        }
        assert!(render(0, 0) == base);
        assert!(render(0, 100) != base && render(100, 0) != base);
        assert!(render(0, 100) != render(100, 0));
        cfg.show_clock = true;
        assert!(comp.render_next_rgb565(&cfg, &sample(), false) != moved);
    }
}

#[test]
fn preview_uses_the_same_pixels_and_bounds_without_advancing_video_or_swapping_red_and_blue() {
    let mut cfg = media_config();
    cfg.classic_media.cpu.position = Some([37, 119]);
    cfg.classic_media.cpu.scale = 125;
    cfg.classic_media.gpu.alpha = 40;
    cfg.classic_media.ram.panel = Some(0);
    cfg.brightness = 77;
    let mut comp = solid();
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/bands.mp4");
    comp.replace_media(
        decode_media_frames(&MediaKind::Video, &cfg.builtin_theme, Some(path), 15).unwrap(),
    );
    let expected = comp.render_next_rgb565(&cfg, &sample(), false).to_vec();
    cfg.swap_rb = true;
    let preview = comp.classic_preview(&cfg, &sample());
    assert_eq!(preview.len(), 32 + FRAME_BYTES);
    assert_eq!(&preview[..4], &[37, 0, 119, 0]);
    assert_eq!(u16::from_le_bytes([preview[6], preview[7]]), 90);
    assert!(preview[32..] == expected);
    let wire = comp.render_next_rgb565(&cfg, &sample(), false);
    let first = u16::from_le_bytes([wire[0], wire[1]]);
    assert!(first > 0 && first <= 31);
    assert!(comp.classic_preview(&cfg, &sample())[32..] == expected);
}

#[test]
fn half_opacity_on_the_analog_face_blends_the_plate_only_once() {
    let mut comp = solid();
    let mut cfg = DisplayConfig {
        show_cpu_temp: false,
        show_cpu_usage: false,
        show_gpu_temp: false,
        brightness: 100,
        swap_rb: false,
        ..Default::default()
    };
    cfg.classic_builtin.clock.panel = Some(50);
    cfg.classic_builtin.clock.alpha = 0;
    let bytes = comp.render_next_rgb565(&cfg, &sample(), false);
    let p = 2 * (240 + 256 * 480);
    let color = u16::from_le_bytes([bytes[p], bytes[p + 1]]);
    assert_eq!(color, pack_rgb565(128, 128, 128));
}

#[test]
fn growing_readings_fit_at_the_edge_without_mutating_the_saved_anchor() {
    let mut comp = solid();
    let mut cfg = media_config();
    cfg.classic_media.cpu.position = Some([330, 450]);
    cfg.classic_media.cpu.scale = 120;
    let mut t = sample();
    t.cpu_usage = Some(100);
    let bytes = comp.classic_preview(&cfg, &t);
    let values: Vec<u16> = bytes[..8]
        .chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .collect();
    assert_eq!(values[0] + values[2], 480);
    assert_eq!(values[1] + values[3], 480);
    assert_eq!(cfg.classic_media.cpu.position, Some([330, 450]));
    let mut builtin = cfg.clone();
    builtin.media_kind = MediaKind::Builtin;
    assert_eq!(builtin.classic_builtin.cpu.position, None);
}

#[test]
fn twelve_second_classic_clip_reaches_its_last_second_then_rewinds() {
    use image::{codecs::gif::GifEncoder, Delay, Frame, Rgba, RgbaImage};
    let path = std::env::temp_dir().join(format!("classic-long-{}.gif", std::process::id()));
    {
        let mut enc = GifEncoder::new(std::fs::File::create(&path).unwrap());
        for (color, ms) in [([255, 0, 0, 255], 11000), ([0, 0, 255, 255], 1000)] {
            let frame = RgbaImage::from_pixel(2, 2, Rgba(color));
            enc.encode_frame(Frame::from_parts(
                frame,
                0,
                0,
                Delay::from_numer_denom_ms(ms, 1),
            ))
            .unwrap();
        }
    }
    let media =
        decode_media_frames(&MediaKind::Gif, &Default::default(), path.to_str(), 30).unwrap();
    let mut compositor = solid();
    compositor.replace_media(media);
    let cfg = media_config();
    let telem = sample();
    for i in 0..361 {
        if i > 0 {
            assert!(compositor.media.advance(Duration::from_secs(2)).unwrap());
        }
        let wire = compositor.render_next_rgb565(&cfg, &telem, false);
        let px = u16::from_le_bytes([wire[0], wire[1]]);
        assert_eq!(
            px,
            if (330..360).contains(&i) {
                0x001f
            } else {
                0xf800
            },
            "frame {i}"
        );
    }
    assert!(compositor.playing());
    assert_eq!(compositor.frame_count(), 1);
    compositor.retain_first_frame();
    assert!(!compositor.playing());
    std::fs::remove_file(path).unwrap();
}
