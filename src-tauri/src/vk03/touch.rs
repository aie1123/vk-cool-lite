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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FeedbackKind {
    Pressed,
    Sent,
    Failed,
    Unbound,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Feedback {
    pub index: usize,
    pub kind: FeedbackKind,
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
    flash: Option<(Feedback, Instant)>,
    contact: Option<(Point, Point)>,
    started: Option<Instant>,
    cancelled_tap: bool,
    confirm: Option<Confirm>,
    last_key_up: Option<Instant>,
    ignore_until_up: bool,
}
impl Gesture {
    fn feedback(&self, now: Instant) -> Option<Feedback> {
        self.flash
            .filter(|(_, until)| now < *until)
            .map(|(flash, _)| flash)
    }

    fn launch_result(&mut self, sent: bool, now: Instant) {
        if let Some((flash, until)) = &mut self.flash {
            if flash.kind == FeedbackKind::Pressed {
                flash.kind = if sent {
                    FeedbackKind::Sent
                } else {
                    FeedbackKind::Failed
                };
                *until = now + Duration::from_millis(850);
            }
        }
    }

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
        cfg: &FrontConfig,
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
        ][super::system_keys::command_index(cfg, key)];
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
                self.flash = None;
                self.started = Some(now);
                self.cancelled_tap = false;
                if pending.is_some_and(|q| system_key(cfg, p) != Some((q.index, q.key))) {
                    self.confirm = None;
                }
            }
            let contact = self.contact.get_or_insert((p, p));
            contact.1 = p;
            let (sx, sy) = contact.0;
            if let Some((index, w)) = target(cfg, (sx, sy)) {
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
                    self.flash = None;
                } else if w.metric == Metric::Shortcut && w.show_text && w.alpha > 0 {
                    self.flash = Some((
                        Feedback {
                            index,
                            kind: FeedbackKind::Pressed,
                        },
                        self.started.unwrap() + Duration::from_secs(2),
                    ));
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
        let (index, w) = target(cfg, (sx, sy))?;
        if w.metric == Metric::SystemKeys {
            let (index, key) = system_key(cfg, (sx, sy))?;
            return self.system_release(cfg, index, key, started, now);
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
            if let Some(slot) = w.slots.first().filter(|s| s.target.is_some()) {
                return Some(Action::Launch(slot.clone()));
            }
            self.flash = Some((
                Feedback {
                    index,
                    kind: FeedbackKind::Unbound,
                },
                now + Duration::from_millis(850),
            ));
            return None;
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

// One contact may span a frame update, layout change or reconnect. In that case
// neither the release nor another "down" report may start a new action.
#[derive(Default)]
struct ContactGate {
    revision: u64,
    down: bool,
    discard: bool,
}

impl ContactGate {
    fn accept(&mut self, revision: u64, visible: bool, packet: &[u8]) -> bool {
        if self.revision != revision {
            self.revision = revision;
            self.discard |= self.down;
        }
        let accepted = visible && !self.discard && (packet.is_empty() || packet.len() == 32);
        if !packet.is_empty() {
            self.down = packet.len() != 32 || packet[0] != 1 || packet[1] & 1 != 0;
            self.discard = self.down && !accepted;
        }
        accepted
    }
}

fn read_session(e: &SharedEngine, gate: &mut ContactGate) -> Result<(), String> {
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
        let (rev, ready) = {
            let scene = e.front.scene.lock();
            (scene.status.revision, scene.accepts_input())
        };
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
        let visible = ready && scene.status.revision == rev && scene.accepts_input();
        if !gate.accept(scene.status.revision, visible, &buf[..n]) {
            bridge = None;
            gesture = Gesture::default();
            if !scene.status.local_touch() && !scene.status.bridge_active() {
                break;
            }
            continue;
        }
        if scene.status.bridge_active() {
            let Some(output) = scene.output.clone() else {
                break;
            };
            if scene.status.desktop_touch == Mode::Calibrating {
                if n > 0 {
                    let done = scene.calibration.accept(&buf[..n]);
                    if scene.status.calibration_step != scene.calibration.step {
                        scene.status.calibration_step = scene.calibration.step;
                        if done {
                            scene.status.desktop_touch = Mode::Windows
                        }
                        scene.invalidate();
                        drop(scene);
                        e.front.wake();
                    }
                }
                continue;
            }
            let angle = output.display_angle(scene.status.desktop_options.angle);
            drop(scene);
            if bridge.is_none() {
                bridge = Some(Bridge::new(&output, angle)?);
            }
            if e.front.scene.lock().status.revision != rev {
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
        let now = Instant::now();
        let dial = gesture.overlay(&scene.status.cfg, now);
        let progress = gesture.progress(now);
        let flash = gesture.feedback(now);
        if scene.wheel != dial || scene.progress != progress || scene.flash != flash {
            scene.wheel = dial;
            scene.progress = progress;
            scene.flash = flash;
            scene.touch_dirty = true;
            e.front.wake();
        }
        let Some(action) = action else { continue };
        if let Action::Brightness(value) = action {
            let mut cfg = scene.status.cfg.clone();
            cfg.brightness = value;
            if let Err(err) = cfg.save() {
                scene.status.error = Some(err);
                continue;
            }
            scene.status.cfg = cfg;
            scene.invalidate();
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
            let result = super::launch::open(slot);
            let mut scene = e.front.scene.lock();
            if scene.status.revision == rev && scene.status.local_touch() {
                let now = Instant::now();
                gesture.launch_result(result.is_ok(), now);
                scene.status.launch_error = result.err();
                scene.flash = gesture.feedback(now);
                scene.touch_dirty = true;
                e.front.wake();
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
        let mut gate = ContactGate::default();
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
                let result = read_session(&e, &mut gate);
                let mut scene = e.front.scene.lock();
                if scene.wheel.is_some() || scene.progress.is_some() || scene.flash.is_some() {
                    scene.wheel = None;
                    scene.progress = None;
                    scene.flash = None;
                    scene.preview = None;
                    e.front.wake();
                }
                if let Err(error) = result {
                    if scene.status.bridge_active() {
                        scene.status.desktop_touch = Mode::Off;
                        scene.invalidate();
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
    fn contacts_starting_before_usb_ack_or_crossing_layouts_do_not_fire() {
        let mut gate = ContactGate::default();
        let mut gesture = Gesture::default();
        let cfg = control_panel();
        let down = packet(Some((678, 303)));
        let up = packet(None);
        let mut send = |rev, ready, packet: &[u8]| {
            if gate.accept(rev, ready, packet) {
                gesture.input(&cfg, packet)
            } else {
                gesture = Gesture::default();
                None
            }
        };
        assert_eq!(send(1, false, &down), None);
        assert_eq!(send(1, true, &down), None);
        assert_eq!(send(1, true, &up), None);
        assert_eq!(send(1, true, &down), None);
        assert_eq!(send(2, true, &down), None);
        assert_eq!(send(2, true, &up), None);
        assert_eq!(send(2, true, &down), None);
        assert_eq!(send(2, true, &up), Some(Action::System(Command::Mic)));
    }

    #[test]
    fn shortcut_feedback_tracks_the_contact_and_clears_even_without_frames() {
        use FeedbackKind::*;
        let mut cfg = control_panel();
        cfg.widgets[0].metric = Metric::Shortcut;
        cfg.widgets[0].slots = vec![Slot {
            name: "Test".into(),
            target: None,
        }];
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        let mut g = Gesture::default();
        let down = packet(Some((690, 300)));
        let up = packet(None);
        let show = |kind| Some(Feedback { index: 0, kind });
        g.event(&cfg, &down, now);
        assert_eq!(g.feedback(now), show(Pressed));
        assert_eq!(g.event(&cfg, &up, at(50)), None);
        assert_eq!(g.feedback(at(100)), show(Unbound));
        assert_eq!(g.feedback(at(1000)), None);
        cfg.widgets[0].slots[0].target = Some(r"C:\Example\test.exe".into());
        for (result, expected) in [(true, Sent), (false, Failed)] {
            g.event(&cfg, &down, now);
            assert!(matches!(
                g.event(&cfg, &up, at(40)),
                Some(Action::Launch(_))
            ));
            g.launch_result(result, at(90));
            assert_eq!(g.feedback(at(100)), show(expected));
            assert_eq!(g.feedback(at(1100)), None);
        }
        g.event(&cfg, &down, now);
        g.event(&cfg, &packet(Some((640, 300))), at(60));
        assert_eq!(g.feedback(at(60)), None);
        g.event(&cfg, &down, at(70));
        assert_eq!(g.event(&cfg, &up, at(80)), None);
        assert_eq!(g.feedback(at(80)), None);
        g.event(&cfg, &down, now);
        assert_eq!(g.feedback(at(2001)), None);
        assert_eq!(g.event(&cfg, &up, at(2002)), None);
        cfg.square = true;
        assert_eq!(tap(&mut g, &cfg, (690, 300), at(2200)), None);
        assert_eq!(g.feedback(at(2300)), None);
    }

    #[test]
    fn falling_flowers_keeps_the_original_key_order_above_five_apps() {
        let mut cfg = super::super::themes::builtin_scene(false, "VK03-30".into(), true).unwrap();
        cfg.touch = true;
        cfg.enabled = true;
        let start = Instant::now();
        for (i, command) in [
            Command::Sleep,
            Command::Restart,
            Command::Shutdown,
            Command::Speaker,
            Command::Mic,
        ]
        .into_iter()
        .enumerate()
        {
            let mut g = Gesture::default();
            let x = 696 + i as u32 * 50;
            let count = if i < 3 { 3 } else { 1 };
            for n in 1..=count {
                assert_eq!(
                    tap(
                        &mut g,
                        &cfg,
                        (x, 266),
                        start + Duration::from_millis(n * 320)
                    ),
                    (n == count).then_some(Action::System(command))
                );
            }
            assert_eq!(
                tap(&mut g, &cfg, (x, 313), start + Duration::from_secs(2)),
                None
            );
            assert_eq!(
                g.feedback(start + Duration::from_millis(2100))
                    .unwrap()
                    .kind,
                FeedbackKind::Unbound
            );
        }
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
