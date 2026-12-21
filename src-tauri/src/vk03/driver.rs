//! Offline optional MttVDD installer. No user-supplied URL, arguments or driver path.
use super::protocol::Result;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Cursor, Read, Write},
    os::windows::{fs::MetadataExt, process::CommandExt},
    path::{Path, PathBuf},
    process::Command,
};
use windows_sys::{
    core::w,
    Win32::System::{Registry::*, SystemInformation::GetSystemDirectoryW},
};

const PACKAGE: &[u8] = include_bytes!("../../resources/MttVDD-26.12.3-x64.zip");
const SHA256: &str = "9238068c6288e05445381e7bfb111d71e1a554d44f5f9293d5156d181c83c066";
const FILES: [&str; 3] = ["MttVDD.inf", "MttVDD.cat", "MttVDD.dll"];
const SETTINGS: &str = include_str!("../../resources/mcvkc03-vdd.xml");
const LICENSE: &str = include_str!("../../resources/LICENSE-MttVDD.txt");

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Missing,
    Ready,
    Configure,
    Conflict,
}

struct Installer {
    store: PathBuf,
    config: PathBuf,
    scratch: PathBuf,
}

fn io(e: impl std::fmt::Display) -> String {
    format!("准备副屏驱动失败：{e}")
}
fn hash(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|v| format!("{v:02x}"))
        .collect()
}

fn system_dir() -> Result<PathBuf> {
    let mut dir = [0u16; 512];
    let n = unsafe { GetSystemDirectoryW(dir.as_mut_ptr(), dir.len() as u32) } as usize;
    if n == 0 || n >= dir.len() {
        return Err("无法定位 Windows 系统目录".into());
    }
    Ok(String::from_utf16_lossy(&dir[..n]).into())
}

impl Installer {
    fn windows() -> Result<Self> {
        let sys = system_dir()?;
        let mut custom = [0u16; 1024];
        let mut len = size_of_val(&custom) as u32;
        let rc = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                w!("SOFTWARE\\MikeTheTech\\VirtualDisplayDriver"),
                w!("VDDPATH"),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                custom.as_mut_ptr().cast(),
                &mut len,
            )
        };
        let config = match rc {
            0 => PathBuf::from(String::from_utf16_lossy(
                &custom[..custom.iter().position(|c| *c == 0).unwrap_or(custom.len())],
            )),
            2 => PathBuf::from(r"C:\VirtualDisplayDriver"),
            _ => return Err(format!("读取 MttVDD 配置路径失败 ({rc})")),
        };
        Ok(Self {
            store: sys.join(r"DriverStore\FileRepository"),
            config,
            scratch: sys.parent().unwrap().join("Temp"),
        })
    }

    fn check(&self) -> Result<Status> {
        let mut installed = false;
        let mut other = false;
        for dir in fs::read_dir(&self.store).map_err(io)?.flatten() {
            if !dir
                .file_name()
                .to_string_lossy()
                .to_ascii_lowercase()
                .starts_with("mttvdd.inf_amd64_")
            {
                continue;
            }
            other = true;
            if FILES.iter().all(|name| dir.path().join(name).is_file()) {
                let inf = fs::read(dir.path().join(FILES[0])).map_err(io)?;
                installed |= hash(&inf)
                    == "2cb2bbf71a3174bc37e5e12be245eb8b767b6b3aac0ab2b36da55ccc61f943b9";
            }
        }
        if self.config.exists() {
            let meta = fs::symlink_metadata(&self.config).map_err(io)?;
            if !meta.is_dir() || meta.file_attributes() & 0x400 != 0 {
                return Ok(Status::Conflict);
            }
            if self.config.join("vdd_settings.xml").is_file() {
                return Ok(if installed {
                    Status::Ready
                } else {
                    Status::Conflict
                });
            }
            return Ok(Status::Conflict);
        }
        if self
            .config
            .file_name()
            .is_none_or(|s| s != "VirtualDisplayDriver")
        {
            return Ok(Status::Conflict);
        }
        Ok(if installed {
            Status::Configure
        } else if other {
            Status::Conflict
        } else {
            Status::Missing
        })
    }

    fn install(&self, stage: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
        let state = self.check()?;
        match state {
            Status::Ready => return Ok(()),
            Status::Conflict => {
                return Err(
                    "检测到其他 MttVDD 版本或自定义目录，已保留原设置。请手动检查驱动和分辨率。"
                        .into(),
                )
            }
            Status::Missing => {
                if hash(PACKAGE) != SHA256 {
                    return Err("内置驱动校验失败".into());
                }
                let mut zip = zip::ZipArchive::new(Cursor::new(PACKAGE)).map_err(io)?;
                let id = unsafe { windows::Win32::System::Com::CoCreateGuid() }.map_err(io)?;
                let temp = self.scratch.join(format!("VKCoolLite-{id:?}"));
                fs::create_dir(&temp).map_err(io)?;
                let result = (|| {
                    for name in FILES {
                        let mut entry = zip.by_name(name).map_err(io)?;
                        let mut data = Vec::new();
                        entry.read_to_end(&mut data).map_err(io)?;
                        fs::File::create_new(temp.join(name))
                            .map_err(io)?
                            .write_all(&data)
                            .map_err(io)?;
                    }
                    stage(&temp.join(FILES[0]))
                })();
                for name in FILES {
                    let _ = fs::remove_file(temp.join(name));
                }
                let _ = fs::remove_dir(&temp);
                result?;
                if self.check()? != Status::Configure {
                    return Err("在 Windows 驱动库中未找到刚安装的 MttVDD".into());
                }
            }
            Status::Configure => {}
        }
        fs::create_dir(&self.config).map_err(io)?;
        let xml = self.config.join("vdd_settings.xml");
        let mut file = fs::File::create_new(&xml).map_err(io)?;
        if let Err(e) = file.write_all(SETTINGS.as_bytes()) {
            drop(file);
            let _ = fs::remove_file(xml);
            let _ = fs::remove_dir(&self.config);
            return Err(io(e));
        }
        Ok(())
    }
}

#[tauri::command]
pub async fn desktop_driver(install: bool) -> Result<(Status, &'static str)> {
    tauri::async_runtime::spawn_blocking(move || {
        static LOCK: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
        let _guard = LOCK.lock();
        let setup = Installer::windows()?;
        if install {
            if setup.config != Path::new(r"C:\VirtualDisplayDriver")
                && setup.check()? != Status::Ready
            {
                return Err("已设置自定义 MttVDD 路径，请手动配置".into());
            }
            setup.install(|inf| {
                let result = Command::new(system_dir()?.join("pnputil.exe"))
                    .arg("/add-driver")
                    .arg(inf)
                    .creation_flags(0x08000000)
                    .output()
                    .map_err(io)?;
                if !result.status.success() {
                    return Err(format!(
                        "Windows 未安装驱动 ({})，请检查签名确认和管理员权限",
                        result.status
                    ));
                }
                Ok(())
            })?;
        }
        Ok((setup.check()?, LICENSE))
    })
    .await
    .map_err(io)?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "Read-only, requires the pinned VDD package on this machine."]
    fn already_staged_on_windows() {
        assert_eq!(
            Installer::windows().unwrap().check().unwrap(),
            Status::Ready
        );
    }

    #[test]
    fn first_use_stages_pinned_driver_only_once_and_preserves_custom_settings() {
        let root = std::env::temp_dir().join(format!("lite-driver-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let store = root.join("FileRepository");
        std::fs::create_dir(&store).unwrap();
        let config = root.join("VirtualDisplayDriver");
        let setup = Installer {
            store: store.clone(),
            config: config.clone(),
            scratch: root.clone(),
        };
        assert_eq!(setup.check().unwrap(), Status::Missing);
        setup
            .install(|inf| {
                assert!(inf.ends_with("MttVDD.inf"));
                let slot = store.join("mttvdd.inf_amd64_fixture");
                std::fs::create_dir(&slot).unwrap();
                for name in ["MttVDD.cat", "MttVDD.inf", "MttVDD.dll"] {
                    std::fs::copy(inf.with_file_name(name), slot.join(name)).unwrap();
                }
                Ok(())
            })
            .unwrap();
        assert_eq!(setup.check().unwrap(), Status::Ready);
        let xml = config.join("vdd_settings.xml");
        assert!(std::fs::read_to_string(&xml)
            .unwrap()
            .contains("<height>360</height>"));
        std::fs::write(&xml, "<custom/>").unwrap();
        setup.install(|_| panic!("do not re-install")).unwrap();
        assert_eq!(std::fs::read_to_string(xml).unwrap(), "<custom/>");
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 2);
        std::fs::remove_dir_all(root).unwrap();
    }
}
