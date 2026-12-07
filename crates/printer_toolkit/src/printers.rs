//! Printer inventory (read-only) via PowerShell printer cmdlets.
//! KEY=VALUE probe like m365's inventory; pure parsing separated for tests.

use anyhow::{Context, Result};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Printer {
    pub name: String,
    pub driver: String,
    pub port: String,
    /// Raw status number; 0 = ready.
    pub status: u32,
    pub jobs: Vec<Job>,
    pub is_default: bool,
    /// Host/IP of a TCP port, when the port is one.
    pub host: Option<String>,
}

impl Printer {
    pub fn network(&self) -> bool {
        self.host.is_some()
    }

    /// True when the status bitmap reports anything but ready/idle.
    pub fn problem(&self) -> bool {
        // Win32_PrinterStatus bits that mean trouble for the user.
        const BAD: u32 = 0x00000001 // paused
            | 0x00000002   // error
            | 0x00000200   // offline
            | 0x00000008   // paper jam
            | 0x00000010   // paper out
            | 0x00000040   // output bin full
            | 0x00020000   // no toner
            | 0x00400000; // door open
        self.status & BAD != 0
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Job {
    pub id: u32,
    pub document: String,
    pub status: String,
    pub owner: String,
    pub pages: u32,
}

/// PowerShell probe: printers with ports, default printer and jobs.
const PROBE: &str = r#"
$default = (Get-CimInstance Win32_Printer -ErrorAction SilentlyContinue | Where-Object { $_.Default }).Name
Write-Output ("DEFAULT=" + $default)
$ports = @{}
Get-PrinterPort -ErrorAction SilentlyContinue | ForEach-Object {
  $key = "PORT|" + $_.Name
  Write-Output ($key + "=" + $_.HostAddress)
}
Get-Printer -ErrorAction Stop | ForEach-Object {
  Write-Output ("PRN=" + $_.Name + "|" + $_.DriverName + "|" + $_.PortName + "|" + [int]$_.PrinterStatus)
  Get-PrintJob -PrinterName $_.Name -ErrorAction SilentlyContinue | ForEach-Object {
    Write-Output ("JOB=" + $_.Id + "|" + ($_.Document -replace '\|',';') + "|" + $_.JobStatus + "|" + ($_.UserName -replace '\|',';') + "|" + $_.TotalPages)
  }
}
"#;

pub fn probe() -> Result<String> {
    let out = hema_ui::cmd::powershell(PROBE)?;
    if !out.stderr.trim().is_empty() {
        anyhow::bail!(out.stderr.trim().to_string());
    }
    Ok(out.stdout)
}

/// Parses probe output into printers. Robust against missing pieces —
/// a customer machine without printers yields an empty list, no error.
pub fn parse(text: &str) -> Vec<Printer> {
    let default = text.lines().find_map(|l| l.trim().strip_prefix("DEFAULT=")).unwrap_or("").trim().to_string();
    let port_hosts: std::collections::HashMap<String, String> = text
        .lines()
        .filter_map(|l| {
            let rest = l.trim().strip_prefix("PORT|")?;
            let (name, host) = rest.split_once('=')?;
            (!host.trim().is_empty()).then(|| (name.trim().to_string(), host.trim().to_string()))
        })
        .collect();
    let mut printers: Vec<Printer> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("PRN=") {
            let mut parts = rest.splitn(4, '|');
            let name = parts.next().unwrap_or("").to_string();
            let driver = parts.next().unwrap_or("").to_string();
            let port = parts.next().unwrap_or("").to_string();
            let status: u32 = parts.next().unwrap_or("0").trim().parse().unwrap_or(0);
            printers.push(Printer {
                is_default: name == default,
                host: port_hosts.get(&port).cloned(),
                name,
                driver,
                port,
                status,
                jobs: Vec::new(),
            });
        } else if let Some(rest) = line.strip_prefix("JOB=") {
            let mut parts = rest.splitn(5, '|');
            let job = Job {
                id: parts.next().unwrap_or("0").trim().parse().unwrap_or(0),
                document: parts.next().unwrap_or("").to_string(),
                status: parts.next().unwrap_or("").to_string(),
                owner: parts.next().unwrap_or("").to_string(),
                pages: parts.next().unwrap_or("0").trim().parse().unwrap_or(0),
            };
            // Jobs follow their printer in the probe output.
            if let Some(p) = printers.last_mut() {
                p.jobs.push(job);
            }
        }
    }
    printers
}

pub fn read() -> Result<Vec<Printer>> {
    probe().map(|t| parse(&t)).context("printer probe failed")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "DEFAULT=HP LaserJet Buero\r\n\
        PORT|192.168.1.50=192.168.1.50\r\n\
        PRN=HP LaserJet Buero|HP Universal Printing PCL 6|192.168.1.50|0\r\n\
        JOB=3|Bewerbung.docx|Printing|matth|12\r\n\
        JOB=4|Scan.pdf|Paused|matth|1\r\n\
        PRN=Microsoft Print to PDF|Microsoft Print To PDF|PORTPROMPT:|0\r\n\
        PRN=Kaputter Drucker|Treiber|WSD-123|514\r\n";

    #[test]
    fn parses_printers_jobs_and_default() {
        let ps = parse(SAMPLE);
        assert_eq!(ps.len(), 3);
        let hp = &ps[0];
        assert_eq!(hp.name, "HP LaserJet Buero");
        assert!(hp.is_default);
        assert_eq!(hp.host.as_deref(), Some("192.168.1.50"));
        assert!(hp.network());
        assert_eq!(hp.jobs.len(), 2);
        assert_eq!(hp.jobs[0].document, "Bewerbung.docx");
        assert_eq!(hp.jobs[0].pages, 12);
        assert!(!ps[1].is_default && ps[1].host.is_none());
    }

    #[test]
    fn problem_detection() {
        let ps = parse(SAMPLE);
        assert!(!ps[0].problem());
        // 514 = 0x202: paused + offline
        assert!(ps[2].problem());
    }

    #[test]
    fn empty_inventory_is_fine() {
        assert!(parse("DEFAULT=\r\n").is_empty());
    }

    #[test]
    #[cfg(windows)]
    fn live_probe_parses() {
        // Works on any Windows machine, even one without printers.
        let ps = read().expect("probe");
        for p in &ps {
            assert!(!p.name.is_empty());
        }
    }
}
