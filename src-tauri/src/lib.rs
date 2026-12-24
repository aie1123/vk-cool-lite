mod power;
mod startup;
mod compositor;
mod decoder;
mod pawnio;
mod telemetry;
mod usb_display;
mod vk03;

use compositor::{decode_media_frames, detect_media_kind, DisplayConfig, FrameCompositor, MediaKind};
use parking_lot::Mutex;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder};
use telemetry::{
    acquire_single_instance_mutex, bring_hwnd_to_foreground, is_elevated,
    signal_existing_instance_wake, spawn_wake_event_listener, TelemetryCollector, TelemetrySnapshot,
};
use usb_display::{DeviceStatus, UsbDisplay};

#[derive(Debug, Clone, serde::Serialize)]
pub struct AppStateSnapshot {
    pub config: DisplayConfig,
    pub telemetry: TelemetrySnapshot,
    pub device: DeviceStatus,
    pub cached_frames: usize,
}

pub struct SharedEngine {
    fan_request: Mutex<Option<Instant>>,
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

fn load_persisted_config() -> DisplayConfig {
    let path = config_file_path();
    if let Ok(text) = std::fs::read_to_string(path) {
        if let Ok(mut cfg) = serde_json::from_str::<DisplayConfig>(&text) {
            if let Some(ref p) = cfg.media_path {
                if !std::path::Path::new(p).exists() {
                    cfg.media_kind = MediaKind::Builtin;
                    cfg.media_path = None;
                }
            }
            return cfg;
        }
    }
    DisplayConfig::default()
}

fn save_persisted_config(cfg: &DisplayConfig) {
    let path = config_file_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(cfg) {
        let _ = std::fs::write(path, json);
    }
}

impl SharedEngine {
    pub fn new(mode: Option<&str>) -> Self {
        let cfg = load_persisted_config();
        let mut collector = TelemetryCollector::new();
        let initial_telemetry = collector.sample();
        let compositor = FrameCompositor::new(&cfg.builtin_theme);
        Self {
            fan_request: Mutex::new(None),
            square: vk03::Front::load_square(&cfg),
            power: Default::default(),
            config: Mutex::new(cfg),
            telemetry: Mutex::new(initial_telemetry),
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

fn spawn_initial_media_restore(engine: Arc<SharedEngine>) {
    let cfg = engine.config.lock().clone();
    if cfg.studio || cfg.media_kind == MediaKind::Builtin || cfg.media_path.is_none() {
        return;
    }
    std::thread::spawn(move || {
        if let Ok(decoded) = decode_media_frames(
            &cfg.media_kind,
            &cfg.builtin_theme,
            cfg.media_path.as_deref(),
            cfg.fps,
        ) {
            let current = engine.config.lock();
            if current.studio || current.media_path != cfg.media_path || current.fps != cfg.fps {
                return;
            }
            engine.compositor.lock().replace_media(decoded);
            engine.config_dirty.store(true, Ordering::Relaxed);
        }
    });
}

fn spawn_engine_loop(engine: Arc<SharedEngine>) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let player = telemetry::player::Reader::spawn();
        let mut collector = TelemetryCollector::new();
        let mut usb = UsbDisplay::new();
        let pushing = engine.config.lock().pushing;
        if pushing {
            let _ = usb.connect();
        }
        *engine.device.lock() = usb.status();

        let mut last_telemetry_sec: Option<i64> = None;
        let mut last_reconnect = Instant::now();
        let mut last_static_sig = String::new();
        let mut frames = 0u64;
        let mut square_due = Instant::now();

        loop {
            if engine.force_quit.load(Ordering::Relaxed) {
                usb.disconnect();
                break;
            }

            // Follow wall-clock second boundaries so the second hand never drifts or skips a second
            let now_sec = chrono::Utc::now().timestamp();
            if last_telemetry_sec != Some(now_sec) {
                let studio = engine.config.lock().studio;
                let editing = engine.fan_request.lock()
                    .is_some_and(|at| at.elapsed() < Duration::from_secs(4));
                let fans = editing
                    || engine.front.wants_board_fans()
                    || (studio && engine.square.wants_board_fans());
                let mut snap = collector.sample_with_board_fans(fans);
                if engine.front.wants_audio_state() {
                    snap.audio_muted = vk03::audio_state();
                }
                let requested = engine.front.wants_track() || (studio && engine.square.wants_track());
                player.requested.store(requested, Ordering::Relaxed);
                snap.media = player.value.lock().clone();
                *engine.telemetry.lock() = snap;
                last_telemetry_sec = Some(now_sec);
            }

            let cfg = engine.config.lock().clone();
            if engine.power.blocked(power::SQUARE) {
                if usb.is_connected() {
                    if cfg.pushing {
                        usb.blank(|| engine.power.valid(power::SQUARE));
                    }
                    usb.disconnect();
                    *engine.device.lock() = usb.status();
                }
                engine.power.ack(power::SQUARE);
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }
            if engine.power.take_wake(power::SQUARE, cfg.pushing) {
                usb.disconnect();
                last_reconnect = Instant::now() - Duration::from_secs(2);
                engine.config_dirty.store(true, Ordering::Release);
            }
            if !cfg.pushing {
                if usb.is_connected() {
                    usb.disconnect();
                    *engine.device.lock() = usb.status();
                }
                last_reconnect = Instant::now() - Duration::from_secs(3);
                std::thread::sleep(Duration::from_millis(120));
                continue;
            }

            if !usb.is_connected() {
                if last_reconnect.elapsed() >= Duration::from_secs(3) {
                    let _ = usb.connect();
                    *engine.device.lock() = usb.status();
                    last_reconnect = Instant::now();
                    engine.config_dirty.store(true, Ordering::Relaxed);
                }
                std::thread::sleep(Duration::from_millis(200));
                continue;
            }

            let telem = engine.telemetry.lock().clone();
            let dirty = engine.config_dirty.swap(false, Ordering::Relaxed);
            if cfg.studio {
                let now = Instant::now();
                if dirty || now >= square_due {
                    match engine.square.square_next(&telem, dirty, cfg.swap_rb) {
                        Ok((bytes, period)) => {
                            if usb.push_frame(&bytes).is_ok() {
                                engine.square.sent();
                            }
                            *engine.device.lock() = usb.status();
                            square_due = if dirty
                                || now.saturating_duration_since(square_due) > period * 2
                            {
                                now + period
                            } else {
                                square_due + period
                            };
                        }
                        Err(_) => square_due = now + Duration::from_millis(200),
                    }
                }
                std::thread::sleep(
                    square_due
                        .saturating_duration_since(Instant::now())
                        .min(Duration::from_millis(50)),
                );
                continue;
            }
            let telem = telem.for_classic(&cfg.sources);
            let is_static_mode =
                cfg.fps == 0 || cfg.media_kind == MediaKind::Image || cfg.media_kind == MediaKind::Builtin;

            if is_static_mode {
                let sec_key = if cfg.media_kind == MediaKind::Builtin && cfg.show_clock {
                    telem.second
                } else {
                    0
                };
                let sig = format!(
                    "{}|{}|{}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{}|{}|{:?}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
                    telem.clock,
                    sec_key,
                    telem.date_str,
                    telem.cpu_temp,
                    telem.cpu_usage,
                    telem.cpu_power_w,
                    telem.cpu_freq_ghz,
                    telem.gpu_temp,
                    telem.gpu_usage,
                    telem.gpu_power_w,
                    telem.gpu_freq_mhz,
                    telem.ram_usage,
                    cfg.brightness,
                    cfg.swap_rb,
                    cfg.builtin_theme,
                    cfg.show_clock,
                    cfg.show_cpu_temp,
                    cfg.show_cpu_usage,
                    cfg.show_cpu_power,
                    cfg.show_cpu_freq,
                    cfg.show_gpu_temp,
                    cfg.show_gpu_usage,
                    cfg.show_gpu_power,
                    cfg.show_gpu_freq,
                    cfg.show_ram_usage
                );
                if dirty || sig != last_static_sig {
                    let mut comp = engine.compositor.lock();
                    let frame = comp.render_next_rgb565(&cfg, &telem, false);
                    let pushed = usb.push_frame(frame).is_ok();
                    drop(comp);
                    *engine.device.lock() = usb.status();
                    if pushed {
                        frames += 1;
                        if matches!(frames, 1 | 5 | 15 | 60) { println!("A005 frames: {frames}"); }
                        last_static_sig = sig;
                    } else {
                        engine.config_dirty.store(true, Ordering::Relaxed);
                    }
                }
                std::thread::sleep(Duration::from_millis(180));
            } else {
                let frame_start = Instant::now();
                let mut comp = engine.compositor.lock();
                let frame = comp.render_next_rgb565(&cfg, &telem, true);
                if usb.push_frame(frame).is_ok() {
                    frames += 1;
                    if matches!(frames, 1 | 5 | 15 | 60) { println!("A005 frames: {frames}"); }
                }
                drop(comp);
                *engine.device.lock() = usb.status();

                let interval = Duration::from_millis((1000 / cfg.fps.clamp(10, 60)) as u64);
                let elapsed = frame_start.elapsed();
                if elapsed < interval {
                    std::thread::sleep(interval - elapsed);
                }
            }
        }
    })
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
    let config = engine.config.lock().clone();
    let mut telemetry = engine.telemetry.lock().clone();
    if !config.studio {
        telemetry = telemetry.for_classic(&config.sources);
    }
    AppStateSnapshot {
        config,
        telemetry,
        device: engine.device.lock().clone(),
        cached_frames: engine.compositor.lock().frame_count(),
    }
}

#[tauri::command]
async fn apply_config(
    mut new_config: DisplayConfig,
    engine: tauri::State<'_, Arc<SharedEngine>>,
) -> Result<AppStateSnapshot, String> {
    if !telemetry::sensors::valid(&new_config.sources) {
        return Err("数据源标识无效".into());
    }
    if let Some(ref p) = new_config.media_path {
        if !p.trim().is_empty() {
            new_config.media_kind = detect_media_kind(p);
        } else {
            new_config.media_kind = MediaKind::Builtin;
            new_config.media_path = None;
        }
    } else {
        new_config.media_kind = MediaKind::Builtin;
    }

    let old_config = engine.config.lock().clone();
    if old_config.studio {
        return Err("请切回经典表盘再编辑此设置".into());
    }
    new_config.studio = false;
    let media_changed = old_config.media_kind != new_config.media_kind
        || old_config.media_path != new_config.media_path
        || (new_config.media_kind == MediaKind::Builtin
            && old_config.builtin_theme != new_config.builtin_theme)
        || (matches!(new_config.media_kind, MediaKind::Video | MediaKind::Gif)
            && old_config.fps != new_config.fps);

    let frames = if media_changed {
        let kind = new_config.media_kind.clone();
        let theme = new_config.builtin_theme.clone();
        let path = new_config.media_path.clone();
        let fps = new_config.fps;

        // Decode off the UI/IPC thread without holding any mutex
        let decoded = tauri::async_runtime::spawn_blocking(move || {
            decode_media_frames(&kind, &theme, path.as_deref(), fps)
        })
        .await
        .map_err(|e| format!("后台解码任务中断: {e}"))??;

        Some(decoded)
    } else {
        None
    };

    {
        let mut current = engine.config.lock();
        if current.studio {
            return Err("已切换到自由布局，忽略先前的表盘更新".into());
        }
        if let Some(decoded) = frames {
            engine.compositor.lock().replace_media(decoded);
        }
        save_persisted_config(&new_config);
        *current = new_config;
    }
    engine.config_dirty.store(true, Ordering::Relaxed);

    Ok(get_state(engine))
}

#[tauri::command]
fn get_preview_frame(
    engine: tauri::State<'_, Arc<SharedEngine>>,
    draft: Option<DisplayConfig>,
) -> tauri::ipc::Response {
    let cfg = draft.unwrap_or_else(|| engine.config.lock().clone());
    let sample = engine.telemetry.lock().clone().for_classic(&cfg.sources);
    let bytes = engine.compositor.lock().classic_preview(&cfg, &sample);
    tauri::ipc::Response::new(bytes)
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
    if let Ok(win) = builder.build()
    {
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
    if let Some(arg) = mode.as_deref().filter(|a| !matches!(*a, "--vk03" | "--vk03-live" | "--vk03-desktop")) {
        match vk03::command(arg) {
            Ok(msg) => println!("{msg}"),
            Err(msg) => { eprintln!("{msg}"); std::process::exit(1); }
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
            let show_item = MenuItem::with_id(app, "show", "打开控制台", true, None::<&str>)?;
            let name = app.state::<Arc<SharedEngine>>().device.lock().device_name.clone();
            let toggle_item = MenuItem::with_id(app, "toggle", format!("暂停 / 恢复 {name}"), true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "退出 VK-Cool Lite", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show_item, &toggle_item, &quit_item])?;

            let icon = tauri::image::Image::from_bytes(include_bytes!("../icons/tray.png"))?;
            let _tray = TrayIconBuilder::new()
                .icon(icon)
                .tooltip("VK-Cool Lite · 低功耗推屏引擎运行中")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => open_or_focus_main_window(app),
                    "toggle" => {
                        let eng = app.state::<Arc<SharedEngine>>();
                        let mut cfg = eng.config.lock();
                        let next = !cfg.pushing;
                        if cfg.studio {
                            drop(cfg);
                            if eng.square.set_active(next).is_err() {
                                return;
                            }
                            cfg = eng.config.lock();
                        }
                        cfg.pushing = next;
                        save_persisted_config(&cfg);
                        eng.config_dirty.store(true, Ordering::Relaxed);
                    }
                    "quit" => {
                        let eng = app.state::<Arc<SharedEngine>>();
                        eng.force_quit.store(true, Ordering::Relaxed);
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| match event {
                    TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    }
                    | TrayIconEvent::DoubleClick {
                        button: MouseButton::Left,
                        ..
                    } => {
                        open_or_focus_main_window(tray.app_handle());
                    }
                    _ => {}
                })
                .build(app)?;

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
