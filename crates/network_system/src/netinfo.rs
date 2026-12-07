//! Network adapter and system inventory (read-only) via an embedded
//! PowerShell probe. Pure parsing is separated for tests.

use anyhow::{Context, Result};

#[derive(Debug, Clone, Default)]
pub struct Adapter {
    pub index: u32,
    pub name: String,
    pub description: String,
    pub status: String,
    pub link_speed: String,
    pub mac: String,
    pub ipv4: Vec<(String, u8)>,
    pub dhcp: Option<bool>,
    pub dns: Vec<String>,
    pub gateways: Vec<String>,
    pub profile: Option<String>,
    pub profile_name: Option<String>,
}

impl Adapter {
    pub fn up(&self) -> bool {
        self.status == "Up"
    }

    /// Loopback and disconnected APIPA-only adapters are noise.
    pub fn noteworthy(&self) -> bool {
        self.index != 1 && (self.up() || self.ipv4.iter().any(|(ip, _)| !ip.starts_with("169.254.")))
    }
}

#[derive(Debug, Clone, Default)]
pub struct SysInfo {
    pub hostname: String,
    pub os_caption: String,
    pub os_version: String,
    pub os_build: String,
    pub uptime_secs: u64,
    pub total_mem_bytes: u64,
    pub free_mem_kb: u64,
    pub cpu: String,
    pub disks: Vec<(String, u64, u64)>,
    pub reboot_pending: Vec<String>,
    pub domain_joined: bool,
    pub domain: String,
}

impl SysInfo {
    pub fn used_mem_fraction(&self) -> f32 {
        if self.total_mem_bytes == 0 {
            return 0.0;
        }
        let free = self.free_mem_kb * 1024;
        (self.total_mem_bytes.saturating_sub(free) as f32 / self.total_mem_bytes as f32).clamp(0.0, 1.0)
    }
}

#[derive(Debug, Clone, Default)]
pub struct Inventory {
    pub adapters: Vec<Adapter>,
    pub sys: SysInfo,
}

fn some(s: &str) -> Option<String> {
    (!s.is_empty()).then(|| s.to_string())
}

/// Parses the KEY=VALUE output of the probe.
pub fn parse(text: &str) -> Inventory {
    let mut inv = Inventory::default();
    let mut by_index: std::collections::HashMap<u32, usize> = std::collections::HashMap::new();
    macro_rules! adapter_mut {
        ($idx:expr) => {{
            let pos = match by_index.get(&$idx) {
                Some(p) => *p,
                None => {
                    inv.adapters.push(Adapter { index: $idx, ..Default::default() });
                    by_index.insert($idx, inv.adapters.len() - 1);
                    inv.adapters.len() - 1
                }
            };
            &mut inv.adapters[pos]
        }};
    }
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let Some((key, value)) = line.split_once('=') else { continue };
        let parts: Vec<&str> = value.split('|').collect();
        let idx = || parts.first().and_then(|p| p.parse::<u32>().ok());
        match key {
            "ADAPTER" if parts.len() >= 6 => {
                let Some(index) = idx() else { continue };
                let a = adapter_mut!(index);
                a.name = parts[1].to_string();
                a.description = parts[2].to_string();
                a.status = parts[3].to_string();
                a.link_speed = parts[4].to_string();
                a.mac = parts[5].to_string();
            }
            "IPV4" if parts.len() >= 3 => {
                if let Some(i) = idx() {
                    let prefix = parts[2].parse().unwrap_or(0);
                    adapter_mut!(i).ipv4.push((parts[1].to_string(), prefix));
                }
            }
            "DHCP" if parts.len() >= 2 => {
                if let Some(i) = idx() {
                    adapter_mut!(i).dhcp = Some(parts[1].eq_ignore_ascii_case("enabled"));
                }
            }
            "DNS" if parts.len() >= 2 => {
                if let Some(i) = idx() {
                    let servers: Vec<String> = parts[1].split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect();
                    if !servers.is_empty() {
                        adapter_mut!(i).dns = servers;
                    }
                }
            }
            "GATEWAY" if parts.len() >= 2 => {
                if let Some(i) = idx() {
                    adapter_mut!(i).gateways.push(parts[1].to_string());
                }
            }
            "PROFILE" if parts.len() >= 3 => {
                if let Some(i) = idx() {
                    let a = adapter_mut!(i);
                    a.profile = some(parts[1]);
                    a.profile_name = some(parts[2]);
                }
            }
            "OS_CAPTION" => inv.sys.os_caption = value.to_string(),
            "OS_VERSION" => inv.sys.os_version = value.to_string(),
            "OS_BUILD" => inv.sys.os_build = value.to_string(),
            "OS_UPTIME_SEC" => inv.sys.uptime_secs = value.parse().unwrap_or(0),
            "OS_FREEMEM_KB" => inv.sys.free_mem_kb = value.parse().unwrap_or(0),
            "TOTALMEM_BYTES" => inv.sys.total_mem_bytes = value.parse().unwrap_or(0),
            "CPU" => inv.sys.cpu = value.to_string(),
            "HOSTNAME" => inv.sys.hostname = value.to_string(),
            "DISK" if parts.len() >= 3 => inv.sys.disks.push((
                parts[0].to_string(),
                parts[1].parse().unwrap_or(0),
                parts[2].parse().unwrap_or(0),
            )),
            "REBOOT" => inv.sys.reboot_pending.push(value.to_string()),
            "DOMAIN" if parts.len() >= 2 => {
                inv.sys.domain_joined = parts[0] == "True";
                inv.sys.domain = parts[1].to_string();
            }
            _ => {}
        }
    }
    // Loopback first in the output would confuse everything: sort by
    // relevance — up adapters first, loopback last.
    inv.adapters.sort_by_key(|a| (a.index == 1, !a.up(), a.index));
    inv
}

const SCRIPT: &str = include_str!("netinfo.ps1");

/// Runs the read-only probe. Takes a few seconds (CIM queries).
pub fn read() -> Result<Inventory> {
    let out = hema_ui::cmd::powershell(SCRIPT).context("inventory probe failed")?;
    Ok(parse(&out.stdout))
}

pub fn format_uptime(secs: u64) -> String {
    let days = secs / 86400;
    let hours = (secs % 86400) / 3600;
    let mins = (secs % 3600) / 60;
    match (days, hours) {
        (0, 0) => format!("{mins} min"),
        (0, h) => format!("{h} h {mins} min"),
        (d, h) => format!("{d} d {h} h"),
    }
}

pub fn format_size(bytes: u64) -> String {
    const GIB: u64 = 1024 * 1024 * 1024;
    if bytes >= GIB {
        format!("{:.1} GB", bytes as f64 / GIB as f64)
    } else {
        format!("{} MB", bytes / (1024 * 1024))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Captured on a real Windows 11 machine (WLAN up, LAN disconnected,
    // one VPN adapter).
    const FIXTURE: &str = "\
ADAPTER=18|WLAN|RZ616 Wi-Fi 6E 160MHz|Up|2.4 Gbps|02-00-5E-00-55-17
ADAPTER=10|Ethernet|Realtek PCIe GbE Family Controller|Disconnected|0 bps|02-00-5E-00-C0-9D
IPV4=18|192.168.1.111|24
IPV4=1|127.0.0.1|8
DHCP=18|Enabled
DNS=18|192.168.1.2,8.8.8.8
GATEWAY=18|192.168.1.1
PROFILE=18|Public|hema-Test 5Ghz 2
OS_CAPTION=Microsoft Windows 11 Pro
OS_BUILD=26300
OS_UPTIME_SEC=1856
OS_FREEMEM_KB=7318336
TOTALMEM_BYTES=14657900544
CPU=AMD Ryzen 7 250
DISK=C:|509522997248|218393436160
REBOOT=fileops
DOMAIN=False|ARBEITSGRUPPE
HOSTNAME=TESTPC
";

    #[test]
    fn parses_adapters() {
        let inv = parse(FIXTURE);
        let wlan = inv.adapters.iter().find(|a| a.name == "WLAN").expect("wlan");
        assert!(wlan.up());
        assert_eq!(wlan.ipv4, vec![("192.168.1.111".to_string(), 24)]);
        assert_eq!(wlan.dhcp, Some(true));
        assert_eq!(wlan.dns, vec!["192.168.1.2", "8.8.8.8"]);
        assert_eq!(wlan.gateways, vec!["192.168.1.1"]);
        assert_eq!(wlan.profile.as_deref(), Some("Public"));
        let lan = inv.adapters.iter().find(|a| a.name == "Ethernet").expect("lan");
        assert!(!lan.up());
    }

    #[test]
    fn loopback_sorts_last() {
        let inv = parse(FIXTURE);
        assert_ne!(inv.adapters.first().map(|a| a.index), Some(1));
        assert_eq!(inv.adapters.last().map(|a| a.index), Some(1));
    }

    #[test]
    fn parses_system() {
        let inv = parse(FIXTURE);
        assert_eq!(inv.sys.os_caption, "Microsoft Windows 11 Pro");
        assert_eq!(inv.sys.uptime_secs, 1856);
        assert_eq!(inv.sys.reboot_pending, vec!["fileops"]);
        assert!(!inv.sys.domain_joined);
        assert!(inv.sys.used_mem_fraction() > 0.3 && inv.sys.used_mem_fraction() < 0.9);
    }

    #[test]
    fn formats() {
        assert_eq!(format_uptime(90), "1 min");
        assert_eq!(format_uptime(3 * 3600 + 15 * 60), "3 h 15 min");
        assert_eq!(format_uptime(2 * 86400 + 5 * 3600), "2 d 5 h");
        assert_eq!(format_size(218393436160), "203.4 GB");
        assert_eq!(format_size(500 * 1024 * 1024), "500 MB");
    }

    #[test]
    #[cfg(windows)]
    fn real_probe_parses() {
        let inv = read().expect("probe");
        assert!(!inv.adapters.is_empty());
        assert!(!inv.sys.os_caption.is_empty());
        assert!(inv.sys.total_mem_bytes > 0);
    }
}
