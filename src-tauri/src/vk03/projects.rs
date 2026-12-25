//! Local library and portable scenes. Only the named background is extracted,
//! under a generated local name. No archive path or shortcut is executed.
use super::{
    layout::{self, FrontConfig, Metric, Style, Widget},
    media,
    protocol::Result,
};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use tauri_plugin_dialog::DialogExt;
use zip::{write::SimpleFileOptions, ZipArchive, ZipWriter};

mod square;
pub(super) use square::commit_square;
pub(crate) use square::recover_square;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
const LIMIT: u64 = 512 * 1024 * 1024;

pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    fs::create_dir_all(path.parent().ok_or("找不到配置目录")?).map_err(err)?;
    let tmp = path.with_extension("json.tmp");
    let mut file = File::create(&tmp).map_err(err)?;
    let result = file.write_all(bytes).and_then(|_| file.sync_all());
    drop(file);
    if let Err(e) = result.and_then(|_| fs::rename(&tmp, path)) {
        let _ = fs::remove_file(tmp);
        return Err(err(e));
    }
    Ok(())
}

type Library = BTreeMap<String, FrontConfig>;

#[derive(serde::Serialize)]
pub struct LibrarySnapshot {
    items: Library,
    version: String,
}

fn version(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|v| format!("{v:02x}"))
        .collect()
}

fn read_optional(path: &Path) -> Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(data) => Ok(Some(data)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(err(e)),
    }
}

#[tauri::command]
pub fn front_library(
    name: Option<String>,
    cfg: Option<FrontConfig>,
    square: Option<bool>,
    expected_version: Option<String>,
) -> Result<LibrarySnapshot> {
    let file = layout::settings_path().with_file_name(if square == Some(true) {
        "square-library.json"
    } else {
        "front-library.json"
    });
    library_at(
        &file,
        name,
        cfg,
        square.unwrap_or(false),
        expected_version.as_deref(),
    )
}

fn library_at(
    file: &Path,
    name: Option<String>,
    cfg: Option<FrontConfig>,
    square: bool,
    expected: Option<&str>,
) -> Result<LibrarySnapshot> {
    // Keep the legacy name → layout JSON. The version belongs to the IPC response
    // only, computed from exactly what the user last saw on disk.
    static LOCK: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
    let _guard = LOCK.lock();
    let mut bytes = read_optional(file)?.unwrap_or_else(|| b"{}".to_vec());
    let mut items: Library = serde_json::from_slice(&bytes).map_err(err)?;
    for scene in items.values_mut() {
        super::themes::recover_theme(scene);
    }
    if let Some(name) = name {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 64 {
            return Err("请输入 1–64 字的方案名".into());
        }
        match expected {
            Some(token) if token != version(&bytes) || !items.contains_key(name) => {
                return Err("方案库已变化，请刷新后重试".into())
            }
            None if cfg.is_none() => return Err("请先刷新方案库再确认删除".into()),
            None if items.contains_key(name) => {
                return Err("已有同名方案，请刷新后确认覆盖或更换名称".into())
            }
            _ => {}
        }
        if let Some(mut scene) = cfg {
            if scene.square != square {
                return Err("此方案尺寸不匹配，请切换目标设备".into());
            }
            scene.validate()?;
            scene.enabled = false;
            scene.touch = false;
            scene.reconnect = false;
            scene.sleep_off = false;
            items.insert(name.into(), scene);
        } else {
            items.remove(name);
        }
        bytes = serde_json::to_vec_pretty(&items).map_err(err)?;
        atomic_write(file, &bytes)?;
    }
    Ok(LibrarySnapshot {
        items,
        version: version(&bytes),
    })
}

#[cfg(test)]
mod library_tests {
    use super::*;

    // The optional directory supplies a copy of an earlier installation. All
    // round trips stay in memory, and assertions never print user bindings.
    #[test]
    fn legacy_panels_and_library_keep_widgets_background_and_app_bindings() {
        let root = std::env::var_os("VKLITE_LAYOUT_FIXTURES").map(PathBuf::from);
        let read = |file: &str, example: Vec<u8>| {
            root.as_ref()
                .map_or(example, |base| fs::read(base.join(file)).unwrap())
        };
        let mut front = super::super::themes::builtin_scene(false, "VK03-30".into(), true).unwrap();
        let shortcut = front
            .widgets
            .iter_mut()
            .find(|w| w.metric == Metric::Shortcut)
            .unwrap();
        shortcut.slots = vec![super::super::launch::Slot {
            name: "Test".into(),
            target: Some("app:Demo.App".into()),
        }];
        let legacy = serde_json::to_vec(&BTreeMap::from([("Test", front.clone())])).unwrap();
        let scenes: Library = serde_json::from_slice(&read("front-library.json", legacy)).unwrap();
        let front: FrontConfig =
            serde_json::from_slice(&read("mcvkc03.json", serde_json::to_vec(&front).unwrap()))
                .unwrap();
        let square: FrontConfig = serde_json::from_slice(&read(
            "a005-studio.json",
            serde_json::to_vec(&FrontConfig::square()).unwrap(),
        ))
        .unwrap();
        assert!(!front.square && square.square);
        for scene in scenes.values().chain([&front, &square]) {
            scene.validate().unwrap();
            let saved = serde_json::to_vec_pretty(scene).unwrap();
            let restored: FrontConfig = serde_json::from_slice(&saved).unwrap();
            assert!(scene == &restored);
        }
        let saved = serde_json::to_vec_pretty(&scenes).unwrap();
        assert!(serde_json::from_slice::<Library>(&saved).unwrap() == scenes);
    }

    #[test]
    fn saving_an_existing_layout_requires_explicit_confirmation() {
        let dir = std::env::temp_dir().join(format!("vklite-library-{}", std::process::id()));
        let file = dir.join("front-library.json");
        let save = |value| {
            library_at(
                &file,
                Some("A".into()),
                Some(FrontConfig {
                    brightness: value,
                    ..Default::default()
                }),
                false,
                None,
            )
        };
        save(35).unwrap();
        let duplicate = save(70);
        let saved = library_at(&file, None, None, false, None).unwrap();
        fs::remove_file(&file).unwrap();
        fs::remove_dir(&dir).unwrap();
        assert!(duplicate.is_err());
        assert_eq!(saved.items["A"].brightness, 35);
    }

    #[test]
    fn two_editors_cannot_overwrite_or_delete_a_changed_legacy_library() {
        let dir = std::env::temp_dir().join(format!("vklite-cas-{}", std::process::id()));
        let file = dir.join("square-library.json");
        let mut scene = FrontConfig::square();
        let legacy = serde_json::to_vec(&BTreeMap::from([("原有", scene.clone())])).unwrap();
        atomic_write(&file, &legacy).unwrap();
        let read = || library_at(&file, None, None, true, None).unwrap();
        let stale = read().version;
        let write = |cfg, token| library_at(&file, Some("原有".into()), cfg, true, token);
        scene.brightness = 31;
        let fresh = write(Some(scene.clone()), Some(&stale)).unwrap();
        assert_ne!(fresh.version, stale);
        scene.brightness = 73;
        assert!(write(Some(scene), Some(&stale)).is_err());
        assert!(write(None, Some(&stale)).is_err());
        assert!(write(None, None).is_err());
        let saved: Library = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        assert_eq!(saved["原有"].brightness, 31);
        assert!(write(None, Some(&fresh.version)).unwrap().items.is_empty());
        fs::remove_file(file).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}

fn extension(path: &str) -> Result<String> {
    let ext = Path::new(path)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "bmp" | "webp") && !media::animated(&ext) {
        return Err("不支持此素材格式".into());
    }
    Ok(ext)
}

pub fn export(path: &Path, cfg: &FrontConfig) -> Result<()> {
    cfg.validate()?;
    let mut scene = cfg.clone();
    super::launch::clear_targets(&mut scene);
    scene.enabled = false;
    scene.touch = false;
    scene.reconnect = false;
    scene.sleep_off = false;
    let source: Option<Box<dyn Read>> = if let Some(p) = &cfg.background {
        let (file, len): (Box<dyn Read>, u64) = if let Some(bytes) = super::themes::media(p) {
            (Box::new(bytes), bytes.len() as u64)
        } else {
            let file = File::open(p).map_err(err)?;
            let len = file.metadata().map_err(err)?.len();
            (Box::new(file), len)
        };
        if len > LIMIT {
            return Err("导出素材不能超过 512 MB".into());
        }
        scene.background = Some(format!("assets/media.{}", extension(p)?));
        Some(file)
    } else {
        None
    };
    let temp = path.with_extension("vklite.part");
    let out = File::create_new(&temp).map_err(err)?;
    let result = (|| -> Result<()> {
        let mut zip = ZipWriter::new(out);
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        zip.start_file("lite.json", options).map_err(err)?;
        zip.write_all(&serde_json::to_vec(&scene).map_err(err)?)
            .map_err(err)?;
        if let (Some(mut file), Some(key)) = (source, scene.background) {
            zip.start_file(key, options).map_err(err)?;
            io::copy(&mut file, &mut zip).map_err(err)?;
        }
        zip.finish().map_err(err)?.sync_all().map_err(err)?;
        fs::rename(&temp, path).map_err(err)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

#[cfg(test)]
pub fn import(path: &Path, root: &Path) -> Result<FrontConfig> {
    import_for(path, root, false)
}

pub(super) fn import_for(path: &Path, root: &Path, square: bool) -> Result<FrontConfig> {
    let file = File::open(path).map_err(err)?;
    if file.metadata().map_err(err)?.len() > 1024 * 1024 * 1024 {
        return Err("方案包过大".into());
    }
    let mut zip = ZipArchive::new(file).map_err(err)?;
    if zip.len() > 100 {
        return Err("方案包文件过多".into());
    }
    let native = zip.index_for_name("lite.json").is_some();
    let mut bytes = Vec::new();
    zip.by_name(if native { "lite.json" } else { "scene.json" })
        .map_err(err)?
        .take(1_048_577)
        .read_to_end(&mut bytes)
        .map_err(err)?;
    if bytes.len() > 1_048_576 {
        return Err("方案描述过大".into());
    }
    let mut scene: FrontConfig = if native {
        serde_json::from_slice(&bytes).map_err(err)?
    } else {
        studio(&bytes)?
    };
    scene.enabled = false;
    scene.touch = false;
    scene.reconnect = false;
    scene.sleep_off = false;
    super::launch::clear_targets(&mut scene);
    scene.validate()?;
    if square != scene.square {
        return Err("方案尺寸不匹配，请切换到对应设备导入".into());
    }
    if native {
        super::themes::recover_theme(&mut scene);
    }
    if let Some(key) = scene.background.as_ref() {
        if !key.starts_with("assets/") || key[7..].contains(['/', '\\', ':']) || key.contains("..")
        {
            return Err("无效的素材引用".into());
        }
        let ext = extension(key)?;
        let size = zip.by_name(key).map_err(err)?.size();
        if size > LIMIT {
            return Err("素材超过 512 MB".into());
        }
        // An exported stock background already contains the panels. Match
        // bytes, not just the extension, before reusing its built-in URI.
        if let Some(id) = &scene.theme {
            let uri = format!("builtin://{id}.{ext}");
            if let Some(stock) = super::themes::media(&uri).filter(|s| s.len() as u64 == size) {
                let mut asset = Vec::with_capacity(stock.len());
                zip.by_name(key)
                    .map_err(err)?
                    .take(size + 1)
                    .read_to_end(&mut asset)
                    .map_err(err)?;
                if asset == stock {
                    scene.background = Some(uri);
                    return Ok(scene);
                }
            }
        }
        let item = zip.by_name(key).map_err(err)?;
        fs::create_dir_all(root).map_err(err)?;
        let target = root.join(format!(
            "media-{}.{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default(),
            ext
        ));
        let mut out = File::create_new(&target).map_err(err)?;
        let result = io::copy(&mut item.take(size + 1), &mut out);
        drop(out);
        if result.ok() != Some(size) {
            let _ = fs::remove_file(&target);
            return Err("素材损坏".into());
        }
        scene.background = Some(target.to_string_lossy().into_owned());
    }
    Ok(scene)
}

fn color(v: &serde_json::Value) -> Option<[u8; 3]> {
    let hex = v.as_str()?.strip_prefix('#')?;
    if hex.len() != 6 {
        return None;
    }
    let [_, r, g, b] = u32::from_str_radix(hex, 16).ok()?.to_be_bytes();
    Some([r, g, b])
}

// VK03 Studio v1 (model.py and projects.py). Convert display properties only.
fn studio(bytes: &[u8]) -> Result<FrontConfig> {
    let d: serde_json::Value = serde_json::from_slice(bytes).map_err(err)?;
    if d["version"] != 1 {
        return Err("不支持此 Studio 版本".into());
    }
    let mut cfg = FrontConfig::default();
    let get = |k: &str| d[k].clone();
    cfg.view=serde_json::from_value(serde_json::json!({"fit":get("fit"),"zoom":get("zoom"),"pan_x":get("pan_x"),"pan_y":get("pan_y")})).map_err(err)?;
    cfg.fps = serde_json::from_value(get("fps")).map_err(err)?;
    cfg.brightness = serde_json::from_value(get("brightness")).map_err(err)?;
    cfg.color = color(&d["background"]).ok_or("Studio 色值无效")?;
    cfg.background_only = d["background_only"].as_bool().unwrap_or(false);
    cfg.background = d["media"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    cfg.widgets.clear();
    let items = d["widgets"].as_array().ok_or("缺少控件")?;
    let ids = |v: &serde_json::Value| v["slots"].as_array().cloned().unwrap_or_default();
    let hidden = items
        .iter()
        .filter(|v| v["type"] == "wheel" && v["wheel_only"] == true)
        .flat_map(ids)
        .filter_map(|key| key.as_str().map(str::to_owned))
        .collect::<std::collections::BTreeSet<_>>();
    let slot = |v: &serde_json::Value| super::launch::Slot {
        name: v["name"]
            .as_str()
            .unwrap_or("应用")
            .chars()
            .take(40)
            .collect(),
        target: None,
    };
    let apps = items
        .iter()
        .filter(|v| v["type"] == "shortcut")
        .filter_map(|v| Some((v["id"].as_str()?, slot(v))))
        .collect::<BTreeMap<_, _>>();
    for v in items {
        let mut w = Widget::default();
        use Metric::*;
        let kind = v["type"].as_str().unwrap_or_default();
        w.metric = match kind {
            "wheel" => {
                w.slots = ids(v)
                    .into_iter()
                    .filter_map(|key| apps.get(key.as_str()?).cloned())
                    .take(8)
                    .collect();
                Wheel
            }
            "shortcut"
                if v["w"].is_number()
                    && v["h"].is_number()
                    && !v["id"].as_str().is_some_and(|key| hidden.contains(key))
                    && v["in_drawer"] != true =>
            {
                w.slots = vec![slot(v)];
                Shortcut
            }
            "music" => Music,
            "volume" => Volume,
            "brightness" => Brightness,
            "cpu" => CpuUsage,
            "gpu" => GpuUsage,
            "memory" | "memory_ball" | "memory_gauge" | "memory_bar" => RamUsage,
            "text" => Text,
            "clock" => Clock,
            "cpu_temp" => CpuTemp,
            "gpu_temp" => GpuTemp,
            "cpu_power" => CpuPower,
            "gpu_power" => GpuPower,
            "ram_temp" => RamTemp,
            "cpu_fan" => CpuFan,
            "gpu_fan" => GpuFan,
            "upload" => Upload,
            "download" => Download,
            _ => continue,
        };
        w.style = match kind {
            "memory_ball" => Style::Ball,
            "memory_gauge" => Style::Gauge,
            "memory_bar" => Style::Bar,
            _ => Style::Text,
        };
        w.caption = v["name"].as_str().unwrap_or_default().into();
        if w.metric == Shortcut {
            w.caption.clear();
        }
        w.x = serde_json::from_value(v["x"].clone()).map_err(err)?;
        w.y = serde_json::from_value(v["y"].clone()).map_err(err)?;
        w.width = serde_json::from_value(v["w"].clone()).map_err(err)?;
        w.height = serde_json::from_value(v["h"].clone()).map_err(err)?;
        w.size = serde_json::from_value(v["size"].clone()).map_err(err)?;
        w.color = color(&v["color"]).unwrap_or(w.color);
        w.fill = color(&v["fill_color"]).unwrap_or(w.fill);
        w.show_text = v["show_text"].as_bool().unwrap_or(true);
        w.glow = v["glow"].as_bool().unwrap_or(false);
        w.alpha = (v["text_alpha"].as_f64().unwrap_or(1.) * 100.) as u8;
        if v["transparent"] == false {
            w.panel = (v["opacity"].as_f64().unwrap_or(0.75) * 100.) as u8;
        }
        w.align = v["align"]
            .as_str()
            .unwrap_or(if w.style == Style::Text {
                "left"
            } else {
                "center"
            })
            .into();
        w.unit = v["unit"]
            .as_str()
            .filter(|u| *u != "自动")
            .unwrap_or("auto")
            .into();
        w.font = "yahei".into();
        cfg.widgets.push(w);
    }
    Ok(cfg)
}

#[tauri::command]
pub async fn front_bundle(
    app: tauri::AppHandle,
    cfg: Option<FrontConfig>,
    square: Option<bool>,
) -> Result<Option<FrontConfig>> {
    tauri::async_runtime::spawn_blocking(move || {
        let dialog = app.dialog().file();
        if let Some(cfg) = cfg {
            if let Some(file) = dialog
                .add_filter("VK-Cool Lite", &["vklite"])
                .set_file_name("我的布局.vklite")
                .blocking_save_file()
            {
                let path = file.into_path().map_err(err)?;
                if path.extension().and_then(|s| s.to_str()) != Some("vklite") {
                    return Err("请使用 .vklite 后缀".into());
                }
                export(&path, &cfg)?;
                return Ok(Some(cfg));
            }
        } else if let Some(file) = dialog
            .add_filter("VK-Cool Lite / VK03 Studio", &["vklite", "vk03"])
            .blocking_pick_file()
        {
            let root: PathBuf = layout::settings_path().with_file_name("assets");
            return import_for(
                &file.into_path().map_err(err)?,
                &root,
                square.unwrap_or(false),
            )
            .map(Some);
        }
        Ok(None)
    })
    .await
    .map_err(err)?
}
