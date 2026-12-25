mod classic_settings;
mod compositor;
mod decoder;
mod pawnio;
mod power;
mod runtime;
mod startup;
mod telemetry;
mod tray;
mod usb_display;
mod vk03;

#[cfg(test)]
use classic_settings::load_persisted_config;
use classic_settings::{
    classic_restore, read_classic_config, save_persisted_config, spawn_initial_media_restore,
};
use compositor::{
    decode_media_frames, detect_media_kind, DisplayConfig, FrameCompositor, MediaKind,
};
use parking_lot::Mutex;
use runtime::spawn_engine_loop;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder};
use telemetry::{
    acquire_single_instance_mutex, bring_hwnd_to_foreground, is_elevated,
    signal_existing_instance_wake, spawn_wake_event_listener, TelemetryCollector,
    TelemetrySnapshot,
};
use usb_display::{DeviceStatus, UsbDisplay};

#[derive(Debug, Clone, serde::Serialize)]
pub struct AppStateSnapshot {
    pub config: DisplayConfig,
    pub telemetry: TelemetrySnapshot,
    pub device: DeviceStatus,
    pub cached_frames: usize,
    pub revision: u64,
    pub sent_revision: u64,
}

pub struct SharedEngine {
    square_edit: Mutex<()>,
    pending_media: AtomicBool,
    classic_revision: AtomicU64,
    classic_sent: AtomicU64,
    fan_request: Mutex<Option<Instant>>,
    monitor_request: Mutex<Option<Instant>>,
    config_warning: Mutex<Option<String>>,
    pub config: Mutex<DisplayConfig>,
    pub telemetry: Mutex<TelemetrySnapshot>,
    pub device: Mutex<DeviceStatus>,
    pub compositor: Mutex<FrameCompositor>,
    pub config_dirty: AtomicBool,
    pub force_quit: AtomicBool,
    pub front: vk03::Front,
    pub square: vk03::Front,
    pub power: power::Cycle,
}

fn config_file_path() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(base).join("VK-Cool-Lite").join("config.json")
}

impl SharedEngine {
    fn changed_classic(&self) {
        self.classic_revision.fetch_add(1, Ordering::AcqRel);
        self.classic_sent.store(0, Ordering::Release);
        self.pending_media.store(false, Ordering::Release);
        self.config_dirty.store(true, Ordering::Release);
    }

    pub fn new(mode: Option<&str>) -> Self {
        let (cfg, warning) = match read_classic_config(&config_file_path()) {
            Ok(cfg) => (cfg, None),
            Err(error) => (
                DisplayConfig {
                    pushing: false,
                    ..Default::default()
                },
                Some(error),
            ),
        };
        let compositor = FrameCompositor::new(&cfg.builtin_theme);
        Self {
            square_edit: Mutex::new(()),
            pending_media: AtomicBool::new(!cfg.studio && cfg.media_path.is_some()),
            classic_revision: AtomicU64::new(1),
            classic_sent: AtomicU64::new(0),
            fan_request: Mutex::new(None),
            monitor_request: Mutex::new(None),
            config_warning: Mutex::new(warning),
            square: vk03::Front::load_square(&cfg),
            power: Default::default(),
            config: Mutex::new(cfg),
            telemetry: Mutex::new(TelemetrySnapshot::default()),
            device: Mutex::new(DeviceStatus {
                connected: false,
                device_name: vk03::device_name(false),
                resolution: "480x480".to_string(),
                error: Some("正在连接设备...".to_string()),
            }),
            compositor: Mutex::new(compositor),
            config_dirty: AtomicBool::new(true),
            force_quit: AtomicBool::new(false),
            front: vk03::Front::new(mode),
        }
    }
}

#[tauri::command]
fn sensor_catalog(
    engine: tauri::State<'_, Arc<SharedEngine>>,
    metrics: Vec<vk03::Metric>,
    unit: String,
) -> serde_json::Value {
    if metrics.contains(&vk03::Metric::CpuFan) {
        *engine.fan_request.lock() = Some(Instant::now());
    }
    let telemetry = engine.telemetry.lock().clone();
    telemetry.catalog(&metrics, &unit)
}

#[tauri::command]
fn get_state(engine: tauri::State<'_, Arc<SharedEngine>>) -> AppStateSnapshot {
    *engine.monitor_request.lock() = Some(Instant::now());
    let (config, revision, sent_revision) = {
        let config = engine.config.lock();
        (
            config.clone(),
            engine.classic_revision.load(Ordering::Acquire),
            engine.classic_sent.load(Ordering::Acquire),
        )
    };
    let mut telemetry = engine.telemetry.lock().clone();
    let mut device = engine.device.lock().clone();
    let comp = engine.compositor.lock();
    if !config.studio {
        telemetry = telemetry.for_classic(&config.sources);
        device.error = device.error.or_else(|| comp.playback_error.clone());
    }
    device.error = engine.config_warning.lock().clone().or(device.error);
    AppStateSnapshot {
        config,
        telemetry,
        device,
        cached_frames: comp.frame_count(),
        revision,
        sent_revision: if sent_revision == revision {
            sent_revision
        } else {
            0
        },
    }
}

#[tauri::command]
async fn apply_config(
    new_config: DisplayConfig,
    engine: tauri::State<'_, Arc<SharedEngine>>,
) -> Result<AppStateSnapshot, String> {
    let e = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _edit = e.square_edit.lock();
        e.apply_classic(new_config)
    })
    .await
    .map_err(|e| format!("后台保存任务中断：{e}"))??;
    Ok(get_state(engine))
}

#[tauri::command]
async fn square_swap_rb(
    enabled: bool,
    engine: tauri::State<'_, Arc<SharedEngine>>,
) -> Result<(), String> {
    let e = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _edit = e.square_edit.lock();
        let mut next = e.config.lock().clone();
        if !next.studio {
            return Err("请在自由布局中调整方屏校色".into());
        }
        next.swap_rb = enabled;
        save_persisted_config(&next)?;
        *e.config.lock() = next;
        *e.config_warning.lock() = None;
        e.square.reset_output();
        e.changed_classic();
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn get_preview_frame(
    engine: tauri::State<'_, Arc<SharedEngine>>,
    draft: Option<DisplayConfig>,
) -> Result<tauri::ipc::Response, String> {
    // A paused tray launch need not even open the file until someone requests
    // a preview. Only the first frame is decoded and no player stays alive.
    if engine.pending_media.load(Ordering::Acquire) {
        let e = engine.inner().clone();
        tauri::async_runtime::spawn_blocking(move || e.restore_initial_media())
            .await
            .map_err(|e| e.to_string())?;
    }
    let cfg = draft.unwrap_or_else(|| engine.config.lock().clone());
    let sample = engine.telemetry.lock().clone().for_classic(&cfg.sources);
    let bytes = engine.compositor.lock().classic_preview(&cfg, &sample);
    Ok(tauri::ipc::Response::new(bytes))
}

#[tauri::command]
fn install_pawnio() -> Result<(), String> {
    pawnio::install_embedded_pawnio()
}

fn webview_data_dir() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".to_string());
    let sub = if is_elevated() {
        "WebView_Admin"
    } else {
        "WebView_User"
    };
    PathBuf::from(base).join("VK-Cool-Lite").join(sub)
}

fn force_focus_window(win: &tauri::WebviewWindow) {
    let _ = win.unminimize();
    let _ = win.show();
    if let Ok(hwnd) = win.hwnd() {
        bring_hwnd_to_foreground(hwnd.0 as isize);
    }
    let _ = win.set_focus();
}

fn open_or_focus_main_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        force_focus_window(&win);
        return;
    }

    let mut builder = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("VK-Cool Lite")
        .data_directory(webview_data_dir())
        .inner_size(1060.0, 696.0)
        .min_inner_size(900.0, 600.0)
        .resizable(true)
        .focused(true)
        .visible(true)
        .center();
    if let Ok(win_icon) = tauri::image::Image::from_bytes(include_bytes!("../icons/icon.png")) {
        builder = builder.icon(win_icon).unwrap_or_else(|_| {
            WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        });
    }
    if let Ok(win) = builder.build() {
        force_focus_window(&win);
        // Re-assert foreground once WebView2 completes initial paint so it never drops behind other apps
        let app_clone = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(140));
            let app_inner = app_clone.clone();
            let _ = app_clone.run_on_main_thread(move || {
                if let Some(w) = app_inner.get_webview_window("main") {
                    force_focus_window(&w);
                }
            });
        });
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let mode = vk03::mode(std::env::args().skip(1));
    if let Some(arg) = mode
        .as_deref()
        .filter(|a| !matches!(*a, "--vk03" | "--vk03-live" | "--vk03-desktop"))
    {
        match vk03::command(arg) {
            Ok(msg) => println!("{msg}"),
            Err(msg) => {
                eprintln!("{msg}");
                std::process::exit(1);
            }
        }
        return;
    }
    let instance = acquire_single_instance_mutex();
    let start_silent = match startup::launch(std::env::args().skip(1), instance.is_some()) {
        startup::Launch::Focus => return signal_existing_instance_wake(),
        startup::Launch::Exit => return,
        startup::Launch::Window => false,
        startup::Launch::Tray => true,
    };

    let engine = Arc::new(SharedEngine::new(mode.as_deref()));
    let _power = power::Registration::install(&engine);
    spawn_initial_media_restore(Arc::clone(&engine));
    let mut engine_worker = Some(spawn_engine_loop(Arc::clone(&engine)));
    vk03::spawn(Arc::clone(&engine));

    let engine_for_run = Arc::clone(&engine);

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(engine)
        .invoke_handler(tauri::generate_handler![
            get_state,
            sensor_catalog,
            get_preview_frame,
            apply_config,
            square_swap_rb,
            startup::autostart,
            install_pawnio,
            vk03::launch::choose_application,
            vk03::square_mode,
            vk03::front_inventory,
            vk03::front_desktop,
            vk03::front_desktop_options,
            vk03::front_desktop_touch,
            vk03::driver::desktop_driver,
            vk03::front_status,
            vk03::front_apply,
            vk03::front_icon,
            vk03::installed::installed_apps,
            vk03::installed::installed_icon,
            vk03::installed::approve_installed_application,
            vk03::front_preview,
            vk03::projects::front_library,
            vk03::themes::builtin_themes,
            vk03::themes::builtin_thumbnail,
            vk03::themes::builtin_scene,
            vk03::projects::front_bundle,
            vk03::front_defaults
        ])
        .setup(move |app| {
            tray::install(app)?;
            let wake_handle = app.handle().clone();
            spawn_wake_event_listener(move || {
                let h = wake_handle.clone();
                let _ = wake_handle.run_on_main_thread(move || {
                    open_or_focus_main_window(&h);
                });
            });

            if !start_silent {
                open_or_focus_main_window(app.handle());
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(move |_app_handle, event| {
            if let RunEvent::ExitRequested { api, .. } = event {
                if !engine_for_run.force_quit.load(Ordering::Relaxed) {
                    api.prevent_exit();
                } else {
                    engine_for_run.front.shutdown();
                    if let Some(worker) = engine_worker.take() {
                        let _ = worker.join();
                    }
                    engine_for_run.square.shutdown();
                }
            }
        });
}
