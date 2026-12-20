use super::sensors::Source;
use crate::vk03::Metric::{Download, Upload};
use std::{collections::HashMap, time::Instant};
use windows_sys::Win32::NetworkManagement::{
    IpHelper::{FreeMibTable, GetIfTable2, IF_TYPE_SOFTWARE_LOOPBACK},
    Ndis::IfOperStatusUp,
};

#[derive(Default)]
pub(super) struct Meter {
    previous: HashMap<String, (u64, u64)>,
    last: Option<Instant>,
    selected: String,
}

#[derive(Default)]
pub(super) struct Rates {
    pub name: String,
    pub upload: Option<u64>,
    pub download: Option<u64>,
    pub sent: Option<u64>,
    pub received: Option<u64>,
}

fn text(chars: &[u16]) -> String {
    String::from_utf16_lossy(&chars[..chars.iter().position(|&c| c == 0).unwrap_or(chars.len())])
}

impl Meter {
    // Use per-adapter deltas so adding or removing an adapter cannot spike the graph.
    pub(super) fn sample(&mut self, sources: &mut Vec<Source>) -> Rates {
        let mut table = std::ptr::null_mut();
        let mut rows_up = Vec::new();
        unsafe {
            if GetIfTable2(&mut table) != 0 || table.is_null() {
                return Rates::default();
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
                    let alias = text(&row.Alias);
                    let model = text(&row.Description);
                    let g = &row.InterfaceGuid;
                    let key = format!(
                        "{:08x}{:04x}{:04x}{:016x}",
                        g.data1,
                        g.data2,
                        g.data3,
                        u64::from_be_bytes(g.data4)
                    );
                    rows_up.push((key, alias, model, row.OutOctets, row.InOctets));
                }
            }
            FreeMibTable(table.cast());
        }
        self.record(rows_up, Instant::now(), sources)
    }

    fn record(
        &mut self,
        rows: Vec<(String, String, String, u64, u64)>,
        now: Instant,
        sources: &mut Vec<Source>,
    ) -> Rates {
        let before = std::mem::take(&mut self.previous);
        let dt = self
            .last
            .replace(now)
            .map(|last| now.duration_since(last).as_secs_f64())
            .filter(|dt| (0.05..=10.).contains(dt));
        let mut result = Rates::default();
        let mut best = None;
        let (mut sent, mut received) = (0u64, 0u64);
        for (id, alias, model, up, down) in rows {
            let alias = if alias.is_empty() {
                model.clone()
            } else {
                alias
            };
            let delta = before.get(&id).zip(dt).map(|(&(u, d), time)| {
                let (a, b) = (up.saturating_sub(u), down.saturating_sub(d));
                sent = sent.saturating_add(a);
                received = received.saturating_add(b);
                (a as f64 / time, b as f64 / time, a.saturating_add(b))
            });
            for (metric, direction, rate) in [
                (Upload, "up", delta.map(|v| v.0)),
                (Download, "down", delta.map(|v| v.1)),
            ] {
                sources.push(Source::network(
                    format!("nic:{id}:{direction}"),
                    &alias,
                    &model,
                    metric,
                    rate,
                ));
            }
            // A pair always follows one interface. Keep it while idle or tied.
            let rank = (delta.map(|v| v.2), id == self.selected, id.clone());
            if best.as_ref().is_none_or(|old| &rank > old) {
                result.name = alias;
                result.upload = delta.map(|v| v.0 as u64);
                result.download = delta.map(|v| v.1 as u64);
                best = Some(rank);
            }
            self.previous.insert(id, (up, down));
        }
        self.selected = best.map(|v| v.2).unwrap_or_default();
        if let Some(seconds) = dt.filter(|_| result.upload.is_some()) {
            result.sent = Some((sent as f64 / seconds) as u64);
            result.received = Some((received as f64 / seconds) as u64);
        }
        result
    }
}

#[test]
fn automatic_pair_switches_together_keeps_the_idle_adapter_and_preserves_totals() {
    use std::time::Duration;
    let mut meter = Meter::default();
    let mut now = Instant::now();
    let wired = |up, down| ("a".into(), "有线 · 主机".into(), "Wired".into(), up, down);
    let wifi = |up, down| ("b".into(), "WLAN".into(), "Radio".into(), up, down);
    let mut tick = |rows| {
        now += Duration::from_secs(1);
        let mut sources = vec![];
        let rates = meter.record(rows, now, &mut sources);
        for source in sources {
            if source.id == "nic:a:up" {
                assert_eq!(source.adapter_name(), Some("有线 · 主机"));
                assert!(source.name.contains("Wired"));
            }
        }
        rates
    };
    assert_eq!(tick(vec![wired(100, 100), wifi(20, 20)]).upload, None);
    let first = tick(vec![wired(300, 105), wifi(21, 50)]);
    assert_eq!(first.name, "有线 · 主机");
    assert_eq!((first.upload, first.download), (Some(200), Some(5)));
    assert_eq!((first.sent, first.received), (Some(201), Some(35)));
    assert_eq!(
        tick(vec![wifi(21, 50), wired(300, 105)]).name,
        "有线 · 主机"
    );
    let next = tick(vec![wired(310, 106), wifi(22, 300)]);
    assert_eq!(next.name, "WLAN");
    assert_eq!((next.upload, next.download), (Some(1), Some(250)));
    assert_eq!(tick(vec![wired(315, 110)]).name, "有线 · 主机");
    assert!(tick(vec![]).name.is_empty());
    assert_eq!(tick(vec![wifi(3_000_000, 4_000_000)]).download, None);
}
