//! HWiNFO SM2: packed 44-byte header, then variable-stride sensor and
//! reading tables. Never treat a sensor table index as a stable binding.
use super::{
    cstr_lossy,
    sensors::{Source, Unit},
    CloseHandle, MapViewOfFile, OpenFileMappingW, UnmapViewOfFile,
};

fn number(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

struct Table {
    offset: usize,
    stride: usize,
    count: usize,
}
impl Table {
    fn parse(h: &[u8], pos: usize, min_size: usize) -> Option<Self> {
        let (offset, stride, count) = (
            number(h, pos) as usize,
            number(h, pos + 4) as usize,
            number(h, pos + 8) as usize,
        );
        if !(44..=16_777_216).contains(&offset)
            || !(min_size..=4096).contains(&stride)
            || count > 8192
        {
            return None;
        }
        Some(Self {
            offset,
            stride,
            count,
        })
    }
    fn end(&self) -> usize {
        self.offset + self.stride * self.count
    }
    fn entry<'a>(&self, bytes: &'a [u8], i: usize) -> Option<&'a [u8]> {
        if i >= self.count {
            return None;
        }
        let start = self.offset + i * self.stride;
        bytes.get(start..start + self.stride)
    }
}

fn tables(h: &[u8]) -> Option<(Table, Table)> {
    if h.len() < 44 || &h[..4] != b"HWiS" || number(h, 4) != 2 {
        return None;
    }
    let sensors = Table::parse(h, 20, 264)?;
    let readings = Table::parse(h, 32, 316)?;
    if readings.offset < sensors.end() || readings.end() > 16_777_216 {
        return None;
    }
    Some((sensors, readings))
}
fn label(pair: &[u8]) -> String {
    let custom = cstr_lossy(&pair[128..256]);
    if custom.is_empty() {
        cstr_lossy(&pair[..128])
    } else {
        custom
    }
}
pub(super) fn decode(bytes: &[u8]) -> Option<Vec<Source>> {
    let (sensors, readings) = tables(bytes)?;
    if bytes.len() < readings.end() {
        return None;
    }
    let mut result = Vec::new();
    for i in 0..readings.count {
        let r = readings.entry(bytes, i)?;
        let Some(s) = sensors.entry(bytes, number(r, 4) as usize) else {
            continue;
        };
        let mut value = f64::from_le_bytes(r[284..292].try_into().unwrap());
        if !value.is_finite() {
            continue;
        }
        let symbol = cstr_lossy(&r[268..284]).trim().to_ascii_lowercase();
        let name = label(&r[12..268]);
        let unit = match number(r, 0) {
            1 => {
                if symbol.ends_with('f') {
                    value = (value - 32.) / 1.8;
                }
                if !(-80.0..=200.).contains(&value) {
                    continue;
                }
                Unit::Temperature
            }
            3 if (0.0..=60000.).contains(&value) => Unit::Rpm,
            5 if symbol == "w" && (0.0..=5000.).contains(&value) => Unit::Power,
            6 if symbol == "mhz" && (0.0..=20000.).contains(&value) => Unit::Mhz,
            7 if symbol == "%" && (0.0..=100.).contains(&value) => {
                if name.to_ascii_lowercase().contains("fan") {
                    Unit::FanPercent
                } else {
                    Unit::Usage
                }
            }
            _ if symbol == "mb" && value >= 0. => Unit::Mib,
            _ => continue,
        };
        let id = format!("hwi:{:x}:{}:{:x}", number(s, 0), number(s, 4), number(r, 8));
        let sensor = label(&s[8..264]);
        let title = format!(
            "HWiNFO · {} · {} #{}",
            sensor.trim(),
            name,
            number(s, 4).saturating_add(1)
        );
        result.push(Source::new(id, title, unit, None, Some(value)));
    }
    Some(result)
}

pub(super) fn read() -> Vec<Source> {
    const READ: u32 = 4;
    let name: Vec<u16> = "Global\\HWiNFO_SENS_SM2\0".encode_utf16().collect();
    unsafe {
        let handle = OpenFileMappingW(READ, 0, name.as_ptr());
        if handle.is_null() {
            return Vec::new();
        }
        // Copy only validated ranges. Recheck the poll ID and offsets after
        // copying in case the producer replaced the tables during this read.
        let copy = |len: usize| -> Option<Vec<u8>> {
            let view = MapViewOfFile(handle, READ, 0, 0, len);
            if view.is_null() {
                return None;
            }
            let mut bytes = vec![0; len];
            std::ptr::copy_nonoverlapping(view, bytes.as_mut_ptr(), len);
            UnmapViewOfFile(view);
            Some(bytes)
        };
        let snapshot = (|| {
            let header = copy(44)?;
            let (_, readings) = tables(&header)?;
            let bytes = copy(readings.end())?;
            if bytes[..44] != header || copy(44)? != header {
                return None;
            }
            Some(bytes)
        })();
        CloseHandle(handle);
        snapshot.and_then(|b| decode(&b)).unwrap_or_default()
    }
}
