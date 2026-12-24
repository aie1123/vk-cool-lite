//! Only the front-panel touch handler calls these operations. No Tauri command.
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use windows::{
    core::Result as WinResult,
    Win32::{
        Foundation::RPC_E_CHANGED_MODE,
        Media::Audio::{
            eCapture, eMultimedia, eRender, EDataFlow, Endpoints::IAudioEndpointVolume,
            IMMDeviceEnumerator, MMDeviceEnumerator,
        },
        System::{
            Com::{
                CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, CLSCTX_INPROC_SERVER,
                COINIT_MULTITHREADED,
            },
            Shutdown::{
                ExitWindowsEx, EWX_POWEROFF, EWX_REBOOT, EXIT_WINDOWS_FLAGS,
                SHTDN_REASON_FLAG_PLANNED,
            },
        },
    },
};
use windows_sys::Win32::{
    Foundation::{GetLastError, ERROR_SUCCESS},
    Security::{
        AdjustTokenPrivileges, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED, SE_SHUTDOWN_NAME,
        TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
    },
    System::{
        Power::SetSuspendState,
        Threading::{GetCurrentProcess, OpenProcessToken},
    },
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Command {
    Mic,
    Speaker,
    Sleep,
    Restart,
    Shutdown,
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

fn with_audio<T>(work: impl FnOnce(&IMMDeviceEnumerator) -> WinResult<T>) -> WinResult<T> {
    // An existing STA can use Core Audio too. Balance only our own successful
    // initialization (including S_FALSE), after dropping all COM interfaces.
    let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let _apartment = if hr == RPC_E_CHANGED_MODE {
        None
    } else {
        hr.ok()?;
        Some(Apartment)
    };
    let devices = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)? };
    work(&devices)
}

fn endpoint(devices: &IMMDeviceEnumerator, flow: EDataFlow) -> WinResult<IAudioEndpointVolume> {
    unsafe {
        devices
            .GetDefaultAudioEndpoint(flow, eMultimedia)?
            .Activate(CLSCTX_ALL, None)
    }
}

fn read_states(read: impl FnMut(EDataFlow) -> Option<bool>) -> [Option<bool>; 2] {
    [eCapture, eRender].map(read)
}

/// Microphone, then speaker. An unavailable endpoint has no mute state.
pub(super) fn audio_state() -> [Option<bool>; 2] {
    if cfg!(test) {
        return [None; 2];
    }
    with_audio(|devices| {
        Ok(read_states(|flow| {
            let volume = endpoint(devices, flow).ok()?;
            unsafe { volume.GetMute().ok().map(|flag| flag.as_bool()) }
        }))
    })
    .unwrap_or_default()
}

// Windows requires SeShutdownPrivilege even for sleep. Restore exactly the
// previous setting once the request has returned, including error paths.
struct ShutdownPrivilege {
    token: OwnedHandle,
    previous: TOKEN_PRIVILEGES,
}

impl ShutdownPrivilege {
    fn acquire() -> std::io::Result<Self> {
        unsafe {
            let mut raw = std::ptr::null_mut();
            if OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
                &mut raw,
            ) == 0
            {
                return Err(std::io::Error::last_os_error());
            }
            let token = OwnedHandle::from_raw_handle(raw);
            let mut request = TOKEN_PRIVILEGES {
                PrivilegeCount: 1,
                ..Default::default()
            };
            let privilege = &mut request.Privileges[0];
            if LookupPrivilegeValueW(std::ptr::null(), SE_SHUTDOWN_NAME, &mut privilege.Luid) == 0 {
                return Err(std::io::Error::last_os_error());
            }
            privilege.Attributes = SE_PRIVILEGE_ENABLED;
            let mut previous = TOKEN_PRIVILEGES::default();
            let mut size = 0;
            let ok = AdjustTokenPrivileges(
                raw,
                0,
                &request,
                std::mem::size_of_val(&previous) as u32,
                &mut previous,
                &mut size,
            );
            // A successful return can still mean ERROR_NOT_ALL_ASSIGNED.
            let code = GetLastError();
            if ok == 0 || code != ERROR_SUCCESS {
                return Err(std::io::Error::from_raw_os_error(code as i32));
            }
            Ok(Self { token, previous })
        }
    }
}
impl Drop for ShutdownPrivilege {
    fn drop(&mut self) {
        if self.previous.PrivilegeCount != 0 {
            unsafe {
                AdjustTokenPrivileges(
                    self.token.as_raw_handle(),
                    0,
                    &self.previous,
                    0,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                );
            }
        }
    }
}

#[derive(Debug, PartialEq)]
enum Operation {
    Toggle(EDataFlow),
    Sleep,
    Exit(EXIT_WINDOWS_FLAGS),
}

fn operation(command: Command) -> Operation {
    match command {
        Command::Mic => Operation::Toggle(eCapture),
        Command::Speaker => Operation::Toggle(eRender),
        Command::Sleep => Operation::Sleep,
        Command::Restart => Operation::Exit(EWX_REBOOT),
        Command::Shutdown => Operation::Exit(EWX_POWEROFF),
    }
}

/// The gesture handler confirms a power action before it reaches this boundary.
pub(super) fn execute(command: Command) -> Result<(), String> {
    if cfg!(test) {
        return Err("测试模式已禁用系统操作".into());
    }
    match operation(command) {
        Operation::Toggle(flow) => with_audio(|devices| {
            let volume = endpoint(devices, flow)?;
            unsafe {
                let muted = volume.GetMute()?.as_bool();
                volume.SetMute(!muted, std::ptr::null())
            }
        })
        .map_err(|e| format!("切换默认音频设备静音失败：{e}")),
        Operation::Sleep => {
            let _guard =
                ShutdownPrivilege::acquire().map_err(|e| format!("无法取得睡眠权限：{e}"))?;
            if unsafe { SetSuspendState(false, false, false) } {
                Ok(())
            } else {
                Err(format!("请求睡眠失败：{}", std::io::Error::last_os_error()))
            }
        }
        Operation::Exit(flags) => {
            let _guard =
                ShutdownPrivilege::acquire().map_err(|e| format!("无法取得关机权限：{e}"))?;
            unsafe { ExitWindowsEx(flags, SHTDN_REASON_FLAG_PLANNED) }
                .map_err(|e| format!("请求关机或重启失败：{e}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_controls_show_two_independent_mute_states() {
        let states = read_states(|flow| Some(flow == eCapture));
        assert_eq!(states, [Some(true), Some(false)]);
        let offline_mic = read_states(|flow| (flow == eRender).then_some(true));
        assert_eq!(offline_mic, [None, Some(true)]);
    }

    #[test]
    fn system_controls_only_address_the_requested_endpoint_or_graceful_power_mode() {
        assert_eq!(operation(Command::Mic), Operation::Toggle(eCapture));
        assert_eq!(operation(Command::Speaker), Operation::Toggle(eRender));
        assert_eq!(operation(Command::Sleep), Operation::Sleep);
        assert_eq!(operation(Command::Restart), Operation::Exit(EWX_REBOOT));
        assert_eq!(operation(Command::Shutdown), Operation::Exit(EWX_POWEROFF));
    }
}
