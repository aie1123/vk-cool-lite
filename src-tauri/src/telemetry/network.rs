use super::sensors::{Source, Unit};
use crate::vk03::Metric::{Download, Upload};
use std::{collections::HashMap, time::Instant};
use windows_sys::Win32::NetworkManagement::{
    IpHelper::{FreeMibTable, GetIfTable2, IF_TYPE_SOFTWARE_LOOPBACK},
    Ndis::IfOperStatusUp,
};

#[derive(Default)]
pub(super) struct Meter {
    previous: HashMap<String, (u64, u64, String)>,
    last: Option<Instant>,
}

impl Meter {
    // Use per-adapter deltas so adding or removing an adapter cannot spike the graph.
    pub(super) fn sample(&mut self, sources: &mut Vec<Source>) -> (Option<u64>, Option<u64>) {
        let mut table = std::ptr::null_mut();
        let mut current = HashMap::new();
        unsafe {
            if GetIfTable2(&mut table) != 0 || table.is_null() {
                return (None, None);
            }
            let rows = std::slice::from_raw_parts(
                std::ptr::addr_of!((*table).Table)
                    .cast::<windows_sys::Win32::NetworkManagement::IpHelper::MIB_IF_ROW2>(),
                (*table).NumEntries as usize,
            );
            for row in rows {
                // NDIS exposes filter interfaces (WFP, QoS) with the same byte
                // counters as their parent. Bit 1 is FilterInterface.
                if row.Type != IF_TYPE_SOFTWARE_LOOPBACK
                    && row.OperStatus == IfOperStatusUp
                    && row.InterfaceAndOperStatusFlags._bitfield & 2 == 0
                {
                    let alias = String::from_utf16_lossy(
                        &row.Alias[..row
                            .Alias
                            .iter()
                            .position(|&ch| ch == 0)
                            .unwrap_or(row.Alias.len())],
                    );
                    let g = &row.InterfaceGuid;
                    let key = format!(
                        "{:08x}{:04x}{:04x}{:016x}",
                        g.data1,
                        g.data2,
                        g.data3,
                        u64::from_be_bytes(g.data4)
                    );
                    current.insert(key, (row.OutOctets, row.InOctets, alias));
                }
            }
            FreeMibTable(table.cast());
        }
        let now = Instant::now();
        let before = std::mem::replace(&mut self.previous, current);
        let Some(last) = self.last.replace(now) else {
            return (None, None);
        };
        let dt = now.duration_since(last).as_secs_f64();
        if !(0.05..=10.).contains(&dt) {
            return (None, None);
        }
        let (mut sent, mut received, mut valid) = (0u64, 0u64, false);
        for (id, (up, down, alias)) in &self.previous {
            if let Some((old_up, old_down, _)) = before.get(id) {
                for (metric, direction, value) in [
                    (Upload, "up", up.saturating_sub(*old_up)),
                    (Download, "down", down.saturating_sub(*old_down)),
                ] {
                    sources.push(Source::new(
                        format!("nic:{id}:{direction}"),
                        format!("Windows · {alias}"),
                        Unit::BytesPerSec,
                        Some(metric),
                        Some(value as f64 / dt),
                    ));
                }
                sent += up.saturating_sub(*old_up);
                received += down.saturating_sub(*old_down);
                valid = true;
            }
        }
        (
            valid.then_some((sent as f64 / dt) as u64),
            valid.then_some((received as f64 / dt) as u64),
        )
    }
}
