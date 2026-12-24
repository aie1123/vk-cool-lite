//! Per-sample minimum and maximum among active logical processor estimates.
use super::sensors::{Source, Unit};
use super::{
    wide_ptr_to_string, PdhAddEnglishCounterW, PdhFmtCountervalueItemW,
    PdhGetFormattedCounterArrayW,
};
use crate::vk03::Metric::CpuFreq;
use std::{ffi::c_void, ptr};

type Processor = (u16, u16);
fn processor(instance: &str) -> Option<Processor> {
    let (node, cpu) = instance.split_once(',')?;
    Some((node.parse().ok()?, cpu.parse().ok()?))
}

#[derive(Default)]
pub(super) struct Clocks {
    low: Option<u32>,
    high: Option<u32>,
}

impl Clocks {
    fn include(
        &mut self,
        instance: &str,
        status: u32,
        percent: f64,
        base: u32,
        parked: &[Processor],
    ) {
        let Some(cpu) = processor(instance) else {
            return;
        };
        // Only PDH_CSTATUS_VALID_DATA and PDH_CSTATUS_NEW_DATA are usable.
        if status > 1 || parked.contains(&cpu) || !(percent > 0.0 && percent < 300.0) {
            return;
        }
        let mhz = (f64::from(base) * percent / 100.).round() as u32;
        if mhz == 0 {
            return;
        }
        self.low = Some(self.low.map_or(mhz, |v| v.min(mhz)));
        self.high = Some(self.high.map_or(mhz, |v| v.max(mhz)));
    }

    pub(super) fn sources(self) -> [Source; 2] {
        [
            Source::new(
                "win:freq:min",
                "Windows · 当前最低核心频率（估算）",
                Unit::Mhz,
                Some(CpuFreq),
                self.low.map(f64::from),
            ),
            Source::new(
                "win:freq:max",
                "Windows · 当前最高核心频率（估算）",
                Unit::Mhz,
                Some(CpuFreq),
                self.high.map(f64::from),
            ),
        ]
    }
}

// Counters share the existing PDH query and are released by PdhCloseQuery.
#[derive(Default)]
pub(super) struct Counters {
    perf: *mut c_void,
    parking: *mut c_void,
    scratch: Vec<u64>,
    parked: Vec<Processor>,
}

impl Counters {
    pub(super) fn attach(query: *mut c_void) -> Self {
        let add = |name: &str| {
            let path: Vec<u16> = format!(r"\Processor Information(*)\{name}")
                .encode_utf16()
                .chain([0])
                .collect();
            let mut h = ptr::null_mut();
            if unsafe { PdhAddEnglishCounterW(query, path.as_ptr(), 0, &mut h) } == 0 {
                h
            } else {
                ptr::null_mut()
            }
        };
        Self {
            perf: add("% Processor Performance"),
            parking: add("Parking Status"),
            ..Default::default()
        }
    }

    pub(super) fn available(&self) -> bool {
        !self.perf.is_null()
    }

    pub(super) fn sample(&mut self, base: u32) -> Clocks {
        let mut clocks = Clocks::default();
        if !self.available() || base == 0 {
            return clocks;
        }
        self.parked.clear();
        for item in rows(&mut self.scratch, self.parking) {
            if item.fmt_value.c_status <= 1 && item.fmt_value.double_value > 0.0 {
                if let Some(cpu) = processor(&wide_ptr_to_string(item.sz_name)) {
                    self.parked.push(cpu);
                }
            }
        }
        for item in rows(&mut self.scratch, self.perf) {
            clocks.include(
                &wide_ptr_to_string(item.sz_name),
                item.fmt_value.c_status,
                item.fmt_value.double_value,
                base,
                &self.parked,
            );
        }
        clocks
    }
}

fn rows(buf: &mut Vec<u64>, counter: *mut c_void) -> &[PdhFmtCountervalueItemW] {
    // Uncapped % Processor Performance can exceed 100 during boost.
    const FORMAT: u32 = 0x0200 | 0x8000; // PDH_FMT_DOUBLE | PDH_FMT_NOCAP100
    const MORE_DATA: u32 = 0x8000_07D2;
    if counter.is_null() {
        return &[];
    }
    let mut size = (buf.len() * 8) as u32;
    let mut count = 0;
    for _ in 0..2 {
        let data = if buf.is_empty() {
            ptr::null_mut()
        } else {
            buf.as_mut_ptr().cast()
        };
        let result =
            unsafe { PdhGetFormattedCounterArrayW(counter, FORMAT, &mut size, &mut count, data) };
        if result == 0
            && !data.is_null()
            && count > 0
            && count as usize <= buf.len() * 8 / std::mem::size_of::<PdhFmtCountervalueItemW>()
        {
            // u64 storage gives the PDH records 8-byte alignment and keeps their
            // trailing UTF-16 names alive until the next use of this buffer.
            return unsafe { std::slice::from_raw_parts(data, count as usize) };
        }
        if !matches!(result, MORE_DATA | 0) || size == 0 || size > 1024 * 1024 {
            break;
        }
        buf.resize((size as usize).div_ceil(8), 0);
    }
    &[]
}

#[test]
#[ignore = "Windows processor performance counters only, no driver or USB access"]
fn core_frequency_live_pdh() {
    use super::{query_cpu_base_mhz, PdhCloseQuery, PdhCollectQueryData, PdhOpenQueryW};
    let mut query = ptr::null_mut();
    assert_eq!(unsafe { PdhOpenQueryW(ptr::null(), 0, &mut query) }, 0);
    let mut counters = Counters::attach(query);
    let base = query_cpu_base_mhz();
    let mut valid = 0;
    for _ in 0..3 {
        let status = unsafe { PdhCollectQueryData(query) };
        if status == 0 {
            let clocks = counters.sample(base);
            eprintln!(
                "nominal {base} MHz, current logical processor estimates {:?} to {:?} MHz",
                clocks.low, clocks.high
            );
            if let (Some(low), Some(high)) = (clocks.low, clocks.high) {
                if low > 0 && high >= low {
                    valid += 1;
                }
            }
        }
        if valid >= 2 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    unsafe { PdhCloseQuery(query) };
    assert!(
        valid >= 1,
        "no usable Windows logical processor frequencies"
    );
}

#[test]
fn core_frequency_bindings_are_live_extrema_without_changing_the_total() {
    use crate::{
        vk03::{Metric::GpuFreq, Widget},
        TelemetrySnapshot,
    };
    let mut clocks = Clocks::default();
    for (name, status, pct) in [
        ("0,0", 0, 84.0),
        ("0,1", 1, 123.5),
        ("0,2", 0, 79.0),
        ("0,3", 0, 0.0),
        ("0,4", 0, 30.0),
        ("0,5", 0, f64::NAN),
        ("0,6", 9, 144.0),
        ("_Total", 0, 150.0),
        ("0,_Total", 0, 26.0),
    ] {
        clocks.include(name, status, pct, 4000, &[(0, 4)]);
    }
    let mut t = TelemetrySnapshot {
        cpu_freq_ghz: Some(4.20),
        sources: Vec::from(clocks.sources()).into(),
        ..Default::default()
    };
    let mut widget = Widget {
        metric: CpuFreq,
        unit: "MHz".into(),
        ..Default::default()
    };
    assert_eq!(widget.content(&t).1, "4200 MHz");
    widget.sources.insert(CpuFreq, "win:freq:min".into());
    assert_eq!(widget.content(&t).1, "3160 MHz");
    widget.sources.insert(CpuFreq, "win:freq:max".into());
    assert_eq!(widget.content(&t).1, "4940 MHz");
    assert!(t.source(GpuFreq, "win:freq:max").is_none());
    t.sources = Vec::from(Clocks::default().sources()).into();
    assert_eq!(widget.content(&t).1, "—");
    assert_eq!(
        t.catalog(&[CpuFreq], "MHz")["automatic"]["cpu_freq"],
        "4200 MHz"
    );
}
