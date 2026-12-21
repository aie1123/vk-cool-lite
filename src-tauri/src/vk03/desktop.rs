//! Only the temporary display created by Lite may feed MCVKC03.
use std::ptr::{null, null_mut};
use windows_sys::{
    core::w,
    Win32::{
        Devices::{DeviceAndDriverInstallation::*, Enumeration::Pnp::*, Properties::*},
        Graphics::Gdi::*,
        UI::{HiDpi::*, WindowsAndMessaging::*},
    },
};

const INSTANCE: &str = r"SWD\VKCoolLite\MCVKC03";

// Default lifetime is SwDeviceLifetimeHandle, including on process termination.
struct Device(HSWDEVICE);
impl Drop for Device {
    fn drop(&mut self) {
        unsafe { SwDeviceClose(self.0) }
    }
}

impl Device {
    fn open() -> Result<Self, String> {
        // No borrowed context. Successful display enumeration, not just PnP
        // creation, determines when the desktop is ready to read.
        unsafe extern "system" fn created(
            _: HSWDEVICE,
            _: i32,
            _: *const std::ffi::c_void,
            _: *const u16,
        ) {
        }
        let info = SW_DEVICE_CREATE_INFO {
            cbSize: size_of::<SW_DEVICE_CREATE_INFO>() as u32,
            pszInstanceId: w!("MCVKC03"),
            pszzHardwareIds: w!("MttVDD\0"),
            pszDeviceDescription: w!("VK-Cool Lite MCVKC03"),
            CapabilityFlags: (SWDeviceCapabilitiesRemovable
                | SWDeviceCapabilitiesSilentInstall
                | SWDeviceCapabilitiesDriverRequired) as u32,
            ..Default::default()
        };
        let mut device = null_mut();
        let hr = unsafe {
            SwDeviceCreate(
                w!("VKCoolLite"),
                w!("HTREE\\ROOT\\0"),
                &info,
                0,
                null(),
                Some(created),
                null(),
                &mut device,
            )
        };
        if hr < 0 {
            return Err(format!(
                "创建 Windows 副屏失败 (0x{hr:08X})，请检查管理员权限和 MttVDD 驱动"
            ));
        }
        Ok(Self(device))
    }
}

fn text(value: &[u16]) -> String {
    String::from_utf16_lossy(&value[..value.iter().position(|c| *c == 0).unwrap_or(value.len())])
}

// EnumDisplayDevices returns the hardware ID "MttVDD" for *all* adapters using
// this driver. Resolve the active monitor interface back to its actual PnP parent.
fn monitor_parent(device: &DISPLAY_DEVICEW) -> Option<String> {
    let mut monitor = DISPLAY_DEVICEW {
        cb: size_of::<DISPLAY_DEVICEW>() as u32,
        ..Default::default()
    };
    let mut id = [0u16; 256];
    let mut size = size_of_val(&id) as u32;
    let mut kind = 0;
    let (mut node, mut parent) = (0, 0);
    unsafe {
        if EnumDisplayDevicesW(
            device.DeviceName.as_ptr(),
            0,
            &mut monitor,
            EDD_GET_DEVICE_INTERFACE_NAME,
        ) == 0
            || CM_Get_Device_Interface_PropertyW(
                monitor.DeviceID.as_ptr(),
                &DEVPKEY_Device_InstanceId,
                &mut kind,
                id.as_mut_ptr().cast(),
                &mut size,
                0,
            ) != CR_SUCCESS
            || kind != DEVPROP_TYPE_STRING
            || CM_Locate_DevNodeW(&mut node, id.as_ptr(), 0) != CR_SUCCESS
            || CM_Get_Parent(&mut parent, node, 0) != CR_SUCCESS
            || CM_Get_Device_IDW(parent, id.as_mut_ptr(), id.len() as u32, 0) != CR_SUCCESS
        {
            return None;
        }
    }
    Some(text(&id))
}

fn outputs() -> Vec<Output> {
    let mut devices = Vec::new();
    for index in 0.. {
        let mut d = DISPLAY_DEVICEW {
            cb: size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        if unsafe { EnumDisplayDevicesW(null(), index, &mut d, 0) } == 0 {
            break;
        }
        if d.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP == 0 {
            continue;
        }
        let mut mode = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        if unsafe { EnumDisplaySettingsW(d.DeviceName.as_ptr(), ENUM_CURRENT_SETTINGS, &mut mode) }
            == 0
        {
            continue;
        }
        let origin = unsafe { mode.Anonymous1.Anonymous2.dmPosition };
        let hw = text(&d.DeviceID);
        devices.push(Output {
            adapter: if hw.eq_ignore_ascii_case("MttVDD") {
                monitor_parent(&d).unwrap_or_default()
            } else {
                hw
            },
            name: text(&d.DeviceName),
            primary: d.StateFlags & DISPLAY_DEVICE_PRIMARY_DEVICE != 0,
            active: true,
            left: origin.x,
            top: origin.y,
            width: mode.dmPelsWidth,
            height: mode.dmPelsHeight,
        });
    }
    devices
}

// A top-down 32-bit DIB. Keep the allocation and DC on the USB worker.
struct Surface {
    previous: Vec<u8>,
    dc: HDC,
    bitmap: HBITMAP,
    pixels: *mut u8,
    width: i32,
    height: i32,
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            DeleteDC(self.dc);
            DeleteObject(self.bitmap);
        }
    }
}

impl Surface {
    fn new(width: i32, height: i32) -> Result<Self, String> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return Err("创建副屏画布失败".into());
            }
            let mut ptr = null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut ptr, null_mut(), 0);
            let dst = Self {
                previous: Vec::new(),
                dc,
                bitmap,
                pixels: ptr.cast(),
                width,
                height,
            };
            if ptr.is_null() || bitmap.is_null() || SelectObject(dc, bitmap).is_null() {
                return Err("创建副屏位图失败".into());
            }
            Ok(dst)
        }
    }

    fn copy_from(&mut self, src: HDC, w: i32, h: i32) -> Result<(), String> {
        let (dw, dh) = (self.width, self.height);
        let ok = unsafe {
            if (w, h) == (dw, dh) {
                BitBlt(self.dc, 0, 0, dw, dh, src, 0, 0, SRCCOPY | CAPTUREBLT)
            } else if (w, h) == (dw * 2, dh * 2) {
                SetStretchBltMode(self.dc, HALFTONE);
                SetBrushOrgEx(self.dc, 0, 0, null_mut());
                StretchBlt(self.dc, 0, 0, dw, dh, src, 0, 0, w, h, SRCCOPY | CAPTUREBLT)
            } else {
                return Err("请将虚拟副屏设为 960×360 或 1920×720".into());
            }
        };
        if ok == 0 {
            return Err("无法读取扩展桌面画面".into());
        }
        Ok(())
    }

    fn changed(&mut self) -> bool {
        // Compare the top-down BGRX data before allocating or swizzling RGBA.
        let raw = unsafe {
            GdiFlush();
            std::slice::from_raw_parts(self.pixels, (self.width * self.height * 4) as usize)
        };
        if self.previous == raw {
            return false;
        }
        self.previous.clear();
        self.previous.extend_from_slice(raw);
        true
    }
    fn rgba(&mut self) -> Vec<u8> {
        let mut frame = unsafe {
            GdiFlush();
            std::slice::from_raw_parts(self.pixels, (self.width * self.height * 4) as usize)
                .to_vec()
        };
        for pixel in frame.chunks_exact_mut(4) {
            pixel.swap(0, 2);
            pixel[3] = 255;
        }
        frame
    }
    fn cursor(&self, output: &Output) {
        let mut cursor = CURSORINFO {
            cbSize: size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        unsafe {
            if GetCursorInfo(&mut cursor) == 0 || cursor.flags != CURSOR_SHOWING {
                return;
            }
            let x = cursor.ptScreenPos.x - output.left;
            let y = cursor.ptScreenPos.y - output.top;
            if x < 0 || y < 0 || x >= output.width as i32 || y >= output.height as i32 {
                return;
            }
            let mut icon = ICONINFO::default();
            if GetIconInfo(cursor.hCursor, &mut icon) == 0 {
                return;
            }
            let scale = output.width as i32 / self.width;
            DrawIconEx(
                self.dc,
                (x - icon.xHotspot as i32) / scale,
                (y - icon.yHotspot as i32) / scale,
                cursor.hCursor,
                GetSystemMetrics(SM_CXCURSOR) / scale,
                GetSystemMetrics(SM_CYCURSOR) / scale,
                0,
                null_mut(),
                DI_NORMAL,
            );
            if !icon.hbmColor.is_null() {
                DeleteObject(icon.hbmColor);
            }
            if !icon.hbmMask.is_null() {
                DeleteObject(icon.hbmMask);
            }
        }
    }
}

struct ScreenDc(HDC);
impl Drop for ScreenDc {
    fn drop(&mut self) {
        unsafe {
            DeleteDC(self.0);
        }
    }
}

pub(super) struct Session {
    requested: Option<bool>,
    failures: u8,
    pub mode_error: Option<String>,
    screen: Option<(String, ScreenDc)>,
    dst: Surface,
    _device: Device,
    started: std::time::Instant,
    previous_dpi: DPI_AWARENESS_CONTEXT,
}

impl Drop for Session {
    fn drop(&mut self) {
        if !self.previous_dpi.is_null() {
            unsafe {
                SetThreadDpiAwarenessContext(self.previous_dpi);
            }
        }
    }
}

impl Session {
    pub fn open() -> Result<Self, String> {
        Ok(Self {
            screen: None,
            requested: None,
            failures: 0,
            mode_error: None,
            dst: Surface::new(960, 360)?,
            _device: Device::open()?,
            started: std::time::Instant::now(),
            previous_dpi: unsafe {
                SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)
            },
        })
    }

    // Never fall back to the desktop DC. Recheck identity and active mode before
    // every read because display names can be recycled during a topology change.
    pub fn frame(
        &mut self,
        force: bool,
        spacious: bool,
    ) -> Result<Option<(Output, Option<Vec<u8>>)>, String> {
        let frame = self.capture(force, spacious);
        // A projection transition can invalidate a DC between enumeration and
        // BitBlt. Release it and re-verify the named target before retrying.
        if frame.is_err() && self.screen.take().is_some() && self.failures < 3 {
            self.failures += 1;
            return Ok(None);
        }
        if matches!(&frame, Ok(Some(_))) {
            self.failures = 0;
        }
        frame
    }
    fn capture(
        &mut self,
        force: bool,
        spacious: bool,
    ) -> Result<Option<(Output, Option<Vec<u8>>)>, String> {
        let mut matches = outputs().into_iter().filter(Output::is_front);
        let Some(d) = matches.next() else {
            // Win+P can remove the active path without unplugging the adapter.
            // Release only the old DC. The same handle can become active again.
            self.screen.take();
            self.requested = None;
            let (mut node, mut state, mut problem) = (0, 0, 0);
            let online = unsafe {
                CM_Locate_DevNodeW(&mut node, w!("SWD\\VKCoolLite\\MCVKC03"), 0) == CR_SUCCESS
                    && CM_Get_DevNode_Status(&mut state, &mut problem, node, 0) == CR_SUCCESS
                    && state & DN_STARTED != 0
                    && problem == 0
            };
            if !online && self.started.elapsed().as_secs() >= 12 {
                return Err(
                    "未找到 MCVKC03 扩展桌面，请检查 MttVDD 驱动和 Windows 扩展模式".into(),
                );
            }
            return Ok(None);
        };
        if matches.next().is_some() {
            return Err("检测到多个匹配的副屏，已停止取帧".into());
        }
        if self.requested != Some(spacious) {
            self.requested = Some(spacious);
            self.mode_error = None;
            if let Some((width, height)) = d.requested_size(spacious) {
                self.screen.take();
                match d.resize(width, height) {
                    Ok(()) => return Ok(None),
                    Err(err) => self.mode_error = Some(err),
                }
            }
        }
        if self.screen.as_ref().is_none_or(|(name, _)| name != &d.name) {
            let name: Vec<_> = d.name.encode_utf16().chain([0]).collect();
            let dc = unsafe { CreateDCW(name.as_ptr(), name.as_ptr(), null(), null()) };
            if dc.is_null() {
                return Err("无法打开 MCVKC03 扩展桌面".into());
            }
            self.screen = Some((d.name.clone(), ScreenDc(dc)));
        }
        let (_, ScreenDc(dc)) = self.screen.as_ref().ok_or("副屏未连接")?;
        let dc = *dc;
        let (w, h) = unsafe {
            (
                GetDeviceCaps(dc, HORZRES as i32),
                GetDeviceCaps(dc, VERTRES as i32),
            )
        };
        if (w as u32, h as u32) != (d.width, d.height) {
            return Err("副屏显示模式已改变，请重新启用扩展桌面".into());
        }
        self.dst.copy_from(dc, w, h)?;
        self.dst.cursor(&d);
        let changed = self.dst.changed();
        Ok(Some((d, (changed || force).then(|| self.dst.rgba()))))
    }
}

pub(super) fn cadence(limit: u8, idle: std::time::Duration) -> std::time::Duration {
    if idle >= std::time::Duration::from_millis(750) {
        std::time::Duration::from_millis(200)
    } else {
        std::time::Duration::from_secs_f64(1. / limit.clamp(15, 30) as f64)
    }
}

// MCVKC03 can time out on the first USB write after a long static desktop.
// Match the monitor's 1 Hz idle cadence, measured from a successful transfer.
pub(super) fn needs_transfer(changed: bool, elapsed: std::time::Duration) -> bool {
    elapsed >= std::time::Duration::from_secs(1) || changed
}

#[test]
fn spacing_targets_only_the_verified_secondary_with_two_exact_modes() {
    let mut d = Output {
        adapter: INSTANCE.into(),
        name: r"\\.\DISPLAY4".into(),
        active: true,
        primary: false,
        left: 2560,
        top: 0,
        width: 960,
        height: 360,
    };
    assert_eq!(d.requested_size(true), Some((1920, 720)));
    assert_eq!(d.requested_size(false), None);
    d.width = 1920;
    d.height = 720;
    assert_eq!(d.requested_size(false), Some((960, 360)));
    d.primary = true;
    assert_eq!(d.requested_size(false), None);
    d.primary = false;
    d.adapter = "GameViewer".into();
    assert_eq!(d.requested_size(false), None);
}

#[test]
fn desktop_tracks_motion_at_the_selected_limit_and_backs_off_when_idle() {
    use std::time::Duration;
    for rate in [15, 24, 30] {
        assert_eq!(
            cadence(rate, Duration::ZERO),
            Duration::from_secs_f64(1. / rate as f64)
        );
        assert_eq!(
            cadence(rate, Duration::from_secs(2)),
            Duration::from_millis(200)
        );
    }
    let mut dst = Surface::new(960, 360).unwrap();
    unsafe {
        PatBlt(dst.dc, 0, 0, 960, 360, BLACKNESS);
    }
    assert!(dst.changed());
    assert!(!dst.changed());
    unsafe {
        PatBlt(dst.dc, 959, 359, 1, 1, WHITENESS);
    }
    assert!(dst.changed());
    assert!(!dst.changed());
}

#[test]
fn static_desktop_keeps_the_usb_stream_alive_while_changes_go_out_immediately() {
    use std::time::Duration;
    assert!(needs_transfer(true, Duration::ZERO));
    assert!(!needs_transfer(false, Duration::from_millis(67)));
    assert!(needs_transfer(true, Duration::from_millis(67)));
    assert!(needs_transfer(false, Duration::from_secs(1)));
}

#[test]
fn desktop_pixels_keep_top_left_origin_rgb_and_wide_aspect() {
    for (w, h) in [(960, 360), (1920, 720)] {
        let src = Surface::new(w, h).unwrap();
        unsafe {
            PatBlt(src.dc, 0, 0, w, h, BLACKNESS);
            PatBlt(src.dc, 0, 0, w / 2, h / 2, WHITENESS);
            let red = CreateSolidBrush(0x0000ff);
            let rect = windows_sys::Win32::Foundation::RECT {
                left: w / 2,
                top: h / 2,
                right: w,
                bottom: h,
            };
            FillRect(src.dc, &rect, red);
            DeleteObject(red);
        }
        let mut dst = Surface::new(960, 360).unwrap();
        dst.copy_from(src.dc, w, h).unwrap();
        let rgba = dst.rgba();
        let at = |x: usize, y: usize| &rgba[(960 * y + x) * 4..][..4];
        assert_eq!(rgba.len(), 960 * 360 * 4);
        assert_eq!(at(0, 0), [255; 4]);
        assert_eq!(at(959, 0), [0, 0, 0, 255]);
        assert_eq!(at(0, 359), [0, 0, 0, 255]);
        assert_eq!(at(959, 359), [255, 0, 0, 255]);
        assert!(dst.copy_from(src.dc, 1920, 1080).is_err());
    }
}

#[test]
#[ignore = "Temporarily connects the dedicated virtual monitor. Requires elevation and staged MttVDD."]
fn temporary_extension_is_removed_on_stop() {
    use std::time::Duration;
    let before = outputs();
    println!("Before: {before:?}");
    assert!(!before.iter().any(Output::is_front));
    {
        let mut session = Session::open().unwrap();
        std::thread::sleep(Duration::from_secs(6));
        let live = outputs();
        println!("Attached: {live:?}");
        assert_eq!(live.iter().filter(|d| d.is_front()).count(), 1);
        assert!(before
            .iter()
            .filter(|d| d.primary)
            .all(|d| live.contains(d)));
        let d = live.iter().find(|d| d.is_front()).unwrap();
        for (fill, expected) in [(WHITENESS, 255u8), (BLACKNESS, 0u8)] {
            // A temporary, non-activating test patch in the middle of the secondary.
            let marker = unsafe {
                CreateWindowExW(
                    WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                    w!("STATIC"),
                    null(),
                    WS_POPUP | WS_VISIBLE,
                    d.left + d.width as i32 / 2 - 45,
                    d.top + d.height as i32 / 2 - 45,
                    90,
                    90,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    null(),
                )
            };
            assert!(!marker.is_null());
            // SS_BLACKRECT may use the theme's dark gray (COLOR_3DDKSHADOW).
            // Draw explicit black and white rather than assuming theme colors.
            unsafe {
                UpdateWindow(marker);
                let dc = GetDC(marker);
                PatBlt(dc, 0, 0, 90, 90, fill);
                ReleaseDC(marker, dc);
                GdiFlush();
            }
            std::thread::sleep(Duration::from_millis(350));
            let frame = session.frame(true, d.width == 1920);
            unsafe {
                DestroyWindow(marker);
            }
            let rgba = frame.unwrap().unwrap().1.unwrap();
            assert_eq!(&rgba[(180 * 960 + 480) * 4..][..3], &[expected; 3]);
        }
    }
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(outputs(), before);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Output {
    pub adapter: String,
    pub name: String,
    pub primary: bool,
    pub active: bool,
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
}

impl Output {
    pub fn verified(&self) -> bool {
        self.is_front() && outputs().iter().filter(|d| d.is_front()).eq([self])
    }
    fn requested_size(&self, spacious: bool) -> Option<(u32, u32)> {
        let size = if spacious { (1920, 720) } else { (960, 360) };
        (self.is_front() && size != (self.width, self.height)).then_some(size)
    }
    fn resize(&self, width: u32, height: u32) -> Result<(), String> {
        // Apply temporarily to one named, still verified display. Never save a
        // global Windows topology or change the primary monitor's DPI/mode.
        let name: Vec<_> = self.name.encode_utf16().chain([0]).collect();
        let mut mode = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            dmFields: DM_PELSWIDTH | DM_PELSHEIGHT,
            dmPelsWidth: width,
            dmPelsHeight: height,
            ..Default::default()
        };
        for flags in [CDS_TEST, 0] {
            if !self.is_front() || !outputs().contains(self) {
                return Err("副屏位置已改变，已取消分辨率切换".into());
            }
            let code = unsafe {
                ChangeDisplaySettingsExW(name.as_ptr(), &mut mode, null_mut(), flags, null())
            };
            if code != DISP_CHANGE_SUCCESSFUL {
                return Err(format!(
                    "Windows 无法将副屏切换到 {width}×{height}（{code}）"
                ));
            }
        }
        Ok(())
    }

    pub fn is_front(&self) -> bool {
        self.adapter.eq_ignore_ascii_case(INSTANCE)
            && self.active
            && !self.primary
            && (self.left != 0 || self.top != 0)
            && !self.name.is_empty()
            && self.width != 0
            && self.height != 0
    }
}
