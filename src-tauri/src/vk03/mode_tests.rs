//! Offline panel transitions, output and preview invariants.

#[test]
fn crop_draft_returns_original_size_and_movable_pixels_without_changing_the_display() {
    use super::{Front, FrontConfig};
    let path = std::env::temp_dir().join(format!("vk-crop-{}.png", std::process::id()));
    image::RgbaImage::from_fn(120, 120, |_, y| {
        if y < 60 {
            image::Rgba([210, 0, 0, 255])
        } else {
            image::Rgba([0, 0, 210, 255])
        }
    })
    .save(&path)
    .unwrap();
    let cfg = FrontConfig {
        background: Some(path.to_string_lossy().into_owned()),
        background_only: true,
        enabled: true,
        ..Default::default()
    };
    let panel = Front::from_config(cfg.clone(), false, true);
    let mut view = cfg.view;
    view.pan_y = 100;
    let bottom = panel.crop_preview(view, &Default::default()).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert_eq!(bottom.len(), 8 + 960 * 360 * 4);
    assert_eq!(&bottom[..8], &[120, 0, 0, 0, 120, 0, 0, 0]);
    assert_eq!(&bottom[8..12], &[0, 0, 210, 255]);
    view.pan_y = -100;
    let top = panel.crop_preview(view, &Default::default()).unwrap();
    assert_eq!(&top[8..12], &[210, 0, 0, 255]);
    assert_eq!(panel.scene.lock().status.cfg, cfg);
    view.zoom = 0;
    assert!(panel.crop_preview(view, &Default::default()).is_err());
    view.zoom = 100;
    panel.clear_draft(false);
    assert!(panel.crop_preview(view, &Default::default()).is_err());
}

#[test]
fn crop_draft_previews_the_first_frame_of_mp4_and_builtin_gif_at_output_scale() {
    use super::{Canvas, Front, FrontConfig};
    let path = std::env::temp_dir().join(format!("vklite-preview-{}.mp4", std::process::id()));
    std::fs::write(&path, include_bytes!("../../tests/fixtures/bands.mp4")).unwrap();
    for (square, source) in [
        (false, path.to_str().unwrap()),
        (true, "builtin://A005-29.gif"),
    ] {
        let mut cfg = if square {
            FrontConfig::square()
        } else {
            FrontConfig::default()
        };
        cfg.enabled = false;
        cfg.background = Some(source.into());
        cfg.widgets.clear();
        let panel = Front::from_config(cfg.clone(), false, true);
        cfg.view.zoom = 127;
        cfg.view.pan_x = -63;
        cfg.view.pan_y = 32;
        let photo = panel.crop_preview(cfg.view, &Default::default()).unwrap();
        let expected = Canvas::new(&cfg)
            .unwrap()
            .compose(&cfg, &Default::default(), None);
        assert_eq!(photo.len(), expected.len() + 8);
        assert!(photo[8..] == expected);
        assert_ne!(cfg.view, panel.scene.lock().status.cfg.view);
    }
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn changing_studio_settings_keeps_old_scene_and_output_until_the_pair_is_saved() {
    use super::{Front, FrontConfig};
    let mut cfg = FrontConfig::square();
    cfg.enabled = true;
    let panel = Front::from_config(cfg.clone(), false, true);
    let old = panel.scene.lock().status.revision;
    panel.sent(old);
    let mut next = cfg.clone();
    next.brightness = 52;
    let _edit = panel.editing.lock();
    assert!(panel
        .apply_locked(next.clone(), false, |_| Err("save failed".into()))
        .is_err());
    {
        let scene = panel.scene.lock();
        assert_eq!(scene.status.cfg, cfg);
        assert_eq!(scene.status.sent_revision, Some(old));
    }
    panel.apply_locked(next.clone(), false, |_| Ok(())).unwrap();
    panel.sent(old);
    assert_eq!(panel.scene.lock().status.sent_revision, None);
    let (_, _, revision) = panel.square_next(&Default::default(), true, false).unwrap();
    panel.sent(revision);
    assert_eq!(panel.scene.lock().status.sent_revision, Some(revision));
    panel.reset_output();
    assert_eq!(panel.scene.lock().status.sent_revision, None);
    assert_eq!(panel.scene.lock().status.cfg, next);
}

#[test]
fn broken_square_media_is_recovered_only_on_reentry_and_new_invalid_edits_are_rejected() {
    use super::{Front, FrontConfig};
    let mut cfg = FrontConfig::square();
    cfg.enabled = true;
    let panel = Front::from_config(cfg.clone(), false, false);
    let mut broken = cfg.clone();
    broken.background = Some("missing-test-file-123456.png".into());
    let _edit = panel.editing.lock();
    assert!(panel
        .apply_locked(broken.clone(), false, |_| panic!("bad file cannot commit"))
        .is_err());
    assert_eq!(panel.scene.lock().status.cfg, cfg);
    panel
        .apply_locked(broken, true, |next| {
            assert!(next.background.is_none());
            Ok(())
        })
        .unwrap();
    let scene = panel.scene.lock();
    assert_eq!(scene.status.cfg, cfg);
    assert!(scene.status.error.is_some());
}
#[test]
fn desktop_brightness_scales_fresh_pixels_once_and_keeps_idle_retransmissions_stable() {
    use super::{Arc, Front, FrontConfig};
    let f = Front::from_config(
        FrontConfig {
            brightness: 50,
            ..Default::default()
        },
        false,
        false,
    );
    let mut scene = f.scene.lock();
    let pixels = vec![254, 129, 64, 255];
    let frame = scene.desktop_frame(Some(pixels.clone())).unwrap();
    assert_eq!(frame.as_slice(), [127, 64, 32, 255]);
    scene.preview = Some(frame.clone());
    for _ in 0..100 {
        assert!(Arc::ptr_eq(&frame, &scene.desktop_frame(None).unwrap()));
        assert_eq!(frame.as_slice(), [127, 64, 32, 255]);
    }
    scene.invalidate();
    scene.status.cfg.brightness = 100;
    assert!(scene.desktop_frame(None).is_none());
    assert_eq!(*scene.desktop_frame(Some(pixels.clone())).unwrap(), pixels);
}
#[test]
fn projection_requires_a_successful_frame_for_the_current_layout() {
    use super::{Arc, Front, FrontConfig};
    let cfg = FrontConfig {
        enabled: true,
        touch: true,
        ..Default::default()
    };
    let f = Front::from_config(cfg, false, false);
    let mut scene = f.scene.lock();
    scene.status.connected = true;
    scene.status.frames = 100;
    scene.change_desktop(true, None);
    scene.projection(false);
    // A preview is ready, but the panel still shows the previous desktop.
    scene.preview = Some(Arc::new(vec![0; 4]));
    assert!(scene.status.local_touch());
    assert!(!scene.accepts_input());
    let first = scene.status.revision;
    scene.status.sent(first - 1);
    assert!(!scene.accepts_input());
    scene.status.sent(first);
    assert!(scene.accepts_input());
    scene.disconnect();
    assert!(!scene.accepts_input());
    scene.status.connected = true;
    scene.preview = Some(Arc::new(vec![1; 4]));
    scene.status.sent(first);
    assert!(!scene.accepts_input());
    let current = scene.status.revision;
    scene.status.sent(current);
    assert!(scene.accepts_input());
    scene.projection(true);
    assert!(!scene.accepts_input());
    scene.change_desktop(false, None);
    assert!(!scene.accepts_input());
}
#[test]
fn an_old_usb_failure_does_not_disable_the_newly_selected_desktop() {
    use super::{Front, FrontConfig};
    let f = Front::from_config(
        FrontConfig {
            enabled: true,
            touch: true,
            ..Default::default()
        },
        false,
        false,
    );
    let mut scene = f.scene.lock();
    scene.status.connected = true;
    let old = scene.status.revision;
    scene.status.sent(old);
    scene.change_desktop(true, None);
    assert!(!scene.transfer_failed(old));
    assert!(scene.status.desktop.is_some());
    assert!(scene.status.cfg.enabled);
    assert!(!scene.accepts_input());
    let current = scene.status.revision;
    assert!(scene.transfer_failed(current));
    assert!(scene.status.desktop.is_none());
    assert!(!scene.accepts_input());
}

#[test]
fn player_polling_is_only_needed_for_visible_music_controls() {
    use super::{Front, FrontConfig, Metric, Widget};
    let f = Front::from_config(
        FrontConfig {
            widgets: vec![Widget {
                metric: Metric::Track,
                ..Default::default()
            }],
            enabled: false,
            ..Default::default()
        },
        false,
        false,
    );
    assert!(!f.wants_track());
    f.scene.lock().status.cfg.enabled = true;
    assert!(f.wants_track());
    f.scene.lock().change_desktop(true, None);
    assert!(!f.wants_track());
    f.scene.lock().projection(false);
    assert!(f.wants_track());
    f.scene.lock().status.cfg.widgets[0].alpha = 0;
    assert!(!f.wants_track());
}
#[test]
fn ms7e49_requests_only_for_visible_native_fan_widgets() {
    use super::{Front, FrontConfig, Metric, Widget};
    let cfg = FrontConfig {
        enabled: true,
        widgets: vec![Widget {
            metric: Metric::CpuFan,
            ..Default::default()
        }],
        ..Default::default()
    };
    let f = Front::from_config(cfg, false, false);
    assert!(f.wants_board_fans());
    f.scene.lock().status.cfg.background_only = true;
    assert!(!f.wants_board_fans());
    {
        let mut scene = f.scene.lock();
        scene.status.cfg.background_only = false;
        scene.status.cfg.enabled = false;
        assert!(scene.status.needs_board_fans());
    }
    assert!(!f.wants_board_fans());
    {
        let mut scene = f.scene.lock();
        scene.status.cfg.enabled = true;
        scene.change_desktop(true, None);
    }
    assert!(!f.wants_board_fans());
    f.scene.lock().projection(false);
    assert!(f.wants_board_fans());
    {
        let mut scene = f.scene.lock();
        let w = &mut scene.status.cfg.widgets[0];
        w.metric = Metric::CpuGroup;
        w.parts = vec![Metric::CpuTemp];
    }
    assert!(!f.wants_board_fans());
    f.scene.lock().status.cfg.widgets[0]
        .parts
        .push(Metric::CpuFan);
    assert!(f.wants_board_fans());
    f.scene.lock().status.cfg.widgets[0]
        .sources
        .insert(Metric::CpuFan, "hwi:other".into());
    assert!(!f.wants_board_fans());
}

#[test]
fn projection_switch_keeps_virtual_monitor_but_returns_controls_to_dashboard() {
    use super::{Front, FrontConfig};
    let cfg = FrontConfig {
        enabled: true,
        touch: true,
        ..Default::default()
    };
    let f = Front::from_config(cfg.clone(), false, false);
    f.scene.lock().status.connected = true;
    f.set_desktop(true).unwrap();
    let mut scene = f.scene.lock();
    for active in [true, false, true] {
        scene.projection(active);
        assert!(scene.status.desktop.is_some());
        assert_eq!(scene.status.local_touch(), !active);
        assert_eq!(scene.status.desktop_waiting, !active);
        assert_eq!(scene.status.cfg, cfg);
    }
}

#[test]
fn extending_only_the_connected_front_restores_its_monitor_settings() {
    use super::{Front, FrontConfig};
    let cfg = FrontConfig {
        enabled: true,
        touch: true,
        ..Default::default()
    };
    let front = Front::from_config(cfg.clone(), false, false);
    let square = Front::from_config(FrontConfig::square(), false, false);
    let square_before = square.scene.lock().status.cfg.clone();
    assert!(front.set_desktop(true).is_err());
    front.scene.lock().status.connected = true;
    square.scene.lock().status.connected = true;
    assert!(square.set_desktop(true).is_err());
    front.set_desktop(true).unwrap();
    {
        let scene = front.scene.lock();
        assert!(scene.status.desktop.is_some());
        assert!(!scene.status.local_touch());
    }
    assert_eq!(square.scene.lock().status.cfg, square_before);
    front.set_desktop(false).unwrap();
    let scene = front.scene.lock();
    assert!(scene.status.desktop.is_none());
    assert!(scene.status.local_touch());
    assert_eq!(scene.status.cfg, cfg);
    assert!(square.scene.lock().status.desktop.is_none());
}

#[test]
fn desktop_selects_only_our_active_secondary_not_uu_or_primary() {
    use super::desktop::Output;
    let mut display = Output {
        adapter: r"SWD\VKCoolLite\MCVKC03".into(),
        name: r"\\.\DISPLAY3".into(),
        primary: false,
        active: true,
        left: -1920,
        top: 0,
        width: 1920,
        height: 720,
        refresh_hz: Some(60),
    };
    assert_eq!(
        display.description(0),
        "1920×720 · 60 Hz · 0° · X -1920  Y 0"
    );
    display.refresh_hz = None;
    assert!(!display.description(0).contains("Hz"));
    assert!(display.is_front());
    display.primary = true;
    assert!(!display.is_front());
    display.primary = false;
    display.active = false;
    assert!(!display.is_front());
    display.active = true;
    for other in [
        r"ROOT\DISPLAY\0000",
        r"SWD\VKCoolLite\MCVKC03-2",
        r"PCI\VEN_10DE",
        "",
    ] {
        display.adapter = other.into();
        assert!(!display.is_front());
    }
}

#[test]
fn cooler_launches_do_not_select_the_front_screen() {
    for flag in ["--silent", "--other"] {
        assert!(super::mode([flag.to_owned()].into_iter()).is_none());
    }
    assert_eq!(
        super::mode(["--vk03".to_owned()].into_iter()).as_deref(),
        Some("--vk03")
    );
}
