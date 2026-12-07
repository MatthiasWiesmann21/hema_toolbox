//! Walk-around survey: named measurement points with averaged signal,
//! BSSID (roaming detection) and gateway latency. Points persist as JSON
//! in the app data dir and export as CSV.

use crate::netsh::{self, Status};
use crate::ping;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// How many signal probes per point, ~1.5 s apart.
pub const PROBES: usize = 5;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub name: String,
    pub at_unix: u64,
    pub probes: u32,
    pub signal_min: u8,
    pub signal_avg: u8,
    pub signal_max: u8,
    pub bssid: Option<String>,
    pub channel: Option<u32>,
    pub band: Option<String>,
    pub rx_mbps: Option<f32>,
    pub gw_ping_ms: Option<u32>,
}

/// Measures one point: 5 signal probes plus one gateway ping. Blocking —
/// run inside a `jobs::Job`. Reports progress through `tick`.
pub fn measure(mut tick: impl FnMut(usize)) -> Result<Point, String> {
    let mut signals = Vec::new();
    let mut bssid = None;
    let mut channel = None;
    let mut band = None;
    let mut rx = None;
    for i in 0..PROBES {
        if i > 0 {
            std::thread::sleep(std::time::Duration::from_millis(1500));
        }
        if let Status::Ok(list) = netsh::read_status()
            && let Some(iface) = list.iter().find(|i| i.ssid.is_some()).or(list.first())
        {
            if let Some(s) = iface.signal {
                signals.push(s);
            }
            if !iface.bssid.is_empty() {
                bssid = Some(iface.bssid.clone());
            }
            channel = iface.channel.or(channel);
            band = iface.band.map(|b| b.label().to_string()).or(band);
            rx = iface.rx_mbps.or(rx);
        }
        tick(i + 1);
    }
    if signals.is_empty() {
        return Err("no signal samples — not connected?".into());
    }
    let (gw, _) = ping::gateway_and_dns(None);
    let ping_ms = gw.and_then(|g| ping::ping(&g).avg_ms.map(|f| f as u32));
    Ok(Point {
        name: String::new(),
        at_unix: hema_ui::time::now_unix(),
        probes: signals.len() as u32,
        signal_min: *signals.iter().min().unwrap(),
        signal_avg: (signals.iter().map(|&s| s as u32).sum::<u32>() / signals.len() as u32) as u8,
        signal_max: *signals.iter().max().unwrap(),
        bssid,
        channel,
        band,
        rx_mbps: rx,
        gw_ping_ms: ping_ms,
    })
}

pub fn load(path: &Path) -> Vec<Point> {
    hema_ui::storage::read_json::<Vec<Point>>(path)
}

pub fn save(path: &Path, points: &[Point]) -> anyhow::Result<()> {
    hema_ui::storage::write_json(path, &points)
}

/// One CSV line per point (semicolon-separated for Excel in de-ch).
pub fn export_csv(points: &[Point]) -> String {
    let mut out = String::from("name;time;signal_avg;signal_min;signal_max;bssid;channel;band;rx_mbps;gw_ping_ms\n");
    for p in points {
        out.push_str(&format!(
            "{};{};{};{};{};{};{};{};{};{}\n",
            p.name.replace([';', '\n'], " "),
            hema_ui::time::format_local(p.at_unix),
            p.signal_avg,
            p.signal_min,
            p.signal_max,
            p.bssid.as_deref().unwrap_or(""),
            p.channel.map(|c| c.to_string()).unwrap_or_default(),
            p.band.as_deref().unwrap_or(""),
            p.rx_mbps.map(|r| r.to_string()).unwrap_or_default(),
            p.gw_ping_ms.map(|m| m.to_string()).unwrap_or_default(),
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(name: &str, avg: u8) -> Point {
        Point {
            name: name.into(),
            at_unix: 1000,
            probes: 5,
            signal_min: avg - 3,
            signal_avg: avg,
            signal_max: avg + 3,
            bssid: Some("aa:bb:cc:dd:ee:ff".into()),
            channel: Some(100),
            band: Some("5 GHz".into()),
            rx_mbps: Some(2402.0),
            gw_ping_ms: Some(3),
        }
    }

    #[test]
    fn json_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("surveys.json");
        let points = vec![point("Büro", 80), point("Keller", 30)];
        save(&p, &points).unwrap();
        assert_eq!(load(&p), points);
        assert!(load(&dir.path().join("missing.json")).is_empty());
    }

    #[test]
    fn csv_escapes_semicolons() {
        let csv = export_csv(&[point("Büro; OG", 80)]);
        assert!(csv.contains("Büro  OG"), "{csv}");
        assert!(csv.lines().nth(1).unwrap().split(';').count() == 10, "{csv}");
    }

    #[test]
    fn measures_real_point() {
        let mut ticks = 0;
        // Only meaningful on a machine with WLAN; the parsing paths are
        // covered by the netsh fixtures either way.
        if let Ok(p) = measure(|_| ticks += 1) {
            assert!(p.probes >= 1 && p.signal_avg <= 100);
        }
    }
}
