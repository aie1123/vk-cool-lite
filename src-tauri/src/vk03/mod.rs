mod desktop;
mod device;
pub mod driver;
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
mod media;
pub mod projects;
pub mod themes;
mod system_actions;
mod system_keys;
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
    pub connected: bool,
    pub error: Option<String>,
    pub touch_error: Option<String>,
    pub launch_error: Option<String>,
    pub focus: bool,
    // Runtime only. An empty description means Windows is connecting.
    pub desktop: Option<String>,
    pub desktop_waiting: bool,
    pub desktop_options: desktop::Options,
    pub desktop_idle: bool,
    pub desktop_touch: pointer::Mode,
    pub calibration_step: usize,
    pub desktop_error: Option<String>,
}

impl FrontStatus {
    fn needs_board_fans(&self) -> bool {
        (self.desktop.is_none() || self.desktop_waiting)
            && !self.cfg.background_only
            && self.cfg.widgets.iter().any(|w| {
                w.alpha > 0
                    && (w.metric == Metric::CpuFan || w.parts.contains(&Metric::CpuFan))
                    && w.sources.get(&Metric::CpuFan).is_none_or(|id| {
                        crate::telemetry::sensors::board_header(id).is_some()
                    })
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
    revision: u64,
    wheel: Option<wheel::Overlay>,
    progress: Option<touch::TapProgress>,
    output: Option<desktop::Output>,
    calibration: pointer::Calibration,
}

impl Scene {
    fn projection(&mut self, active: bool) {
        if self.status.desktop_waiting == active {
            if self.status.desktop_touch == pointer::Mode::Calibrating {
                self.status.desktop_touch = pointer::Mode::Off;
                self.calibration = Default::default();
            }
            self.status.desktop_waiting = !active;
            self.output = None;
            self.preview = None;
            self.wheel = None;
            self.progress = None;
            self.revision += 1;
        }
    }

    fn change_desktop(&mut self, on: bool, error: Option<String>) {
        self.status.desktop_touch = pointer::Mode::Off;
        self.calibration = Default::default();
        self.status.desktop = on.then(String::new);
        self.status.desktop_waiting = false;
        self.status.desktop_idle = false;
        self.output = None;
        self.status.desktop_error = error;
        self.wheel = None;
        self.progress = None;
        self.preview = None;
        self.revision += 1;
    }
}

pub struct Front {
    scene: Mutex<Scene>,
    editing: Mutex<()>,
    stop_requested: AtomicBool,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
    reader: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl Front {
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
                    connected: false,
                    error,
                    touch_error: None,
                    launch_error: None,
                    desktop: None,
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
                revision: 1,
                wheel: None,
                progress: None,
                output: None,
                calibration: Default::default(),
            }),
            editing: Mutex::new(()),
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

    pub fn set_active(&self, active: bool) -> Result<()> {
        let mut cfg = self.scene.lock().status.cfg.clone();
        cfg.enabled = active;
        self.apply(cfg)
    }

    fn set_desktop(&self, enabled: bool) -> Result<()> {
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
    ) -> Result<(Vec<u8>, Duration)> {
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
        let period = if canvas.animated() {
            Duration::from_secs_f64(1. / cfg.fps as f64)
        } else {
            Duration::from_secs(1)
        };
        let frame = canvas.output_frame(&cfg, data, None, Instant::now());
        let bytes = square_frame(&frame, swap)?;
        scene.preview = Some(Arc::new(frame));
        Ok((bytes, period))
    }

    pub fn sent(&self) {
        self.scene.lock().status.frames += 1;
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
            && state.cfg.widgets.iter().any(|w| {
                w.metric == Metric::SystemKeys && w.alpha > 0 && w.show_text
            })
    }

    pub fn wants_track(&self) -> bool {
        let scene = self.scene.lock();
        let cfg = &scene.status.cfg;
        !cfg.background_only
            && cfg.widgets.iter().any(|w| {
                matches!(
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
        cfg.validate()?;
        let _edit = self.editing.lock();
        let (replace, bindings_changed) = {
            let scene = self.scene.lock();
            let old = &scene.status.cfg;
            if old.square != cfg.square {
                return Err("方案与目标屏幕不匹配".into());
            }
            let replace = old.background != cfg.background
                || old.theme != cfg.theme
                || old.view != cfg.view
                || old.fps != cfg.fps
                || scene.canvas.is_none()
                || (cfg.enabled
                    && cfg.background.as_deref().is_some_and(media::animated)
                    && !scene.canvas.as_ref().is_some_and(Canvas::animated));
            (replace, !icons::targets(old).eq(icons::targets(&cfg)))
        };
        // Decode the first frame before committing, without blocking either running display.
        let next = if replace {
            Some(Canvas::new(&cfg)?)
        } else {
            None
        };
        let icons = (!replace && bindings_changed).then(|| icons::Icons::load(&cfg));
        let mut scene = self.scene.lock();
        cfg.save()?;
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
        scene.revision += 1;
        scene.preview = None;
        if scene.status.cfg.touch != cfg.touch {
            scene.status.touch_error = None;
        }
        scene.wheel = None;
        scene.progress = None;
        if let Some(canvas) = scene.canvas.as_mut() {
            canvas.progress = None;
        }
        scene.status.launch_error = None;
        scene.status.cfg = cfg;
        scene.status.error = None;
        drop(scene);
        if let Some(handle) = self.thread.lock().as_ref() {
            handle.thread().unpark();
        }
        Ok(())
    }
}

pub fn spawn(engine: Arc<SharedEngine>) {
    let e = engine.clone();
    let handle = std::thread::spawn(move || {
        let f = &e.front;
        let mut session: Option<(Panel, Stream)> = None;
        let mut desktop: Option<desktop::Session> = None;
        let mut recheck = Instant::now();
        let mut last_transfer = Instant::now();
        let mut last_change = Instant::now();
        let mut revision = 0;
        let mut next = Instant::now();
        let mut last_media = Instant::now();
        let mut retries = 0;
        let mut waking = false;
        let mut retry_at: Option<Instant> = None;
        while !f.stop_requested.load(Ordering::Acquire) && !e.force_quit.load(Ordering::Relaxed) {
            let mut scene = f.scene.lock();
            if scene.status.desktop.is_none() && desktop.is_some() {
                drop(scene);
                desktop.take();
                continue;
            }
            if e.power.blocked(crate::power::FRONT) {
                if scene.status.desktop.is_some() {
                    scene.change_desktop(false, None);
                }
                scene.status.connected = false;
                scene.wheel = None;
                scene.progress = None;
                drop(scene);
                desktop.take();
                if let Some((mut panel, mut stream)) = session.take() {
                    let _ = stream.suspend(&mut panel, || e.power.valid(crate::power::FRONT));
                }
                e.power.ack(crate::power::FRONT);
                std::thread::park_timeout(Duration::from_millis(150));
                continue;
            }
            if e.power
                .take_wake(crate::power::FRONT, scene.status.cfg.enabled)
            {
                if scene.status.desktop.is_some() {
                    scene.change_desktop(false, None);
                    desktop.take();
                }
                session.take();
                scene.status.connected = false;
                scene.wheel = None;
                scene.progress = None;
                scene.revision += 1;
                waking = true;
                retries = 0;
                retry_at = Some(Instant::now() + Duration::from_millis(1500));
            }
            if !scene.status.cfg.enabled {
                waking = false;
                session.take();
                retry_at = None;
                retries = 0;
                scene.status.connected = false;
                drop(scene);
                std::thread::park();
                continue;
            }
            if let Some(until) = retry_at {
                if (waking || scene.status.cfg.reconnect) && Instant::now() < until {
                    drop(scene);
                    std::thread::park_timeout(until.saturating_duration_since(Instant::now()));
                    continue;
                }
                retry_at = None;
            }
            let mut dirty =
                revision != scene.revision || session.is_none() || scene.preview.is_none();
            if !dirty && Instant::now() < next {
                drop(scene);
                std::thread::park_timeout(next.saturating_duration_since(Instant::now()));
                continue;
            }
            let start = Instant::now();
            revision = scene.revision;
            // The physical panel must already have accepted a frame before
            // Windows gets a new desktop. No capture or PnP work under the lock.
            let captured = if scene.status.desktop.is_some()
                && session.is_some()
                && (!scene.status.desktop_waiting || start >= recheck)
            {
                let force = dirty || scene.status.desktop_waiting;
                let options = scene.status.desktop_options;
                drop(scene);
                let capture = (|| {
                    let source = match desktop.as_mut() {
                        Some(source) => source,
                        None => desktop.insert(desktop::Session::open()?),
                    };
                    source.frame(force, options)
                })();
                scene = f.scene.lock();
                if revision != scene.revision || e.power.blocked(crate::power::FRONT) {
                    continue;
                }
                match capture {
                    Ok(Some((d, rgba))) => {
                        scene.projection(true);
                        scene.status.desktop_error = desktop
                            .as_ref()
                            .and_then(|source| source.mode_error.clone());
                        if (d.width, d.height) != options.size()
                            && scene.status.desktop_error.is_none()
                        {
                            scene.status.desktop_error =
                                Some("Windows 保留了当前分辨率，请选择其他档位重试".into());
                        }
                        revision = scene.revision;
                        scene.status.desktop = Some(format!(
                            "{}×{} · {}° · X {}  Y {}",
                            d.width,
                            d.height,
                            d.display_angle(options.angle),
                            d.left,
                            d.top
                        ));
                        if scene.output.as_ref().is_some_and(|old| old != &d) {
                            scene.revision += 1;
                            revision = scene.revision;
                        }
                        scene.output = Some(d);
                        let mut rgba = rgba;
                        if scene.status.desktop_touch == pointer::Mode::Calibrating {
                            if let Some(frame) = rgba.as_mut() {
                                scene.calibration.draw(frame);
                            }
                        }
                        if rgba.is_some() {
                            last_change = start;
                        }
                        let period = desktop::cadence(options.fps, last_change.elapsed());
                        scene.status.desktop_idle = period >= Duration::from_millis(200);
                        if !desktop::needs_transfer(rgba.is_some(), last_transfer.elapsed()) {
                            next = start + period;
                            continue;
                        }
                        let frame = rgba.map(Arc::new).or_else(|| scene.preview.clone());
                        frame.map(|pixels| (pixels, period))
                    }
                    Ok(None) => {
                        recheck = start + Duration::from_millis(300);
                        dirty |= !scene.status.desktop_waiting;
                        scene.projection(false);
                        revision = scene.revision;
                        None
                    }
                    Err(error) => {
                        scene.change_desktop(false, Some(error));
                        continue;
                    }
                }
            } else {
                None
            };
            let (frame, period) = if let Some(pair) = captured {
                pair
            } else {
                let cfg = scene.status.cfg.clone();
                let overlay = scene.wheel;
                let progress = scene.progress;
                let waiting = scene.status.desktop_waiting;
                let Some(canvas) = scene.canvas.as_mut() else {
                    scene.status.cfg.enabled = false;
                    scene.status.error = Some("前屏画布不可用".into());
                    continue;
                };
                if dirty {
                    last_media = start;
                } else if canvas.animated() {
                    let problem = match canvas.advance(Duration::ZERO) {
                        Ok(true) => {
                            last_media = start;
                            None
                        }
                        Ok(false) if last_media.elapsed() < Duration::from_secs(4) => {
                            next = start + Duration::from_millis(5);
                            continue;
                        }
                        Ok(false) => Some("视频读取超时，请重新选择素材".to_string()),
                        Err(e) => Some(e),
                    };
                    if let Some(error) = problem {
                        canvas.pause();
                        scene.status.error = Some(error);
                        next = start + Duration::from_secs(1);
                        continue;
                    }
                } else if cfg.background_only || cfg.widgets.is_empty() {
                    drop(scene);
                    if waiting {
                        std::thread::park_timeout(Duration::from_millis(300))
                    } else {
                        std::thread::park()
                    }
                    continue;
                }
                let period = if canvas.animated() {
                    Duration::from_secs_f64(1. / cfg.fps as f64)
                } else {
                    Duration::from_secs(1)
                };
                let data = e.telemetry.lock().clone();
                canvas.progress = progress;
                (
                    Arc::new(canvas.output_frame(&cfg, &data, overlay, start)),
                    period,
                )
            };
            scene.preview = Some(frame.clone());
            drop(scene);

            let result = (|| -> Result<()> {
                if session.is_none() {
                    f.scene.lock().status.device_name = device_name(true);
                    let (p, profile) = Panel::open(true)?;
                    session = Some((p, Stream::new(profile)));
                }
                let (p, stream) = session.as_mut().unwrap();
                stream.push(p, &frame)
            })();
            // Keep absolute deadlines. A coarse Windows wake-up must not accumulate
            // into a slower playback rate on every frame.
            next = if dirty || start.saturating_duration_since(next) > period * 2 {
                start + period
            } else {
                next + period
            };
            let mut scene = f.scene.lock();
            if let Err(error) = result {
                session.take();
                scene.progress = None;
                if scene.status.desktop.is_some() {
                    scene.change_desktop(false, None);
                    revision = scene.revision;
                }
                scene.status.connected = false;
                if e.power.blocked(crate::power::FRONT) {
                    continue;
                }
                if revision == scene.revision {
                    let mut opts = scene.status.cfg.clone();
                    opts.reconnect |= waking;
                    if let Some(delay) = opts.retry_delay(retries) {
                        retries += 1;
                        retry_at = Some(Instant::now() + delay);
                        scene.status.error = Some(format!("等待重连 {retries}/3 · {error}"));
                        continue;
                    }
                    scene.status.error = Some(error);
                    scene.status.cfg.enabled = false;
                    if let Some(c) = scene.canvas.as_mut() {
                        c.pause();
                    }
                    let _ = scene.status.cfg.save();
                }
            } else {
                last_transfer = Instant::now();
                waking = false;
                let s = &mut scene.status;
                if retries > 0 {
                    s.error = None;
                    retries = 0;
                }
                s.frames += 1;
                s.connected = true;
                if matches!(s.frames, 1 | 5 | 15 | 60 | 300 | 900) {
                    println!("MCVKC03 frames: {}", s.frames);
                }
                if s.frames == 1 {
                    let _ = s.cfg.save();
                }
            }
        }
    });
    *engine.front.thread.lock() = Some(handle);
    *engine.front.reader.lock() = Some(touch::spawn(engine.clone()));
}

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
    scene.revision += 1;
    scene.preview = None;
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
    std::fs::write(
        layout::settings_path().with_file_name("desktop.json"),
        serde_json::to_vec(&options).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    if scene.status.desktop_options.angle != options.angle
        || scene.status.desktop_options.size() != options.size()
    {
        scene.preview = None;
        scene.output = None;
        scene.status.desktop = Some(String::new());
    }
    scene.status.desktop_options = options;
    scene.revision += 1;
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

#[tauri::command]
pub async fn square_mode(engine: State<'_, Arc<SharedEngine>>, studio: bool) -> Result<()> {
    let e = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let old = e.config.lock().clone();
        if old.studio == studio {
            return Ok(());
        }
        // Keep the inactive editor's settings, release its decoder and cached video.
        let classic = if !studio && old.media_path.is_some() {
            Some(crate::decode_media_frames(
                &old.media_kind,
                &old.builtin_theme,
                old.media_path.as_deref(),
                old.fps,
            )?)
        } else {
            None
        };
        if studio {
            let mut cfg = e.square.scene.lock().status.cfg.clone();
            cfg.enabled = old.pushing;
            cfg.sleep_off = old.sleep_off;
            if !cfg.path().is_file() {
                cfg.brightness = old.brightness.clamp(10, 100);
                cfg.background = old.media_path.clone();
            }
            if cfg
                .background
                .as_deref()
                .is_some_and(|p| themes::media(p).is_none() && !std::path::Path::new(p).is_file())
            {
                cfg.background = None;
            }
            e.square.apply(cfg)?;
        } else {
            e.square.set_active(false)?;
        }
        let mut display = e.config.lock();
        if let Some(frames) = classic {
            e.compositor.lock().replace_media(frames);
        } else if studio {
            e.compositor.lock().retain_first_frame();
        }
        display.studio = studio;
        crate::save_persisted_config(&display);
        e.config_dirty.store(true, Ordering::Release);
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
        if !e.config.lock().studio {
            return Err("请先切换到自由布局".into());
        }
        let (pushing, sleep) = (cfg.enabled, cfg.sleep_off);
        e.square.apply(cfg)?;
        let mut display = e.config.lock();
        display.pushing = pushing;
        display.sleep_off = sleep;
        crate::save_persisted_config(&display);
        e.config_dirty.store(true, Ordering::Release);
        Ok(())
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
pub fn front_preview(
    engine: State<'_, Arc<SharedEngine>>,
    square: Option<bool>,
    wheel: Option<usize>,
) -> Result<tauri::ipc::Response> {
    let panel = if square == Some(true) {
        &engine.square
    } else {
        &engine.front
    };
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
mod mode_tests {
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
        f.scene.lock().status.cfg.widgets[0].parts.push(Metric::CpuFan);
        assert!(f.wants_board_fans());
        f.scene.lock().status.cfg.widgets[0].sources.insert(Metric::CpuFan, "hwi:other".into());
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
        };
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
}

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
