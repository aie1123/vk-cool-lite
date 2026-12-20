//! Per-user Windows logon. Only the running executable can be registered.
use std::path::Path;
use windows::{
    core::{Interface, BSTR},
    Win32::System::{Com::*, TaskScheduler::*, Variant::VARIANT},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const SOURCE: &str = "com.vkcool.lite.logon";
const SILENT: &str = "--silent";

#[derive(Debug, PartialEq, Eq)]
pub enum Launch {
    Window,
    Tray,
    Focus,
    Exit,
}

pub fn launch(mut args: impl Iterator<Item = String>, first: bool) -> Launch {
    match (first, args.any(|arg| arg == SILENT)) {
        (true, false) => Launch::Window,
        (true, true) => Launch::Tray,
        (false, false) => Launch::Focus,
        (false, true) => Launch::Exit,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Off,
    On,
    Repair,
}

struct Apartment;
impl Apartment {
    fn open() -> Result<Self> {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

trait Tasks {
    fn read(&self, name: &str) -> Result<Option<ITaskDefinition>>;
    fn write(&mut self, name: &str, task: &ITaskDefinition, update: bool) -> Result<()>;
    fn remove(&mut self, name: &str) -> Result<()>;
}

impl Tasks for ITaskFolder {
    fn read(&self, name: &str) -> Result<Option<ITaskDefinition>> {
        unsafe {
            match self.GetTask(&name.into()) {
                Ok(task) => Ok(Some(task.Definition()?)),
                Err(e)
                    if e.code()
                        == windows::Win32::Foundation::ERROR_FILE_NOT_FOUND.to_hresult() =>
                {
                    Ok(None)
                }
                Err(e) => Err(e.into()),
            }
        }
    }

    fn write(&mut self, name: &str, task: &ITaskDefinition, update: bool) -> Result<()> {
        let flag = if update { TASK_UPDATE } else { TASK_CREATE };
        let empty = VARIANT::default();
        unsafe {
            let mut user = BSTR::new();
            task.Principal()?.UserId(&mut user)?;
            self.RegisterTaskDefinition(
                &name.into(),
                task,
                flag.0,
                &user.into(),
                &empty,
                TASK_LOGON_INTERACTIVE_TOKEN,
                &empty,
            )?;
        }
        Ok(())
    }

    fn remove(&mut self, name: &str) -> Result<()> {
        unsafe { self.DeleteTask(&name.into(), 0)? };
        Ok(())
    }
}

fn current(enabled: Option<bool>) -> Result<Status> {
    static LOCK: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
    let _guard = LOCK.lock();
    if enabled.is_some() && !crate::telemetry::is_elevated() {
        return Err("请以管理员身份启动 VK-Cool Lite 后修改开机自启".into());
    }
    let _com = Apartment::open()?;
    let exe = std::env::current_exe()?;
    let startup = Startup::local(&exe)?;
    let mut folder = unsafe { startup.service.GetFolder(&"\\".into())? };
    startup.apply(&mut folder, enabled)
}

#[tauri::command]
pub async fn autostart(enabled: Option<bool>) -> std::result::Result<Status, String> {
    tauri::async_runtime::spawn_blocking(move || current(enabled).map_err(|e| e.to_string()))
        .await
        .map_err(|e| e.to_string())?
}

struct Startup<'a> {
    service: ITaskService,
    name: String,
    account: String,
    path: &'a str,
    folder: &'a str,
}

impl<'a> Startup<'a> {
    fn local(exe: &'a Path) -> Result<Self> {
        let path = exe.to_str().ok_or("程序路径无效")?;
        let folder = exe.parent().and_then(Path::to_str).ok_or("程序目录无效")?;
        unsafe {
            let service: ITaskService =
                CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
            let empty = VARIANT::default();
            service.Connect(&empty, &empty, &empty, &empty)?;
            let user = service.ConnectedUser()?.to_string();
            let domain = service.ConnectedDomain()?.to_string();
            if user.is_empty() || domain.is_empty() {
                return Err("无法识别当前 Windows 账户".into());
            }
            Ok(Self {
                service,
                name: format!("VK-Cool-Lite-Logon-{user}"),
                account: format!(r"{domain}\{user}"),
                path,
                folder,
            })
        }
    }

    fn definition(&self) -> Result<ITaskDefinition> {
        unsafe {
            let task = self.service.NewTask(0)?;
            let info = task.RegistrationInfo()?;
            info.SetSource(&SOURCE.into())?;
            info.SetDescription(
                &"VK-Cool Lite · 登录时以管理员权限启动到托盘，恢复屏幕显示".into(),
            )?;
            let principal = task.Principal()?;
            let user = BSTR::from(self.account.as_str());
            principal.SetUserId(&user)?;
            principal.SetLogonType(TASK_LOGON_INTERACTIVE_TOKEN)?;
            principal.SetRunLevel(TASK_RUNLEVEL_HIGHEST)?;
            let trigger: ILogonTrigger = task.Triggers()?.Create(TASK_TRIGGER_LOGON)?.cast()?;
            trigger.SetUserId(&user)?;
            let settings = task.Settings()?;
            settings.SetMultipleInstances(TASK_INSTANCES_IGNORE_NEW)?;
            settings.SetDisallowStartIfOnBatteries(false.into())?;
            settings.SetStopIfGoingOnBatteries(false.into())?;
            settings.SetExecutionTimeLimit(&"PT0S".into())?;
            let action: IExecAction = task.Actions()?.Create(TASK_ACTION_EXEC)?.cast()?;
            action.SetPath(&self.path.into())?;
            action.SetWorkingDirectory(&self.folder.into())?;
            action.SetArguments(&SILENT.into())?;
            Ok(task)
        }
    }

    fn status(&self, task: Option<&ITaskDefinition>) -> Result<Status> {
        let Some(task) = task else {
            return Ok(Status::Off);
        };
        unsafe {
            let (mut source, mut owner) = (BSTR::new(), BSTR::new());
            task.RegistrationInfo()?.Source(&mut source)?;
            let principal = task.Principal()?;
            principal.UserId(&mut owner)?;
            if source.to_string() != SOURCE || !self.matches_user(&owner) {
                return Err("同名任务不属于本程序或当前账户，未更改。请检查任务计划程序。".into());
            }
            let settings = task.Settings()?;
            let mut enabled = false.into();
            settings.Enabled(&mut enabled)?;
            if !enabled.as_bool() {
                return Ok(Status::Off);
            }
            let (actions, triggers) = (task.Actions()?, task.Triggers()?);
            let (mut ac, mut tc) = (0, 0);
            actions.Count(&mut ac)?;
            triggers.Count(&mut tc)?;
            if ac != 1 || tc != 1 {
                return Ok(Status::Repair);
            }
            let Ok(action) = actions.get_Item(1)?.cast::<IExecAction>() else {
                return Ok(Status::Repair);
            };
            let Ok(trigger) = triggers.get_Item(1)?.cast::<ILogonTrigger>() else {
                return Ok(Status::Repair);
            };
            trigger.Enabled(&mut enabled)?;
            let (mut path, mut args, mut folder) = (BSTR::new(), BSTR::new(), BSTR::new());
            action.Path(&mut path)?;
            action.Arguments(&mut args)?;
            action.WorkingDirectory(&mut folder)?;
            let mut level = TASK_RUNLEVEL_TYPE::default();
            let mut logon = TASK_LOGON_TYPE::default();
            principal.RunLevel(&mut level)?;
            principal.LogonType(&mut logon)?;
            let mut policy = TASK_INSTANCES_POLICY::default();
            settings.MultipleInstances(&mut policy)?;
            let mut user = BSTR::new();
            trigger.UserId(&mut user)?;
            if enabled.as_bool()
                && self.matches_user(&user)
                && level == TASK_RUNLEVEL_HIGHEST
                && logon == TASK_LOGON_INTERACTIVE_TOKEN
                && policy == TASK_INSTANCES_IGNORE_NEW
                && path.to_string().eq_ignore_ascii_case(self.path)
                && folder.to_string().eq_ignore_ascii_case(self.folder)
                && args.to_string() == SILENT
            {
                return Ok(Status::On);
            }
            Ok(Status::Repair)
        }
    }

    fn matches_user(&self, id: &BSTR) -> bool {
        // Task Scheduler may shorten a local account to its unqualified name.
        let id = id.to_string();
        self.account.eq_ignore_ascii_case(&id)
            || self
                .account
                .rsplit_once('\\')
                .is_some_and(|(_, user)| user.eq_ignore_ascii_case(&id))
    }

    // Older installers share a task with the desktop shortcut. Never change that task.
    fn legacy_logon(&self, task: &ITaskDefinition) -> Result<bool> {
        unsafe {
            let mut active = false.into();
            task.Settings()?.Enabled(&mut active)?;
            if !active.as_bool() {
                return Ok(false);
            }
            let triggers = task.Triggers()?;
            let mut count = 0;
            triggers.Count(&mut count)?;
            for index in 1..=count {
                let Ok(trigger) = triggers.get_Item(index)?.cast::<ILogonTrigger>() else {
                    continue;
                };
                trigger.Enabled(&mut active)?;
                let mut user = BSTR::new();
                trigger.UserId(&mut user)?;
                if active.as_bool() && (user.is_empty() || self.matches_user(&user)) {
                    return Ok(true);
                }
            }
            Ok(false)
        }
    }

    fn apply(&self, tasks: &mut impl Tasks, enabled: Option<bool>) -> Result<Status> {
        let task = tasks.read(&self.name)?;
        let status = self.status(task.as_ref())?;
        if enabled == Some(true) || (enabled.is_none() && status == Status::Off) {
            if let Some(old) = tasks.read("VK-Cool-Lite")? {
                if self.legacy_logon(&old)? {
                    return Err("旧版 VK-Cool-Lite 任务已设置自启。请先在任务计划程序中禁用它的登录触发器。".into());
                }
            }
        }
        match enabled {
            Some(true) if status != Status::On => {
                tasks.write(&self.name, &self.definition()?, task.is_some())?;
            }
            Some(false) if task.is_some() => tasks.remove(&self.name)?,
            _ => return Ok(status),
        }
        let saved = tasks.read(&self.name)?;
        let status = self.status(saved.as_ref())?;
        if status == Status::Repair || Some(status == Status::On) != enabled {
            return Err("Windows 任务计划程序未保存开机自启设置".into());
        }
        Ok(status)
    }
}

#[cfg(test)]
mod tests;
