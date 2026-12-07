//! Connectivity quick tests: gateway, internet, DNS.
//!
//! `ping.exe` output is localized too; replies are recognized by "TTL="
//! (identical in all languages) and the time by the "<n>ms" token.

use std::net::ToSocketAddrs;
use std::time::Instant;

pub const COUNT: u32 = 4;
pub const INTERNET_IP: &str = "1.1.1.1";
pub const DNS_TEST_HOST: &str = "www.microsoft.com";

#[derive(Debug, Clone, PartialEq)]
pub struct PingResult {
    pub target: String,
    pub sent: u32,
    pub received: u32,
    /// Average round trip of the replies, ms.
    pub avg_ms: Option<f32>,
}

impl PingResult {
    pub fn loss_percent(&self) -> u32 {
        if self.sent == 0 {
            return 100;
        }
        (self.sent - self.received) * 100 / self.sent
    }
}

/// Reply time in a "TTL=" line: "Zeit=11ms", "time<1ms", "temps=11 ms".
fn reply_ms(line: &str) -> Option<f32> {
    let lower = line.to_lowercase();
    let idx = lower.find("ms")?;
    let before = lower[..idx].trim_end();
    let digits: String = before.chars().rev().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    let value: f32 = digits.chars().rev().collect::<String>().parse().ok()?;
    // "<1ms" means below one millisecond.
    Some(if before[..before.len() - digits.len()].ends_with('<') { value.min(1.0) } else { value })
}

pub fn parse_ping(target: &str, sent: u32, text: &str) -> PingResult {
    let times: Vec<f32> = text.lines().filter(|l| l.contains("TTL=")).filter_map(reply_ms).collect();
    let received = text.lines().filter(|l| l.contains("TTL=")).count() as u32;
    let avg_ms = (!times.is_empty()).then(|| times.iter().sum::<f32>() / times.len() as f32);
    PingResult { target: target.to_string(), sent, received, avg_ms }
}

/// Validates the target so nothing but a host/IP ever reaches ping.exe.
fn safe_target(t: &str) -> bool {
    // No leading '-': ping.exe would read it as an option.
    !t.is_empty() && !t.starts_with('-') && t.len() < 256 && t.chars().all(|c| c.is_ascii_alphanumeric() || ".-:".contains(c))
}

pub fn ping(target: &str) -> PingResult {
    if !safe_target(target) {
        return PingResult { target: target.into(), sent: COUNT, received: 0, avg_ms: None };
    }
    let n = COUNT.to_string();
    let text = hema_ui::cmd::run("ping.exe", &["-n", &n, "-w", "1500", target]).map(|o| o.stdout).unwrap_or_default();
    parse_ping(target, COUNT, &text)
}

#[derive(Debug, Clone, PartialEq)]
pub struct DnsResult {
    pub host: String,
    pub ok: bool,
    pub ms: u128,
    pub addresses: Vec<String>,
}

pub fn resolve(host: &str) -> DnsResult {
    let start = Instant::now();
    let addrs: Vec<String> = (host, 443)
        .to_socket_addrs()
        .map(|it| it.map(|a| a.ip().to_string()).collect())
        .unwrap_or_default();
    DnsResult { host: host.into(), ok: !addrs.is_empty(), ms: start.elapsed().as_millis(), addresses: addrs }
}

/// Default gateway + DNS servers of the WLAN adapter `alias` (from netsh).
/// Without alias, or if it has none: the default route with the lowest
/// metric. Never just "the first adapter" — VPN/virtual adapters (ZeroTier,
/// Hyper-V) would win and the test would ping the wrong router.
pub fn gateway_and_dns(alias: Option<&str>) -> (Option<String>, Vec<String>) {
    let pick = match alias {
        Some(a) => format!(
            "$c = Get-NetIPConfiguration -InterfaceAlias {} -ErrorAction SilentlyContinue | Where-Object {{ $_.IPv4DefaultGateway }}; ",
            hema_ui::cmd::ps_quote(a)
        ),
        None => String::from("$c = $null; "),
    };
    let script = format!(
        "{pick}if (-not $c) {{ $r = Get-NetRoute -DestinationPrefix '0.0.0.0/0' -ErrorAction SilentlyContinue | Sort-Object {{ $_.RouteMetric + $_.InterfaceMetric }} | Select-Object -First 1;          if ($r) {{ $c = Get-NetIPConfiguration -InterfaceIndex $r.ifIndex }} }};          if ($c) {{ 'GW=' + (@($c.IPv4DefaultGateway)[0].NextHop); 'DNS=' + (($c.DNSServer | Where-Object AddressFamily -eq 2).ServerAddresses -join ',') }}"
    );
    let text = hema_ui::cmd::powershell(&script).map(|o| o.stdout).unwrap_or_default();
    parse_gateway_dns(&text)
}

fn parse_gateway_dns(text: &str) -> (Option<String>, Vec<String>) {
    let mut gw = None;
    let mut dns = Vec::new();
    for line in text.lines() {
        if let Some(v) = line.trim().strip_prefix("GW=") {
            gw = Some(v.trim().to_string()).filter(|s| !s.is_empty());
        } else if let Some(v) = line.trim().strip_prefix("DNS=") {
            dns = v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
        }
    }
    (gw, dns)
}

/// Asks one DNS server directly. Pinging it would be misleading: many DNS
/// servers (Pi-hole, firewalls) drop ICMP but answer DNS just fine.
pub fn query_server(server: &str) -> DnsResult {
    let fail = DnsResult { host: server.into(), ok: false, ms: 0, addresses: Vec::new() };
    if server.parse::<std::net::IpAddr>().is_err() {
        return fail;
    }
    let script = format!(
        "$w = [Diagnostics.Stopwatch]::StartNew(); try {{ $r = Resolve-DnsName -Name {} -Server {} -DnsOnly -QuickTimeout -Type A -ErrorAction Stop;          'MS=' + $w.ElapsedMilliseconds; $r | Where-Object IPAddress | ForEach-Object {{ 'IP=' + $_.IPAddress }} }} catch {{ 'FAIL' }}",
        hema_ui::cmd::ps_quote(DNS_TEST_HOST),
        hema_ui::cmd::ps_quote(server)
    );
    let text = hema_ui::cmd::powershell(&script).map(|o| o.stdout).unwrap_or_default();
    let ms = text.lines().find_map(|l| l.trim().strip_prefix("MS=")?.parse().ok());
    let addresses: Vec<String> = text.lines().filter_map(|l| l.trim().strip_prefix("IP=").map(str::to_string)).collect();
    match ms {
        Some(ms) => DnsResult { host: server.into(), ok: true, ms, addresses },
        None => fail,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct QuickTests {
    pub gateway: Option<PingResult>,
    /// One entry per configured DNS server, in order.
    pub dns_servers: Vec<DnsResult>,
    pub internet: PingResult,
    pub dns: DnsResult,
}

/// All tests in parallel — an unreachable router costs 6 s, not 6 s each.
pub fn run_all(alias: Option<String>) -> QuickTests {
    let internet = std::thread::spawn(|| ping(INTERNET_IP));
    let dns = std::thread::spawn(|| resolve(DNS_TEST_HOST));
    let (gw, dns_servers) = gateway_and_dns(alias.as_deref());
    let gateway = gw.map(|g| std::thread::spawn(move || ping(&g)));
    let servers: Vec<_> = dns_servers.into_iter().take(4).map(|d| std::thread::spawn(move || query_server(&d))).collect();
    QuickTests {
        gateway: gateway.and_then(|h| h.join().ok()),
        dns_servers: servers.into_iter().filter_map(|h| h.join().ok()).collect(),
        internet: internet.join().unwrap_or(PingResult { target: INTERNET_IP.into(), sent: COUNT, received: 0, avg_ms: None }),
        dns: dns.join().unwrap_or(DnsResult { host: DNS_TEST_HOST.into(), ok: false, ms: 0, addresses: Vec::new() }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DE: &str = "\nPing wird ausgeführt für 1.1.1.1 mit 32 Bytes Daten:\nAntwort von 1.1.1.1: Bytes=32 Zeit=11ms TTL=55\nAntwort von 1.1.1.1: Bytes=32 Zeit=10ms TTL=55\nZeitüberschreitung der Anforderung.\nAntwort von 1.1.1.1: Bytes=32 Zeit<1ms TTL=55\n";
    const FR: &str = "Réponse de 192.168.1.1 : octets=32 temps=3 ms TTL=64\nRéponse de 192.168.1.1 : octets=32 temps=5 ms TTL=64\n";

    #[test]
    fn parses_german_with_loss_and_sub_ms() {
        let r = parse_ping("1.1.1.1", 4, DE);
        assert_eq!(r.received, 3);
        assert_eq!(r.loss_percent(), 25);
        assert!((r.avg_ms.unwrap() - (11.0 + 10.0 + 1.0) / 3.0).abs() < 0.01);
    }

    #[test]
    fn parses_french_spaced_ms() {
        let r = parse_ping("gw", 2, FR);
        assert_eq!(r.received, 2);
        assert_eq!(r.avg_ms, Some(4.0));
    }

    #[test]
    fn unreachable_has_no_replies() {
        let r = parse_ping("x", 4, "Antwort von 10.0.0.5: Zielhost nicht erreichbar.\n");
        assert_eq!((r.received, r.loss_percent(), r.avg_ms), (0, 100, None));
    }

    #[test]
    fn parses_gateway_and_dns_lines() {
        let (gw, dns) = parse_gateway_dns("GW=192.168.1.1
DNS=192.168.1.2,8.8.8.8
");
        assert_eq!(gw.as_deref(), Some("192.168.1.1"));
        assert_eq!(dns, ["192.168.1.2", "8.8.8.8"]);
        assert_eq!(parse_gateway_dns("GW=
DNS=
"), (None, vec![]));
    }

    #[test]
    fn rejects_injection_targets() {
        assert!(safe_target("192.168.1.1") && safe_target("fe80::1") && safe_target("router.local"));
        assert!(!safe_target("1.1.1.1 & calc") && !safe_target("-t"));
    }
}
