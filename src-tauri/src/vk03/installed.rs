//! Windows AppsFolder. Reading entries or icons must never activate an app.
use super::{icons, launch, protocol::Result};
use serde::Serialize;
use std::collections::BTreeSet;
use windows::Win32::{
    Foundation::RPC_E_CHANGED_MODE,
    System::Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED},
    UI::Shell::{
        BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem,
        SHCreateItemFromParsingName, SHGetKnownFolderItem, KF_FLAG_DEFAULT, SIGDN,
        SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
    },
};

// Balance our own initialization, including S_FALSE. Leave an existing MTA alone.
pub(super) struct Apartment(bool);
impl Apartment {
    pub(super) fn enter() -> Result<Self> {
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if hr.is_err() && hr != RPC_E_CHANGED_MODE {
            return Err(format!("Windows 应用服务不可用 ({hr:?})"));
        }
        Ok(Self(hr.is_ok()))
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

fn text(item: &IShellItem, format: SIGDN) -> Option<String> {
    unsafe {
        let raw = item.GetDisplayName(format).ok()?;
        let value = raw.to_string().ok();
        CoTaskMemFree(Some(raw.0.cast()));
        value.filter(|s| !s.trim().is_empty())
    }
}

#[derive(Serialize)]
pub struct Entry {
    name: String,
    target: String,
    packaged: bool,
}

fn list() -> Result<Vec<Entry>> {
    let _com = Apartment::enter()?;
    let error = |e: windows::core::Error| format!("读取 Windows 应用列表失败 ({e})");
    let folder: IShellItem =
        unsafe { SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None) }
            .map_err(error)?;
    let items: IEnumShellItems =
        unsafe { folder.BindToHandler(None, &BHID_EnumItems) }.map_err(error)?;
    let mut entries = Vec::new();
    let mut seen = BTreeSet::new();
    loop {
        let mut next = [None];
        unsafe { items.Next(&mut next, None) }.map_err(error)?;
        let Some(item) = next[0].take() else { break };
        let Some(id) = text(&item, SIGDN_PARENTRELATIVEPARSING) else {
            continue;
        };
        // Some traditional Start entries use a full path instead of a shell ID.
        let target = if std::path::Path::new(&id).is_absolute() {
            if !launch::allowed(&id) || !std::path::Path::new(&id).is_file() {
                continue;
            }
            id.clone()
        } else {
            format!("app:{id}")
        };
        if !launch::allowed(&target) || !seen.insert(target.clone()) {
            continue;
        }
        if let Some(name) = text(&item, SIGDN_NORMALDISPLAY) {
            entries.push(Entry {
                name,
                packaged: id.contains('!') && !id.contains('\\'),
                target,
            });
        }
    }
    Ok(entries)
}

pub(super) fn shell_path(id: &str) -> String {
    format!(r"shell:AppsFolder\{id}")
}

pub(super) fn resolve(id: &str) -> Result<String> {
    let _com = Apartment::enter()?;
    let path = shell_path(id);
    let item: IShellItem =
        unsafe { SHCreateItemFromParsingName(&windows::core::HSTRING::from(&path), None) }
            .map_err(|_| "应用已卸载或不可用，请重新选择".to_owned())?;
    if text(&item, SIGDN_PARENTRELATIVEPARSING).as_deref() != Some(id) {
        return Err("应用标识已变更，请重新选择".into());
    }
    Ok(path)
}

// A webview can request pixels only for a previously enumerated entry.
static VISIBLE: parking_lot::Mutex<BTreeSet<String>> = parking_lot::Mutex::new(BTreeSet::new());

#[tauri::command]
pub async fn installed_apps() -> Result<Vec<Entry>> {
    tauri::async_runtime::spawn_blocking(|| {
        let entries = list()?;
        *VISIBLE.lock() = entries.iter().map(|e| e.target.clone()).collect();
        Ok(entries)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn installed_icon(target: String) -> Result<tauri::ipc::Response> {
    if !VISIBLE.lock().contains(&target) {
        return Err("请刷新应用列表".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let _com = Apartment::enter()?;
        let bytes = icons::extract(&target)
            .map(|i| i.into_raw())
            .unwrap_or_default();
        Ok(tauri::ipc::Response::new(bytes))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn approve_installed_application(target: String) -> Result<launch::Slot> {
    if !VISIBLE.lock().contains(&target) {
        return Err("请刷新应用列表".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let app = list()?
            .into_iter()
            .find(|e| e.target == target)
            .ok_or("已安装应用列表中找不到此应用，请刷新后重试")?;
        if let Some(id) = launch::app_id(&app.target) {
            resolve(id)?;
        }
        launch::approve(app.target, &app.name)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[test]
#[ignore = "Read-only: enumerate the Windows AppsFolder without activating any items"]
fn local_installed_catalog_lists_packaged_and_desktop_apps() {
    let entries = list().unwrap();
    let packaged = entries.iter().filter(|e| e.packaged).count();
    println!("AppsFolder: {} apps, {} packaged", entries.len(), packaged);
    assert!(packaged > 0 && packaged < entries.len());
    assert!(entries
        .iter()
        .all(|e| !e.name.trim().is_empty() && super::launch::allowed(&e.target)));
    if let Ok(expected) = std::env::var("VK_TEST_APP_ID") {
        assert!(entries
            .iter()
            .any(|e| super::launch::app_id(&e.target) == Some(&expected)));
    }
}

#[test]
#[ignore = "Read-only: check Windows shell artwork without touching any binding or launching an app"]
fn local_installed_icons_are_available_for_previews() {
    use super::icons::extract;
    let _com = Apartment::enter().unwrap();
    let entries = list().unwrap();
    let mut store = 0;
    let mut desktop = 0;
    let mut found = false;
    let mut resolved = 0;
    for app in entries {
        if let Some(id) = launch::app_id(&app.target) {
            if resolve(id).is_ok() {
                resolved += 1;
            }
        }
        let Some(icon) = extract(&app.target) else {
            continue;
        };
        assert_eq!(icon.dimensions(), (64, 64));
        if !icon.pixels().any(|p| p[3] > 100) {
            continue;
        }
        if app.packaged {
            store += 1;
        } else {
            desktop += 1;
        }
        if std::env::var("VK_TEST_APP_ID").is_ok_and(|id| launch::app_id(&app.target) == Some(&id))
        {
            assert_eq!(
                resolve(launch::app_id(&app.target).unwrap()).unwrap(),
                format!(
                    r"shell:AppsFolder\{}",
                    std::env::var("VK_TEST_APP_ID").unwrap()
                )
            );
            found = true;
        }
    }
    println!("Icons: {store} packaged, {desktop} desktop. Resolved {resolved} shell IDs");
    assert!(store > 0 && desktop > 0);
    if std::env::var_os("VK_TEST_APP_ID").is_some() {
        assert!(found);
    }
}
