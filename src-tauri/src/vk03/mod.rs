mod device;
mod protocol;

use device::Panel;
use protocol::{Profile, Result, Stream, Wire};

pub fn command(arg: &str) -> Result<String> {
    match arg {
        "--vk03-inventory" => device::inventory(),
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
    pub frames: u64,
    pub connected: bool,
    pub error: Option<String>,
    pub focus: bool,
}

pub struct Front {
    status: Mutex<FrontStatus>,
    canvas: Mutex<Option<Canvas>>,
    dirty: AtomicBool,
    stop_requested: AtomicBool,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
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
            status: Mutex::new(FrontStatus {
                cfg,
                frames: 0,
                connected: false,
                error,
                focus: mode.is_some(),
            }),
            canvas: Mutex::new(canvas),
            dirty: AtomicBool::new(true),
            stop_requested: AtomicBool::new(false),
            thread: Mutex::new(None),
        }
    }

    pub fn shutdown(&self) {
        self.stop_requested.store(true, Ordering::Release);
        if let Some(worker) = self.thread.lock().take() {
            worker.thread().unpark();
            let _ = worker.join();
        }
    }
}

pub fn spawn(engine: Arc<SharedEngine>) {
    let e = engine.clone();
    let handle = std::thread::spawn(move || {
        let f = &e.front;
        let mut session: Option<(Panel, Stream)> = None;
        let mut last = Instant::now() - Duration::from_secs(1);
        while !f.stop_requested.load(Ordering::Acquire) && !e.force_quit.load(Ordering::Relaxed) {
            let dirty = f.dirty.swap(false, Ordering::AcqRel);
            let cfg = f.status.lock().cfg.clone();
            if !cfg.enabled {
                session.take();
                f.status.lock().connected = false;
            } else if dirty
                || (!cfg.widgets.is_empty() && last.elapsed() >= Duration::from_millis(975))
            {
                let result = (|| -> Result<()> {
                    let canvas = f.canvas.lock().clone().ok_or("前屏字体不可用")?;
                    let data = e.telemetry.lock().clone();
                    let frame = canvas.render(&cfg, &data);
                    if session.is_none() {
                        let (p, profile) = Panel::open(true)?;
                        session = Some((p, Stream::new(profile)));
                    }
                    let (p, stream) = session.as_mut().unwrap();
                    stream.push(p, &frame)
                })();
                last = Instant::now();
                let mut s = f.status.lock();
                if let Err(error) = result {
                    eprintln!("MCVKC03: {error}");
                    session.take();
                    s.connected = false;
                    s.error = Some(error);
                    s.cfg.enabled = false;
                    let _ = s.cfg.save();
                } else {
                    s.frames += 1;
                    s.connected = true;
                    s.error = None;
                    if matches!(s.frames, 1 | 5 | 15 | 60) {
                        println!("MCVKC03 frames: {}", s.frames);
                    }
                    if s.frames == 1 {
                        let _ = s.cfg.save();
                    }
                }
            }
            std::thread::park_timeout(Duration::from_millis(100));
        }
    });
    *engine.front.thread.lock() = Some(handle);
}

#[tauri::command]
pub fn front_status(engine: State<'_, Arc<SharedEngine>>) -> FrontStatus {
    engine.front.status.lock().clone()
}

#[tauri::command]
pub fn front_defaults() -> FrontConfig {
    FrontConfig::default()
}

#[tauri::command]
pub async fn front_apply(engine: State<'_, Arc<SharedEngine>>, cfg: FrontConfig) -> Result<()> {
    cfg.validate()?;
    let f = &engine.front;
    let old = f.status.lock().cfg.clone();
    if old.background != cfg.background || old.color != cfg.color || f.canvas.lock().is_none() {
        let canvas = Canvas::new(&cfg)?;
        cfg.save()?;
        *f.canvas.lock() = Some(canvas);
    } else {
        cfg.save()?;
    }
    let mut state = f.status.lock();
    state.cfg = cfg;
    state.error = None;
    f.dirty.store(true, Ordering::Release);
    if let Some(handle) = f.thread.lock().as_ref() {
        handle.thread().unpark();
    }
    Ok(())
}

#[tauri::command]
pub fn front_preview(engine: State<'_, Arc<SharedEngine>>) -> Result<tauri::ipc::Response> {
    let cfg = engine.front.status.lock().cfg.clone();
    let canvas = engine.front.canvas.lock().clone().ok_or("前屏字体不可用")?;
    let t = engine.telemetry.lock().clone();
    Ok(tauri::ipc::Response::new(canvas.render(&cfg, &t)))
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
