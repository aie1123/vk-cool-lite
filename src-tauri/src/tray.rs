//! Tray actions target the device selected at menu opening. Always confirm a
//! Windows desktop disconnect, including a display waiting for Win + P.
use super::*;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Toggle {
    Pause,
    Resume,
    Disconnect,
}

impl Toggle {
    fn for_state(enabled: bool, desktop: bool) -> Self {
        match (enabled, desktop) {
            (false, _) => Self::Resume,
            (true, false) => Self::Pause,
            (true, true) => Self::Disconnect,
        }
    }

    fn applies_to(self, enabled: bool, desktop: bool) -> bool {
        self == Self::for_state(enabled, desktop)
    }

    fn label(self, name: &str) -> String {
        match self {
            Self::Pause => format!("暂停 {name}"),
            Self::Resume => format!("恢复 {name}"),
            Self::Disconnect => format!("断开副屏并暂停 {name}…"),
        }
    }

    fn apply(self, engine: &SharedEngine, front: bool) -> Result<(), String> {
        if engine.force_quit.load(Ordering::Acquire) {
            return Ok(());
        }
        let active = self == Self::Resume;
        if front {
            let (enabled, attached) = engine.front.tray_state();
            if !self.applies_to(enabled, attached) {
                return Ok(());
            }
            return engine.front.set_active(active, self == Self::Disconnect);
        }
        let _edit = engine.square_edit.lock();
        let mut cfg = engine.config.lock().clone();
        if !self.applies_to(cfg.pushing, false) {
            return Ok(());
        }
        if cfg.studio {
            vk03::toggle_square_studio(engine, active)
        } else {
            cfg.pushing = active;
            engine.apply_classic(cfg)
        }
    }
}

fn actions(engine: &SharedEngine) -> [Toggle; 2] {
    let (enabled, desktop) = engine.front.tray_state();
    [
        Toggle::for_state(engine.config.lock().pushing, false),
        Toggle::for_state(enabled, desktop),
    ]
}

fn toggle(app: AppHandle, front: bool, action: Toggle) {
    // Decoding on resume and even a file save may block. Never do either
    // on the tray event thread, and re-check the menu state after confirmation.
    tauri::async_runtime::spawn_blocking(move || {
        if action == Toggle::Disconnect
            && !app
                .dialog()
                .message("副屏上的窗口可能移回主屏。要断开副屏并暂停输出吗？")
                .title("VK-Cool Lite")
                .buttons(MessageDialogButtons::OkCancelCustom(
                    "断开并暂停".into(),
                    "取消".into(),
                ))
                .blocking_show()
        {
            return;
        }
        if let Err(error) = action.apply(app.state::<Arc<SharedEngine>>().inner(), front) {
            app.dialog()
                .message(error)
                .title("输出状态未更新")
                .kind(MessageDialogKind::Error)
                .show(|_| {});
        }
    });
}

pub(super) fn install(app: &tauri::App) -> tauri::Result<()> {
    let engine = app.state::<Arc<SharedEngine>>();
    let labels = [
        engine.device.lock().device_name.clone(),
        vk03::device_name(true),
    ];
    let initial = actions(&engine);
    let show = MenuItem::with_id(app, "show", "打开控制台", true, None::<&str>)?;
    let square = MenuItem::with_id(
        app,
        "toggle",
        initial[0].label(&labels[0]),
        true,
        None::<&str>,
    )?;
    let front = MenuItem::with_id(
        app,
        "toggle-front",
        initial[1].label(&labels[1]),
        true,
        None::<&str>,
    )?;
    let quit = MenuItem::with_id(app, "quit", "退出 VK-Cool Lite", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &square, &front, &quit])?;
    let current = Arc::new(Mutex::new(initial));
    let selected = current.clone();
    let icon = tauri::image::Image::from_bytes(include_bytes!("../icons/tray.png"))?;
    TrayIconBuilder::new()
        .icon(icon)
        .tooltip("VK-Cool Lite · 双屏控制台")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, event| match event.id.as_ref() {
            "show" => open_or_focus_main_window(app),
            "toggle" => toggle(app.clone(), false, selected.lock()[0]),
            "toggle-front" => toggle(app.clone(), true, selected.lock()[1]),
            "quit" => {
                app.state::<Arc<SharedEngine>>()
                    .force_quit
                    .store(true, Ordering::Release);
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(move |tray, event| match event {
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
            TrayIconEvent::Click {
                button: MouseButton::Right,
                button_state: MouseButtonState::Down,
                ..
            } => {
                let engine = tray.app_handle().state::<Arc<SharedEngine>>();
                let next = actions(&engine);
                for (i, item) in [&square, &front].iter().enumerate() {
                    if item.set_text(next[i].label(&labels[i])).is_ok() {
                        current.lock()[i] = next[i];
                    }
                }
            }
            _ => {}
        })
        .build(app)?;
    Ok(())
}

#[test]
fn each_tray_action_names_its_own_device_and_disconnect_consequence() {
    assert_eq!(
        Toggle::for_state(true, false).label("Vk-Copl-08"),
        "暂停 Vk-Copl-08"
    );
    assert_eq!(
        Toggle::for_state(false, false).label("MS USB Display"),
        "恢复 MS USB Display"
    );
    assert_eq!(
        Toggle::for_state(true, true).label("MS USB Display"),
        "断开副屏并暂停 MS USB Display…"
    );
    assert!(!Toggle::Pause.applies_to(true, true));
    assert!(!Toggle::Disconnect.applies_to(false, false));
    assert!(Toggle::Disconnect.applies_to(true, true));
}
