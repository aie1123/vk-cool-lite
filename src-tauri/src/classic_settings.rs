//! Cold-plate editor transactions. Preparing media and writing settings must
//! not hold the configuration, preview, or USB locks.
use super::*;
use compositor::DecodedMedia;
use std::path::Path;

pub(super) fn read_classic_config(path: &Path) -> Result<DisplayConfig, String> {
    vk03::projects::recover_square(path)?;
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(DisplayConfig::default()),
        Err(e) => return Err(format!("读取方屏配置失败：{e}")),
    };
    serde_json::from_slice(&bytes).map_err(|e| format!("方屏配置损坏：{e}"))
}

#[cfg(test)]
pub(super) fn load_persisted_config() -> DisplayConfig {
    read_classic_config(&config_file_path()).unwrap()
}

fn write_classic_config(path: &Path, cfg: &DisplayConfig) -> Result<(), String> {
    vk03::projects::recover_square(path)?;
    let bytes = serde_json::to_vec_pretty(cfg).map_err(|e| e.to_string())?;
    vk03::projects::atomic_write(path, &bytes).map_err(|e| format!("保存方屏配置失败：{e}"))
}

pub(super) fn save_persisted_config(cfg: &DisplayConfig) -> Result<(), String> {
    write_classic_config(&config_file_path(), cfg)
}

fn prepare(cfg: &DisplayConfig) -> Result<DecodedMedia, String> {
    decode_media_frames(
        &cfg.media_kind,
        &cfg.builtin_theme,
        cfg.media_path.as_deref(),
        if cfg.pushing { cfg.fps } else { 0 },
    )
}

// Recovery is only for a previously saved background. A newly chosen invalid
// path must fail before publication and leave the last valid preview intact.
pub(super) fn classic_restore(cfg: &mut DisplayConfig) -> DecodedMedia {
    prepare(cfg).unwrap_or_else(|error| {
        cfg.media_path = None;
        cfg.media_kind = MediaKind::Builtin;
        DecodedMedia::fallback(&cfg.builtin_theme, error)
    })
}

pub(super) fn spawn_initial_media_restore(engine: Arc<SharedEngine>) {
    let cfg = engine.config.lock().clone();
    if cfg.studio || !cfg.pushing || cfg.media_path.is_none() {
        return;
    }
    std::thread::spawn(move || engine.restore_initial_media());
}

impl SharedEngine {
    pub(super) fn restore_initial_media(&self) {
        let _edit = self.square_edit.lock();
        if !self.pending_media.load(Ordering::Acquire) {
            return;
        }
        let mut current = self.config.lock().clone();
        let media = classic_restore(&mut current);
        let mut display = self.config.lock();
        self.compositor.lock().replace_media(media);
        *display = current;
        self.changed_classic();
    }

    // The caller serializes all writes to config.json with square_edit. That
    // mutex is private to edits and never acquired by either display worker.
    pub(super) fn apply_classic(&self, new: DisplayConfig) -> Result<(), String> {
        commit_classic(
            &config_file_path(),
            &self.config,
            &self.compositor,
            new,
            self.pending_media.load(Ordering::Acquire),
            || self.changed_classic(),
        )?;
        *self.config_warning.lock() = None;
        Ok(())
    }
}

fn commit_classic(
    path: &Path,
    config: &Mutex<DisplayConfig>,
    compositor: &Mutex<FrameCompositor>,
    mut new: DisplayConfig,
    pending_media: bool,
    publish: impl FnOnce(),
) -> Result<(), String> {
    if !telemetry::sensors::valid(&new.sources) {
        return Err("数据源标识无效".into());
    }
    let old = config.lock().clone();
    if old.studio {
        return Err("请切回经典表盘再编辑此设置".into());
    }
    new.studio = false;
    new.media_path = new.media_path.filter(|p| !p.trim().is_empty());
    new.media_kind = new
        .media_path
        .as_deref()
        .map_or(MediaKind::Builtin, detect_media_kind);

    let changed = old.media_kind != new.media_kind
        || old.media_path != new.media_path
        || (new.media_kind == MediaKind::Builtin && old.builtin_theme != new.builtin_theme);
    let animated = matches!(new.media_kind, MediaKind::Video | MediaKind::Gif);
    let media = if changed {
        Some(prepare(&new)?)
    } else if pending_media || (new.pushing && !old.pushing && new.media_path.is_some()) {
        Some(classic_restore(&mut new))
    } else if new.pushing
        && animated
        && (new.fps != old.fps || (new.fps > 0 && !compositor.lock().playing()))
    {
        Some(prepare(&new)?)
    } else {
        None
    };
    write_classic_config(path, &new)?;
    let mut current = config.lock();
    if let Some(media) = media {
        compositor.lock().replace_media(media);
    } else if !new.pushing {
        compositor.lock().retain_first_frame();
    }
    *current = new;
    publish();
    Ok(())
}

#[test]
fn classic_persistence_failure_keeps_the_previous_background_and_settings() {
    let root = std::env::temp_dir().join(format!("vk-classic-test-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let path = root.join("config.json");
    let old = DisplayConfig::default();
    write_classic_config(&path, &old).unwrap();
    let mut new = old.clone();
    new.brightness = 50;
    std::fs::create_dir(path.with_extension("json.tmp")).unwrap();
    let old = Mutex::new(old);
    let comp = Mutex::new(FrameCompositor::new(&Default::default()));
    assert!(commit_classic(&path, &old, &comp, new, false, || {}).is_err());
    assert_eq!(old.lock().brightness, 88);
    assert_eq!(read_classic_config(&path).unwrap().brightness, 88);
    std::fs::remove_dir(path.with_extension("json.tmp")).unwrap();
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(root).unwrap();
}

#[test]
fn paused_media_and_failed_replacements_preserve_previous_settings() {
    let root = std::env::temp_dir().join(format!("vk-classic-media-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let config_path = root.join("config.json");
    let video = root.join("bands.mp4");
    std::fs::write(&video, include_bytes!("../tests/fixtures/bands.mp4")).unwrap();
    let cfg = Mutex::new(DisplayConfig::default());
    let comp = Mutex::new(FrameCompositor::new(&Default::default()));
    let apply = |new| commit_classic(&config_path, &cfg, &comp, new, false, || {});
    let mut new = cfg.lock().clone();
    new.media_path = video.to_str().map(str::to_owned);
    new.pushing = false;
    apply(new.clone()).unwrap();
    assert!(!comp.lock().playing());
    assert_eq!(
        read_classic_config(&config_path).unwrap().media_path,
        new.media_path
    );
    new.pushing = true;
    apply(new.clone()).unwrap();
    assert!(comp.lock().playing());

    let mut broken = new.clone();
    let bad = root.join("broken.gif");
    std::fs::write(&bad, b"broken GIF").unwrap();
    broken.media_path = bad.to_str().map(str::to_owned);
    assert!(apply(broken).is_err());
    assert!(comp.lock().playing());
    assert_eq!(
        read_classic_config(&config_path).unwrap().media_path,
        new.media_path
    );
    new.brightness = 49;
    apply(new.clone()).unwrap();
    assert_eq!(read_classic_config(&config_path).unwrap().brightness, 49);

    new.pushing = false;
    apply(new.clone()).unwrap();
    assert!(!comp.lock().playing());
    std::fs::remove_file(video).unwrap();
    new.pushing = true;
    apply(new).unwrap();
    assert!(comp.lock().playback_error.is_some());
    assert_eq!(cfg.lock().media_kind, MediaKind::Builtin);
    assert!(read_classic_config(&config_path)
        .unwrap()
        .media_path
        .is_none());
    std::fs::remove_file(bad).unwrap();
    std::fs::remove_file(config_path).unwrap();
    std::fs::remove_dir(root).unwrap();
}

#[test]
fn returning_to_classic_does_not_commit_a_stale_editor_or_reset_its_groups() {
    let mut cfg = DisplayConfig {
        studio: true,
        pushing: true,
        media_kind: MediaKind::Gif,
        media_path: Some("missing-classic-test-file.gif".into()),
        ..Default::default()
    };
    cfg.classic_media.cpu.position = Some([42, 63]);
    let locked = Mutex::new(cfg.clone());
    let comp = Mutex::new(FrameCompositor::new(&cfg.builtin_theme));
    assert!(commit_classic(
        Path::new(""),
        &locked,
        &comp,
        DisplayConfig::default(),
        false,
        || {}
    )
    .is_err());
    assert!(locked.lock().studio);
    cfg.studio = false;
    comp.lock().replace_media(classic_restore(&mut cfg));
    assert_eq!(cfg.media_kind, MediaKind::Builtin);
    assert_eq!(cfg.classic_media.cpu.position, Some([42, 63]));
    assert!(comp.lock().playback_error.is_some());
}
