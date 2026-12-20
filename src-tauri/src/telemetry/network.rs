use std::{collections::HashMap, time::Instant};
use windows_sys::Win32::NetworkManagement::{
    IpHelper::{FreeMibTable, GetIfTable2, IF_TYPE_SOFTWARE_LOOPBACK},
    Ndis::IfOperStatusUp,
};

#[derive(Default)]
pub(super) struct Meter {
    previous: HashMap<u32, (u64, u64)>,
    last: Option<Instant>,
}

impl Meter {
    // Use per-adapter deltas so adding or removing an adapter cannot spike the graph.
    pub(super) fn sample(&mut self) -> (Option<u64>, Option<u64>) {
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
                if row.Type != IF_TYPE_SOFTWARE_LOOPBACK && row.OperStatus == IfOperStatusUp {
                    current.insert(row.InterfaceIndex, (row.OutOctets, row.InOctets));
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
        for (id, (up, down)) in &self.previous {
            if let Some((old_up, old_down)) = before.get(id) {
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
