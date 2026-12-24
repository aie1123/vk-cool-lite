//! Touch input is opt-in and never controls the other display. Coordinates follow
//! VK03 Studio device.py (12-bit digitizer mounted clockwise).
use super::{
    launch::Slot,
    layout::{FrontConfig, Metric, Widget},
    pointer::{Bridge, Mode},
    system_actions::{self, Command},
    wheel::{self, Overlay, Point},
};
use std::time::Instant;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Debug, PartialEq)]
enum Action {
    System(Command),
    Launch(Slot),
    Prev,
    Play,
    Next,
    Down,
    Mute,
    Up,
    Brightness(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TapProgress {
    pub index: usize,
    pub key: usize,
    pub count: u8,
}

struct Confirm {
    progress: TapProgress,
    first: Instant,
}

fn target(cfg: &FrontConfig, p: Point) -> Option<(usize, &Widget)> {
    cfg.widgets
        .iter()
        .enumerate()
        .rev()
        .find(|(_, w)| (w.x..w.x + w.width).contains(&p.0) && (w.y..w.y + w.height).contains(&p.1))
}

// Do not give a touch target to the translucent gutters between icons.
fn system_key(cfg: &FrontConfig, p: Point) -> Option<(usize, usize)> {
    let (index, w) = target(cfg, p)?;
    if w.metric != Metric::SystemKeys || !w.show_text || w.alpha == 0 {
        return None;
    }
    let dx = p.0 - w.x;
    let key = dx * 5 / w.width;
    let (left, top, right, bottom) = super::system_keys::bounds(w, key);
    ((left..right).contains(&p.0) && (top..bottom).contains(&p.1)).then_some((index, key as usize))
}

#[derive(Default)]
struct Gesture {
    contact: Option<(Point, Point)>,
    started: Option<Instant>,
    cancelled_tap: bool,
    confirm: Option<Confirm>,
    last_key_up: Option<Instant>,
    ignore_until_up: bool,
}
impl Gesture {
    fn progress(&mut self, now: Instant) -> Option<TapProgress> {
        let pending = self.confirm.as_ref()?;
        if now.saturating_duration_since(pending.first) > Duration::from_secs(2)
            || self.started.is_some_and(|start| {
                now.saturating_duration_since(start) > Duration::from_millis(500)
            })
        {
            self.confirm = None;
            self.cancelled_tap = true;
            return None;
        }
        Some(pending.progress)
    }

    fn system_release(
        &mut self,
        index: usize,
        key: usize,
        started: Instant,
        now: Instant,
    ) -> Option<Action> {
        let last = self.last_key_up.replace(now);
        if self.cancelled_tap
            || now.saturating_duration_since(started) > Duration::from_millis(500)
            || last.is_some_and(|prev| {
                now.saturating_duration_since(prev) < Duration::from_millis(100)
            })
        {
            self.confirm = None;
            return None;
        }
        let command = [
            Command::Mic,
            Command::Speaker,
            Command::Sleep,
            Command::Restart,
            Command::Shutdown,
        ][key];
        if matches!(command, Command::Mic | Command::Speaker) {
            self.confirm = None;
            return Some(Action::System(command));
        }
        let pending = self.confirm.get_or_insert(Confirm {
            progress: TapProgress {
                index,
                key,
                count: 0,
            },
            first: started,
        });
        pending.progress.count += 1;
        if pending.progress.count < 3 {
            return None;
        }
        self.confirm = None;
        Some(Action::System(command))
    }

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
        let (index, w) = target(cfg, start)?;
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
            *self = Self::default();
            return None;
        }
        let down = packet[1] & 1 != 0;
        if self.ignore_until_up || (packet.len() == 32 && (packet[0] != 1 || packet[31] > 1)) {
            *self = Self {
                ignore_until_up: down || packet[0] != 1 || packet.get(31).is_some_and(|&n| n > 1),
                ..Default::default()
            };
            return None;
        }
        let pending = self.progress(now);
        if down {
            let x = u16::from_le_bytes([packet[3], packet[4]]) as u32;
            let y = u16::from_le_bytes([packet[5], packet[6]]) as u32;
            if x > 4095 || y > 4095 {
                *self = Self {
                    ignore_until_up: true,
                    ..Default::default()
                };
                return None;
            }
            let p = (y * 959 / 4095, (4095 - x) * 359 / 4095);
            if self.contact.is_none() {
                self.started = Some(now);
                self.cancelled_tap = false;
                if pending.is_some_and(|q| system_key(cfg, p) != Some((q.index, q.key))) {
                    self.confirm = None;
                }
            }
            let contact = self.contact.get_or_insert((p, p));
            contact.1 = p;
            let (sx, sy) = contact.0;
            if let Some((_, w)) = target(cfg, (sx, sy)) {
                self.cancelled_tap |= !(w.x..w.x + w.width).contains(&p.0)
                    || !(w.y..w.y + w.height).contains(&p.1)
                    || p.0.abs_diff(sx) > w.width / 5
                    || p.1.abs_diff(sy) > w.height / 3;
                if w.metric == Metric::SystemKeys {
                    let key = system_key(cfg, p);
                    self.cancelled_tap |= key.is_none()
                        || system_key(cfg, (sx, sy)) != key
                        || p.0.abs_diff(sx) > w.width / 15;
                }
                if self.cancelled_tap {
                    self.confirm = None;
                }
            }
            return None;
        }
        let dial = self.overlay(cfg, now);
        let ((sx, sy), (x, y)) = self.contact.take()?;
        let started = self.started.take()?;
        let held = now.saturating_duration_since(started);
        if let Some(overlay) = dial {
            let slot = cfg.widgets[overlay.index].slots.get(overlay.chosen?)?;
            return slot.target.as_ref().map(|_| Action::Launch(slot.clone()));
        }
        let (_, w) = target(cfg, (sx, sy))?;
        if w.metric == Metric::SystemKeys {
            let (index, key) = system_key(cfg, (sx, sy))?;
            return self.system_release(index, key, started, now);
        }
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
        Action::Launch(_) | Action::Brightness(_) | Action::System(_) => return,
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
        let visible = scene.preview.is_some() && scene.status.frames > 0;
        let action = if n == 0 {
            None
        } else if n != 32 {
            gesture = Gesture::default();
            None
        } else {
            gesture.input(&scene.status.cfg, &buf[..n])
        };
        if !visible && n > 0 {
            gesture.confirm = None;
            if gesture
                .contact
                .is_some_and(|(start, _)| system_key(&scene.status.cfg, start).is_some())
            {
                gesture.cancelled_tap = true;
            }
        }
        let now = Instant::now();
        let dial = gesture.overlay(&scene.status.cfg, now);
        let progress = gesture.progress(now);
        if scene.wheel != dial || scene.progress != progress {
            scene.wheel = dial;
            scene.progress = progress;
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
        } else if let Action::System(command) = action {
            if !visible
                || e.front.stop_requested.load(Ordering::Acquire)
                || e.force_quit.load(Ordering::Relaxed)
                || e.power.blocked(crate::power::FRONT)
            {
                continue;
            }
            scene.status.launch_error = None;
            drop(scene);
            if let Err(message) = system_actions::execute(command) {
                e.front.scene.lock().status.launch_error = Some(message);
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
                if scene.wheel.is_some() || scene.progress.is_some() {
                    scene.wheel = None;
                    scene.progress = None;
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

    fn control_panel() -> FrontConfig {
        let row = Widget {
            metric: Metric::SystemKeys,
            x: 650,
            y: 280,
            width: 280,
            height: 46,
            ..Default::default()
        };
        FrontConfig {
            enabled: true,
            touch: true,
            widgets: vec![row.clone(), Widget { y: 220, ..row }],
            ..Default::default()
        }
    }

    // A401 reports the release separately, without dependable coordinates.
    fn packet(point: Option<Point>) -> [u8; 32] {
        let mut bytes = [0; 32];
        bytes[0] = 1;
        if let Some((x, y)) = point {
            bytes[1] = 1;
            let u = (4095 - (y * 4095).div_ceil(359)) as u16;
            let v = (x * 4095).div_ceil(959) as u16;
            bytes[3..5].copy_from_slice(&u.to_le_bytes());
            bytes[5..7].copy_from_slice(&v.to_le_bytes());
            bytes[31] = 1;
        }
        bytes
    }
    fn tap(g: &mut Gesture, cfg: &FrontConfig, p: Point, now: Instant) -> Option<Action> {
        assert_eq!(g.event(cfg, &packet(Some(p)), now), None);
        g.event(cfg, &packet(None), now + Duration::from_millis(60))
    }

    #[test]
    fn system_keys_mute_once_but_each_power_key_needs_three_complete_taps() {
        let cfg = control_panel();
        let now = Instant::now();
        for (key, command) in [
            Command::Mic,
            Command::Speaker,
            Command::Sleep,
            Command::Restart,
            Command::Shutdown,
        ]
        .into_iter()
        .enumerate()
        {
            let mut g = Gesture::default();
            let p = (678 + 56 * key as u32, 303);
            let required = if key < 2 { 1 } else { 3 };
            for i in 1..=required {
                let t = now + Duration::from_millis(i * 450);
                assert_eq!(
                    tap(&mut g, &cfg, p, t),
                    (i == required).then_some(Action::System(command))
                );
                assert_eq!(
                    g.progress(t + Duration::from_millis(70)),
                    (i < required).then_some(TapProgress {
                        index: 0,
                        key,
                        count: i as u8
                    })
                );
                assert_eq!(
                    g.event(&cfg, &packet(None), t + Duration::from_millis(90)),
                    None
                );
            }
        }
    }

    #[test]
    fn system_keys_cancel_timeout_crossings_and_invalid_taps() {
        let cfg = control_panel();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let shutdown = (902, 303);
        let mut g = Gesture::default();
        assert_eq!(tap(&mut g, &cfg, shutdown, at(0)), None);
        assert_eq!(tap(&mut g, &cfg, shutdown, at(900)), None);
        assert_eq!(g.progress(at(2001)), None);
        assert_eq!(tap(&mut g, &cfg, shutdown, at(2100)), None);
        for p in [(846, 303), (902, 243), (873, 303), (10, 10)] {
            let mut g = Gesture::default();
            assert_eq!(tap(&mut g, &cfg, shutdown, at(0)), None);
            assert_eq!(tap(&mut g, &cfg, p, at(300)), None);
            assert_eq!(tap(&mut g, &cfg, shutdown, at(600)), None);
            assert_eq!(tap(&mut g, &cfg, shutdown, at(900)), None);
        }
        for (point, elapsed, contacts) in [
            ((874, 303), 100, 1),
            ((846, 303), 100, 1),
            (shutdown, 700, 1),
            (shutdown, 100, 2),
        ] {
            let mut g = Gesture::default();
            assert_eq!(tap(&mut g, &cfg, shutdown, at(0)), None);
            assert_eq!(tap(&mut g, &cfg, shutdown, at(250)), None);
            let down = packet(Some(shutdown));
            let mut moved = packet(Some(point));
            moved[31] = contacts;
            for (p, ms) in [
                (down, 500),
                (moved, 535),
                (down, 565),
                (packet(None), 500 + elapsed),
            ] {
                assert_eq!(g.event(&cfg, &p, at(ms)), None);
            }
            assert_eq!(g.progress(at(1250)), None);
        }
    }

    #[test]
    fn system_keys_reject_contact_bounce_hidden_or_disabled_controls() {
        let p = (790, 303);
        let start = Instant::now();
        let mut g = Gesture::default();
        let cfg = control_panel();
        for ms in [0, 65, 130] {
            assert_eq!(
                tap(&mut g, &cfg, p, start + Duration::from_millis(ms)),
                None
            );
        }
        for variant in 0..6 {
            let mut cfg = control_panel();
            let mut g = Gesture::default();
            assert_eq!(tap(&mut g, &cfg, p, start), None);
            assert_eq!(
                tap(&mut g, &cfg, p, start + Duration::from_millis(300)),
                None
            );
            match variant {
                0 => cfg.touch = false,
                1 => cfg.enabled = false,
                2 => cfg.square = true,
                3 => cfg.background_only = true,
                4 => cfg.widgets[0].alpha = 0,
                _ => cfg.widgets[0].show_text = false,
            }
            assert_eq!(
                tap(&mut g, &cfg, p, start + Duration::from_millis(600)),
                None
            );
            assert_eq!(g.progress(start + Duration::from_millis(700)), None);
        }
    }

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
