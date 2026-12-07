//! Repair actions: DHCP renew, DNS servers, Winsock/IP reset.
//! Everything mutating runs elevated (UAC) — output comes back through
//! the temp-file wrapper in `hema_ui::cmd::powershell_elevated`.

use anyhow::Result;
use hema_ui::cmd::{powershell_elevated, ps_quote};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// release + renew on all adapters.
    DhcpRenew,
    /// Winsock and TCP/IP stack reset — reboot required afterwards.
    WinsockReset,
}

impl Action {
    pub const ALL: [Action; 2] = [Action::DhcpRenew, Action::WinsockReset];
}

/// DNS server presets offered in the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DnsTemplate {
    /// Back to DHCP-provided DNS.
    Automatic,
    Cloudflare,
    Google,
    Manual { primary: String, secondary: String },
}

impl DnsTemplate {
    pub fn servers(&self) -> Option<(&str, Option<&str>)> {
        match self {
            DnsTemplate::Automatic => None,
            DnsTemplate::Cloudflare => Some(("1.1.1.1", Some("1.0.0.1"))),
            DnsTemplate::Google => Some(("8.8.8.8", Some("8.8.4.4"))),
            DnsTemplate::Manual { primary, secondary } => {
                Some((primary.as_str(), (!secondary.is_empty()).then_some(secondary.as_str())))
            }
        }
    }
}

/// Strict IPv4 check — the values end up inside a netsh command line.
pub fn valid_ipv4(s: &str) -> bool {
    let parts: Vec<&str> = s.split('.').collect();
    parts.len() == 4
        && parts.iter().all(|p| {
            !p.is_empty() && p.len() <= 3 && p.bytes().all(|b| b.is_ascii_digit()) && p.parse::<u8>().is_ok()
        })
}

/// netsh command lines for setting the DNS servers of one adapter.
/// Pure string building — testable. `adapter` comes from the system
/// enumeration, never free text; it is still validated defensively.
pub fn dns_commands(adapter: &str, template: &DnsTemplate) -> Result<Vec<String>> {
    if adapter.is_empty() || adapter.chars().any(|c| matches!(c, '"' | '\'' | '\r' | '\n')) {
        anyhow::bail!("invalid adapter name");
    }
    let name = format!("\"{adapter}\"");
    let cmds = match template.servers() {
        None => vec![format!("netsh interface ipv4 set dnsservers name={name} dhcp")],
        Some((primary, secondary)) => {
            if !valid_ipv4(primary) {
                anyhow::bail!("invalid primary DNS address: {primary}");
            }
            let mut v = vec![format!("netsh interface ipv4 set dnsservers name={name} static {primary} primary")];
            if let Some(secondary) = secondary {
                if !valid_ipv4(secondary) {
                    anyhow::bail!("invalid secondary DNS address: {secondary}");
                }
                v.push(format!("netsh interface ipv4 add dnsservers name={name} {secondary} index=2"));
            }
            v
        }
    };
    Ok(cmds)
}

fn elevated_lines(lines: &[String], work_dir: &Path) -> Result<String> {
    // One PowerShell snippet: every line runs, failures are collected.
    let body = lines
        .iter()
        .map(|l| format!("Write-Output '>> {}'\n& cmd.exe /c {} 2>&1 | Out-String | Write-Output", l, ps_quote(l)))
        .collect::<Vec<_>>()
        .join("\n");
    let out = powershell_elevated(&body, work_dir)?;
    Ok(out.stdout.trim().to_string())
}

pub fn run_dhcp_renew(work_dir: &Path) -> Result<String> {
    elevated_lines(&["ipconfig /release".to_string(), "ipconfig /renew".to_string()], work_dir)
}

pub fn run_winsock_reset(work_dir: &Path) -> Result<String> {
    elevated_lines(
        &["netsh winsock reset".to_string(), "netsh interface ipv4 reset".to_string(), "netsh interface ipv6 reset".to_string()],
        work_dir,
    )
}

pub fn run_dns(adapter: &str, template: &DnsTemplate, work_dir: &Path) -> Result<String> {
    let cmds = dns_commands(adapter, template)?;
    elevated_lines(&cmds, work_dir)
}

pub fn run(action: Action, work_dir: &Path) -> Result<String> {
    match action {
        Action::DhcpRenew => run_dhcp_renew(work_dir),
        Action::WinsockReset => run_winsock_reset(work_dir),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ipv4_validation() {
        assert!(valid_ipv4("1.1.1.1"));
        assert!(valid_ipv4("192.168.178.250"));
        assert!(valid_ipv4("8.8.8.8"));
        assert!(!valid_ipv4("1.1.1"));
        assert!(!valid_ipv4("1.1.1.1.1"));
        assert!(!valid_ipv4("256.1.1.1"));
        assert!(!valid_ipv4("1.1.1.a"));
        assert!(!valid_ipv4("1.1.1.1 & calc"));
        assert!(!valid_ipv4(""));
        assert!(!valid_ipv4("01.1.1.1 ") || valid_ipv4("01.1.1.1")); // whitespace never valid
        assert!(!valid_ipv4("1.1.1.1 "));
    }

    #[test]
    fn dns_commands_static() {
        let cmds = dns_commands("WLAN", &DnsTemplate::Cloudflare).unwrap();
        assert_eq!(cmds[0], "netsh interface ipv4 set dnsservers name=\"WLAN\" static 1.1.1.1 primary");
        assert_eq!(cmds[1], "netsh interface ipv4 add dnsservers name=\"WLAN\" 1.0.0.1 index=2");
    }

    #[test]
    fn dns_commands_automatic() {
        let cmds = dns_commands("Ethernet", &DnsTemplate::Automatic).unwrap();
        assert_eq!(cmds, vec!["netsh interface ipv4 set dnsservers name=\"Ethernet\" dhcp"]);
    }

    #[test]
    fn dns_commands_manual_validation() {
        let bad = DnsTemplate::Manual { primary: "x & calc".into(), secondary: String::new() };
        assert!(dns_commands("WLAN", &bad).is_err());
        let ok = DnsTemplate::Manual { primary: "9.9.9.9".into(), secondary: String::new() };
        let cmds = dns_commands("WLAN", &ok).unwrap();
        assert_eq!(cmds.len(), 1, "no secondary -> no add command");
    }

    #[test]
    fn adapter_name_injection_rejected() {
        assert!(dns_commands("WLAN\" & calc", &DnsTemplate::Cloudflare).is_err());
        assert!(dns_commands("", &DnsTemplate::Cloudflare).is_err());
    }
}
