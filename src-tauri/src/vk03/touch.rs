//! Touch input is opt-in and never controls the other display. Coordinates follow
//! VK03 Studio device.py (12-bit digitizer mounted clockwise).
use super::{
    launch::Slot,
    layout::{FrontConfig, Metric},
    pointer::{Bridge, Mode},
    wheel::{self, Overlay, Point},
};
use std::time::Instant;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Debug, PartialEq)]
enum Action {
    Launch(Slot),
    Prev,
    Play,
    Next,
    Down,
    Mute,
    Up,
    Brightness(u8),
}

#[derive(Default)]
struct Gesture {
    contact: Option<(Point, Point)>,
    started: Option<Instant>,
    cancelled_tap: bool,
}
impl Gesture {
    fn overlay(&self, cfg: &FrontConfig, now: Instant) -> Option<Overlay> {
        let (start, last) = self.contact?;
        let held = now.saturating_duration_since(self.started?);
        if !cfg.touch
            || cfg.background_only
            || !cfg.enabled
            || held < Duration::from_millis(180)
            || held > Duration::from_secs(8)
        {
            return None;
        }
        let (index, w) = cfg.widgets.iter().enumerate().rev().find(|(_, w)| {
            (w.x..w.x + w.width).contains(&start.0) && (w.y..w.y + w.height).contains(&start.1)
        })?;
        if w.metric != Metric::Wheel || !w.show_text || w.alpha == 0 || !wheel::hub(w, start) {
            return None;
        }
        Some(Overlay {
            index,
            chosen: wheel::pick(w, start, last),
        })
    }

    fn input(&mut self, cfg: &FrontConfig, packet: &[u8]) -> Option<Action> {
        self.event(cfg, packet, Instant::now())
    }
    fn event(&mut self, cfg: &FrontConfig, packet: &[u8], now: Instant) -> Option<Action> {
        if cfg.square || !cfg.enabled || !cfg.touch || cfg.background_only || packet.len() < 7 {
            self.contact = None;
            return None;
        }
        if packet[1] != 0 {
            let x = u16::from_le_bytes([packet[3], packet[4]]) as u32;
            let y = u16::from_le_bytes([packet[5], packet[6]]) as u32;
            if x > 4095 || y > 4095 {
                self.contact = None;
                return None;
            }
            let p = (y * 959 / 4095, (4095 - x) * 359 / 4095);
            if self.contact.is_none() {
                self.started = Some(now);
                self.cancelled_tap = false;
            }
            let contact = self.contact.get_or_insert((p, p));
            contact.1 = p;
            let (sx, sy) = contact.0;
            if let Some(w) =
                cfg.widgets.iter().rev().find(|w| {
                    (w.x..w.x + w.width).contains(&sx) && (w.y..w.y + w.height).contains(&sy)
                })
            {
                self.cancelled_tap |= !(w.x..w.x + w.width).contains(&p.0)
                    || !(w.y..w.y + w.height).contains(&p.1)
                    || p.0.abs_diff(sx) > w.width / 5
                    || p.1.abs_diff(sy) > w.height / 3;
            }
            return None;
        }
        let dial = self.overlay(cfg, now);
        let ((sx, sy), (x, y)) = self.contact.take()?;
        let held = now.saturating_duration_since(self.started.take()?);
        if let Some(overlay) = dial {
            let slot = cfg.widgets[overlay.index].slots.get(overlay.chosen?)?;
            return slot.target.as_ref().map(|_| Action::Launch(slot.clone()));
        }
        let w =
            cfg.widgets.iter().rev().find(|w| {
                (w.x..w.x + w.width).contains(&sx) && (w.y..w.y + w.height).contains(&sy)
            })?;
        if !w.show_text
            || w.alpha == 0
            || !(w.x..w.x + w.width).contains(&x)
            || !(w.y..w.y + w.height).contains(&y)
        {
            return None;
        }
        let percent = ((x - w.x) * 100 + w.width / 2) / w.width;
        if w.metric == Metric::Brightness {
            return Some(Action::Brightness(percent.clamp(10, 100) as u8));
        }
        if self.cancelled_tap {
            return None;
        }
        if w.metric == Metric::Shortcut && held < Duration::from_secs(2) {
            let slot = w.slots.first()?;
            return slot.target.as_ref().map(|_| Action::Launch(slot.clone()));
        }
        let third = ((x - w.x) * 3 / w.width) as usize;
        if (sx - w.x) * 3 / w.width != third as u32 {
            return None;
        }
        match w.metric {
            Metric::Music => [Action::Prev, Action::Play, Action::Next]
                .into_iter()
                .nth(third),
            Metric::Volume => [Action::Down, Action::Mute, Action::Up]
                .into_iter()
                .nth(third),
            _ => None,
        }
    }
}

fn dispatch(action: Action) {
    let vk = match action {
        Action::Prev => VK_MEDIA_PREV_TRACK,
        Action::Play => VK_MEDIA_PLAY_PAUSE,
        Action::Next => VK_MEDIA_NEXT_TRACK,
        Action::Down => VK_VOLUME_DOWN,
        Action::Mute => VK_VOLUME_MUTE,
        Action::Up => VK_VOLUME_UP,
        Action::Launch(_) | Action::Brightness(_) => return,
    };
    unsafe {
        keybd_event(vk as u8, 0, KEYEVENTF_EXTENDEDKEY, 0);
        keybd_event(vk as u8, 0, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP, 0);
    }
}

use super::{Arc, Duration, Ordering, SharedEngine};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use windows_sys::Win32::{
    Foundation::{GetLastError, ERROR_IO_PENDING, WAIT_OBJECT_0, WAIT_TIMEOUT},
    Storage::FileSystem::ReadFile,
    System::{
        Threading::{CreateEventW, WaitForSingleObject},
        IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED},
    },
};

// Keep the HID read off the USB display thread. Cancel and drain any pending
// request before the report buffer, event or OVERLAPPED goes out of scope.
fn report(file: &std::fs::File, event: &OwnedHandle, buf: &mut [u8]) -> std::io::Result<usize> {
    unsafe {
        let handle = file.as_raw_handle();
        let mut io = OVERLAPPED {
            hEvent: event.as_raw_handle(),
            ..Default::default()
        };
        let mut n = 0;
        if ReadFile(handle, buf.as_mut_ptr(), buf.len() as u32, &mut n, &mut io) != 0 {
            return Ok(n as usize);
        }
        if GetLastError() != ERROR_IO_PENDING {
            return Err(std::io::Error::last_os_error());
        }
        let wait = WaitForSingleObject(io.hEvent, 100);
        if wait != WAIT_OBJECT_0 {
            CancelIoEx(handle, &io);
            GetOverlappedResult(handle, &io, &mut n, 1);
            return if wait == WAIT_TIMEOUT {
                Ok(0)
            } else {
                Err(std::io::Error::last_os_error())
            };
        }
        if GetOverlappedResult(handle, &io, &mut n, 1) == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(n as usize)
    }
}

fn read_session(e: &SharedEngine) -> Result<(), String> {
    let file = super::device::touch_input()?;
    let event = unsafe {
        let raw = CreateEventW(std::ptr::null(), 1, 0, std::ptr::null());
        if raw.is_null() {
            return Err("无法创建触摸事件".into());
        }
        OwnedHandle::from_raw_handle(raw)
    };
    let mut buf = [0u8; 128];
    let mut gesture = Gesture::default();
    let mut bridge: Option<Bridge> = None;
    let mut revision = 0;
    while !e.front.stop_requested.load(Ordering::Acquire) {
        let rev = e.front.scene.lock().revision;
        if revision != rev {
            bridge = None;
            gesture = Gesture::default();
            revision = rev;
        }
        let n = report(&file, &event, &mut buf).map_err(|err| err.to_string())?;
        let mut scene = e.front.scene.lock();
        if e.power.blocked(crate::power::FRONT) {
            break;
        }
        if scene.revision != rev {
            gesture = Gesture::default();
            continue;
        }
        if scene.status.bridge_active() {
            let Some(output) = scene.output.clone() else {
                break;
            };
            if scene.status.desktop_touch == Mode::Calibrating {
                if n > 0 && scene.preview.is_some() {
                    let done = scene.calibration.accept(&buf[..n]);
                    if scene.status.calibration_step != scene.calibration.step {
                        scene.status.calibration_step = scene.calibration.step;
                        if done {
                            scene.status.desktop_touch = Mode::Windows
                        }
                        scene.revision += 1;
                        scene.preview = None;
                        drop(scene);
                        e.front.wake();
                    }
                }
                continue;
            }
            if scene.preview.is_none() {
                continue;
            }
            let angle = output.display_angle(scene.status.desktop_options.angle);
            drop(scene);
            if bridge.is_none() {
                bridge = Some(Bridge::new(&output, angle)?);
            }
            if e.front.scene.lock().revision != rev {
                bridge = None;
                continue;
            }
            if let Some(active) = bridge.as_mut() {
                active.report(&buf[..n], &output)?;
            }
            continue;
        }
        bridge = None;
        if !scene.status.local_touch() {
            break;
        }
        let action = if n == 0 {
            None
        } else {
            gesture.input(&scene.status.cfg, &buf[..n])
        };
        let dial = gesture.overlay(&scene.status.cfg, Instant::now());
        if scene.wheel != dial {
            scene.wheel = dial;
            scene.preview = None;
            e.front.wake();
        }
        let Some(action) = action else { continue };
        if let Action::Brightness(value) = action {
            scene.status.cfg.brightness = value;
            scene.revision += 1;
            if let Err(e) = scene.status.cfg.save() {
                scene.status.touch_error = Some(e);
            }
            drop(scene);
            if let Some(worker) = e.front.thread.lock().as_ref() {
                worker.thread().unpark();
            }
        } else if let Action::Launch(slot) = action {
            scene.status.launch_error = None;
            drop(scene);
            if let Err(message) = super::launch::open(slot) {
                e.front.scene.lock().status.launch_error = Some(message);
            }
        } else {
            drop(scene);
            dispatch(action);
        }
    }
    Ok(())
}

pub fn spawn(e: Arc<SharedEngine>) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        while !e.front.stop_requested.load(Ordering::Acquire) {
            let active = {
                let mut scene = e.front.scene.lock();
                let s = &mut scene.status;
                if (!s.cfg.touch && s.desktop.is_none()) || !s.connected {
                    s.touch_error = None;
                }
                (s.local_touch() || s.bridge_active()) && s.touch_error.is_none()
            };
            if active {
                let result = read_session(&e);
                let mut scene = e.front.scene.lock();
                if scene.wheel.take().is_some() {
                    scene.preview = None;
                    e.front.wake();
                }
                if let Err(error) = result {
                    if scene.status.bridge_active() {
                        scene.status.desktop_touch = Mode::Off;
                        scene.revision += 1;
                        scene.preview = None;
                        e.front.wake();
                    }
                    scene.status.touch_error = Some(error);
                }
            } else {
                std::thread::park_timeout(Duration::from_millis(250));
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vk03::layout::Widget;

    #[test]
    fn only_enabled_visible_controls_handle_a_complete_tap() {
        let mut cfg = FrontConfig {
            enabled: true,
            widgets: vec![Widget {
                x: 0,
                y: 0,
                width: 960,
                height: 360,
                metric: Metric::Music,
                ..Widget::default()
            }],
            ..Default::default()
        };
        let mut g = Gesture::default();
        let up = [0; 7];
        let left = [1, 1, 0, 0xff, 0xf, 0, 0];
        let center = [1, 1, 0, 0, 8, 0, 8];
        let right = [1, 1, 0, 0, 0, 0xff, 0xf];
        assert!(!cfg.touch);
        assert_eq!(g.input(&cfg, &center), None);
        assert_eq!(g.input(&cfg, &up), None);
        cfg.touch = true;
        for (point, action) in [
            (left, Action::Prev),
            (center, Action::Play),
            (right, Action::Next),
        ] {
            assert_eq!(g.input(&cfg, &point), None);
            assert_eq!(g.input(&cfg, &up), Some(action));
            assert_eq!(g.input(&cfg, &up), None);
        }
        g.input(&cfg, &left);
        g.input(&cfg, &right);
        assert_eq!(g.input(&cfg, &up), None);
        cfg.widgets[0].metric = Metric::Volume;
        for (point, action) in [
            (left, Action::Down),
            (center, Action::Mute),
            (right, Action::Up),
        ] {
            g.input(&cfg, &point);
            assert_eq!(g.input(&cfg, &up), Some(action));
        }
        cfg.widgets[0].metric = Metric::Brightness;
        g.input(&cfg, &center);
        assert_eq!(g.input(&cfg, &up), Some(Action::Brightness(50)));
        cfg.background_only = true;
        g.input(&cfg, &left);
        assert_eq!(g.input(&cfg, &up), None);
    }
}

#[cfg(test)]
#[test]
fn wheel_hold_slide_and_release_or_cancel_without_execution() {
    use super::{launch::Slot, layout::Widget};
    let slot = Slot {
        name: "测试".into(),
        target: Some(r"C:\Example\app.exe".into()),
    };
    let mut cfg = FrontConfig {
        enabled: true,
        touch: true,
        widgets: vec![Widget {
            metric: Metric::Wheel,
            x: 430,
            y: 130,
            width: 100,
            height: 100,
            slots: vec![
                slot.clone(),
                Slot {
                    name: "未绑定".into(),
                    target: None,
                },
            ],
            ..Default::default()
        }],
        ..Default::default()
    };
    let center = [1, 1, 0, 0, 8, 0, 8];
    let top = [1, 1, 0, 0, 13, 0, 8];
    let bottom = [1, 1, 0, 0, 3, 0, 8];
    let up = [0; 7];
    let mut gesture = Gesture::default();
    let now = std::time::Instant::now();
    let later = now + Duration::from_millis(250);
    for (point, time, expected) in [
        (top, now, None),
        (center, later, None),
        (bottom, later, None),
        (top, later, Some(Action::Launch(slot.clone()))),
    ] {
        assert_eq!(gesture.event(&cfg, &center, now), None);
        assert_eq!(gesture.event(&cfg, &point, time), None);
        assert_eq!(gesture.overlay(&cfg, time).is_some(), time != now);
        assert_eq!(gesture.event(&cfg, &up, time), expected);
        assert_eq!(gesture.event(&cfg, &up, time), None);
    }
    gesture.event(&cfg, &center, now);
    gesture.event(&cfg, &top, later);
    gesture.event(&cfg, &center, later);
    assert_eq!(gesture.event(&cfg, &up, later), None);
    gesture.event(&cfg, &center, now);
    gesture.event(&cfg, &top, later);
    assert_eq!(
        gesture.event(&cfg, &up, later + Duration::from_secs(9)),
        None
    );
    cfg.widgets[0].metric = Metric::Shortcut;
    cfg.widgets[0].slots.truncate(1);
    gesture.event(&cfg, &center, now);
    gesture.event(&cfg, &top, later);
    gesture.event(&cfg, &center, later);
    assert_eq!(gesture.event(&cfg, &up, later), None);
    gesture.event(&cfg, &center, now);
    assert_eq!(gesture.event(&cfg, &up, later), Some(Action::Launch(slot)));
    cfg.touch = false;
    gesture.event(&cfg, &center, now);
    assert_eq!(gesture.event(&cfg, &up, later), None);
}
