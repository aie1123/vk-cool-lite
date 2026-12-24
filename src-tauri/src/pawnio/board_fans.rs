//! MS-7E49 tachometers only. See docs/ms-7e49-fan-telemetry.md.
//! The only outputs are transient Super I/O selectors. The monitor data
//! port is input-only here, including when the monitoring engine is off.
use super::{open_module, DeviceIoControl, PawnIoStatus, FN_NAME_LENGTH, IOCTL_PIO_EXECUTE_FN};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::time::{Duration, Instant};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::{WAIT_ABANDONED, WAIT_OBJECT_0},
        System::Threading::{
            CreateMutexExW, ReleaseMutex, WaitForSingleObject, MUTEX_MODIFY_STATE,
            SYNCHRONIZATION_SYNCHRONIZE,
        },
    },
};

// Original signed LpcIO.bin from PawnIO.Modules 0.2.12 (LGPL-2.1+).
const MODULE: &[u8] = include_bytes!("../../resources/LpcIO.bin");
const MONITOR: u64 = 0x0a20;
const CHIP: u16 = 0xd592;
pub const HEADERS: [(&str, u8); 7] = [
    ("CPU_FAN1", 0x40),
    ("PUMP_SYS1", 0x42),
    ("SYS_FAN1", 0x5e),
    ("SYS_FAN2", 0x5c),
    ("SYS_FAN3", 0x5a),
    ("SYS_FAN4", 0x58),
    ("SYS_FAN5", 0x56),
];
pub type Readings = [Option<u32>; HEADERS.len()];
type Result<T> = std::result::Result<T, &'static str>;
const BUSY: &str = "主板监控总线忙，稍后重试";
const PAGE_BUSY: &str = "主板监控页正被占用，稍后重试";
const IO: &str = "PawnIO 未能读取主板风扇";
const OFF: &str = "主板未启用转速监控，已跳过读取";

pub fn supported() -> bool {
    use crate::telemetry::sensors::registry_text;
    const KEY: &str = r"HARDWARE\DESCRIPTION\System\BIOS";
    cfg!(target_arch = "x86_64")
        && registry_text(KEY, "BaseBoardManufacturer")
            .eq_ignore_ascii_case("Micro-Star International Co., Ltd.")
        && registry_text(KEY, "BaseBoardProduct")
            .eq_ignore_ascii_case("MPG X870E CARBON WIFI (MS-7E49)")
}

// Only the background sampler waits. A hardware utility on the test machine
// holds this mutex for roughly 600 ms at a time.
struct IsaGuard(OwnedHandle);
impl IsaGuard {
    fn acquire() -> Result<Self> {
        let raw = unsafe {
            CreateMutexExW(
                std::ptr::null(),
                w!("Global\\Access_ISABUS.HTP.Method"),
                0,
                SYNCHRONIZATION_SYNCHRONIZE | MUTEX_MODIFY_STATE,
            )
        };
        if raw.is_null() {
            return Err("无法打开主板监控互斥锁");
        }
        let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
        match unsafe { WaitForSingleObject(raw, 800) } {
            WAIT_OBJECT_0 => Ok(Self(handle)),
            WAIT_ABANDONED => {
                drop(Self(handle));
                Err(BUSY)
            }
            _ => Err(BUSY),
        }
    }
}
impl Drop for IsaGuard {
    fn drop(&mut self) {
        unsafe {
            ReleaseMutex(self.0.as_raw_handle());
        }
    }
}

struct Lpc(OwnedHandle);
impl Lpc {
    fn open() -> Result<Self> {
        let device = open_module(MODULE).map_err(|s| match s {
            PawnIoStatus::NeedAdmin => "需要管理员权限访问主板风扇",
            _ => "无法加载 PawnIO 主板监控模块",
        })?;
        Ok(Self(unsafe { OwnedHandle::from_raw_handle(device) }))
    }

    // Fixed-size PawnIO calls, private to the board reader. No addresses,
    // module names or function names come from layouts, webviews or files.
    fn call(&self, name: &'static [u8], args: &[u64], read: bool) -> Result<u16> {
        if name.len() >= FN_NAME_LENGTH || args.len() > 2 {
            return Err(IO);
        }
        let mut input = [0u8; FN_NAME_LENGTH + 16];
        input[..name.len()].copy_from_slice(name);
        for (chunk, n) in input[FN_NAME_LENGTH..].chunks_exact_mut(8).zip(args) {
            chunk.copy_from_slice(&n.to_le_bytes());
        }
        let mut count = 0;
        let mut output = 0u64;
        let ok = unsafe {
            DeviceIoControl(
                self.0.as_raw_handle(),
                IOCTL_PIO_EXECUTE_FN,
                input.as_ptr(),
                (FN_NAME_LENGTH + args.len() * 8) as u32,
                if read {
                    std::ptr::addr_of_mut!(output).cast()
                } else {
                    std::ptr::null_mut()
                },
                if read { 8 } else { 0 },
                &mut count,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 || (read && count != 8) {
            return Err(IO);
        }
        u16::try_from(output).map_err(|_| IO)
    }

    fn identify(&self, _bus: &IsaGuard) -> Result<()> {
        for (slot, port) in [(0, 0x2e), (1, 0x4e)] {
            self.call(b"ioctl_select_slot", &[slot], false)?;
            self.call(b"ioctl_pio_outb", &[port, 0x87], false)?;
            let result = (|| {
                self.call(b"ioctl_pio_outb", &[port, 0x87], false)?;
                if self.call(b"ioctl_superio_inw", &[0x20], true)? != CHIP {
                    return Ok(false);
                }
                if self.call(b"ioctl_superio_inw", &[0x20], true)? != CHIP {
                    return Err(IO);
                }
                let prior = self.call(b"ioctl_superio_inb", &[7], true)?;
                if prior > 255 {
                    return Err(IO);
                }
                let checked = self.check_monitor();
                self.call(b"ioctl_superio_outb", &[7, u64::from(prior)], false)?;
                checked.map(|_| true)
            })();
            self.call(b"ioctl_pio_outb", &[port, 0xaa], false)?;
            if result? {
                return Ok(());
            }
        }
        Err("未识别到 NCT6687-R，已跳过主板风扇")
    }

    fn check_monitor(&self) -> Result<()> {
        self.call(b"ioctl_superio_outb", &[7, 0x0b], false)?;
        if self.call(b"ioctl_superio_inb", &[7], true)? != 0x0b {
            return Err(IO);
        }
        let active = self.call(b"ioctl_superio_inb", &[0x30], true)?;
        if active == 255 || active & 1 == 0 {
            return Err(OFF);
        }
        // Fail closed on a different firmware layout. Check the fixed
        // MS-7E49 monitor base twice, with the module's BAR discovery between.
        for pass in 0..2 {
            if self.call(b"ioctl_superio_inw", &[0x60], true)? != MONITOR as u16 {
                return Err("主板监控地址与 MS-7E49 已知布局不符");
            }
            if pass == 0 {
                self.call(b"ioctl_find_bars", &[], false)?;
                self.call(b"ioctl_superio_outb", &[7, 0x0b], false)?;
            }
        }
        Ok(())
    }

    fn byte(&self, index: u8) -> Result<u8> {
        // Only page 1, its status byte, and the seven tachometer pairs.
        if index != 0x80 && !HEADERS.iter().any(|&(_, offset)| index & !1 == offset) {
            return Err(IO);
        }
        if self.call(b"ioctl_pio_inb", &[MONITOR + 4], true)? != 0xff {
            return Err(PAGE_BUSY);
        }
        self.call(b"ioctl_pio_outb", &[MONITOR + 4, 1], false)?;
        let sample = self
            .call(b"ioctl_pio_outb", &[MONITOR + 5, index.into()], false)
            .and_then(|_| self.call(b"ioctl_pio_inb", &[MONITOR + 6], true));
        self.call(b"ioctl_pio_outb", &[MONITOR + 4, 0xff], false)?;
        u8::try_from(sample?).map_err(|_| IO)
    }

    fn read(&self, _bus: &IsaGuard) -> Result<Readings> {
        let status = self.byte(0x80)?;
        if status == 255 || status & 0x80 == 0 {
            return Err(OFF);
        }
        let mut values = [None; HEADERS.len()];
        for (out, (_, index)) in values.iter_mut().zip(HEADERS) {
            // Retry once if the counter changed between the two bytes.
            for _ in 0..2 {
                let hi = self.byte(index)?;
                let lo = self.byte(index + 1)?;
                if hi == self.byte(index)? {
                    let n = u16::from_be_bytes([hi, lo]);
                    *out = (n <= 60000).then_some(u32::from(n));
                    break;
                }
            }
        }
        Ok(values)
    }
}

#[derive(Default)]
struct Monitor {
    reader: Option<Lpc>,
    retry: Option<(Instant, &'static str)>,
    last: Option<Instant>,
}
impl Monitor {
    fn sample(&mut self) -> Result<Readings> {
        if let Some((until, reason)) = self.retry {
            if Instant::now() < until {
                return Err(reason);
            }
        }
        if self
            .last
            .is_some_and(|t| t.elapsed() > Duration::from_secs(5))
        {
            self.reader = None;
        }
        self.last = Some(Instant::now());
        let result = self.poll();
        if let Err(reason) = result {
            if reason != BUSY && reason != PAGE_BUSY {
                self.reader = None;
                self.retry = Some((Instant::now() + Duration::from_secs(30), reason));
            }
        } else {
            self.retry = None;
        }
        result
    }

    fn poll(&mut self) -> Result<Readings> {
        let bus = IsaGuard::acquire()?;
        if self.reader.is_none() {
            if !supported() {
                return Err("此主板暂不支持原生测速");
            }
            let lpc = Lpc::open()?;
            lpc.identify(&bus)?;
            self.reader = Some(lpc);
        }
        self.reader.as_ref().ok_or(IO)?.read(&bus)
    }
}

const FRESH: Duration = Duration::from_secs(3);
type Snapshot = Option<(Instant, Result<Readings>)>;

fn publish(snapshot: &mut Snapshot, now: Instant, sample: Result<Readings>) {
    // Brief contention is common with a second monitoring utility. Never
    // extend the timestamp of a previous sample or mask a hard error.
    if matches!(sample, Err(BUSY | PAGE_BUSY))
        && matches!(snapshot, Some((at, Ok(_))) if now.duration_since(*at) < FRESH)
    {
        return;
    }
    *snapshot = Some((now, sample));
}

// At most one queued request. While idle, release the hardware and sleep
// without polling. Joining on shutdown allows the last page read to finish.
pub struct Reader {
    requests: Option<std::sync::mpsc::SyncSender<()>>,
    latest: std::sync::Arc<parking_lot::Mutex<Snapshot>>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Reader {
    pub fn start() -> Option<Self> {
        let (requests, rx) = std::sync::mpsc::sync_channel(1);
        let latest = std::sync::Arc::new(parking_lot::Mutex::new(None));
        let shared = latest.clone();
        let worker = std::thread::Builder::new()
            .name("MSI fan readings".into())
            .spawn(move || {
                use std::sync::mpsc::RecvTimeoutError;
                let mut monitor = Monitor::default();
                while rx.recv().is_ok() {
                    loop {
                        let sample = monitor.sample();
                        publish(&mut shared.lock(), Instant::now(), sample);
                        match rx.recv_timeout(FRESH) {
                            Ok(()) => (),
                            Err(RecvTimeoutError::Timeout) => {
                                monitor.reader = None;
                                break;
                            }
                            Err(RecvTimeoutError::Disconnected) => return,
                        }
                    }
                }
            })
            .ok()?;
        Some(Self {
            requests: Some(requests),
            latest,
            worker: Some(worker),
        })
    }

    pub fn request(&self) -> Result<Readings> {
        use std::sync::mpsc::TrySendError;
        if let Err(TrySendError::Disconnected(_)) = self.requests.as_ref().ok_or(IO)?.try_send(()) {
            return Err("主板风扇采样已停止");
        }
        match *self.latest.lock() {
            Some((at, result)) if at.elapsed() < FRESH => result,
            _ => Err("正在读取主板风扇"),
        }
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.requests.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[test]
fn ms7e49_busy_cannot_extend_old_readings_or_hide_failure() {
    let now = Instant::now();
    let values = [Some(1200); 7];
    let mut cached = Some((now, Ok(values)));
    publish(&mut cached, now + Duration::from_secs(1), Err(BUSY));
    assert_eq!(cached, Some((now, Ok(values))));
    publish(&mut cached, now + FRESH, Err(PAGE_BUSY));
    assert_eq!(cached.unwrap().1, Err(PAGE_BUSY));
    publish(&mut cached, now + FRESH, Ok(values));
    publish(&mut cached, now + FRESH, Err(OFF));
    assert_eq!(cached.unwrap().1, Err(OFF));
}

#[test]
fn ms7e49_embeds_unmodified_lpc_module() {
    use sha2::{Digest, Sha256};
    let hash: String = Sha256::digest(MODULE)
        .iter()
        .map(|v| format!("{v:02X}"))
        .collect();
    assert_eq!(
        hash,
        "B3896A1CAB0D808FCA31FE2EBCAE045D59DAC690DA87B17C858BB8DA357EB45E"
    );
}
