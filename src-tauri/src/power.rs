//! Process-wide Windows sleep notifications, including while the WebView is closed.
//! Only the owning output worker touches USB. Neither path changes saved settings.
use crate::SharedEngine;
use parking_lot::Mutex;
use std::{
    ffi::c_void,
    sync::{Arc, OnceLock, Weak},
    time::{Duration, Instant},
};
use windows_sys::Win32::{System::Power::*, UI::WindowsAndMessaging::*};

pub const FRONT: u8 = 1;
pub const SQUARE: u8 = 2;

#[derive(Default)]
struct Phase {
    started: Option<Instant>,
    suspended: u8,
    pending: u8,
    wake: u8,
}

#[derive(Default)]
pub struct Cycle(Mutex<Phase>);
impl Cycle {
    fn suspend(&self, front: bool, square: bool) {
        let mut s = self.0.lock();
        if s.started.is_some() {
            return;
        }
        s.started = Some(Instant::now());
        s.suspended = (if front { FRONT } else { 0 }) | (if square { SQUARE } else { 0 });
        s.pending = s.suspended;
        s.wake = 0;
    }
    fn resume(&self) {
        let mut s = self.0.lock();
        if s.started.take().is_some() {
            s.wake = s.suspended;
            s.suspended = 0;
            s.pending = 0;
        }
    }
    pub fn blocked(&self, id: u8) -> bool {
        self.0.lock().suspended & id != 0
    }
    pub fn valid(&self, id: u8) -> bool {
        let s = self.0.lock();
        s.pending & id != 0
            && s.started
                .is_some_and(|t| t.elapsed() < Duration::from_secs(1))
    }
    pub fn ack(&self, id: u8) {
        self.0.lock().pending &= !id;
    }
    pub fn take_wake(&self, id: u8, enabled: bool) -> bool {
        let mut s = self.0.lock();
        let wake = s.wake & id != 0;
        s.wake &= !id;
        wake && enabled
    }
}

static ENGINE: OnceLock<Weak<SharedEngine>> = OnceLock::new();
unsafe extern "system" fn notify(
    _context: *const c_void,
    event: u32,
    _setting: *const c_void,
) -> u32 {
    let Some(e) = ENGINE.get().and_then(Weak::upgrade) else {
        return 0;
    };
    match event {
        PBT_APMSUSPEND => {
            let square = {
                let cfg = e.config.lock();
                cfg.pushing && cfg.sleep_off
            };
            e.power.suspend(e.front.sleep_off(), square);
            e.front.wake();
            let start = Instant::now();
            while e.power.0.lock().pending != 0 && start.elapsed() < Duration::from_millis(1100) {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND | PBT_APMRESUMECRITICAL => {
            e.power.resume();
            e.front.wake();
        }
        _ => {}
    }
    0
}

pub struct Registration(isize);
impl Registration {
    pub fn install(engine: &Arc<SharedEngine>) -> Option<Self> {
        let _ = ENGINE.set(Arc::downgrade(engine));
        let mut params = DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
            Callback: Some(notify),
            Context: std::ptr::null_mut(),
        };
        let mut handle = std::ptr::null_mut();
        let rc = unsafe {
            PowerRegisterSuspendResumeNotification(
                DEVICE_NOTIFY_CALLBACK,
                (&mut params as *mut DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS).cast(),
                &mut handle,
            )
        };
        if rc != 0 {
            eprintln!("Windows 睡眠通知注册失败 ({rc})");
            return None;
        }
        Some(Self(handle as isize))
    }
}
impl Drop for Registration {
    fn drop(&mut self) {
        unsafe {
            PowerUnregisterSuspendResumeNotification(self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn simulated_suspend_is_independent_idempotent_and_never_enables_a_paused_output() {
        let cycle = Cycle::default();
        cycle.suspend(true, false);
        assert!(cycle.blocked(FRONT));
        assert!(!cycle.blocked(SQUARE));
        cycle.ack(FRONT);
        assert!(cycle.blocked(FRONT));
        assert!(!cycle.valid(FRONT));
        cycle.suspend(true, true);
        assert!(!cycle.blocked(SQUARE));
        cycle.resume();
        assert!(!cycle.blocked(FRONT));
        assert!(!cycle.valid(FRONT));
        assert!(cycle.take_wake(FRONT, true));
        assert!(!cycle.take_wake(FRONT, true));
        cycle.suspend(true, true);
        assert!(cycle.valid(SQUARE));
        cycle.resume();
        cycle.resume();
        assert!(!cycle.take_wake(SQUARE, false));
        assert!(!cycle.take_wake(SQUARE, true));
        assert!(cycle.take_wake(FRONT, true));
    }
}
