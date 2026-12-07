//! Parsing `netsh wlan show interfaces` / `show networks mode=bssid`.
//!
//! netsh output is localized ("Kanal" / "Channel" / "Canal" …) and its
//! encoding depends on the console (cp850 or UTF-8). The parser therefore
//! never depends on one language: every field is recognized by keyword
//! lists covering de/en/fr/es/it, and where possible by the shape of the
//! value itself ("84%", "5 GHz", "45 (17 %)"). Tested against frozen real
//! outputs in `tests/fixtures`.

use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Band {
    G24,
    G5,
    G6,
}

impl Band {
    pub fn label(self) -> &'static str {
        match self {
            Band::G24 => "2.4 GHz",
            Band::G5 => "5 GHz",
            Band::G6 => "6 GHz",
        }
    }

    /// From a value like "2.4 GHz", "2,4 GHz", "5 GHz".
    fn parse(value: &str) -> Option<Band> {
        let v = value.to_lowercase();
        if !v.contains("ghz") {
            return None;
        }
        let num = v.replace(',', ".");
        let n: f32 = num.split_whitespace().next()?.trim_end_matches("ghz").parse().ok()?;
        match n {
            n if (2.0..3.0).contains(&n) => Some(Band::G24),
            n if (4.5..5.9).contains(&n) => Some(Band::G5),
            n if (5.9..7.5).contains(&n) => Some(Band::G6),
            _ => None,
        }
    }

    /// Fallback when netsh shows no band line (older Windows builds).
    fn from_channel(ch: u32) -> Option<Band> {
        match ch {
            1..=14 => Some(Band::G24),
            32..=177 => Some(Band::G5),
            _ => None,
        }
    }
}

/// The adapter's current connection (`show interfaces`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Interface {
    pub name: String,
    pub description: String,
    /// `None` = not connected.
    pub ssid: Option<String>,
    pub bssid: String,
    pub band: Option<Band>,
    pub channel: Option<u32>,
    pub radio: String,
    pub auth: String,
    pub cipher: String,
    pub rx_mbps: Option<f32>,
    pub tx_mbps: Option<f32>,
    pub signal: Option<u8>,
    pub rssi: Option<i32>,
}

/// One access point / radio seen in a scan.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Bss {
    /// Empty for hidden networks.
    pub ssid: String,
    pub auth: String,
    pub encryption: String,
    pub bssid: String,
    pub signal: u8,
    pub radio: String,
    pub band: Option<Band>,
    pub channel: u32,
    pub stations: Option<u32>,
    /// Channel utilization in percent (from the BSS load element).
    pub utilization: Option<u8>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Scan {
    Ok(Vec<Bss>),
    /// Windows 11 24H2+: WLAN data needs the location permission.
    LocationDenied,
    /// No WLAN adapter or the WLAN service is not running; raw message.
    Unavailable(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    /// One entry per WLAN adapter (usually one).
    Ok(Vec<Interface>),
    LocationDenied,
    Unavailable(String),
}

// ------------------------------------------------------------------ keys

/// Field recognized from a localized key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Key {
    Name,
    Description,
    Ssid,
    Bssid,
    Band,
    Channel,
    Radio,
    Auth,
    Cipher,
    Encryption,
    Rx,
    Tx,
    Signal,
    Rssi,
    Stations,
    Utilization,
    Other,
}

fn key_of(raw: &str) -> Key {
    let k = raw.trim().to_lowercase();
    let starts = |list: &[&str]| list.iter().any(|p| k.starts_with(p));
    let has = |list: &[&str]| list.iter().any(|p| k.contains(p));
    // Order matters: "AP BSSID" before "SSID", "Verschlüsselungsverfahren"
    // (cipher) before "Verschlüsselung" (encryption), "akm" lines are noise.
    if k.contains("akm") {
        return Key::Other;
    }
    if k.contains("bssid") {
        return Key::Bssid;
    }
    if k.starts_with("ssid") {
        return Key::Ssid;
    }
    if k == "name" || k == "nom" || k == "nombre" || k == "nome" {
        return Key::Name;
    }
    if starts(&["beschreibung", "description", "descripción", "descripcion", "descrizione"]) {
        return Key::Description;
    }
    if starts(&["band", "bereich", "bande", "banda"]) {
        return Key::Band;
    }
    if starts(&["kanal", "channel", "canal", "canale"]) && !has(&["nutzung", "util", "utiliz"]) {
        return Key::Channel;
    }
    if has(&["nutzung", "utilization", "utilisation", "utilización", "utilizacion", "utilizzo"]) {
        return Key::Utilization;
    }
    if has(&["station", "stazion", "estacion", "estación"]) {
        return Key::Stations;
    }
    if starts(&["funktyp", "radio type", "type de radio", "tipo de radio", "tipo radio", "tipo frequenza"]) {
        return Key::Radio;
    }
    if starts(&["authentifizierung", "authentication", "authentification", "autenticación", "autenticacion", "autenticazione"]) {
        return Key::Auth;
    }
    if starts(&["verschlüsselungsverfahren", "cipher", "chiffrement", "cifrado", "crittografia"]) && !k.contains("akm") {
        return Key::Cipher;
    }
    if starts(&["verschlüsselung", "encryption", "chiffre", "cifrado", "crittografia"]) {
        return Key::Encryption;
    }
    if starts(&["empfangsrate", "receive rate", "débit de réception", "debit de reception", "velocidad de recepción", "velocidad de recepcion", "velocità di ricezione", "velocita di ricezione"]) {
        return Key::Rx;
    }
    if starts(&["übertragungsrate", "transmit rate", "débit de transmission", "debit de transmission", "velocidad de transmisión", "velocidad de transmision", "velocità di trasmissione", "velocita di trasmissione"]) {
        return Key::Tx;
    }
    if k.starts_with("signal") || k.starts_with("señal") || k.starts_with("segnale") {
        return Key::Signal;
    }
    if k.starts_with("rssi") {
        return Key::Rssi;
    }
    Key::Other
}

/// Splits "    Kanal                : 100" into ("Kanal", "100"). Keys
/// never contain " : " but values may contain ":" (MAC addresses).
fn split_kv(line: &str) -> Option<(&str, &str)> {
    let idx = line.find(" : ").or_else(|| line.find(":").filter(|&i| line[..i].trim().len() > 1))?;
    let (k, v) = line.split_at(idx);
    let v = v.trim_start_matches(" : ").trim_start_matches(':');
    Some((k.trim(), v.trim()))
}

fn percent(v: &str) -> Option<u8> {
    v.trim().trim_end_matches('%').trim().parse().ok()
}

fn number<T: std::str::FromStr>(v: &str) -> Option<T> {
    v.trim().replace(',', ".").split_whitespace().next()?.parse().ok()
}

/// "45 (17 %)" -> 17
fn utilization(v: &str) -> Option<u8> {
    let inner = v.split('(').nth(1)?.split(')').next()?;
    percent(inner.trim())
}

fn location_denied(text: &str) -> bool {
    text.contains("privacy-location")
}

// --------------------------------------------------------------- parsers

pub fn parse_interfaces(text: &str) -> Status {
    if location_denied(text) {
        return Status::LocationDenied;
    }
    let mut out: Vec<Interface> = Vec::new();
    for line in text.lines() {
        let Some((k, v)) = split_kv(line) else { continue };
        let key = key_of(k);
        if key == Key::Name {
            out.push(Interface { name: v.to_string(), ..Default::default() });
            continue;
        }
        let Some(cur) = out.last_mut() else { continue };
        match key {
            Key::Description => cur.description = v.to_string(),
            Key::Ssid if !v.is_empty() => cur.ssid = Some(v.to_string()),
            Key::Bssid => cur.bssid = v.to_string(),
            Key::Band => cur.band = Band::parse(v),
            Key::Channel => cur.channel = number(v),
            Key::Radio => cur.radio = v.to_string(),
            Key::Auth => cur.auth = v.split_whitespace().next().unwrap_or_default().to_string(),
            Key::Cipher => cur.cipher = v.to_string(),
            Key::Rx => cur.rx_mbps = number(v),
            Key::Tx => cur.tx_mbps = number(v),
            Key::Signal => cur.signal = percent(v),
            Key::Rssi => cur.rssi = number(v),
            _ => {}
        }
    }
    for i in &mut out {
        if i.band.is_none() {
            i.band = i.channel.and_then(Band::from_channel);
        }
    }
    if out.is_empty() {
        return Status::Unavailable(text.trim().to_string());
    }
    Status::Ok(out)
}

pub fn parse_networks(text: &str) -> Scan {
    if location_denied(text) {
        return Scan::LocationDenied;
    }
    let mut out: Vec<Bss> = Vec::new();
    // Network-level fields, copied into each of its BSSIDs.
    let mut net = Bss::default();
    let mut in_bss = false;
    let mut seen_header = false;
    for line in text.lines() {
        let Some((k, v)) = split_kv(line) else { continue };
        match key_of(k) {
            Key::Ssid => {
                net = Bss { ssid: v.to_string(), ..Default::default() };
                in_bss = false;
                seen_header = true;
            }
            Key::Bssid if seen_header => {
                out.push(Bss { bssid: v.to_string(), ..net.clone() });
                in_bss = true;
            }
            key if in_bss => {
                let Some(b) = out.last_mut() else { continue };
                match key {
                    Key::Signal => b.signal = percent(v).unwrap_or(0),
                    Key::Radio => b.radio = v.to_string(),
                    Key::Band => b.band = Band::parse(v),
                    Key::Channel => b.channel = number(v).unwrap_or(0),
                    Key::Stations => b.stations = number(v),
                    Key::Utilization => b.utilization = utilization(v),
                    _ => {}
                }
            }
            Key::Auth => net.auth = v.to_string(),
            Key::Encryption | Key::Cipher => net.encryption = v.to_string(),
            _ => {}
        }
    }
    for b in &mut out {
        if b.band.is_none() {
            b.band = Band::from_channel(b.channel);
        }
    }
    if out.is_empty() && !seen_header && !text.contains(" : ") {
        return Scan::Unavailable(text.trim().to_string());
    }
    Scan::Ok(out)
}

// --------------------------------------------------------------- running

fn netsh(args: &[&str]) -> anyhow::Result<String> {
    let mut cmd = Command::new("netsh");
    cmd.args(args).stdin(std::process::Stdio::null());
    hema_ui::cmd::hide_window(&mut cmd);
    let out = cmd.output()?;
    Ok(hema_ui::process::decode_console(&out.stdout))
}

pub fn read_status() -> Status {
    match netsh(&["wlan", "show", "interfaces"]) {
        Ok(text) => parse_interfaces(&text),
        Err(e) => Status::Unavailable(e.to_string()),
    }
}

pub fn read_scan() -> Scan {
    match netsh(&["wlan", "show", "networks", "mode=bssid"]) {
        Ok(text) => parse_networks(&text),
        Err(e) => Scan::Unavailable(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> String {
        let bytes = std::fs::read(format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        hema_ui::process::decode_console(&bytes)
    }

    #[test]
    fn german_interface_real_device() {
        let Status::Ok(list) = parse_interfaces(&fixture("interfaces_de.txt")) else { panic!() };
        let i = &list[0];
        assert_eq!(i.name, "WLAN");
        assert_eq!(i.ssid.as_deref(), Some("hema-Test 5Ghz"));
        assert_eq!(i.bssid, "02:00:5e:48:23:a0");
        assert_eq!(i.band, Some(Band::G5));
        assert_eq!(i.channel, Some(100));
        assert_eq!(i.radio, "802.11ax");
        assert_eq!(i.auth, "WPA3-Personal");
        assert_eq!(i.cipher, "CCMP");
        assert_eq!(i.rx_mbps, Some(2402.0));
        assert_eq!(i.tx_mbps, Some(2402.0));
        assert_eq!(i.signal, Some(84));
        assert_eq!(i.rssi, Some(-53));
    }

    #[test]
    fn english_interface() {
        let Status::Ok(list) = parse_interfaces(&fixture("interfaces_en.txt")) else { panic!() };
        let i = &list[0];
        assert_eq!(i.ssid.as_deref(), Some("Praxis Meier"));
        assert_eq!(i.band, Some(Band::G24));
        assert_eq!(i.channel, Some(6));
        assert_eq!(i.auth, "WPA2-Personal");
        assert_eq!(i.rx_mbps, Some(72.2));
        assert_eq!(i.signal, Some(34));
    }

    #[test]
    fn disconnected_and_unavailable() {
        let Status::Ok(list) = parse_interfaces(&fixture("interfaces_disconnected_de.txt")) else { panic!() };
        assert_eq!(list[0].ssid, None);
        assert!(matches!(parse_interfaces(&fixture("interfaces_none_de.txt")), Status::Unavailable(_)));
    }

    #[test]
    fn german_scan_real_device() {
        let Scan::Ok(list) = parse_networks(&fixture("networks_de.txt")) else { panic!() };
        assert_eq!(list.len(), 1);
        let b = &list[0];
        assert_eq!(b.ssid, "hema-Test 5Ghz");
        assert_eq!(b.auth, "WPA3-Personal");
        assert_eq!(b.encryption, "CCMP");
        assert_eq!(b.signal, 86);
        assert_eq!(b.channel, 100);
        assert_eq!(b.band, Some(Band::G5));
        assert_eq!(b.stations, Some(2));
        assert_eq!(b.utilization, Some(3));
    }

    #[test]
    fn english_scan_multiple_bssids_and_hidden() {
        let Scan::Ok(list) = parse_networks(&fixture("networks_en.txt")) else { panic!() };
        assert_eq!(list.len(), 4);
        assert_eq!(list[0].utilization, Some(70));
        assert_eq!(list[0].stations, Some(12));
        assert_eq!(list[1].ssid, "Praxis Meier", "network fields copied to 2nd BSSID");
        assert_eq!(list[1].band, Some(Band::G5));
        assert_eq!(list[1].channel, 44);
        assert_eq!(list[3].ssid, "", "hidden network");
        assert_eq!(list[3].auth, "Open");
    }

    #[test]
    fn location_permission_is_detected() {
        assert_eq!(parse_networks(&fixture("networks_location_de.txt")), Scan::LocationDenied);
    }

    #[test]
    fn band_parsing() {
        assert_eq!(Band::parse("2,4 GHz"), Some(Band::G24));
        assert_eq!(Band::parse("6 GHz"), Some(Band::G6));
        assert_eq!(Band::parse("100"), None);
        assert_eq!(Band::from_channel(11), Some(Band::G24));
    }
}
