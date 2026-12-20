//! Local file picker is the only way to approve a target. Import never grants
//! that capability. The webview has no command for executing a path.
use super::{
    layout::{settings_path, FrontConfig},
    protocol::Result,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, fs, path::Path};
use tauri_plugin_dialog::DialogExt;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slot {
    pub name: String,
    pub target: Option<String>,
}

pub(super) fn allowed(path: &str) -> bool {
    let p = Path::new(path);
    p.is_absolute()
        && path.as_bytes().get(1) == Some(&b':')
        && !path[2..].contains([':', '"', '\0'])
        && p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("exe") || e.eq_ignore_ascii_case("lnk"))
}

impl Slot {
    pub fn valid(&self) -> bool {
        self.name.chars().count() <= 40 && self.target.as_deref().is_none_or(allowed)
    }
}
pub fn clear_targets(cfg: &mut FrontConfig) {
    for w in &mut cfg.widgets {
        for slot in &mut w.slots {
            slot.target = None;
        }
    }
}
pub(super) fn approved() -> BTreeSet<String> {
    fs::read(settings_path().with_file_name("selected-apps.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

#[tauri::command]
pub async fn choose_application(app: tauri::AppHandle) -> Result<Option<Slot>> {
    tauri::async_runtime::spawn_blocking(move || {
        let Some(selection) = app
            .dialog()
            .file()
            .add_filter("本机程序或快捷方式", &["exe", "lnk"])
            .blocking_pick_file()
        else {
            return Ok(None);
        };
        let p = selection.into_path().map_err(|e| e.to_string())?;
        let target = p.to_str().ok_or("程序路径无效")?.to_owned();
        if !allowed(&target) || !p.is_file() {
            return Err("请选择本机磁盘上的 EXE 或 LNK 文件".into());
        }
        let name = p
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .chars()
            .take(40)
            .collect();
        static LOCK: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
        let _guard = LOCK.lock();
        let mut paths = approved();
        paths.insert(target.clone());
        super::projects::atomic_write(
            &settings_path().with_file_name("selected-apps.json"),
            &serde_json::to_vec(&paths).map_err(|e| e.to_string())?,
        )?;
        Ok(Some(Slot {
            name,
            target: Some(target),
        }))
    })
    .await
    .map_err(|e| e.to_string())?
}

pub(super) fn open(slot: Slot) -> Result<()> {
    let target = slot.target.ok_or("请先在本机绑定应用")?;
    if !allowed(&target) || !approved().contains(&target) || !Path::new(&target).is_file() {
        return Err("目标不可用，请重新选择本机应用".into());
    }
    // Ask the desktop shell to open a single local file, even if the
    // controller itself was elevated to read hardware sensors.
    let explorer =
        std::path::PathBuf::from(std::env::var_os("WINDIR").ok_or("找不到 Windows 目录")?)
            .join("explorer.exe");
    std::process::Command::new(explorer)
        .arg(target)
        .spawn()
        .map_err(|e| format!("无法启动应用：{e}"))?;
    Ok(())
}
