mod device;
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

mod layout;
mod media;
pub mod projects;
mod touch;
mod widgets;
use crate::SharedEngine;
use layout::{Canvas, FrontConfig};
use parking_lot::Mutex;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};
use tauri::State;

#[derive(Clone, serde::Serialize)]
pub struct FrontStatus {
    pub cfg: FrontConfig,
    pub device_name: String,
    pub frames: u64,
    pub connected: bool,
    pub error: Option<String>,
    pub touch_error: Option<String>,
    pub focus: bool,
}

struct Scene {
    status: FrontStatus,
    canvas: Option<Canvas>,
    preview: Option<Arc<Vec<u8>>>,
    revision: u64,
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
            .filter(|c: &FrontConfig| c.validate().is_ok())
            .unwrap_or_default();
        if mode == Some("--vk03-live") {
            cfg.enabled = true;
        }
        let mut error = None;
        let canvas = match Canvas::new(&cfg) {
            Ok(c) => Some(c),
            Err(e) => {
                error = Some(e);
                cfg.enabled = false;
                cfg.background = None;
                Canvas::new(&cfg).ok()
            }
        };
        Self {
            scene: Mutex::new(Scene {
                status: FrontStatus {
                    cfg,
                    device_name: device_name(true),
                    frames: 0,
                    connected: false,
                    error,
                    touch_error: None,
                    focus: mode.is_some(),
                },
                canvas,
                preview: None,
                revision: 1,
            }),
            editing: Mutex::new(()),
            stop_requested: AtomicBool::new(false),
            thread: Mutex::new(None),
            reader: Mutex::new(None),
        }
    }

    pub fn shutdown(&self) {
        self.stop_requested.store(true, Ordering::Release);
        if let Some(worker) = self.thread.lock().take() {
            worker.thread().unpark();
            let _ = worker.join();
        }
        if let Some(reader) = self.reader.lock().take() {
            reader.thread().unpark();
            let _ = reader.join();
        }
        self.scene.lock().canvas.take();
    }

    fn apply(&self, cfg: FrontConfig) -> Result<()> {
        cfg.validate()?;
        let _edit = self.editing.lock();
        let replace = {
            let scene = self.scene.lock();
            let old = &scene.status.cfg;
            old.background != cfg.background
                || old.view != cfg.view
                || old.fps != cfg.fps
                || scene.canvas.is_none()
                || (cfg.enabled
                    && cfg.background.as_deref().is_some_and(media::animated)
                    && !scene.canvas.as_ref().is_some_and(Canvas::animated))
        };
        // Decode the first frame before committing, without blocking either running display.
        let next = if replace {
            Some(Canvas::new(&cfg)?)
        } else {
            None
        };
        let mut scene = self.scene.lock();
        cfg.save()?;
        if next.is_some() {
            scene.canvas = next;
        }
        if !cfg.enabled {
            if let Some(c) = scene.canvas.as_mut() {
                c.pause();
            }
        }
        scene.revision += 1;
        scene.preview = None;
        if scene.status.cfg.touch != cfg.touch {
            scene.status.touch_error = None;
        }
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
        let mut revision = 0;
        let mut next = Instant::now();
        let mut last_media = Instant::now();
        let mut retries = 0;
        let mut retry_at: Option<Instant> = None;
        while !f.stop_requested.load(Ordering::Acquire) && !e.force_quit.load(Ordering::Relaxed) {
            let mut scene = f.scene.lock();
            if !scene.status.cfg.enabled {
                session.take();
                retry_at = None;
                retries = 0;
                scene.status.connected = false;
                drop(scene);
                std::thread::park();
                continue;
            }
            if let Some(until) = retry_at {
                if scene.status.cfg.reconnect && Instant::now() < until {
                    drop(scene);
                    std::thread::park_timeout(until.saturating_duration_since(Instant::now()));
                    continue;
                }
                retry_at = None;
            }
            let dirty = revision != scene.revision || session.is_none();
            if !dirty && Instant::now() < next {
                drop(scene);
                std::thread::park_timeout(next.saturating_duration_since(Instant::now()));
                continue;
            }
            let start = Instant::now();
            revision = scene.revision;
            let cfg = scene.status.cfg.clone();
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
                std::thread::park();
                continue;
            }
            let period = if canvas.animated() {
                Duration::from_secs_f64(1. / cfg.fps as f64)
            } else {
                Duration::from_secs(1)
            };
            let data = e.telemetry.lock().clone();
            let frame = Arc::new(canvas.render(&cfg, &data));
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
                scene.status.connected = false;
                if revision == scene.revision {
                    if let Some(delay) = scene.status.cfg.retry_delay(retries) {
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

#[tauri::command]
pub fn front_inventory() -> Result<String> {
    device::inventory()
}

#[tauri::command]
pub fn front_status(engine: State<'_, Arc<SharedEngine>>) -> FrontStatus {
    engine.front.scene.lock().status.clone()
}

#[tauri::command]
pub fn front_defaults() -> FrontConfig {
    FrontConfig::default()
}

#[tauri::command]
pub async fn front_apply(engine: State<'_, Arc<SharedEngine>>, cfg: FrontConfig) -> Result<()> {
    let e = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || e.front.apply(cfg))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn front_preview(engine: State<'_, Arc<SharedEngine>>) -> Result<tauri::ipc::Response> {
    let scene = engine.front.scene.lock();
    if scene.status.cfg.enabled {
        if let Some(frame) = &scene.preview {
            return Ok(tauri::ipc::Response::new((**frame).clone()));
        }
    }
    let canvas = scene.canvas.as_ref().ok_or("字体不可用")?;
    let data = engine.telemetry.lock().clone();
    Ok(tauri::ipc::Response::new(
        canvas.render(&scene.status.cfg, &data),
    ))
}

#[cfg(test)]
mod mode_tests {
    #[test]
    fn cooler_launches_do_not_select_the_front_screen() {
        for flag in ["--silent", "--wait-handoff", "--other"] {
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
#[ignore = "Writes to both physical devices. Run explicitly in a separate test process with an isolated config directory."]
fn dual_panel_playback_smoke() {
    use std::{path::PathBuf, thread::sleep};
    let root = PathBuf::from(std::env::var("VK03_TEST_MEDIA").expect("requires VK03_TEST_MEDIA"));
    assert_eq!(
        PathBuf::from(std::env::var("LOCALAPPDATA").unwrap()),
        root.join("isolated")
    );
    assert!(crate::acquire_single_instance_mutex());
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
    crate::release_single_instance_mutex();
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
