mod desktop;
mod device;
pub mod driver;
mod meters;
mod motion;
mod pointer;
mod protocol;

pub use device::device_name;
use device::Panel;
use protocol::{Profile, Result, Stream, Wire};

pub fn command(arg: &str) -> Result<String> {
    match arg {
        "--vk03-inventory" => device::inventory(),
        "--vk03-defaults" => {
            serde_json::to_string_pretty(&FrontConfig::default()).map_err(|e| e.to_string())
        }
        "--vk03-probe" => {
            let (mut panel, profile) = Panel::open(false)?;
            let (port, gate) = if profile == Profile::Port5 {
                (5, 0xf507)
            } else {
                (6, 0xf005)
            };
            let value = panel.read(gate)?;
            Ok(format!("MS912C B7 16 0A · port {port} · MI_03 Bulk OUT 04 · {gate:04X}={value:02X}。未初始化、未推屏。"))
        }
        "--vk03-test" => {
            let rgba = pattern();
            let (mut panel, profile) = Panel::open(true)?;
            let mut stream = Stream::new(profile);
            for _ in 0..3 {
                stream.push(&mut panel, &rgba)?;
            }
            Ok("测试图已发送 3 帧，已释放接口。请目视核对左红、中绿、右蓝，白条在上。".into())
        }
        _ => Err("未知前屏命令，未打开任何设备".into()),
    }
}

fn pattern() -> Vec<u8> {
    let mut bytes = Vec::with_capacity(protocol::WIDTH * protocol::HEIGHT * 4);
    for y in 0..protocol::HEIGHT {
        for x in 0..protocol::WIDTH {
            bytes.extend_from_slice(if y < 24 {
                &[255, 255, 255, 255]
            } else if x < 320 {
                &[230, 30, 30, 255]
            } else if x < 640 {
                &[30, 220, 30, 255]
            } else {
                &[30, 30, 235, 255]
            });
        }
    }
    bytes
}

pub fn mode(mut args: impl Iterator<Item = String>) -> Option<String> {
    args.find(|arg| arg.starts_with("--vk03"))
}

mod groups;
mod icons;
pub mod installed;
pub mod launch;
mod layout;
pub(crate) mod media;
pub mod projects;
mod system_actions;
mod system_keys;
pub mod themes;
mod touch;
mod wheel;
mod widgets;
use crate::SharedEngine;
use layout::{Canvas, FrontConfig};
pub use layout::{Metric, Widget};
use parking_lot::Mutex;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};
use tauri::State;
pub use widgets::rate;

#[derive(Clone, serde::Serialize)]
pub struct FrontStatus {
    pub cfg: FrontConfig,
    pub device_name: String,
    pub frames: u64,
    pub revision: u64,
    pub sent_revision: Option<u64>,
    pub connected: bool,
    pub error: Option<String>,
    pub touch_error: Option<String>,
    pub launch_error: Option<String>,
    pub focus: bool,
    // Runtime only. An empty description means Windows is connecting.
    pub desktop: Option<String>,
    pub desktop_hz: Option<u32>,
    pub desktop_waiting: bool,
    pub desktop_options: desktop::Options,
    pub desktop_idle: bool,
    pub desktop_touch: pointer::Mode,
    pub calibration_step: usize,
    pub desktop_error: Option<String>,
}

impl FrontStatus {
    fn sent(&mut self, revision: u64) {
        self.frames += 1;
        if self.revision == revision && self.cfg.enabled {
            self.sent_revision = Some(revision);
        }
    }

    fn needs_board_fans(&self) -> bool {
        (self.desktop.is_none() || self.desktop_waiting)
            && !self.cfg.background_only
            && self.cfg.widgets.iter().any(|w| {
                w.alpha > 0
                    && (w.metric == Metric::CpuFan || w.parts.contains(&Metric::CpuFan))
                    && w.sources
                        .get(&Metric::CpuFan)
                        .is_none_or(|id| crate::telemetry::sensors::board_header(id).is_some())
            })
    }

    fn bridge_active(&self) -> bool {
        self.connected
            && self.cfg.enabled
            && !self.cfg.square
            && !self.desktop_waiting
            && self.desktop.as_ref().is_some_and(|s| !s.is_empty())
            && matches!(
                self.desktop_touch,
                pointer::Mode::Calibrating | pointer::Mode::Windows
            )
    }
    fn local_touch(&self) -> bool {
        (self.desktop.is_none() || self.desktop_waiting)
            && !self.cfg.square
            && self.cfg.enabled
            && self.connected
            && self.cfg.touch
            && !self.cfg.background_only
    }
}

pub fn square_frame(rgba: &[u8], swap: bool) -> Result<Vec<u8>> {
    use crate::usb_display::FRAME_BYTES;
    if rgba.len() != FRAME_BYTES * 2 {
        return Err("方屏需要 480×480 帧".into());
    }
    let mut bytes = Vec::with_capacity(FRAME_BYTES);
    for pixel in rgba.chunks_exact(4) {
        let (r, b) = if swap {
            (pixel[2], pixel[0])
        } else {
            (pixel[0], pixel[2])
        };
        let value = (u16::from(r >> 3) << 11) | (u16::from(pixel[1] >> 2) << 5) | u16::from(b >> 3);
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    Ok(bytes)
}

struct Scene {
    status: FrontStatus,
    canvas: Option<Canvas>,
    preview: Option<Arc<Vec<u8>>>,
    wheel: Option<wheel::Overlay>,
    progress: Option<touch::TapProgress>,
    flash: Option<touch::Feedback>,
    touch_dirty: bool,
    output: Option<desktop::Output>,
    calibration: pointer::Calibration,
}

impl Scene {
    fn invalidate(&mut self) {
        self.status.revision += 1;
        self.status.sent_revision = None;
        self.preview = None;
    }

    fn disconnect(&mut self) {
        if self.status.connected {
            self.invalidate();
            self.status.connected = false;
        }
        self.wheel = None;
        self.progress = None;
        self.flash = None;
    }

    fn transfer_failed(&mut self, revision: u64) -> bool {
        let current = self.status.revision == revision;
        if current && self.status.desktop.is_some() {
            self.change_desktop(false, None);
        }
        self.disconnect();
        current
    }

    fn accepts_input(&self) -> bool {
        self.status.connected
            && self.preview.is_some()
            && self.status.sent_revision == Some(self.status.revision)
    }

    fn desktop_frame(&self, rgba: Option<Vec<u8>>) -> Option<Arc<Vec<u8>>> {
        // Keep-alives reuse the already scaled frame. A brightness edit invalidates
        // preview and forces a fresh, unmodified read from the capture surface.
        rgba.map(|mut pixels| {
            layout::apply_brightness(&mut pixels, self.status.cfg.brightness);
            Arc::new(pixels)
        })
        .or_else(|| self.preview.clone())
    }

    fn projection(&mut self, active: bool) {
        if self.status.desktop_waiting == active {
            if self.status.desktop_touch == pointer::Mode::Calibrating {
                self.status.desktop_touch = pointer::Mode::Off;
                self.calibration = Default::default();
            }
            self.status.desktop_waiting = !active;
            self.status.desktop_hz = None;
            self.output = None;
            self.wheel = None;
            self.progress = None;
            self.flash = None;
            self.invalidate();
        }
    }

    fn change_desktop(&mut self, on: bool, error: Option<String>) {
        self.status.desktop_touch = pointer::Mode::Off;
        self.calibration = Default::default();
        self.status.desktop = on.then(String::new);
        self.status.desktop_hz = None;
        self.status.desktop_waiting = false;
        self.status.desktop_idle = false;
        self.output = None;
        self.status.desktop_error = error;
        self.wheel = None;
        self.progress = None;
        self.flash = None;
        self.invalidate();
    }
}

pub struct Front {
    scene: Mutex<Scene>,
    draft: Mutex<Option<media::Draft>>,
    editing: Mutex<()>,
    stop_requested: AtomicBool,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
    reader: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl Front {
    fn crop_preview(&self, view: media::View, data: &crate::TelemetrySnapshot) -> Result<Vec<u8>> {
        if !view.valid() {
            return Err("取景范围无效".into());
        }
        let mut draft = self.draft.lock();
        let (mut cfg, revision) = {
            let scene = self.scene.lock();
            if scene.status.desktop.is_some() && !scene.status.desktop_waiting {
                return Err("请先退出扩展桌面再取景".into());
            }
            (scene.status.cfg.clone(), scene.status.revision)
        };
        let source = cfg.background.as_deref().ok_or("请先选择背景素材")?;
        if draft.as_ref().is_none_or(|d| d.revision != revision) {
            draft.take();
            *draft = Some(media::Draft::open(source, cfg.fps, revision)?);
        }
        cfg.view = view;
        let ((w, h), background) = draft.as_mut().unwrap().project(view, cfg.dimensions())?;
        let scene = self.scene.lock();
        if scene.status.revision != revision {
            draft.take();
            return Err("画面已改变，请重新取景".into());
        }
        let canvas = scene.canvas.as_ref().ok_or("画布不可用")?;
        let pixels = canvas.compose_background(background, &cfg, data, None);
        let mut frame = Vec::with_capacity(8 + pixels.len());
        frame.extend_from_slice(&w.to_le_bytes());
        frame.extend_from_slice(&h.to_le_bytes());
        frame.extend_from_slice(&pixels);
        Ok(frame)
    }

    fn clear_draft(&self, expired_only: bool) {
        if let Some(mut slot) = self.draft.try_lock() {
            if !expired_only || slot.as_ref().is_some_and(media::Draft::expired) {
                slot.take();
            }
        }
    }

    pub fn new(mode: Option<&str>) -> Self {
        let mut cfg: FrontConfig = std::fs::read(layout::settings_path())
            .ok()
            .and_then(|s| serde_json::from_slice(&s).ok())
            .filter(|c: &FrontConfig| !c.square && c.validate().is_ok())
            .unwrap_or_default();
        if mode == Some("--vk03-live") {
            cfg.enabled = true;
        }
        let front = Self::from_config(cfg, mode.is_some(), true);
        if mode == Some("--vk03-desktop") {
            let mut scene = front.scene.lock();
            if scene.status.cfg.enabled {
                scene.change_desktop(true, None);
            }
        }
        front
    }

    fn from_config(mut cfg: FrontConfig, focus: bool, initialize: bool) -> Self {
        themes::recover_theme(&mut cfg);
        let options = if cfg.square {
            desktop::Options::default()
        } else {
            desktop_options()
        };
        let name = device_name(!cfg.square);
        let mut error = None;
        let canvas = if !initialize {
            None
        } else {
            match Canvas::new(&cfg) {
                Ok(c) => Some(c),
                Err(e) => {
                    error = Some(e);
                    cfg.enabled = false;
                    cfg.background = None;
                    Canvas::new(&cfg).ok()
                }
            }
        };
        Self {
            scene: Mutex::new(Scene {
                status: FrontStatus {
                    cfg,
                    device_name: name,
                    frames: 0,
                    revision: 1,
                    sent_revision: None,
                    connected: false,
                    error,
                    touch_error: None,
                    launch_error: None,
                    desktop: None,
                    desktop_hz: None,
                    desktop_waiting: false,
                    desktop_options: options,
                    desktop_idle: false,
                    desktop_touch: pointer::Mode::Off,
                    calibration_step: 0,
                    desktop_error: None,
                    focus,
                },
                canvas,
                preview: None,
                wheel: None,
                progress: None,
                flash: None,
                touch_dirty: false,
                output: None,
                calibration: Default::default(),
            }),
            editing: Mutex::new(()),
            draft: Mutex::new(None),
            stop_requested: AtomicBool::new(false),
            thread: Mutex::new(None),
            reader: Mutex::new(None),
        }
    }

    pub fn load_square(classic: &crate::DisplayConfig) -> Self {
        let defaults = FrontConfig::square();
        let mut cfg = std::fs::read(defaults.path())
            .ok()
            .and_then(|bytes| serde_json::from_slice::<FrontConfig>(&bytes).ok())
            .filter(|c| c.square && c.validate().is_ok())
            .unwrap_or_else(|| FrontConfig {
                brightness: classic.brightness.clamp(10, 100),
                background: classic.media_path.clone(),
                ..defaults
            });
        cfg.enabled = classic.studio && classic.pushing;
        cfg.sleep_off = classic.sleep_off;
        Self::from_config(cfg, false, classic.studio)
    }

    pub fn set_active(&self, active: bool, has_desktop: bool) -> Result<()> {
        let _edit = self.editing.lock();
        let scene = self.scene.lock();
        if has_desktop != scene.status.desktop.is_some() {
            return Err("副屏状态已改变，请重新选择托盘操作".into());
        }
        let mut cfg = scene.status.cfg.clone();
        drop(scene);
        cfg.enabled = active;
        self.apply_locked(cfg, false, FrontConfig::save)
    }

    pub(crate) fn tray_state(&self) -> (bool, bool) {
        let scene = self.scene.lock();
        (scene.status.cfg.enabled, scene.status.desktop.is_some())
    }

    pub(crate) fn monitor_requested(&self) -> bool {
        // Also reclaim abandoned drag sessions when the control window closes.
        self.clear_draft(true);
        let scene = self.scene.lock();
        let s = &scene.status;
        s.cfg.enabled
            && (s.desktop.is_none() || s.desktop_waiting)
            && !s.cfg.background_only
            && !s.cfg.widgets.is_empty()
    }

    pub(crate) fn reset_output(&self) {
        let mut scene = self.scene.lock();
        if scene.preview.is_some() || scene.status.sent_revision.is_some() {
            scene.invalidate();
        }
    }

    fn set_desktop(&self, enabled: bool) -> Result<()> {
        let _edit = self.editing.lock();
        let mut scene = self.scene.lock();
        if scene.status.cfg.square {
            return Err("扩展桌面仅适用于 MCVKC03".into());
        }
        if enabled && (!scene.status.cfg.enabled || !scene.status.connected) {
            return Err("请先启用并连接 MCVKC03".into());
        }
        if enabled != scene.status.desktop.is_some() {
            scene.change_desktop(enabled, None);
            drop(scene);
            self.wake();
        }
        Ok(())
    }

    pub fn sleep_off(&self) -> bool {
        let scene = self.scene.lock();
        scene.status.cfg.enabled && scene.status.cfg.sleep_off
    }
    pub fn wake(&self) {
        if let Some(worker) = self.thread.lock().as_ref() {
            worker.thread().unpark();
        }
    }

    // Returned bytes are the same RGBA image the editor previews, packed only at the USB boundary.
    pub fn square_next(
        &self,
        data: &crate::TelemetrySnapshot,
        dirty: bool,
        swap: bool,
    ) -> Result<(Vec<u8>, Duration, u64)> {
        let mut scene = self.scene.lock();
        let cfg = scene.status.cfg.clone();
        let canvas = scene.canvas.as_mut().ok_or("方屏画布不可用")?;
        if !dirty && canvas.animated() {
            if let Err(e) = canvas.advance(Duration::from_millis(4)) {
                canvas.pause();
                scene.status.error = Some(e.clone());
                return Err(e);
            }
        }
        let start = Instant::now();
        let frame = canvas.output_frame(&cfg, data, None, start);
        let period = canvas.period(&cfg, start);
        let bytes = square_frame(&frame, swap)?;
        scene.preview = Some(Arc::new(frame));
        Ok((bytes, period, scene.status.revision))
    }

    pub fn sent(&self, revision: u64) {
        self.scene.lock().status.sent(revision);
    }

    pub fn wants_board_fans(&self) -> bool {
        let scene = self.scene.lock();
        scene.status.cfg.enabled && scene.status.needs_board_fans()
    }

    pub fn wants_audio_state(&self) -> bool {
        let scene = self.scene.lock();
        let state = &scene.status;
        (state.desktop.is_none() || state.desktop_waiting)
            && state.cfg.enabled
            && !state.cfg.background_only
            && state
                .cfg
                .widgets
                .iter()
                .any(|w| w.metric == Metric::SystemKeys && w.alpha > 0 && w.show_text)
    }

    pub fn wants_track(&self) -> bool {
        let scene = self.scene.lock();
        let cfg = &scene.status.cfg;
        cfg.enabled
            && (scene.status.desktop.is_none() || scene.status.desktop_waiting)
            && !cfg.background_only
            && cfg.widgets.iter().any(|w| {
                w.alpha > 0
                    && matches!(
                        w.metric,
                        layout::Metric::Track
                            | layout::Metric::Artist
                            | layout::Metric::Album
                            | layout::Metric::Progress
                            | layout::Metric::PlayerGroup
                            | layout::Metric::Music
                    )
            })
    }
    pub fn shutdown(&self) {
        self.stop_requested.store(true, Ordering::Release);
        let worker = self.thread.lock().take();
        if let Some(worker) = worker {
            worker.thread().unpark();
            let _ = worker.join();
        }
        let reader = self.reader.lock().take();
        if let Some(reader) = reader {
            reader.thread().unpark();
            let _ = reader.join();
        }
        self.scene.lock().canvas.take();
    }

    fn apply(&self, cfg: FrontConfig) -> Result<()> {
        let _edit = self.editing.lock();
        self.apply_locked(cfg, false, FrontConfig::save)
    }

    fn apply_locked(
        &self,
        mut cfg: FrontConfig,
        recover_media: bool,
        persist: impl FnOnce(&FrontConfig) -> Result<()>,
    ) -> Result<()> {
        cfg.validate()?;
        let (replace, bindings_changed) = {
            let scene = self.scene.lock();
            let old = &scene.status.cfg;
            if old.square != cfg.square {
                return Err("方案与目标屏幕不匹配".into());
            }
            let replace = recover_media
                || old.background != cfg.background
                || old.theme != cfg.theme
                || old.theme_motion != cfg.theme_motion
                || old.view != cfg.view
                || old.fps != cfg.fps
                || scene.canvas.is_none()
                || (cfg.enabled
                    && cfg.background.as_deref().is_some_and(media::animated)
                    && !scene.canvas.as_ref().is_some_and(Canvas::animated));
            (replace, !icons::targets(old).eq(icons::targets(&cfg)))
        };
        // Decode the first frame before committing, without blocking either running display.
        let mut warning = None;
        let next = if replace {
            Some(match Canvas::new(&cfg) {
                Err(error) if recover_media && cfg.background.is_some() => {
                    cfg.background = None;
                    warning = Some(format!("原背景不可用，已恢复纯色：{error}"));
                    Canvas::new(&cfg)?
                }
                result => result?,
            })
        } else {
            None
        };
        let icons = (!replace && bindings_changed).then(|| icons::Icons::load(&cfg));
        // Square writes are serialized by square_edit; keep file I/O away from
        // the display worker. On the front screen touch can also save settings.
        let mut scene = if cfg.square {
            persist(&cfg)?;
            self.scene.lock()
        } else {
            let scene = self.scene.lock();
            persist(&cfg)?;
            scene
        };
        if next.is_some() {
            scene.canvas = next;
        }
        if let (Some(canvas), Some(icons)) = (scene.canvas.as_mut(), icons) {
            canvas.icons = icons;
        }
        if !cfg.enabled {
            scene.change_desktop(false, None);
            if let Some(c) = scene.canvas.as_mut() {
                c.pause();
            }
        }
        scene.invalidate();
        if scene.status.cfg.touch != cfg.touch {
            scene.status.touch_error = None;
        }
        scene.wheel = None;
        scene.progress = None;
        scene.flash = None;
        if let Some(canvas) = scene.canvas.as_mut() {
            canvas.progress = None;
            canvas.flash = None;
        }
        scene.status.launch_error = None;
        scene.status.cfg = cfg;
        scene.status.error = warning;
        drop(scene);
        self.clear_draft(false);
        if let Some(handle) = self.thread.lock().as_ref() {
            handle.thread().unpark();
        }
        Ok(())
    }
}

mod output;
pub use output::spawn;

pub(crate) fn audio_state() -> [Option<bool>; 2] {
    system_actions::audio_state()
}

#[tauri::command]
pub fn front_desktop_touch(engine: State<'_, Arc<SharedEngine>>, enabled: bool) -> Result<()> {
    let f = &engine.front;
    let mut scene = f.scene.lock();
    let mode = if enabled {
        let d = scene.output.as_ref().ok_or("请先连接扩展桌面")?;
        if pointer::native(d)? {
            if d.display_angle(scene.status.desktop_options.angle) != 0 {
                return Err("旋转时请在 Windows 中校准原生触摸映射，Lite 不重复转发触点".into());
            }
            pointer::Mode::Native
        } else {
            pointer::Mode::Calibrating
        }
    } else {
        pointer::Mode::Off
    };
    scene.status.desktop_touch = mode;
    scene.calibration = Default::default();
    scene.status.calibration_step = 0;
    scene.status.touch_error = None;
    scene.invalidate();
    drop(scene);
    f.wake();
    Ok(())
}

#[tauri::command]
pub fn front_desktop_options(
    engine: State<'_, Arc<SharedEngine>>,
    options: desktop::Options,
) -> Result<()> {
    options.validate()?;
    let f = &engine.front;
    let mut scene = f.scene.lock();
    if scene.status.desktop.is_none()
        || scene.status.desktop_waiting
        || scene.status.desktop_touch == pointer::Mode::Calibrating
    {
        return Err("请在扩展桌面连接成功并完成校准后调整".into());
    }
    if options.angle != 0 && scene.status.desktop_touch == pointer::Mode::Native {
        return Err("Windows 已直接控制触摸，无法自动旋转系统原生触点".into());
    }
    projects::atomic_write(
        &layout::settings_path().with_file_name("desktop.json"),
        &serde_json::to_vec(&options).map_err(|e| e.to_string())?,
    )?;
    if scene.status.desktop_options.angle != options.angle
        || scene.status.desktop_options.size() != options.size()
    {
        scene.preview = None;
        scene.output = None;
        scene.status.desktop = Some(String::new());
        scene.status.desktop_hz = None;
    }
    scene.status.desktop_options = options;
    scene.invalidate();
    drop(scene);
    f.wake();
    Ok(())
}

fn desktop_options() -> desktop::Options {
    std::fs::read(layout::settings_path().with_file_name("desktop.json"))
        .ok()
        .and_then(|s| desktop::Options::decode(&s))
        .unwrap_or_default()
}

#[tauri::command]
pub fn front_desktop(engine: State<'_, Arc<SharedEngine>>, enabled: bool) -> Result<()> {
    engine.front.set_desktop(enabled)
}

#[tauri::command]
pub fn front_inventory() -> Result<String> {
    device::inventory()
}

#[tauri::command]
pub fn front_status(engine: State<'_, Arc<SharedEngine>>, square: Option<bool>) -> FrontStatus {
    if square != Some(true) {
        return engine.front.scene.lock().status.clone();
    }
    let mut s = engine.square.scene.lock().status.clone();
    let device = engine.device.lock().clone();
    let cfg = engine.config.lock().clone();
    s.device_name = device.device_name;
    s.connected = device.connected;
    if !s.connected || !cfg.studio || !cfg.pushing {
        s.sent_revision = None;
    }
    s.cfg.enabled = cfg.pushing;
    s.cfg.sleep_off = cfg.sleep_off;
    s.error = s.error.or(device.error);
    s
}

#[tauri::command]
pub fn front_defaults(square: Option<bool>) -> FrontConfig {
    if square == Some(true) {
        FrontConfig::square()
    } else {
        FrontConfig::default()
    }
}

mod studio;
use studio::commit_studio;
pub(crate) use studio::toggle_square_studio;

#[tauri::command]
pub async fn square_mode(engine: State<'_, Arc<SharedEngine>>, studio: bool) -> Result<()> {
    let e = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _edit = e.square_edit.lock();
        let mut next = e.config.lock().clone();
        if next.studio == studio {
            return Ok(());
        }
        if studio {
            let mut cfg = e.square.scene.lock().status.cfg.clone();
            cfg.enabled = next.pushing;
            cfg.sleep_off = next.sleep_off;
            if !cfg.path().is_file() {
                cfg.brightness = next.brightness.clamp(10, 100);
                cfg.background = next.media_path.clone();
            }
            return commit_studio(&e, cfg, true);
        }

        // config.json owns mode and power. Leave inactive studio preferences
        // untouched; load_square always restores enabled/sleep from config.json.
        next.studio = false;
        let classic = crate::classic_restore(&mut next);
        crate::save_persisted_config(&next)?;
        e.square.clear_draft(false);
        {
            let mut scene = e.square.scene.lock();
            scene.status.cfg.enabled = false;
            scene.invalidate();
            if let Some(canvas) = scene.canvas.as_mut() {
                canvas.pause();
            }
        }
        let mut display = e.config.lock();
        e.compositor.lock().replace_media(classic);
        *display = next;
        e.changed_classic();
        *e.config_warning.lock() = None;
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn front_apply(
    engine: State<'_, Arc<SharedEngine>>,
    cfg: FrontConfig,
    square: Option<bool>,
) -> Result<()> {
    let e = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        if square != Some(true) {
            return e.front.apply(cfg);
        }
        let _edit = e.square_edit.lock();
        commit_studio(&e, cfg, false)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn front_icon(engine: State<'_, Arc<SharedEngine>>, target: String) -> tauri::ipc::Response {
    // Only return pixels already loaded for an approved on-screen binding.
    let scene = engine.front.scene.lock();
    let pixels = scene
        .canvas
        .as_ref()
        .and_then(|c| c.icons.get(&target))
        .map(|image| image.as_raw().clone())
        .unwrap_or_default();
    tauri::ipc::Response::new(pixels)
}

#[tauri::command]
pub async fn front_preview(
    engine: State<'_, Arc<SharedEngine>>,
    square: Option<bool>,
    wheel: Option<usize>,
    draft_view: Option<media::View>,
) -> Result<tauri::ipc::Response> {
    if let Some(view) = draft_view {
        let e = engine.inner().clone();
        return tauri::async_runtime::spawn_blocking(move || {
            let panel = if square == Some(true) {
                &e.square
            } else {
                &e.front
            };
            let snapshot = e.telemetry.lock().clone();
            panel
                .crop_preview(view, &snapshot)
                .map(tauri::ipc::Response::new)
        })
        .await
        .map_err(|e| e.to_string())?;
    }
    let panel = if square == Some(true) {
        &engine.square
    } else {
        &engine.front
    };
    panel.clear_draft(false);
    let scene = panel.scene.lock();
    if scene.status.cfg.enabled
        && (wheel.is_none() || (scene.status.desktop.is_some() && !scene.status.desktop_waiting))
    {
        if let Some(frame) = &scene.preview {
            return Ok(tauri::ipc::Response::new((**frame).clone()));
        }
    }
    let canvas = scene.canvas.as_ref().ok_or("字体不可用")?;
    if !scene.status.cfg.enabled && scene.status.needs_board_fans() {
        *engine.fan_request.lock() = Some(Instant::now());
    }
    let data = engine.telemetry.lock().clone();
    Ok(tauri::ipc::Response::new(canvas.compose(
        &scene.status.cfg,
        &data,
        wheel.map(|index| wheel::Overlay {
            index,
            chosen: None,
        }),
    )))
}

#[cfg(test)]
mod mode_tests;

#[test]
#[ignore = "Read-only. Requires both local Windows device names in the environment."]
fn reports_windows_names_for_both_devices() {
    assert_eq!(device_name(false), std::env::var("A005_NAME").unwrap());
    assert_eq!(device_name(true), std::env::var("VK03_NAME").unwrap());
}

#[test]
#[ignore = "Temporarily extends Windows and writes to both LCDs. Requires an isolated copy of enabled configs, staged driver and elevation."]
fn desktop_stays_active_and_returns_to_monitoring() {
    use std::{path::PathBuf, thread::sleep};
    let root = PathBuf::from(std::env::var("VK03_TEST_MEDIA").expect("requires VK03_TEST_MEDIA"));
    assert_eq!(
        PathBuf::from(std::env::var("LOCALAPPDATA").unwrap()),
        root.join("isolated")
    );
    let _instance =
        crate::acquire_single_instance_mutex().expect("VK-Cool Lite is already running");
    let engine = Arc::new(SharedEngine::new(Some("--vk03-desktop")));
    let f = &engine.front;
    f.scene.lock().status.cfg.touch = false;
    let original = f.scene.lock().status.cfg.clone();
    let cooler = serde_json::to_vec(&*engine.config.lock()).unwrap();
    assert!(original.enabled && engine.config.lock().pushing);
    crate::spawn_initial_media_restore(engine.clone());
    crate::spawn_engine_loop(engine.clone());
    spawn(engine.clone());
    let start = Instant::now();
    let mut last_report = None;
    let mut live = false;
    let mut last_change = Instant::now();
    let mut previous = 0;
    while start.elapsed() < Duration::from_secs(110) {
        sleep(Duration::from_millis(100));
        let s = f.scene.lock().status.clone();
        let active = s.desktop.as_ref().is_some_and(|msg| !msg.is_empty());
        if previous != s.frames {
            previous = s.frames;
            last_change = Instant::now();
        }
        if last_report != Some(start.elapsed().as_secs() / 5)
            || s.desktop.is_none()
            || active != live
        {
            last_report = Some(start.elapsed().as_secs() / 5);
            println!("t={:.2}s desktop={:?} usb={} frames={} last={:.1}s capture_error={:?} usb_error={:?} cooler={}",
                start.elapsed().as_secs_f32(), s.desktop,s.connected,s.frames,last_change.elapsed().as_secs_f32(),
                s.desktop_error,s.error,engine.device.lock().connected);
        }
        assert!(s.desktop.is_some(), "lost extension");
        if live || start.elapsed() > Duration::from_secs(15) {
            assert!(active && s.connected && s.error.is_none());
            assert!(
                last_change.elapsed() < Duration::from_secs(3),
                "USB refresh stalled"
            );
        }
        live |= active;
    }
    assert!(live && previous > 1);
    f.set_desktop(false).unwrap();
    sleep(Duration::from_secs(3));
    let s = f.scene.lock().status.clone();
    assert!(s.desktop.is_none() && s.connected && s.frames > previous);
    assert_eq!(original, s.cfg);
    assert!(engine.device.lock().connected);
    assert_eq!(cooler, serde_json::to_vec(&*engine.config.lock()).unwrap());
    f.shutdown();
    engine.force_quit.store(true, Ordering::Release);
    sleep(Duration::from_millis(400));
}

#[test]
#[ignore = "Writes to both physical devices. Run explicitly in a separate test process with an isolated config directory."]
fn dual_panel_playback_smoke() {
    use std::{path::PathBuf, thread::sleep};
    let root = PathBuf::from(std::env::var("VK03_TEST_MEDIA").expect("requires VK03_TEST_MEDIA"));
    assert_eq!(
        PathBuf::from(std::env::var("LOCALAPPDATA").unwrap()),
        root.join("isolated")
    );
    let _instance =
        crate::acquire_single_instance_mutex().expect("VK-Cool Lite is already running");
    let engine = Arc::new(SharedEngine::new(None));
    let cooler = serde_json::to_vec(&*engine.config.lock()).unwrap();
    crate::spawn_initial_media_restore(engine.clone());
    crate::spawn_engine_loop(engine.clone());
    spawn(engine.clone());
    let f = &engine.front;
    let mut cfg = FrontConfig {
        enabled: true,
        ..Default::default()
    };
    for (ext, fps) in [("mp4", 15), ("gif", 30)] {
        cfg.background = Some(
            root.join(format!("Tide.{ext}"))
                .to_string_lossy()
                .into_owned(),
        );
        cfg.fps = fps;
        f.apply(cfg.clone()).unwrap();
        sleep(Duration::from_secs(2));
        let before = f.scene.lock().status.frames;
        let t = Instant::now();
        sleep(Duration::from_secs(if ext == "mp4" { 10 } else { 6 }));
        let elapsed = t.elapsed().as_secs_f32();
        let s = f.scene.lock().status.clone();
        println!(
            "{ext}: {} frames in {elapsed:.2}s, {:.2} fps, error {:?}",
            s.frames - before,
            (s.frames - before) as f32 / elapsed,
            s.error
        );
        assert!(s.connected && s.error.is_none() && s.frames > before + 30);
        assert!(!s.cfg.touch);
        assert!(engine.device.lock().connected);
        assert_eq!(cooler, serde_json::to_vec(&*engine.config.lock()).unwrap());
        let frame = f.scene.lock().preview.as_ref().unwrap().clone();
        image::save_buffer(
            root.join(format!("frame-{ext}.png")),
            &frame,
            960,
            360,
            image::ColorType::Rgba8,
        )
        .unwrap();
        let mut bad = cfg.clone();
        bad.background = Some(root.join("missing.mp4").to_string_lossy().into_owned());
        assert!(f.apply(bad).is_err());
        assert_eq!(cfg, f.scene.lock().status.cfg);
        cfg.enabled = false;
        f.apply(cfg.clone()).unwrap();
        sleep(Duration::from_millis(400));
        assert!(!f.scene.lock().status.connected);
        assert!(engine.device.lock().connected);
        cfg.enabled = true;
    }
    f.shutdown();
    engine.force_quit.store(true, Ordering::Release);
    sleep(Duration::from_millis(400));
}

#[test]
fn recovery_is_opt_in_capped_and_cancelled_by_pause() {
    let mut cfg = FrontConfig {
        enabled: true,
        ..Default::default()
    };
    assert_eq!(cfg.retry_delay(0), None);
    cfg.reconnect = true;
    assert_eq!(cfg.retry_delay(0), Some(Duration::from_secs(2)));
    assert_eq!(cfg.retry_delay(2), Some(Duration::from_secs(15)));
    assert_eq!(cfg.retry_delay(3), None);
    cfg.enabled = false;
    assert_eq!(cfg.retry_delay(1), None);
}
