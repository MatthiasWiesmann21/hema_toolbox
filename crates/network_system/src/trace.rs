//! Traceroute: runs `tracert` (no admin needed), streams its output line
//! by line and parses hops language-independently — the tokens are numbers,
//! `ms` and `*`, which are the same in every Windows display language.

use anyhow::{Context, Result};
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver};

/// Validates the traceroute target: host names and IPv4/IPv6 literals,
/// nothing a shell could ever interpret (not that we use one — defense in
/// depth for the display too).
pub fn valid_target(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 253
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':'))
        // Labels must not start/end with a hyphen or be empty.
        && !s.starts_with(['.', '-']) && !s.ends_with(['.', '-']) && !s.contains("..")
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hop {
    pub number: u32,
    /// One entry per probe; None = `*` (no answer).
    pub probes: Vec<Option<u32>>,
    /// IP/host answering, or the language-dependent timeout text.
    pub target: String,
}

impl Hop {
    pub fn timed_out(&self) -> bool {
        !self.probes.is_empty() && self.probes.iter().all(|p| p.is_none())
    }

    /// Average of the answered probes in ms.
    pub fn avg_ms(&self) -> Option<u32> {
        let vals: Vec<u32> = self.probes.iter().flatten().copied().collect();
        (!vals.is_empty()).then(|| vals.iter().sum::<u32>() / vals.len() as u32)
    }
}

/// Parses one output line into a hop. Language-independent: a hop line is
/// `<number>` followed by up to three probe results (`*` or `<n> ms`) and a
/// trailing target. Everything else (headers, blank lines) yields None.
pub fn parse_hop(line: &str) -> Option<Hop> {
    let t = line.trim();
    let split = t.find([' ', '\t'])?;
    let number: u32 = t[..split].trim().parse().ok()?;
    if number == 0 || number > 64 {
        return None;
    }
    let mut probes = Vec::new();
    let mut rest = t[split..].trim_start();
    loop {
        if let Some(r) = rest.strip_prefix('*') {
            probes.push(None);
            rest = r.trim_start();
            continue;
        }
        // `<1 ms` / `< 1 ms` counts as 0 ms (below resolution); `N ms` as N.
        let r = rest.strip_prefix('<').map(str::trim_start).unwrap_or(rest);
        let digits: String = r.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !digits.is_empty() {
            let after = &r[digits.len()..];
            let after = after.strip_prefix(' ').unwrap_or(after);
            if let Some(stripped) = after.strip_prefix("ms") {
                let val: u32 = digits.parse().unwrap_or(0);
                probes.push(Some(if rest.starts_with('<') { 0 } else { val }));
                rest = stripped.trim_start();
                continue;
            }
        }
        break;
    }
    if probes.is_empty() {
        return None;
    }
    Some(Hop { number, probes, target: rest.trim_end().to_string() })
}

/// Streams the lines of `tracert -d -h 20 -w 1000 <target>` as they arrive.
/// The receiver ends when the process exits. Runs without admin rights.
pub fn stream(target: &str) -> Result<Receiver<String>> {
    anyhow::ensure!(valid_target(target), "invalid target");
    let mut cmd = Command::new("tracert.exe");
    cmd.args(["-d", "-h", "20", "-w", "1000", target]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    hema_ui::cmd::hide_window(&mut cmd);
    let mut child = cmd.spawn().context("could not start tracert")?;
    let mut pipe = child.stdout.take().context("no pipe")?;
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let mut byte = [0u8; 512];
        loop {
            match pipe.read(&mut byte) {
                Ok(0) => break,
                Ok(n) => buf.extend_from_slice(&byte[..n]),
                Err(_) => break,
            }
            while let Some(pos) = buf.iter().position(|&b| b == b'\n') {
                let line: Vec<u8> = buf.drain(..=pos).collect();
                let _ = tx.send(hema_ui::process::decode_console(&line).trim_end().to_string());
            }
        }
        if !buf.is_empty() {
            let _ = tx.send(hema_ui::process::decode_console(&buf).trim_end().to_string());
        }
        let _ = child.wait();
    });
    Ok(rx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_targets() {
        assert!(valid_target("8.8.8.8"));
        assert!(valid_target("www.example-shop.ch"));
        assert!(valid_target("2001:4860:4860::8888"));
        for bad in ["8.8.8.8 & calc", "a;b", "$(evil)", "x y", "-bad", "a..b", "", &"a".repeat(300)] {
            assert!(!valid_target(bad), "{bad}");
        }
    }

    #[test]
    fn parses_german_hops() {
        let h = parse_hop("  2     8 ms     6 ms    16 ms  178.194.204.1 ").unwrap();
        assert_eq!(h.number, 2);
        assert_eq!(h.probes, vec![Some(8), Some(6), Some(16)]);
        assert_eq!(h.target, "178.194.204.1");
        assert_eq!(h.avg_ms(), Some(10));
        assert!(!h.timed_out());
    }

    #[test]
    fn parses_timeout_and_subms() {
        let h = parse_hop("  3     *        *        *     Zeitüberschreitung der Anforderung.").unwrap();
        assert!(h.timed_out());
        assert_eq!(h.avg_ms(), None);
        let h2 = parse_hop("  1    <1 ms    <1 ms    <1 ms  192.168.1.1 ").unwrap();
        assert_eq!(h2.probes, vec![Some(0); 3]);
        assert_eq!(h2.target, "192.168.1.1");
    }

    #[test]
    fn parses_english_timeout() {
        let h = parse_hop("  5     *        *        *     Request timed out.").unwrap();
        assert!(h.timed_out());
    }

    #[test]
    fn ignores_non_hop_lines() {
        for line in ["", "Routenverfolgung zu 8.8.8.8 über maximal 8 Hops", "Ablaufverfolgung beendet.", "Tracing route to x", "  abc  1 ms  x"] {
            assert_eq!(parse_hop(line), None, "{line}");
        }
    }

    #[test]
    fn parses_real_fixture() {
        let raw = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/tracert_de.bin")).unwrap();
        let text = hema_ui::process::decode_console(&raw);
        let hops: Vec<Hop> = text.lines().filter_map(parse_hop).collect();
        assert_eq!(hops.len(), 8, "{text}");
        assert_eq!(hops[0].target, "192.168.1.1");
        assert!(hops[2].timed_out());
        assert!(hops.iter().any(|h| h.avg_ms().is_some()));
    }

    #[test]
    fn streams_real_tracert() {
        let rx = stream("127.0.0.1").unwrap();
        let lines: Vec<String> = rx.iter().collect();
        let hops: Vec<Hop> = lines.iter().filter_map(|l| parse_hop(l)).collect();
        assert_eq!(hops.len(), 1, "{lines:?}");
        assert_eq!(hops[0].target, "127.0.0.1");
    }
}
