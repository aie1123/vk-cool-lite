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

// Remember the long edge independently for each aspect. Angles describe the
// image on the installed horizontal panel, before the USB protocol rotation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Options {
    pub fps: u8,
    pub angle: u16,
    pub landscape: u32,
    pub portrait: u32,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            fps: 30,
            angle: 0,
            landscape: 1920,
            portrait: 1440,
        }
    }
}

impl Options {
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let opts = serde_json::from_slice::<Self>(bytes).ok().or_else(|| {
            let (fps, spacious) = serde_json::from_slice::<(u8, bool)>(bytes).ok()?;
            Some(Self {
                fps,
                landscape: if spacious { 1920 } else { 960 },
                ..Self::default()
            })
        })?;
        opts.validate().ok()?;
        Some(opts)
    }
    pub fn validate(self) -> Result<(), String> {
        if !matches!(self.fps, 15 | 24 | 30) {
            return Err("推屏帧率上限仅支持 15、24 或 30 FPS".into());
        }
        if !matches!(self.angle, 0 | 90 | 180 | 270)
            || ![self.landscape, self.portrait]
                .into_iter()
                .all(|edge| matches!(edge, 960 | 1280 | 1440 | 1600 | 1728 | 1920))
        {
            return Err("不支持该副屏方向或分辨率".into());
        }
        Ok(())
    }
    pub fn size(self) -> (u32, u32) {
        if matches!(self.angle, 90 | 270) {
            (self.portrait * 3 / 8, self.portrait)
        } else {
            (self.landscape, self.landscape * 3 / 8)
        }
    }
}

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
            // Windows reports 0 or 1 for the hardware default, not a measured rate.
            refresh_hz: (mode.dmDisplayFrequency > 1).then_some(mode.dmDisplayFrequency),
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
    fn for_angle(angle: u16) -> Result<Self, String> {
        if matches!(angle, 90 | 270) {
            Self::new(360, 960)
        } else {
            Self::new(960, 360)
        }
    }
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
            } else if w >= dw && h >= dh && w * dh == h * dw {
                SetStretchBltMode(self.dc, HALFTONE);
                SetBrushOrgEx(self.dc, 0, 0, null_mut());
                StretchBlt(self.dc, 0, 0, dw, dh, src, 0, 0, w, h, SRCCOPY | CAPTUREBLT)
            } else {
                return Err("副屏比例不匹配，请在 Lite 选择横向或纵向分辨率".into());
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
    fn rgba(&self, angle: u16) -> Vec<u8> {
        let raw = unsafe {
            GdiFlush();
            std::slice::from_raw_parts(self.pixels, (self.width * self.height * 4) as usize)
        };
        // Write the preview and physical frame in one pass. The cursor is
        // already drawn on this DIB so it follows the exact same transform.
        let mut frame = vec![0; raw.len()];
        let w = self.width as usize;
        for (y, row) in raw.chunks_exact(w * 4).enumerate() {
            for (x, p) in row.chunks_exact(4).enumerate() {
                let i = 4 * match angle {
                    90 => x * 960 + (959 - y),
                    180 => (359 - y) * 960 + (959 - x),
                    270 => (359 - x) * 960 + y,
                    _ => y * 960 + x,
                };
                frame[i..i + 4].copy_from_slice(&[p[2], p[1], p[0], 255]);
            }
        }
        frame
    }
    fn cursor_point(&self, x: i32, y: i32, w: i32, h: i32) -> (i32, i32) {
        (
            (x * self.width).div_euclid(w),
            (y * self.height).div_euclid(h),
        )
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
            let (w, h) = (output.width as i32, output.height as i32);
            let (left, top) =
                self.cursor_point(x - icon.xHotspot as i32, y - icon.yHotspot as i32, w, h);
            let (cw, ch) = self.cursor_point(
                GetSystemMetrics(SM_CXCURSOR),
                GetSystemMetrics(SM_CYCURSOR),
                w,
                h,
            );
            DrawIconEx(
                self.dc,
                left,
                top,
                cursor.hCursor,
                cw,
                ch,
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
    requested: Option<(u32, u32)>,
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
        options: Options,
    ) -> Result<Option<(Output, Option<Vec<u8>>)>, String> {
        let frame = self.capture(force, options);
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
        options: Options,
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
        let size = options.size();
        let mut d = d;
        if self.requested != Some(size) {
            self.requested = Some(size);
            self.mode_error = None;
            if let Some((width, height)) = d.requested_size(size) {
                self.screen.take();
                match d.resize(width, height) {
                    Ok(()) => {
                        let Some(next) = outputs()
                            .into_iter()
                            .find(|screen| screen.is_front() && screen.name == d.name)
                        else {
                            self.requested = None;
                            return Ok(None);
                        };
                        d = next;
                    }
                    Err(err) => {
                        self.mode_error =
                            Some(format!("{err}。请检查 MttVDD 分辨率配置，或选择其他档位。"))
                    }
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
        let angle = d.display_angle(options.angle);
        if (self.dst.width < self.dst.height) != (w < h) {
            self.dst = Surface::for_angle(angle)?;
        }
        self.dst.copy_from(dc, w, h)?;
        self.dst.cursor(&d);
        let changed = self.dst.changed();
        Ok(Some((d, (changed || force).then(|| self.dst.rgba(angle)))))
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
fn saved_settings_restore_each_orientation_and_keep_legacy_landscape() {
    let mut cfg = Options::decode(b"[24,true]").unwrap();
    assert_eq!((cfg.size(), cfg.angle, cfg.fps), ((1920, 720), 0, 24));
    assert_eq!(Options::decode(b"[15,false]").unwrap().size(), (960, 360));
    cfg.angle = 90;
    assert_eq!(cfg.size(), (540, 1440));
    cfg.portrait = 1280;
    cfg.landscape = 1728;
    let data = serde_json::to_vec(&cfg).unwrap();
    let mut restored = Options::decode(&data).unwrap();
    assert_eq!(restored.size(), (480, 1280));
    restored.angle = 180;
    assert_eq!(restored.size(), (1728, 648));
    restored.angle = 270;
    assert_eq!(restored.size(), (480, 1280));
    for invalid in [
        r#"{"angle":45,"portrait":1440,"landscape":1920,"fps":30}"#,
        r#"{"angle":90,"portrait":1080,"landscape":1920,"fps":30}"#,
        r#"{"angle":0,"portrait":960,"landscape":1080,"fps":30}"#,
        "[60,true]",
    ] {
        assert!(Options::decode(invalid.as_bytes()).is_none());
    }
}

#[test]
fn spacing_targets_only_the_verified_secondary() {
    let mut d = Output {
        adapter: INSTANCE.into(),
        name: r"\\.\DISPLAY4".into(),
        active: true,
        primary: false,
        left: 2560,
        top: 0,
        width: 960,
        height: 360,
        refresh_hz: Some(60),
    };
    assert_eq!(d.requested_size((1920, 720)), Some((1920, 720)));
    assert_eq!(d.requested_size((960, 360)), None);
    assert_eq!(d.requested_size((540, 1440)), Some((540, 1440)));
    d.width = 1920;
    d.height = 720;
    assert_eq!(d.requested_size((960, 360)), Some((960, 360)));
    d.primary = true;
    assert_eq!(d.requested_size((540, 1440)), None);
    d.primary = false;
    d.adapter = "GameViewer".into();
    assert_eq!(d.requested_size((540, 1440)), None);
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
fn every_angle_scales_into_the_same_landscape_preview_and_usb_frame() {
    // A white top-left and red bottom-right marker must stay opposite.
    for (angle, white, red) in [
        (0, (0, 0), (959, 359)),
        (90, (959, 0), (0, 359)),
        (180, (959, 359), (0, 0)),
        (270, (0, 359), (959, 0)),
    ] {
        for edge in [960, 1280, 1440, 1600, 1728, 1920] {
            let opts = Options {
                angle,
                landscape: edge,
                portrait: edge,
                ..Default::default()
            };
            let (w, h) = opts.size();
            let (w, h) = (w as i32, h as i32);
            let src = Surface::new(w, h).unwrap();
            unsafe {
                PatBlt(src.dc, 0, 0, w, h, BLACKNESS);
                PatBlt(src.dc, 0, 0, 32, 32, WHITENESS);
                let brush = CreateSolidBrush(0xff);
                FillRect(
                    src.dc,
                    &windows_sys::Win32::Foundation::RECT {
                        left: w - 32,
                        top: h - 32,
                        right: w,
                        bottom: h,
                    },
                    brush,
                );
                DeleteObject(brush);
            }
            let mut dst = Surface::for_angle(angle).unwrap();
            dst.copy_from(src.dc, w, h).unwrap();
            let rgba = dst.rgba(angle);
            assert_eq!(rgba.len(), 960 * 360 * 4);
            let at = |(x, y): (usize, usize)| &rgba[(y * 960 + x) * 4..][..4];
            assert_eq!(at(white), [255; 4], "{angle}° {w}x{h}");
            assert_eq!(at(red), [255, 0, 0, 255], "{angle}° {w}x{h}");
            assert_eq!(at((480, 180)), [0, 0, 0, 255]);
            assert_eq!(
                dst.cursor_point(w / 2, h / 2, w, h),
                (dst.width / 2, dst.height / 2)
            );
        }
    }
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
        let rgba = dst.rgba(0);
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
            let frame = session.frame(
                true,
                Options {
                    angle: if d.width < d.height { 90 } else { 0 },
                    landscape: d.width,
                    portrait: d.height,
                    ..Default::default()
                },
            );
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
    pub refresh_hz: Option<u32>,
}

impl Output {
    pub fn description(&self, requested: u16) -> String {
        let hz = self
            .refresh_hz
            .map(|hz| format!(" · {hz} Hz"))
            .unwrap_or_default();
        format!(
            "{}×{}{} · {}° · X {}  Y {}",
            self.width,
            self.height,
            hz,
            self.display_angle(requested),
            self.left,
            self.top
        )
    }
    pub fn verified(&self) -> bool {
        self.is_front() && outputs().iter().filter(|d| d.is_front()).eq([self])
    }
    pub fn display_angle(&self, requested: u16) -> u16 {
        // Windows can keep the old mode on a rejected change. Always match the
        // orientation of the actual DC, even on a failed transition.
        match (self.width < self.height, requested) {
            (true, 270) => 270,
            (true, _) => 90,
            (false, 180) => 180,
            (false, _) => 0,
        }
    }
    fn requested_size(&self, size: (u32, u32)) -> Option<(u32, u32)> {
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
