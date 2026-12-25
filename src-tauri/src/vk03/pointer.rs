//! MCVKC03 only. An opt-in calibrated bridge for firmware not exposed as a
//! physical Windows pointer. Never treat unreported secondary slots as fingers.
use super::{desktop::Output, protocol::Result};
use std::{
    ptr::null_mut,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{GetLastError, ERROR_NOT_READY, POINT, RECT},
    Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONULL},
    UI::{
        Controls::{POINTER_DEVICE_INFO, POINTER_DEVICE_TYPE_TOUCH},
        Input::{GetRawInputDeviceInfoW, Pointer::*, RIDI_DEVICENAME},
        WindowsAndMessaging::{PT_TOUCH, TOUCH_MASK_CONTACTAREA},
    },
};
type Point = (i32, i32);
const TARGETS: [Point; 3] = [(120, 80), (840, 280), (480, 180)];

fn read(packet: &[u8], width: u32, height: u32, angle: u16) -> Result<Option<Point>> {
    if packet.len() != 32 || packet[0] != 1 {
        return Err("触摸报告格式不匹配".into());
    }
    if packet[1] & 1 == 0 {
        return Ok(None);
    }
    let x = u16::from_le_bytes([packet[3], packet[4]]) as u32;
    let y = u16::from_le_bytes([packet[5], packet[6]]) as u32;
    if x > 4096 || y > 4096 || packet[31] > 1 {
        return Err("触点无效或存在多个触点".into());
    }
    // First undo the A401 digitizer mounting, then the displayed rotation,
    // retaining the original 12-bit precision until the final rounding.
    let (u, v) = (y, 4096 - x);
    let (u, v) = match angle {
        0 => (u, v),
        90 => (v, 4096 - u),
        180 => (4096 - u, 4096 - v),
        270 => (4096 - v, u),
        _ => return Err("无效的触摸方向".into()),
    };
    Ok(Some((
        ((u * (width - 1) + 2048) / 4096) as i32,
        ((v * (height - 1) + 2048) / 4096) as i32,
    )))
}

fn map(packet: &[u8], d: &Output, angle: u16) -> Result<Option<Point>> {
    let edge = d.width.max(d.height);
    let mode = super::desktop::Options {
        angle,
        landscape: edge,
        portrait: edge,
        ..Default::default()
    };
    if !d.is_front() || mode.validate().is_err() || mode.size() != (d.width, d.height) {
        return Err("触摸目标已改变".into());
    }
    Ok(read(packet, d.width, d.height, angle)?.map(|(x, y)| (x + d.left, y + d.top)))
}

#[derive(Clone, Copy, Default, Debug)]
pub(super) struct Calibration {
    pub step: usize,
    pressed: Option<bool>,
}
impl Calibration {
    pub fn accept(&mut self, packet: &[u8]) -> bool {
        let Some(&(tx, ty)) = TARGETS.get(self.step) else {
            return false;
        };
        match read(packet, 960, 360, 0) {
            Ok(Some((x, y))) => {
                let hit = (x - tx).pow(2) + (y - ty).pow(2) <= 56 * 56;
                self.pressed = Some(self.pressed.unwrap_or(true) && hit);
            }
            Ok(None) if self.pressed.take() == Some(true) => self.step += 1,
            Err(_) => self.pressed = None,
            _ => {}
        }
        self.step == TARGETS.len()
    }

    pub fn draw(&self, rgba: &mut [u8]) {
        let Some(&(cx, cy)) = TARGETS.get(self.step) else {
            return;
        };
        for pixel in rgba.chunks_exact_mut(4) {
            pixel.copy_from_slice(&[12, 27, 46, 255]);
        }
        for y in cy - 56..=cy + 56 {
            for x in cx - 56..=cx + 56 {
                let r = (x - cx).pow(2) + (y - cy).pow(2);
                let i = ((y * 960 + x) * 4) as usize;
                if r <= 56 * 56 {
                    let color = if r < 10 * 10 || r >= 51 * 51 {
                        [240, 252, 255, 255]
                    } else {
                        [0, 130, 207, 255]
                    };
                    rgba[i..i + 4].copy_from_slice(&color);
                }
            }
        }
    }
}

#[derive(Default, Clone, Copy, serde::Serialize, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Off,
    Calibrating,
    Windows,
    Native,
}

// Do not infer physical input from Windows' generic VIRTUAL_DIGITIZER.
pub(super) fn native(d: &Output) -> Result<bool> {
    if !d.verified() {
        return Err("副屏未激活，已禁止触控".into());
    }
    unsafe {
        let mut n = 0;
        if GetPointerDevices(&mut n, null_mut()) == 0 || n > 256 {
            return Err("无法核对 Windows 触摸设备".into());
        }
        if n == 0 {
            return Ok(false);
        }
        let mut list = vec![POINTER_DEVICE_INFO::default(); n as usize];
        if GetPointerDevices(&mut n, list.as_mut_ptr()) == 0 {
            return Err("Windows 触摸设备已改变，请重试".into());
        }
        for dev in list
            .iter()
            .take(n as usize)
            .filter(|dev| dev.pointerDeviceType == POINTER_DEVICE_TYPE_TOUCH)
        {
            let mut path = [0u16; 1024];
            let mut len = path.len() as u32;
            let ok = GetRawInputDeviceInfoW(
                dev.device,
                RIDI_DEVICENAME,
                path.as_mut_ptr().cast(),
                &mut len,
            ) != u32::MAX;
            let id = String::from_utf16_lossy(if ok {
                &path[..]
            } else {
                &dev.productString[..]
            })
            .to_ascii_uppercase();
            if !id.contains("VID_374A&PID_A401") {
                continue;
            }
            let target = MonitorFromPoint(
                POINT {
                    x: d.left,
                    y: d.top,
                },
                MONITOR_DEFAULTTONULL,
            );
            let (mut raw, mut mapped) = (RECT::default(), RECT::default());
            if !target.is_null()
                && dev.monitor == target
                && GetPointerDeviceRects(dev.device, &mut raw, &mut mapped) != 0
                && (mapped.left, mapped.top, mapped.right, mapped.bottom)
                    == (
                        d.left,
                        d.top,
                        d.left + d.width as i32,
                        d.top + d.height as i32,
                    )
            {
                return Ok(true);
            }
            return Err(
                "A401 已由 Windows 接管，但指向其他显示器。请在 Tablet PC 设置中指定副屏。".into(),
            );
        }
    }
    Ok(false)
}

#[derive(Default, Clone, Copy)]
struct Finger(Option<Point>);
impl Finger {
    fn step(&mut self, pt: Option<Point>, cancel: bool) -> Option<POINTER_TOUCH_INFO> {
        let old = self.0;
        let (x, y) = pt.or(old)?;
        let flags = if cancel {
            POINTER_FLAG_CANCELED | POINTER_FLAG_UP
        } else if pt.is_none() {
            POINTER_FLAG_UP
        } else {
            POINTER_FLAG_INRANGE
                | POINTER_FLAG_INCONTACT
                | if old.is_none() {
                    POINTER_FLAG_DOWN
                } else {
                    POINTER_FLAG_UPDATE
                }
        };
        self.0 = if cancel { None } else { pt };
        Some(POINTER_TOUCH_INFO {
            pointerInfo: POINTER_INFO {
                pointerType: PT_TOUCH,
                // InitializeTouchInjection(1, ...) accepts only slot 0. The first
                // down with ID 1 fails with ERROR_INVALID_PARAMETER on Windows 11.
                pointerId: 0,
                pointerFlags: flags,
                ptPixelLocation: POINT { x, y },
                ..Default::default()
            },
            touchMask: TOUCH_MASK_CONTACTAREA,
            rcContact: RECT {
                left: x - 2,
                top: y - 2,
                right: x + 2,
                bottom: y + 2,
            },
            ..Default::default()
        })
    }
}

pub(super) struct Bridge {
    finger: Finger,
    last: Instant,
    output: Output,
    angle: u16,
}
impl Bridge {
    pub fn new(output: &Output, angle: u16) -> Result<Self> {
        if native(output)? {
            return Err("系统已接管 A401，已停用重复输入".into());
        }
        static READY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if !*READY
            .get_or_init(|| unsafe { InitializeTouchInjection(1, TOUCH_FEEDBACK_DEFAULT) != 0 })
        {
            return Err("Windows 无法初始化触摸输入".into());
        }
        Ok(Self {
            finger: Finger::default(),
            last: Instant::now(),
            output: output.clone(),
            angle,
        })
    }
    fn send(&mut self, pt: Option<Point>, cancel: bool) -> Result<()> {
        let mut next = self.finger;
        let Some(mut info) = next.step(pt, cancel) else {
            return Ok(());
        };
        let d = &self.output;
        info.rcContact.left = info.rcContact.left.max(d.left);
        info.rcContact.top = info.rcContact.top.max(d.top);
        info.rcContact.right = info.rcContact.right.min(d.left + d.width as i32);
        info.rcContact.bottom = info.rcContact.bottom.min(d.top + d.height as i32);
        for _ in 0..3 {
            if unsafe { InjectTouchInput(1, &info) } != 0 {
                self.finger = next;
                return Ok(());
            }
            let code = unsafe { GetLastError() };
            if code != ERROR_NOT_READY {
                return Err(format!("Windows 触摸输入失败 ({code})"));
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        Err("Windows 触摸输入暂时不可用".into())
    }
    pub fn report(&mut self, packet: &[u8], output: &Output) -> Result<()> {
        if packet.is_empty() && self.finger.0.is_none() {
            return Ok(());
        }
        if output != &self.output || !output.verified() {
            return Err("显示器已切换，触点已取消".into());
        }
        if packet.is_empty() {
            if self.last.elapsed() >= Duration::from_secs(3) {
                return self.send(None, true);
            }
            return self.send(self.finger.0, false);
        }
        let pt = map(packet, output, self.angle)?;
        if self.finger.0.is_none() && pt.is_some() && native(output)? {
            return Err("A401 已由 Windows 接管".into());
        }
        self.last = Instant::now();
        self.send(pt, false)
    }
}
impl Drop for Bridge {
    fn drop(&mut self) {
        let _ = self.send(None, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(x: u16, y: u16) -> [u8; 32] {
        let mut p = [0; 32];
        p[0] = 1;
        p[1] = 1;
        p[3..5].copy_from_slice(&x.to_le_bytes());
        p[5..7].copy_from_slice(&y.to_le_bytes());
        // Stale slot data on the real A401, even on single-finger inputs.
        p[13] = 1;
        p[14] = 4;
        p
    }

    #[test]
    fn single_contact_injection_uses_slot_zero_for_the_whole_gesture() {
        let mut finger = Finger::default();
        for pt in [Some((3520, 360)), Some((3524, 364)), None] {
            let event = finger.step(pt, false).unwrap();
            assert_eq!(event.pointerInfo.pointerId, 0);
        }
        finger.step(Some((3520, 360)), false).unwrap();
        assert_eq!(finger.step(None, true).unwrap().pointerInfo.pointerId, 0);
    }

    #[test]
    fn windows_contacts_drag_release_at_last_position_and_cancel_on_detach() {
        let mut finger = Finger::default();
        assert!(finger.step(None, false).is_none());
        let down = finger.step(Some((2650, 125)), false).unwrap();
        assert_ne!(down.pointerInfo.pointerFlags & POINTER_FLAG_DOWN, 0);
        let drag = finger.step(Some((2850, 160)), false).unwrap();
        assert_ne!(drag.pointerInfo.pointerFlags & POINTER_FLAG_UPDATE, 0);
        let release = finger.step(None, false).unwrap();
        assert_eq!(release.pointerInfo.pointerFlags, POINTER_FLAG_UP);
        assert_eq!(release.pointerInfo.ptPixelLocation.x, 2850);
        finger.step(Some((2750, 120)), false);
        let cancel = finger.step(None, true).unwrap();
        assert_eq!(
            cancel.pointerInfo.pointerFlags,
            POINTER_FLAG_UP | POINTER_FLAG_CANCELED
        );
        assert!(finger.step(None, true).is_none());
    }

    #[test]
    fn panel_corners_and_off_center_touches_follow_the_rotated_desktop() {
        let mut d = Output {
            adapter: r"SWD\VKCoolLite\MCVKC03".into(),
            name: r"\\.\DISPLAY7".into(),
            active: true,
            primary: false,
            left: 2560,
            top: 0,
            width: 540,
            height: 1440,
            refresh_hz: Some(60),
        };
        let check = |d: &Output, angle, points: [Point; 4]| {
            for (packet, expected) in [
                sample(4096, 0),
                sample(4096, 4096),
                sample(0, 4096),
                sample(0, 0),
            ]
            .iter()
            .zip(points)
            {
                assert_eq!(map(packet, d, angle).unwrap(), Some(expected));
            }
        };
        check(&d, 90, [(2560, 1439), (2560, 0), (3099, 0), (3099, 1439)]);
        check(&d, 270, [(3099, 0), (3099, 1439), (2560, 1439), (2560, 0)]);
        assert_eq!(map(&sample(3072, 3072), &d, 90).unwrap(), Some((2695, 360)));
        assert!(map(&sample(3072, 3072), &d, 0).is_err());
        d.width = 1600;
        d.height = 600;
        check(&d, 180, [(4159, 599), (2560, 599), (2560, 0), (4159, 0)]);
        check(&d, 0, [(2560, 0), (4159, 0), (4159, 599), (2560, 599)]);
    }

    #[test]
    fn measured_points_must_pass_in_order_before_windows_gets_any_contacts() {
        let mut c = Calibration::default();
        let mut up = [0; 32];
        up[0] = 1;
        assert!(!c.accept(&sample(2020, 2100)));
        assert!(!c.accept(&up));
        assert_eq!(c.step, 0);
        for (i, (x, y)) in [(3228, 525), (1049, 3565), (2018, 2105)]
            .into_iter()
            .enumerate()
        {
            assert!(!c.accept(&sample(x, y)));
            assert!(!c.accept(&sample(x, y)));
            assert_eq!(c.accept(&up), i == 2);
        }
        for (w, h) in [(960, 360), (1920, 720)] {
            let mut output = Output {
                adapter: r"SWD\VKCoolLite\MCVKC03".into(),
                name: r"\\.\DISPLAY9".into(),
                active: true,
                primary: false,
                left: -w,
                top: -100,
                width: w as u32,
                height: h as u32,
                refresh_hz: Some(60),
            };
            assert_eq!(map(&sample(4096, 0), &output, 0).unwrap(), Some((-w, -100)));
            assert_eq!(
                map(&sample(0, 4096), &output, 0).unwrap(),
                Some((-1, h - 101))
            );
            assert_eq!(map(&up, &output, 0).unwrap(), None);
            assert!(map(&sample(4097, 0), &output, 0).is_err());
            output.primary = true;
            assert!(map(&sample(2000, 2200), &output, 0).is_err());
        }
    }
}
