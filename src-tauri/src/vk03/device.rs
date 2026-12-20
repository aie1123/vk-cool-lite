//! VK03 uses a HID feature collection and libusb-win32 MI_03, separate from
//! the A005 cooler's WinUSB protocol. No driver installation, reset or synthetic touch input.
use super::protocol::{self, Result, Wire, DISPLAY, TOUCH};
use libloading::os::windows::{Library, LOAD_LIBRARY_SEARCH_SYSTEM32};
use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::os::windows::{
    fs::OpenOptionsExt,
    io::{AsRawHandle, FromRawHandle, OwnedHandle},
};
use std::ptr::null;
use windows_sys::Win32::{
    Devices::{DeviceAndDriverInstallation::*, HumanInterfaceDevice::*},
    Foundation::{GetLastError, ERROR_ALREADY_EXISTS, ERROR_NO_MORE_FILES, INVALID_HANDLE_VALUE},
    System::{Diagnostics::ToolHelp::*, Threading::CreateMutexW},
};

fn last_error(action: &str) -> String {
    format!("{action}失败，{}", std::io::Error::last_os_error())
}

fn ensure_idle() -> Result<()> {
    unsafe {
        let raw = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if raw == INVALID_HANDLE_VALUE {
            return Err(last_error("检查程序占用"));
        }
        let _snapshot = OwnedHandle::from_raw_handle(raw);
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(raw, &mut entry) == 0 {
            return Err(last_error("枚举进程"));
        }
        loop {
            let name = String::from_utf16_lossy(&entry.szExeFile);
            let exe = name.split('\0').next().unwrap_or_default();
            if [
                "MythCool.exe",
                "MythCoolLite.exe",
                "VK03Studio.exe",
                "MythTool.exe",
            ]
            .iter()
            .any(|s| exe.eq_ignore_ascii_case(s))
            {
                return Err(format!("请先从托盘退出 {exe}，再连接前屏。"));
            }
            if Process32NextW(raw, &mut entry) == 0 {
                if GetLastError() != ERROR_NO_MORE_FILES {
                    return Err(last_error("枚举进程"));
                }
                return Ok(());
            }
        }
    }
}

fn lock_panel() -> Result<OwnedHandle> {
    let name: Vec<_> = "Local\\VKCoolLite_MCVKC03\0".encode_utf16().collect();
    unsafe {
        let raw = CreateMutexW(null(), 0, name.as_ptr());
        if raw.is_null() {
            return Err(last_error("创建前屏锁"));
        }
        let busy = GetLastError() == ERROR_ALREADY_EXISTS;
        let handle = OwnedHandle::from_raw_handle(raw);
        if busy {
            return Err("已有 VK-Cool Lite 前屏会话".into());
        }
        Ok(handle)
    }
}

fn strings(buf: &[u16]) -> impl Iterator<Item = String> + '_ {
    buf.split(|v| *v == 0)
        .take_while(|s| !s.is_empty())
        .map(|s| String::from_utf16_lossy(s).to_ascii_lowercase())
}

fn present_devices() -> Result<Vec<String>> {
    let mut size = 0;
    let flag = CM_GETIDLIST_FILTER_PRESENT;
    unsafe {
        if CM_Get_Device_ID_List_SizeW(&mut size, null(), flag) != CR_SUCCESS {
            return Err("无法读取即插即用设备列表".into());
        }
        let mut buf = vec![0; size as usize];
        if CM_Get_Device_ID_ListW(null(), buf.as_mut_ptr(), size, flag) != CR_SUCCESS {
            return Err("设备列表已变更，请重新检查".into());
        }
        Ok(strings(&buf).collect())
    }
}

// Read Device Manager names independently, even if the companion device is absent.
pub fn device_name(front: bool) -> String {
    use windows_sys::Win32::Devices::Properties::*;
    let (prefix, fallback) = if front {
        ("usb\\vid_345f&pid_9132&mi_03\\", "345F:9132")
    } else {
        ("usb\\vid_374a&pid_a005\\", "374A:A005")
    };
    for id in present_devices()
        .unwrap_or_default()
        .iter()
        .filter(|s| s.starts_with(prefix))
    {
        let id: Vec<u16> = id.encode_utf16().chain([0]).collect();
        let mut node = 0;
        unsafe {
            if CM_Locate_DevNodeW(&mut node, id.as_ptr(), 0) != CR_SUCCESS {
                continue;
            }
            for key in [
                DEVPKEY_Device_FriendlyName,
                DEVPKEY_Device_DeviceDesc,
                DEVPKEY_Device_BusReportedDeviceDesc,
            ] {
                let mut buf = [0u16; 512];
                let mut len = size_of_val(&buf) as u32;
                let mut kind = 0;
                if CM_Get_DevNode_PropertyW(
                    node,
                    &key,
                    &mut kind,
                    buf.as_mut_ptr().cast(),
                    &mut len,
                    0,
                ) == CR_SUCCESS
                    && kind == DEVPROP_TYPE_STRING
                {
                    let name = String::from_utf16_lossy(
                        &buf[..buf.iter().position(|x| *x == 0).unwrap_or(buf.len())],
                    );
                    if !name.trim().is_empty() {
                        return name;
                    }
                }
            }
        }
    }
    fallback.to_owned()
}

fn nodes() -> Result<Vec<String>> {
    let mut ids = Vec::new();
    let mut found = Vec::new();
    for path in present_devices()? {
        let id = if path.starts_with("usb\\vid_345f&pid_9132\\") {
            DISPLAY
        } else if path.starts_with("usb\\vid_374a&pid_a401\\") {
            TOUCH
        } else {
            continue;
        };
        ids.push(id);
        found.push(path);
    }
    protocol::select(&ids)?;
    found.sort();
    Ok(found)
}

fn caps(file: &File) -> Result<HIDP_CAPS> {
    unsafe {
        let mut blob = 0;
        if !HidD_GetPreparsedData(file.as_raw_handle(), &mut blob) {
            return Err(last_error("读取 HID 能力"));
        }
        let mut caps = HIDP_CAPS::default();
        let status = HidP_GetCaps(blob, &mut caps);
        HidD_FreePreparsedData(blob);
        if status != HIDP_STATUS_SUCCESS {
            return Err("无法确认 HID 用途".into());
        }
        Ok(caps)
    }
}

fn hid_paths() -> Result<(String, String)> {
    let mut size = 0;
    let flag = CM_GET_DEVICE_INTERFACE_LIST_PRESENT;
    let mut buf;
    unsafe {
        let mut guid = std::mem::zeroed();
        HidD_GetHidGuid(&mut guid);
        if CM_Get_Device_Interface_List_SizeW(&mut size, &guid, null(), flag) != CR_SUCCESS {
            return Err("无法读取 HID 列表".into());
        }
        buf = vec![0; size as usize];
        if CM_Get_Device_Interface_ListW(&guid, null(), buf.as_mut_ptr(), size, flag) != CR_SUCCESS
        {
            return Err("HID 列表已变更".into());
        }
    }
    let mut controls = Vec::new();
    let mut touches = Vec::new();
    for path in strings(&buf) {
        let control = path.starts_with(r"\\?\hid#vid_345f&pid_9132&mi_00");
        if !control && !path.starts_with(r"\\?\hid#vid_374a&pid_a401") {
            continue;
        }
        // Zero access is sufficient for the HID descriptor, including system touch devices.
        let file = OpenOptions::new()
            .read(true)
            .access_mode(0)
            .open(&path)
            .map_err(|_| last_error("检查 HID 描述符"))?;
        let c = caps(&file)?;
        match (control, c.UsagePage, c.Usage) {
            (true, 0xff00, 1) if c.FeatureReportByteLength == 9 => controls.push(path),
            (false, 13, 4) => touches.push(path),
            _ => {}
        }
    }
    if controls.len() != 1 || touches.len() != 1 {
        return Err(format!(
            "HID 未唯一匹配，控制 {}，触摸 {}",
            controls.len(),
            touches.len()
        ));
    }
    Ok((controls.remove(0), touches.remove(0)))
}

pub fn touch_input() -> Result<File> {
    let (_, path) = hid_paths()?;
    OpenOptions::new()
        .read(true)
        .custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OVERLAPPED)
        .open(path)
        .map_err(|e| format!("触摸接口不可用：{e}"))
}

pub const INVENTORY: &str = "345F:9132 + 374A:A401 · HID FF00:01 / 0D:04 · libusb0 x64";
pub fn inventory() -> Result<String> {
    nodes()?;
    hid_paths()?;
    Api::load()?;
    Ok(format!(
        "{} / {} · {INVENTORY}。仅查接口，未初始化或推屏。",
        device_name(false),
        device_name(true)
    ))
}

// Prefixes of libusb-win32's byte-packed usb_bus and usb_device (lusb0_usb.h).
// The driver owns both lists until the next usb_find_* call. Only traverse while
// holding the per-session lock. We parse configuration bytes separately.
#[repr(C, packed)]
struct Bus {
    next: *mut Bus,
    prev: *mut Bus,
    dirname: [u8; 512],
    devices: *mut Device,
}
#[repr(C, packed)]
struct Device {
    next: *mut Device,
    prev: *mut Device,
    filename: [u8; 512],
    bus: *mut Bus,
    descriptor: [u8; 18],
}
type Handle = *mut c_void;
type Claim = unsafe extern "C" fn(Handle, i32) -> i32;

struct Api {
    _dll: Library,
    init: unsafe extern "C" fn(),
    buses: unsafe extern "C" fn() -> i32,
    devices: unsafe extern "C" fn() -> i32,
    list: unsafe extern "C" fn() -> *mut Bus,
    open: unsafe extern "C" fn(*mut Device) -> Handle,
    close: unsafe extern "C" fn(Handle) -> i32,
    descriptor: unsafe extern "C" fn(Handle, u8, u8, *mut u8, i32) -> i32,
    claim: Claim,
    release: Claim,
    write: unsafe extern "C" fn(Handle, i32, *const u8, i32, i32) -> i32,
}

impl Api {
    fn load() -> Result<Self> {
        // Never load libusb0 from the application directory or PATH.
        unsafe {
            let dll = Library::load_with_flags("libusb0.dll", LOAD_LIBRARY_SEARCH_SYSTEM32)
                .map_err(|e| format!("无法加载系统 64 位 libusb0.dll ({e})"))?;
            macro_rules! symbol {
                ($s:literal) => {
                    *dll.get($s).map_err(|e| format!("libusb0 接口缺失 ({e})"))?
                };
            }
            Ok(Self {
                init: symbol!(b"usb_init"),
                buses: symbol!(b"usb_find_busses"),
                devices: symbol!(b"usb_find_devices"),
                list: symbol!(b"usb_get_busses"),
                open: symbol!(b"usb_open"),
                close: symbol!(b"usb_close"),
                descriptor: symbol!(b"usb_get_descriptor"),
                claim: symbol!(b"usb_claim_interface"),
                release: symbol!(b"usb_release_interface"),
                write: symbol!(b"usb_bulk_write"),
                _dll: dll,
            })
        }
    }

    fn unique(&self) -> Result<*mut Device> {
        let mut matches = Vec::new();
        unsafe {
            (self.init)();
            if (self.buses)() < 0 || (self.devices)() < 0 {
                return Err("libusb0 枚举失败".into());
            }
            let mut bus = (self.list)();
            while !bus.is_null() {
                let mut dev = (*bus).devices;
                while !dev.is_null() {
                    let d = (*dev).descriptor;
                    if d[0..2] == [18, 1] && d[8..12] == [0x5f, 0x34, 0x32, 0x91] && d[17] == 1 {
                        matches.push(dev);
                    }
                    dev = (*dev).next;
                }
                bus = (*bus).next;
            }
        }
        if matches.len() != 1 {
            return Err(format!(
                "libusb0 显示设备匹配数 {}，需要 1 台",
                matches.len()
            ));
        }
        Ok(matches[0])
    }
}

pub struct Panel {
    api: Api,
    usb: Handle,
    hid: File,
    claimed: Option<u8>,
    _lock: OwnedHandle,
}

impl Panel {
    pub fn open(claim: bool) -> Result<(Self, protocol::Profile)> {
        let lock = lock_panel()?;
        ensure_idle()?;
        let before = nodes()?;
        let (path, _) = hid_paths()?;
        let api = Api::load()?;
        let dev = api.unique()?;
        let hid = OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .map_err(|_| last_error("打开控制 HID"))?;
        let usb = unsafe { (api.open)(dev) };
        if usb.is_null() {
            return Err("打开 libusb0 显示接口失败，检查占用".into());
        }
        let mut panel = Self {
            api,
            usb,
            hid,
            claimed: None,
            _lock: lock,
        };
        let mut raw = [0u8; 4096];
        let n = unsafe { (panel.api.descriptor)(usb, 2, 0, raw.as_mut_ptr(), raw.len() as i32) };
        if !(9..=4096).contains(&n) {
            return Err(format!("读取 MS USB 配置失败 ({n})"));
        }
        let iface = protocol::interface(&raw[..n as usize])?;
        let profile = protocol::identify(|addr| panel.read(addr))?;
        if before != nodes()? {
            return Err("校验期间设备发生变化".into());
        }
        if claim {
            ensure_idle()?;
            let rc = unsafe { (panel.api.claim)(usb, i32::from(iface)) };
            if rc < 0 {
                return Err(format!("无法申请 MI_03，可能被占用 ({rc})"));
            }
            panel.claimed = Some(iface);
            if before != nodes()? {
                return Err("申请接口期间设备发生变化".into());
            }
        }
        Ok((panel, profile))
    }
}

impl Drop for Panel {
    fn drop(&mut self) {
        unsafe {
            if let Some(iface) = self.claimed.take() {
                (self.api.release)(self.usb, i32::from(iface));
            }
            (self.api.close)(self.usb);
        }
    }
}

impl Wire for Panel {
    fn feature(&mut self, data: &[u8]) -> Result<()> {
        if data.len() > 8 || (self.claimed.is_none() && data.first() != Some(&181)) {
            return Err("拒绝未申请显示接口的写入".into());
        }
        let mut report = [0; 9];
        report[1..1 + data.len()].copy_from_slice(data);
        if !unsafe { HidD_SetFeature(self.hid.as_raw_handle(), report.as_ptr().cast(), 9) } {
            return Err(last_error("HID 发送"));
        }
        Ok(())
    }

    fn read(&mut self, reg: u16) -> Result<u8> {
        let [hi, lo] = reg.to_be_bytes();
        self.feature(&[181, hi, lo])?;
        let mut report = [0u8; 9];
        if !unsafe { HidD_GetFeature(self.hid.as_raw_handle(), report.as_mut_ptr().cast(), 9) } {
            return Err(last_error("HID 读取"));
        }
        Ok(report[4])
    }

    fn bulk(&mut self, bytes: &[u8]) -> Result<usize> {
        if self.claimed.is_none() {
            return Err("未申请显示接口".into());
        }
        let n = unsafe { (self.api.write)(self.usb, 4, bytes.as_ptr(), bytes.len() as i32, 1500) };
        usize::try_from(n).map_err(|_| format!("前屏 USB 写入失败 ({n})"))
    }
}
