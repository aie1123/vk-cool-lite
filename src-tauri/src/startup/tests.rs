//! Use the Windows task definition and XML parser, never register a task.
use super::*;
use std::collections::HashMap;

#[derive(Default)]
struct Offline(HashMap<String, ITaskDefinition>);

impl Tasks for Offline {
    fn read(&self, name: &str) -> Result<Option<ITaskDefinition>> {
        Ok(self.0.get(name).cloned())
    }

    fn write(&mut self, name: &str, task: &ITaskDefinition, update: bool) -> Result<()> {
        assert_eq!(self.0.contains_key(name), update);
        self.0.insert(name.to_owned(), task.clone());
        Ok(())
    }

    fn remove(&mut self, name: &str) -> Result<()> {
        self.0.remove(name).ok_or("missing task")?;
        Ok(())
    }
}

const EXE: &str = r"D:\监控 Tools & LCD\vk-cool-lite.exe";

#[test]
fn logon_never_raises_a_window_even_if_a_manual_instance_won_the_race() {
    let silent = || ["--silent".to_string()].into_iter();
    let normal = || std::iter::empty::<String>();
    assert_eq!(launch(silent(), true), Launch::Tray);
    assert_eq!(launch(silent(), false), Launch::Exit);
    assert_eq!(launch(normal(), false), Launch::Focus);
    assert_eq!(launch(normal(), true), Launch::Window);
}

#[test]
#[ignore = "Read-only: queries Windows Task Scheduler without registering or launching anything."]
fn local_logon_status_is_readable_without_a_write() {
    assert!(matches!(
        current(None).unwrap(),
        Status::Off | Status::On | Status::Repair
    ));
}

#[test]
fn foreign_task_is_untouched_and_legacy_logon_cannot_create_a_second_entry() {
    let _com = Apartment::open().unwrap();
    let startup = Startup::local(Path::new(EXE)).unwrap();
    let mut tasks = Offline::default();
    startup.apply(&mut tasks, Some(true)).unwrap();
    let (name, task) = tasks.0.drain().next().unwrap();
    unsafe {
        task.RegistrationInfo()
            .unwrap()
            .SetSource(&"Other".into())
            .unwrap()
    };
    tasks.0.insert(name.clone(), task.clone());
    for request in [None, Some(true), Some(false)] {
        assert!(startup.apply(&mut tasks, request).is_err());
        assert!(tasks.0.contains_key(&name));
    }
    tasks.0.clear();
    tasks.0.insert("VK-Cool-Lite".into(), task);
    assert!(startup.apply(&mut tasks, Some(true)).is_err());
    assert_eq!(tasks.0.len(), 1);
    assert!(tasks.0.contains_key("VK-Cool-Lite"));
}

#[test]
fn moving_the_exe_or_disabling_the_task_is_visible_and_only_an_explicit_opt_in_repairs_it() {
    let _com = Apartment::open().unwrap();
    let old = Startup::local(Path::new(EXE)).unwrap();
    let new = Startup::local(Path::new(r"E:\Vk Cool\vk-cool-lite.exe")).unwrap();
    let mut tasks = Offline::default();
    old.apply(&mut tasks, Some(true)).unwrap();
    assert_eq!(new.apply(&mut tasks, None).unwrap(), Status::Repair);
    assert_eq!(old.apply(&mut tasks, None).unwrap(), Status::On);
    assert_eq!(new.apply(&mut tasks, Some(true)).unwrap(), Status::On);
    assert_eq!(tasks.0.len(), 1);
    let task = tasks.0.values().next().unwrap();
    unsafe { task.Settings().unwrap().SetEnabled(false.into()).unwrap() };
    assert_eq!(new.apply(&mut tasks, None).unwrap(), Status::Off);
    assert_eq!(new.apply(&mut tasks, Some(true)).unwrap(), Status::On);
    let task = tasks.0.values().next().unwrap();
    unsafe {
        task.Principal()
            .unwrap()
            .SetRunLevel(TASK_RUNLEVEL_LUA)
            .unwrap()
    };
    assert_eq!(new.apply(&mut tasks, None).unwrap(), Status::Repair);
    assert_eq!(new.apply(&mut tasks, Some(false)).unwrap(), Status::Off);
}

#[test]
fn repeated_changes_read_back_one_task_and_switching_off_removes_it() {
    let _com = Apartment::open().unwrap();
    let startup = Startup::local(Path::new(EXE)).unwrap();
    let mut tasks = Offline::default();
    for active in [true, true, false, false] {
        let expected = if active { Status::On } else { Status::Off };
        assert_eq!(startup.apply(&mut tasks, Some(active)).unwrap(), expected);
        assert_eq!(tasks.0.len(), usize::from(active));
        assert_eq!(startup.apply(&mut tasks, None).unwrap(), expected);
    }
}

#[test]
fn opt_in_runs_the_portable_copy_elevated_at_user_logon_without_opening_a_window() {
    let _com = Apartment::open().unwrap();
    let startup = Startup::local(Path::new(EXE)).unwrap();
    let mut tasks = Offline::default();
    assert_eq!(startup.apply(&mut tasks, None).unwrap(), Status::Off);
    assert!(tasks.0.is_empty());
    assert_eq!(startup.apply(&mut tasks, Some(true)).unwrap(), Status::On);
    let mut xml = BSTR::new();
    unsafe { tasks.0.values().next().unwrap().XmlText(&mut xml).unwrap() };
    // Exercise the native XML round trip without registering anything.
    let restored = unsafe { startup.service.NewTask(0).unwrap() };
    unsafe { restored.SetXmlText(&xml).unwrap() };
    *tasks.0.values_mut().next().unwrap() = restored;
    assert_eq!(startup.apply(&mut tasks, None).unwrap(), Status::On);
    let text = xml.to_string();
    for expected in [
        "<LogonTrigger>",
        "<UserId>",
        "<LogonType>InteractiveToken</LogonType>",
        "<RunLevel>HighestAvailable</RunLevel>",
        "<MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>",
        "<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>",
        r"<Command>D:\监控 Tools &amp; LCD\vk-cool-lite.exe</Command>",
        r"<WorkingDirectory>D:\监控 Tools &amp; LCD</WorkingDirectory>",
        "<Arguments>--silent</Arguments>",
    ] {
        assert!(text.contains(expected), "{expected}");
    }
}
