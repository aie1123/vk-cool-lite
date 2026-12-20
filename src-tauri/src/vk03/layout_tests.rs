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
