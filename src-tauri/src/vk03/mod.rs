use crate::telemetry::{TelemetryCollector, TelemetrySnapshot};
use parking_lot::Mutex;
use std::sync::mpsc::{sync_channel, SyncSender};
use tauri::{
    ipc::{InvokeBody, Request},
    Manager, State, WebviewUrl, WebviewWindowBuilder,
};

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

// Explicit launch intent is consumed once. A reload cannot re-arm the device.
struct Launch(std::sync::atomic::AtomicBool);
impl Launch {
    fn new(mode: &str) -> Self {
        Self(std::sync::atomic::AtomicBool::new(mode == "--vk03-live"))
    }
    fn take(&self) -> bool {
        self.0.swap(false, std::sync::atomic::Ordering::Relaxed)
    }
}

#[tauri::command]
fn vk03_launch(launch: State<'_, Launch>) -> bool {
    launch.take()
}

enum Job {
    Probe,
    Frame { start: bool, bytes: Vec<u8> },
    Stop,
}

struct Worker(SyncSender<(Job, SyncSender<Result<String>>)>);

impl Worker {
    fn spawn() -> Self {
        let (tx, rx) = sync_channel::<(Job, SyncSender<Result<String>>)>(0);
        // Keep the libusb0 pointer on one thread for its entire lifetime.
        std::thread::spawn(move || {
            let mut session: Option<(Panel, Stream)> = None;
            let mut sent = 0u64;
            while let Ok((job, reply)) = rx.recv() {
                let result = (|| -> Result<String> {
                    match job {
                        Job::Probe if session.is_none() => command("--vk03-probe"),
                        Job::Probe => Err("请先断开前屏".into()),
                        Job::Stop => {
                            session.take();
                            Ok("已释放前屏，屏幕可保留最后一帧。".into())
                        }
                        Job::Frame { start, bytes } => {
                            if start && session.is_none() {
                                let (panel, profile) = Panel::open(true)?;
                                session = Some((panel, Stream::new(profile)));
                                sent = 0;
                            }
                            let (panel, stream) = session.as_mut().ok_or("请先连接前屏")?;
                            stream.push(panel, &bytes)?;
                            sent += 1;
                            if matches!(sent, 1 | 5 | 15) {
                                println!("VK03 USB frames sent: {sent}");
                            }
                            Ok("已推送到 MCVKC03".into())
                        }
                    }
                })();
                if let Err(error) = &result {
                    eprintln!("VK03: {error}");
                    session.take();
                }
                let _ = reply.send(result);
            }
        });
        Self(tx)
    }

    fn submit(&self, job: Job) -> Result<String> {
        let (tx, rx) = sync_channel(1);
        self.0.send((job, tx)).map_err(|_| "前屏工作线程已退出")?;
        rx.recv().map_err(|_| "前屏任务中止")?
    }
}

#[tauri::command]
fn vk03_telemetry(collector: State<'_, Mutex<TelemetryCollector>>) -> TelemetrySnapshot {
    collector.lock().sample()
}

#[tauri::command]
async fn vk03_control(worker: State<'_, Worker>, action: String) -> Result<String> {
    let job = match action.as_str() {
        "probe" => Job::Probe,
        "stop" => Job::Stop,
        _ => return Err("未知设备操作".into()),
    };
    worker.submit(job)
}

#[tauri::command]
async fn vk03_frame(worker: State<'_, Worker>, request: Request<'_>) -> Result<String> {
    let InvokeBody::Raw(data) = request.body() else {
        return Err("仅接收 RGBA 帧".into());
    };
    if data.len() != protocol::WIDTH * protocol::HEIGHT * 4 {
        return Err("前屏图像尺寸错误".into());
    }
    let start = request
        .headers()
        .get("x-vk03-start")
        .is_some_and(|v| v == "1");
    worker.submit(Job::Frame {
        start,
        bytes: data.clone(),
    })
}

// This mode never starts the A005 engine, touches its saved preferences or takes
// its single-instance mutex. Closing the window releases the panel at a frame boundary.
pub fn run(mode: &str) {
    tauri::Builder::default()
        .manage(Launch::new(mode))
        .manage(Worker::spawn())
        .manage(Mutex::new(TelemetryCollector::new()))
        .invoke_handler(tauri::generate_handler![
            vk03_launch,
            vk03_telemetry,
            vk03_control,
            vk03_frame
        ])
        .setup(|app| {
            WebviewWindowBuilder::new(app, "main", WebviewUrl::App("vk03.html".into()))
                .title("VK-Cool Lite · VK03 机箱前屏")
                .inner_size(1040., 616.)
                .min_inner_size(800., 520.)
                .center()
                .build()?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if matches!(event, tauri::WindowEvent::CloseRequested { .. }) {
                let _ = window.state::<Worker>().submit(Job::Stop);
            }
        })
        .run(tauri::generate_context!())
        .expect("启动前屏窗口失败");
}

#[cfg(test)]
mod mode_tests {
    #[test]
    fn only_explicit_live_mode_connects_once() {
        let live = super::Launch::new("--vk03-live");
        assert!(live.take());
        assert!(!live.take());
        for arg in ["--vk03", "--silent", "--vk03-test", "--vk03-probe"] {
            assert!(!super::Launch::new(arg).take());
        }
    }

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
