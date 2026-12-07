//! Connectivity to the Microsoft 365 endpoints. DNS + TCP 443 are checked
//! natively (fast, parallel); HTTPS/TLS and proxy settings via Windows.
//! Offline, every check simply fails — the UI then shows "no connection"
//! instead of errors.

use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

pub const ENDPOINTS: [&str; 5] = [
    "login.microsoftonline.com",
    "outlook.office365.com",
    "graph.microsoft.com",
    "teams.microsoft.com",
    "officecdn.microsoft.com",
];

#[derive(Debug, Clone, PartialEq)]
pub enum Check {
    Ok { ms: u128 },
    DnsFailed,
    Unreachable,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Endpoint {
    pub host: String,
    pub check: Check,
}

pub fn check_host(host: &str) -> Endpoint {
    let start = Instant::now();
    let addrs: Vec<_> = (host, 443).to_socket_addrs().map(|a| a.collect()).unwrap_or_default();
    let check = if addrs.is_empty() {
        Check::DnsFailed
    } else if addrs.iter().any(|a| TcpStream::connect_timeout(a, Duration::from_secs(3)).is_ok()) {
        Check::Ok { ms: start.elapsed().as_millis() }
    } else {
        Check::Unreachable
    };
    Endpoint { host: host.into(), check }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Proxy {
    /// `netsh winhttp show proxy` says direct access.
    pub winhttp_direct: bool,
    pub winhttp_raw: String,
    /// User (WinINet) settings: manual proxy and/or PAC script.
    pub user_proxy: Option<String>,
    pub user_pac: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Autodiscover {
    pub domain: String,
    /// CNAME/target of autodiscover.<domain>; `None` = not resolvable.
    pub target: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub endpoints: Vec<Endpoint>,
    /// HTTPS handshake to login.microsoftonline.com (TLS ok).
    pub https: Result<u128, String>,
    pub proxy: Proxy,
    pub autodiscover: Vec<Autodiscover>,
}

impl Report {
    pub fn online(&self) -> bool {
        self.endpoints.iter().any(|e| matches!(e.check, Check::Ok { .. }))
    }
}

/// netsh output is localized; "direct" is recognized via the absence of a
/// proxy server entry ("Proxy-Server:" / "Proxy Server(s)").
pub fn parse_winhttp(text: &str) -> (bool, String) {
    let lower = text.to_lowercase();
    let direct = lower.contains("direkt") || lower.contains("direct") || lower.contains("directo") || lower.contains("diretto");
    let raw = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ");
    (direct, raw)
}

const PROXY_PS: &str = "$p = Get-ItemProperty 'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings' -ErrorAction SilentlyContinue; \
    if ($p.ProxyEnable -eq 1 -and $p.ProxyServer) { 'PROXY=' + $p.ProxyServer }; if ($p.AutoConfigURL) { 'PAC=' + $p.AutoConfigURL }";

const HTTPS_PS: &str = "[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12; \
    $w = [Diagnostics.Stopwatch]::StartNew(); try { $r = [Net.WebRequest]::Create('https://login.microsoftonline.com/common/discovery/keys'); \
    $r.Timeout = 8000; $resp = $r.GetResponse(); $resp.Close(); 'OK=' + $w.ElapsedMilliseconds } catch { 'ERR=' + $_.Exception.Message }";

fn autodiscover(domain: &str) -> Autodiscover {
    let script = format!(
        "try {{ $r = Resolve-DnsName -Name {} -DnsOnly -QuickTimeout -ErrorAction Stop | Select-Object -First 1; \
         if ($r.NameHost) {{ 'T=' + $r.NameHost }} elseif ($r.IPAddress) {{ 'T=' + $r.IPAddress }} }} catch {{ }}",
        hema_ui::cmd::ps_quote(&format!("autodiscover.{domain}"))
    );
    let text = hema_ui::cmd::powershell(&script).map(|o| o.stdout).unwrap_or_default();
    let target = text.lines().find_map(|l| l.trim().strip_prefix("T=").map(str::to_string));
    Autodiscover { domain: domain.into(), target }
}

pub fn run(domains: Vec<String>) -> Report {
    let hosts: Vec<_> = ENDPOINTS.iter().map(|h| std::thread::spawn(move || check_host(h))).collect();
    let https = std::thread::spawn(|| {
        let text = hema_ui::cmd::powershell(HTTPS_PS).map(|o| o.stdout).unwrap_or_default();
        match text.lines().find_map(|l| l.trim().strip_prefix("OK=").and_then(|v| v.parse().ok())) {
            Some(ms) => Ok(ms),
            None => Err(text.lines().find_map(|l| l.trim().strip_prefix("ERR=").map(str::to_string)).unwrap_or_default()),
        }
    });
    let ad: Vec<_> = domains.into_iter().take(3).map(|d| std::thread::spawn(move || autodiscover(&d))).collect();
    let (winhttp_direct, winhttp_raw) =
        parse_winhttp(&hema_ui::cmd::run("netsh.exe", &["winhttp", "show", "proxy"]).map(|o| o.stdout).unwrap_or_default());
    let user = hema_ui::cmd::powershell(PROXY_PS).map(|o| o.stdout).unwrap_or_default();
    let value = |k: &str| user.lines().find_map(|l| l.trim().strip_prefix(k).map(str::to_string));
    Report {
        endpoints: hosts.into_iter().filter_map(|h| h.join().ok()).collect(),
        https: https.join().unwrap_or_else(|_| Err("thread".into())),
        proxy: Proxy { winhttp_direct, winhttp_raw, user_proxy: value("PROXY="), user_pac: value("PAC=") },
        autodiscover: ad.into_iter().filter_map(|h| h.join().ok()).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn winhttp_direct_in_german_and_english() {
        let de = "\r\nAktuelle WinHTTP-Proxyeinstellungen:\r\n\r\n    Direktzugriff (kein Proxyserver).\r\n";
        let en = "\r\nCurrent WinHTTP proxy settings:\r\n\r\n    Direct access (no proxy server).\r\n";
        let proxy = "Current WinHTTP proxy settings:\r\n    Proxy Server(s) :  10.0.0.1:8080\r\n    Bypass List     :  (none)\r\n";
        assert!(parse_winhttp(de).0);
        assert!(parse_winhttp(en).0);
        let (direct, raw) = parse_winhttp(proxy);
        assert!(!direct);
        assert!(raw.contains("10.0.0.1:8080"));
    }

    #[test]
    fn unresolvable_host_is_dns_failure() {
        assert_eq!(check_host("does-not-exist.invalid").check, Check::DnsFailed);
    }
}
