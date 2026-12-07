//! Plain-language findings from the connection + scan ("Ratgeber").
//! Pure logic — the UI translates each finding.

use crate::netsh::{Band, Bss, Interface};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Ok,
    Info,
    Warn,
    Bad,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Finding {
    NotConnected,
    SignalBad(u8),
    SignalFair(u8),
    SignalGood(u8),
    /// Connected on 2.4 GHz although the same network offers 5/6 GHz here.
    BetterBand { band: Band, signal: u8 },
    /// Other networks overlapping the own 2.4 GHz channel.
    Crowded24 { channel: u32, others: usize },
    /// 2.4 GHz channel other than 1/6/11 (overlaps two neighbours).
    OddChannel(u32),
    /// Channel utilization from the access point's BSS load.
    ChannelBusy { channel: u32, percent: u8 },
    /// Open / WEP / TKIP on the own network.
    WeakSecurity(String),
    SlowLink(f32),
    AllGood,
}

impl Finding {
    pub fn level(&self) -> Level {
        match self {
            Finding::NotConnected | Finding::SignalBad(_) | Finding::WeakSecurity(_) => Level::Bad,
            Finding::SignalFair(_) | Finding::Crowded24 { .. } | Finding::ChannelBusy { .. } | Finding::SlowLink(_) => {
                Level::Warn
            }
            Finding::BetterBand { .. } | Finding::OddChannel(_) => Level::Info,
            Finding::SignalGood(_) | Finding::AllGood => Level::Ok,
        }
    }
}

/// 2.4 GHz channels are 5 MHz apart but 20 MHz wide: within ±4 overlap.
fn overlaps_24(a: u32, b: u32) -> bool {
    a.abs_diff(b) <= 4
}

pub fn analyze(iface: Option<&Interface>, scan: &[Bss]) -> Vec<Finding> {
    let Some(i) = iface.filter(|i| i.ssid.is_some()) else {
        return vec![Finding::NotConnected];
    };
    let mut out = Vec::new();
    let ssid = i.ssid.as_deref().unwrap_or_default();

    match i.signal {
        Some(s) if s < 40 => out.push(Finding::SignalBad(s)),
        Some(s) if s < 65 => out.push(Finding::SignalFair(s)),
        Some(s) => out.push(Finding::SignalGood(s)),
        None => {}
    }

    if i.band == Some(Band::G24)
        && let Some(better) = scan
            .iter()
            .filter(|b| b.ssid == ssid && matches!(b.band, Some(Band::G5 | Band::G6)) && b.signal >= 50)
            .max_by_key(|b| b.signal)
    {
        out.push(Finding::BetterBand { band: better.band.unwrap_or(Band::G5), signal: better.signal });
    }

    if let (Some(Band::G24), Some(ch)) = (i.band, i.channel) {
        let others = scan
            .iter()
            .filter(|b| b.band == Some(Band::G24) && b.bssid != i.bssid && b.ssid != ssid && overlaps_24(b.channel, ch))
            .count();
        if others >= 3 {
            out.push(Finding::Crowded24 { channel: ch, others });
        }
        if ![1, 6, 11].contains(&ch) {
            out.push(Finding::OddChannel(ch));
        }
    }

    let own_load = scan.iter().find(|b| b.bssid.eq_ignore_ascii_case(&i.bssid)).and_then(|b| b.utilization);
    if let (Some(p), Some(ch)) = (own_load, i.channel)
        && p >= 50
    {
        out.push(Finding::ChannelBusy { channel: ch, percent: p });
    }

    let auth = i.auth.to_lowercase();
    let cipher = i.cipher.to_lowercase();
    let open = ["open", "offen", "ouvert", "abierta", "aperta"].iter().any(|w| auth.starts_with(w));
    if open || auth.contains("wep") || cipher.contains("wep") || cipher.contains("tkip") {
        out.push(Finding::WeakSecurity(format!("{} / {}", i.auth, i.cipher)));
    }

    if let Some(rate) = i.rx_mbps.into_iter().chain(i.tx_mbps).reduce(f32::min)
        && rate < 20.0
    {
        out.push(Finding::SlowLink(rate));
    }

    if out.iter().all(|f| f.level() == Level::Ok) {
        out.push(Finding::AllGood);
    }
    out.sort_by_key(|f| std::cmp::Reverse(f.level()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn iface(band: Band, ch: u32, signal: u8) -> Interface {
        Interface {
            ssid: Some("Praxis".into()),
            bssid: "aa:00".into(),
            band: Some(band),
            channel: Some(ch),
            signal: Some(signal),
            auth: "WPA2-Personal".into(),
            cipher: "CCMP".into(),
            rx_mbps: Some(144.0),
            tx_mbps: Some(144.0),
            ..Default::default()
        }
    }

    fn bss(ssid: &str, bssid: &str, band: Band, ch: u32, signal: u8) -> Bss {
        Bss { ssid: ssid.into(), bssid: bssid.into(), band: Some(band), channel: ch, signal, ..Default::default() }
    }

    #[test]
    fn good_connection_is_all_good() {
        let f = analyze(Some(&iface(Band::G5, 44, 90)), &[]);
        assert_eq!(f, vec![Finding::SignalGood(90), Finding::AllGood]);
    }

    #[test]
    fn weak_crowded_24_with_5ghz_available() {
        let scan = vec![
            bss("Praxis", "aa:01", Band::G5, 44, 70),
            bss("A", "b1", Band::G24, 5, 60),
            bss("B", "b2", Band::G24, 7, 50),
            bss("C", "b3", Band::G24, 3, 40),
            bss("D", "b4", Band::G24, 11, 40),
        ];
        let f = analyze(Some(&iface(Band::G24, 6, 30)), &scan);
        assert_eq!(f[0], Finding::SignalBad(30));
        assert!(f.contains(&Finding::Crowded24 { channel: 6, others: 3 }));
        assert!(f.contains(&Finding::BetterBand { band: Band::G5, signal: 70 }));
        assert!(!f.contains(&Finding::AllGood));
    }

    #[test]
    fn odd_channel_busy_and_weak_security() {
        let mut i = iface(Band::G24, 4, 80);
        i.auth = "Open".into();
        i.cipher = "None".into();
        let mut own = bss("Praxis", "aa:00", Band::G24, 4, 80);
        own.utilization = Some(72);
        let f = analyze(Some(&i), &[own]);
        assert_eq!(f[0], Finding::WeakSecurity("Open / None".into()));
        assert!(f.contains(&Finding::OddChannel(4)));
        assert!(f.contains(&Finding::ChannelBusy { channel: 4, percent: 72 }));
    }

    #[test]
    fn not_connected() {
        assert_eq!(analyze(None, &[]), vec![Finding::NotConnected]);
    }
}
