//! Each capture is immutable. A binding selects an exact source ID, never a
//! display string or an array index. Unavailable pinned sources stay unavailable.
use super::TelemetrySnapshot;
use crate::vk03::Metric::{self, *};
use serde::Serialize;
use std::collections::BTreeMap;
pub(super) fn processor_name() -> String {
    registry_text(
        r"HARDWARE\DESCRIPTION\System\CentralProcessor\0",
        "ProcessorNameString",
    )
}

pub(crate) fn registry_text(path: &str, name: &str) -> String {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let key: Vec<u16> = path.encode_utf16().chain([0]).collect();
    let field: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let mut buffer = [0u16; 256];
    let mut size = std::mem::size_of_val(&buffer) as u32;
    let code = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            field.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if code != 0 {
        return String::new();
    }
    String::from_utf16_lossy(
        &buffer[..buffer
            .iter()
            .position(|&ch| ch == 0)
            .unwrap_or(buffer.len())],
    )
    .trim()
    .into()
}

pub(super) fn gpu_readings(out: &mut Vec<Source>, id: &str, label: &str, sample: super::GpuSample) {
    use Unit::*;
    for (metric, key, unit, value) in [
        (GpuTemp, "temp", Temperature, sample.temp),
        (GpuUsage, "usage", Usage, sample.usage),
        (GpuFreq, "freq", Mhz, sample.freq_mhz),
        (GpuPower, "power", Power, sample.power_w),
    ] {
        if let Some(v) = value {
            out.push(Source::new(
                format!("{id}:{key}"),
                label,
                unit,
                Some(metric),
                Some(v as f64),
            ))
        }
    }
}

// nvml-wrapper 0.10 only exposes duty percentage. Query the optional
// nvmlFanSpeedInfo_v1 API from the same DLL that owns this device handle.
pub(super) fn fan_rpm(device: &nvml_wrapper::Device<'_>, fan: u32) -> Option<u32> {
    use libloading::os::windows::Library;
    #[repr(C)]
    struct FanSpeed {
        version: u32,
        fan: u32,
        speed: u32,
    }
    type ReadRpm = unsafe extern "C" fn(*mut std::ffi::c_void, *mut FanSpeed) -> i32;
    let dll = Library::open_already_loaded("nvml.dll").ok()?;
    let mut info = FanSpeed {
        version: (1 << 24) | std::mem::size_of::<FanSpeed>() as u32,
        fan,
        speed: 0,
    };
    let result = unsafe {
        let read = dll.get::<ReadRpm>(b"nvmlDeviceGetFanSpeedRPM\0").ok()?;
        read(device.handle().cast(), &mut info)
    };
    (result == 0 && info.speed <= 60000).then_some(info.speed)
}

pub(super) fn fan_readings(
    id: &str,
    name: &str,
    fan: u32,
    rpm: Option<u32>,
    percent: Option<u32>,
) -> Vec<Source> {
    [
        (rpm, Unit::Rpm, " RPM", ":rpm"),
        (percent, Unit::FanPercent, " (%)", ""),
    ]
    .into_iter()
    .filter_map(|(value, unit, label, suffix)| {
        Some(Source::new(
            format!("{id}:fan{fan}{suffix}"),
            format!("{name} · 风扇 {}{label}", fan + 1),
            unit,
            Some(GpuFan),
            Some(value? as f64),
        ))
    })
    .collect()
}

pub type Bindings = BTreeMap<Metric, String>;
pub fn valid(bindings: &Bindings) -> bool {
    bindings.len() <= SENSOR_METRICS.len()
        && bindings.iter().all(|(m, id)| {
            SENSOR_METRICS.contains(m)
                && !id.is_empty()
                && id.len() <= 160
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b":._-".contains(&b))
        })
}
pub const SENSOR_METRICS: &[Metric] = &[
    CpuUsage, CpuTemp, CpuFreq, CpuPower, CpuFan, GpuUsage, GpuTemp, GpuPower, GpuFreq, GpuFan,
    RamUsage, RamTemp, RamUsed, RamTotal, VramUsed, VramTotal, Upload, Download,
];

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    Temperature,
    Power,
    Mhz,
    Rpm,
    FanPercent,
    Usage,
    Mib,
    BytesPerSec,
}
impl Unit {
    fn accepts(self, m: Metric) -> bool {
        match self {
            Self::Temperature => matches!(m, CpuTemp | GpuTemp | RamTemp),
            Self::Power => matches!(m, CpuPower | GpuPower),
            Self::Mhz => matches!(m, CpuFreq | GpuFreq),
            Self::Rpm | Self::FanPercent => matches!(m, CpuFan | GpuFan),
            Self::Usage => matches!(m, CpuUsage | GpuUsage | RamUsage),
            Self::Mib => matches!(m, RamUsed | RamTotal | VramUsed | VramTotal),
            Self::BytesPerSec => matches!(m, Upload | Download),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Source {
    #[serde(skip)]
    network_alias: Option<String>,
    pub id: String,
    pub name: String,
    pub unit: Unit,
    pub metric: Option<Metric>,
    pub value: Option<f64>,
}
impl Source {
    pub fn network(
        id: String,
        alias: &str,
        model: &str,
        metric: Metric,
        rate: Option<f64>,
    ) -> Self {
        let name = if model.is_empty() || model == alias {
            format!("Windows · {alias}")
        } else {
            format!("Windows · {alias} · {model}")
        };
        let mut source = Self::new(id, name, Unit::BytesPerSec, Some(metric), rate);
        source.network_alias = Some(alias.to_owned());
        source
    }
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        unit: Unit,
        metric: Option<Metric>,
        value: Option<f64>,
    ) -> Self {
        Self {
            network_alias: None,
            id: id.into(),
            name: name.into(),
            unit,
            metric,
            value: value.filter(|v| v.is_finite()),
        }
    }
    // Native GPU labels have the form "provider · model [· channel]".
    // Model names are presentation only. All lookups use the stable ID.
    pub fn adapter_name(&self) -> Option<&str> {
        if let Some(name) = self.network_alias.as_deref() {
            return Some(name);
        }
        if matches!(self.id.as_str(), "win:upload" | "win:download") {
            return Some("所有活动网卡");
        }
        if self.id.starts_with("nvml:") || self.id.starts_with("adl:") {
            return self
                .name
                .split(" · ")
                .nth(1)
                .filter(|name| !name.is_empty());
        }
        None
    }
    pub fn accepts(&self, m: Metric) -> bool {
        self.metric.is_none_or(|target| target == m) && self.unit.accepts(m)
    }
    pub fn text(&self, m: Metric, unit: &str) -> String {
        let Some(v) = self.value else {
            return "—".into();
        };
        match self.unit {
            Unit::Power => format!("{v:.0} W"),
            Unit::Temperature => format!("{v:.0}°C"),
            Unit::Mhz if unit == "GHz" || (m == CpuFreq && !matches!(unit, "MHz" | "digits")) => {
                format!("{:.2} GHz", v / 1000.)
            }
            Unit::Mhz => format!("{v:.0} MHz"),
            Unit::Usage | Unit::FanPercent => format!("{v:.0}%"),
            Unit::Rpm => format!("{v:.0} RPM"),
            Unit::Mib => format!("{:.1} GiB", v / 1024.),
            Unit::BytesPerSec => crate::vk03::rate(Some(v as u64), unit),
        }
    }
    pub fn scale_value(&self) -> Option<f32> {
        let v = self.value? as f32;
        Some(match self.unit {
            Unit::BytesPerSec => v / 1e6,
            Unit::Mib => v / 1024.,
            _ => v,
        })
    }
}
const BOARD_PREFIX: &str = "pawn:ms7e49:";

pub(crate) fn board_header(id: &str) -> Option<&'static str> {
    let header = id.strip_prefix(BOARD_PREFIX)?;
    crate::pawnio::board_fans::HEADERS
        .into_iter()
        .find_map(|(name, _)| (name == header).then_some(name))
}

impl TelemetrySnapshot {
    pub(crate) fn apply_board_fans(&mut self, values: crate::pawnio::board_fans::Readings) {
        self.cpu_fan = values[0].or(self.cpu_fan);
        let sources = std::sync::Arc::make_mut(&mut self.sources);
        for ((name, _), rpm) in crate::pawnio::board_fans::HEADERS.into_iter().zip(values) {
            sources.push(Source::new(
                format!("{BOARD_PREFIX}{name}"),
                format!("MSI · {name}"),
                Unit::Rpm,
                Some(CpuFan),
                rpm.map(f64::from),
            ));
        }
    }

    pub fn for_classic(mut self, bindings: &Bindings) -> Self {
        for (&m, id) in bindings {
            let value = self.source(m, id).and_then(|s| s.value);
            let whole = value.map(|v| v.round() as u32);
            match m {
                CpuUsage => self.cpu_usage = whole,
                CpuTemp => {
                    self.cpu_temp = whole;
                    if id != "pawn:temp" {
                        self.cpu_temp_action = None;
                    }
                }
                CpuPower => self.cpu_power_w = whole,
                CpuFreq => self.cpu_freq_ghz = value.map(|v| (v / 1000.) as f32),
                GpuUsage => self.gpu_usage = whole,
                GpuTemp => self.gpu_temp = whole,
                GpuPower => self.gpu_power_w = whole,
                GpuFreq => self.gpu_freq_mhz = whole,
                RamUsage => self.ram_usage = whole,
                _ => {}
            }
        }
        self
    }

    // Only the open editor requests the compatible choices for its own rows.
    pub fn catalog(&self, metrics: &[Metric], unit: &str) -> serde_json::Value {
        use serde_json::json;
        let mut choices = BTreeMap::new();
        let mut automatic = BTreeMap::new();
        for &metric in SENSOR_METRICS.iter().filter(|m| metrics.contains(m)) {
            let mut entries: Vec<_> = self.sources.iter().filter(|s| s.accepts(metric)).collect();
            entries.sort_by_key(|s| (s.metric.is_none(), &s.name, &s.id));
            choices.insert(metric,entries.into_iter().map(|s|json!({"id":s.id,"name":s.name,"text":s.text(metric,unit),"adapter":s.adapter_name(),"unit":s.unit})).collect::<Vec<_>>());
            let item = crate::vk03::Widget {
                metric,
                unit: unit.to_owned(),
                ..Default::default()
            };
            automatic.insert(metric, item.content(self).1);
        }
        json!({"choices":choices,"automatic":automatic,"note":self.cpu_temp_note,
            "fan_note": self.fan_note,
            "hwinfo":self.sources.iter().any(|s|s.id.starts_with("hwi:")),
            "cpu_name":self.cpu_name,"gpu_name":self.gpu_name,"network_name":self.network_name})
    }

    pub fn source(&self, m: Metric, id: &str) -> Option<&Source> {
        self.sources.iter().find(|s| s.id == id && s.accepts(m))
    }
}

#[test]
fn hwinfo_provides_distinct_per_module_readings_and_skips_malformed_entries() {
    let mut data = vec![0u8; 48 + 2 * 392 + 2 * 460];
    data[..4].copy_from_slice(b"HWiS");
    for (offset, n) in [
        (4, 2u32),
        (20, 48),
        (24, 392),
        (28, 2),
        (32, 832),
        (36, 460),
        (40, 2),
    ] {
        data[offset..offset + 4].copy_from_slice(&n.to_le_bytes());
    }
    for i in 0..2 {
        let sensor = 48 + i * 392;
        data[sensor] = 19;
        data[sensor + 4] = i as u8;
        data[sensor + 8..sensor + 13].copy_from_slice(b"DIMM ");
        let r = 832 + i * 460;
        data[r] = 1;
        data[r + 4] = i as u8;
        data[r + 8] = 10;
        data[r + 12..r + 23].copy_from_slice(b"Temperature");
        data[r + 284..r + 292].copy_from_slice(&(38.0 + i as f64).to_le_bytes());
    }
    let samples = super::hwinfo::decode(&data).unwrap();
    assert_eq!(samples.len(), 2);
    assert_ne!(samples[0].id, samples[1].id);
    assert_eq!(samples[1].text(RamTemp, "auto"), "39°C");
    assert!(samples[1].accepts(RamTemp));
    assert!(!samples[1].accepts(CpuFan));
    assert!(super::hwinfo::decode(&data[..900]).is_none());
    data[832 + 4] = 9;
    assert_eq!(super::hwinfo::decode(&data).unwrap().len(), 1);
    data[40..44].fill(255);
    assert!(super::hwinfo::decode(&data).is_none());
}

#[test]
#[ignore = "Optional external SM2 capture from Hwinfo.SharedMemory.Net. No live hardware required."]
fn public_hwinfo_capture_decodes_a_known_temperature() {
    let bytes = std::fs::read(std::env::var("VK_SM2_FIXTURE").unwrap()).unwrap();
    let readings = super::hwinfo::decode(&bytes).unwrap();
    let temp = readings
        .iter()
        .find(|r| r.name.contains("Temp9 #") && r.unit == Unit::Temperature)
        .unwrap();
    assert_eq!(temp.value, Some(24.));
    println!("compatible SM2 readings: {}", readings.len());
}

#[test]
#[ignore = "Read-only inventory. Does not connect to either display or launch other programs."]
fn live_sensor_inventory_describes_the_available_sources() {
    let mut collector = super::TelemetryCollector::new();
    let _ = collector.sample();
    std::thread::sleep(std::time::Duration::from_secs(1));
    let sample = collector.sample();
    println!(
        "CPU {} / GPU {} / {:?}",
        sample.cpu_name, sample.gpu_name, sample.cpu_temp_note
    );
    for src in sample.sources.iter().filter(|s| s.metric.is_some()) {
        println!(
            "{}: {:?} {:?} {:?}",
            src.name, src.metric, src.value, src.unit
        );
    }
    assert!(!sample.sources.iter().any(|s| s.id.starts_with("nic:")
        && (s.name.contains("WFP ") || s.name.contains("QoS Packet Scheduler"))));
    assert!(!sample.cpu_name.is_empty());
    assert!(sample.source(CpuUsage, "win:cpu").is_some());
    assert!(sample.source(RamUsed, "win:ram_used").is_some());
    assert!(sample.source(Upload, "win:upload").is_some());
    if sample.sources.iter().any(|s| s.id.starts_with("nic:")) {
        let catalog = sample.catalog(&[Upload, Download], "auto");
        let name = catalog["network_name"]
            .as_str()
            .expect("automatic adapter name");
        for m in [Upload, Download] {
            let item = crate::vk03::Widget {
                metric: m,
                ..Default::default()
            };
            let nic = sample
                .sources
                .iter()
                .find(|s| {
                    s.accepts(m) && s.id.starts_with("nic:") && s.adapter_name() == Some(name)
                })
                .unwrap();
            assert!(item.content(&sample).0.contains(name));
            assert_eq!(item.content(&sample).1, nic.text(m, "auto"));
        }
    }
    let mut ids = std::collections::BTreeSet::new();
    assert!(sample.sources.iter().all(|s| ids.insert(&s.id)));
}

#[test]
#[ignore = "MS-7E49 only, elevated, sample the motherboard tachometers without USB or config writes"]
fn ms7e49_live_fan_catalog() {
    let mut collector = super::TelemetryCollector::new();
    let _warmup = collector.sample_with_board_fans(true);
    let mut cpu = 0;
    for _ in 0..5 {
        std::thread::sleep(std::time::Duration::from_secs(1));
        let t = collector.sample_with_board_fans(true);
        let catalog = t.catalog(&[CpuFan, GpuFan], "auto");
        let channels: Vec<_> = catalog["choices"]["cpu_fan"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|v| v["id"].as_str().unwrap().starts_with("pawn:ms7e49:"))
            .collect();
        eprintln!(
            "CPU FAN {} / status {} / headers {:?}",
            catalog["automatic"]["cpu_fan"],
            catalog["fan_note"],
            channels
                .iter()
                .map(|v| (&v["id"], &v["text"]))
                .collect::<Vec<_>>()
        );
        if channels.is_empty() {
            continue;
        }
        assert_eq!(channels.len(), 7, "missing board fan sources");
        assert!(channels.iter().all(|s| s["unit"] == "rpm"));
        assert!(catalog["choices"]["gpu_fan"]
            .as_array()
            .unwrap()
            .iter()
            .all(|v| !v["id"].as_str().unwrap().starts_with("pawn:ms7e49:")));
        if t.cpu_fan.is_some() && channels[0]["text"] == catalog["automatic"]["cpu_fan"] {
            cpu += 1;
        }
    }
    assert!(cpu >= 4, "missing automatic CPU_FAN1 readings");
}

#[test]
fn catalog_preserves_zero_filters_units_and_explains_missing_readings() {
    let mut t = TelemetrySnapshot::default();
    t.cpu_temp_note = Some("需管理员权限".into());
    t.sources = vec![
        Source::new("fan", "显卡风扇", Unit::FanPercent, Some(GpuFan), Some(0.)),
        Source::new("pawn:temp", "CPU", Unit::Temperature, Some(CpuTemp), None),
    ]
    .into();
    let data = t.catalog(&[GpuFan, CpuFan, CpuTemp], "auto");
    assert_eq!(data["choices"]["gpu_fan"][0]["text"], "0%");
    assert_eq!(data["choices"]["cpu_fan"], serde_json::json!([]));
    assert_eq!(data["automatic"]["cpu_temp"], "—");
    assert_eq!(data["note"], "需管理员权限");
    assert_eq!(data["hwinfo"], false);
}

#[test]
fn classic_pins_persist_and_only_override_the_classic_snapshot() {
    let mut t = TelemetrySnapshot::default();
    t.gpu_temp = Some(32);
    t.cpu_usage = Some(9);
    t.sources = vec![
        Source::new("hwi:1", "GPU 热点", Unit::Temperature, None, Some(67.)),
        Source::new("hwi:2", "核心 1", Unit::Mhz, None, Some(3050.)),
    ]
    .into();
    let mut cfg = crate::compositor::DisplayConfig::default();
    cfg.sources = Bindings::from([
        (GpuTemp, "hwi:1".into()),
        (CpuFreq, "hwi:2".into()),
        (CpuUsage, "offline".into()),
    ]);
    let saved: crate::compositor::DisplayConfig =
        serde_json::from_slice(&serde_json::to_vec(&cfg).unwrap()).unwrap();
    let classic = t.clone().for_classic(&saved.sources);
    assert_eq!(classic.gpu_temp, Some(67));
    assert_eq!(classic.cpu_freq_ghz, Some(3.05));
    assert_eq!(classic.cpu_usage, None);
    assert_eq!(t.gpu_temp, Some(32));
    assert_eq!(t.cpu_usage, Some(9));
}

#[test]
fn fan_readings_preserve_stopped_fans_and_native_units() {
    let values = fan_readings("nvml:0", "NVML · GPU", 1, Some(0), Some(0));
    assert_eq!(values[0].text(GpuFan, "auto"), "0 RPM");
    assert_eq!(values[1].text(GpuFan, "auto"), "0%");
    assert!(values
        .iter()
        .all(|s| s.accepts(GpuFan) && !s.accepts(CpuFan)));
    assert_ne!(values[0].id, values[1].id);
    assert_eq!(
        fan_readings("nvml:0", "GPU", 0, None, Some(26))[0].text(GpuFan, "auto"),
        "26%"
    );
}

#[test]
fn automatic_cpu_power_matches_the_package_and_keeps_other_rails_selectable() {
    let inputs = [
        Source::new("hwi:1", "CPU Core Power", Unit::Power, None, Some(11.)),
        Source::new("hwi:2", "CPU Package Power", Unit::Power, None, Some(43.)),
    ];
    assert_eq!(super::read_hwinfo(&inputs).cpu_power_w, Some(43));
    assert_eq!(super::read_hwinfo(&inputs[..1]).cpu_power_w, None);
    assert!(inputs[0].accepts(CpuPower));
}
