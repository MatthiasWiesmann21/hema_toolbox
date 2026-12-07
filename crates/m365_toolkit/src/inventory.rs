//! Office / Outlook / Teams inventory (offline, read-only). The PowerShell
//! script prints `KEY=VALUE` lines; parsing is pure and tested.

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Inventory {
    pub office_version: Option<String>,
    /// "x64" / "x86" — needed for the repair command.
    pub platform: Option<String>,
    pub products: Vec<String>,
    pub channel: Option<String>,
    /// e.g. "de-de" — needed for the repair command.
    pub culture: Option<String>,
    pub c2r_exe: Option<String>,
    pub outlook_classic: Option<String>,
    pub outlook_new: Option<String>,
    pub teams_new: Option<String>,
    pub teams_classic: Option<String>,
    pub onedrive: Option<String>,
    /// (process name, pid)
    pub processes: Vec<(String, u32)>,
    /// (email, provider id)
    pub accounts: Vec<(String, String)>,
    pub profiles: Vec<String>,
    pub default_profile: Option<String>,
}

impl Inventory {
    pub fn has_office(&self) -> bool {
        self.office_version.is_some()
    }

    pub fn running(&self, name: &str) -> bool {
        self.processes.iter().any(|(p, _)| p.eq_ignore_ascii_case(name))
    }
}

/// Microsoft's update channel ids (from the CDN url).
pub fn channel_name(url: &str) -> String {
    const CHANNELS: [(&str, &str); 6] = [
        ("492350f6-3a01-4f97-b9c0-c7c6ddf67d60", "Current Channel"),
        ("64256afe-f5d9-4f86-8936-8840a6a4f5be", "Current Channel (Preview)"),
        ("55336b82-a18d-4dd6-b5f6-9e5095c314a6", "Monthly Enterprise Channel"),
        ("7ffbc6bf-bc32-4f92-8982-f9dd17fd3114", "Semi-Annual Enterprise Channel"),
        ("b8f9b850-328d-4355-9145-c59439a0c4cf", "Semi-Annual Enterprise Channel (Preview)"),
        ("5440fd1f-7ecb-4221-8110-145efaa6372f", "Beta Channel"),
    ];
    let lower = url.to_lowercase();
    CHANNELS
        .iter()
        .find(|(id, _)| lower.contains(id))
        .map(|(_, n)| n.to_string())
        .unwrap_or_else(|| url.to_string())
}

pub fn parse(text: &str) -> Inventory {
    let mut inv = Inventory::default();
    let some = |v: &str| Some(v.to_string()).filter(|s| !s.is_empty());
    let mut cdn = None;
    let mut channel = None;
    for line in text.lines() {
        let Some((k, v)) = line.trim().split_once('=') else { continue };
        let v = v.trim();
        match k {
            "OFFICE_VERSION" => inv.office_version = some(v),
            "OFFICE_PLATFORM" => inv.platform = some(v),
            "OFFICE_PRODUCTS" => inv.products = v.split(',').map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect(),
            "OFFICE_CDN" => cdn = some(v),
            "OFFICE_CHANNEL" => channel = some(v),
            "OFFICE_CULTURE" => inv.culture = some(v),
            "C2R_EXE" => inv.c2r_exe = some(v),
            "OUTLOOK_CLASSIC" => inv.outlook_classic = some(v),
            "OUTLOOK_NEW" => inv.outlook_new = some(v),
            "TEAMS_NEW" => inv.teams_new = some(v),
            "TEAMS_CLASSIC" => inv.teams_classic = some(v),
            "ONEDRIVE" => inv.onedrive = some(v),
            "PROC" => {
                if let Some((name, pid)) = v.split_once('|')
                    && let Ok(pid) = pid.trim().parse()
                {
                    inv.processes.push((name.to_string(), pid));
                }
            }
            "ACCOUNT" => {
                let (mail, provider) = v.split_once('|').unwrap_or((v, ""));
                if !mail.is_empty() && !inv.accounts.iter().any(|(m, _)| m.eq_ignore_ascii_case(mail)) {
                    inv.accounts.push((mail.to_string(), provider.to_string()));
                }
            }
            "PROFILE" => inv.profiles.push(v.to_string()),
            "PROFILE_DEFAULT" => inv.default_profile = some(v),
            _ => {}
        }
    }
    // An explicit update channel (policy) wins over the install CDN.
    inv.channel = channel.or(cdn).map(|u| channel_name(&u));
    inv
}

const SCRIPT: &str = include_str!("inventory.ps1");

pub fn read() -> Result<Inventory, String> {
    hema_ui::cmd::powershell(SCRIPT).map(|o| parse(&o.stdout)).map_err(|e| format!("{e:#}"))
}

/// Mail domains of the signed-in Office accounts (for the autodiscover test).
pub fn domains(inv: &Inventory) -> Vec<String> {
    let mut d: Vec<String> = inv
        .accounts
        .iter()
        .filter_map(|(m, _)| m.rsplit_once('@').map(|(_, d)| d.to_lowercase()))
        .filter(|d| d.chars().all(|c| c.is_ascii_alphanumeric() || ".-".contains(c)) && d.contains('.'))
        .collect();
    d.sort();
    d.dedup();
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    const REAL: &str = "OFFICE_VERSION=16.0.20625.20174\r\nOFFICE_PLATFORM=x64\r\nOFFICE_PRODUCTS=O365HomePremRetail\r\n\
OFFICE_CDN=http://officecdn.microsoft.com/pr/492350f6-3a01-4f97-b9c0-c7c6ddf67d60\r\n\
OFFICE_CHANNEL=http://officecdn.microsoft.com/pr/492350f6-3a01-4f97-b9c0-c7c6ddf67d60\r\nOFFICE_CULTURE=de-de\r\n\
C2R_EXE=C:\\Program Files\\Common Files\\Microsoft Shared\\ClickToRun\\OfficeClickToRun.exe\r\n\
OUTLOOK_NEW=1.2026.929.200\r\nTEAMS_NEW=26225.1806.5074.1452\r\n";

    #[test]
    fn parses_real_inventory() {
        let inv = parse(REAL);
        assert_eq!(inv.office_version.as_deref(), Some("16.0.20625.20174"));
        assert_eq!(inv.platform.as_deref(), Some("x64"));
        assert_eq!(inv.culture.as_deref(), Some("de-de"));
        assert_eq!(inv.channel.as_deref(), Some("Current Channel"));
        assert_eq!(inv.products, ["O365HomePremRetail"]);
        assert!(inv.outlook_classic.is_none() && inv.outlook_new.is_some() && inv.teams_new.is_some());
    }

    #[test]
    fn parses_business_device() {
        let text = "OFFICE_VERSION=16.0.1\nOFFICE_PRODUCTS=O365BusinessRetail,VisioProRetail\n\
OFFICE_CHANNEL=http://officecdn.microsoft.com/pr/55336b82-a18d-4dd6-b5f6-9e5095c314a6\n\
PROC=OUTLOOK|4242\nPROC=ms-teams|17\nPROC=broken\n\
ACCOUNT=anna@praxis-meier.ch|ADAL\nACCOUNT=ANNA@praxis-meier.ch|ADAL\nACCOUNT=bob@outlook.com|LiveId\n\
PROFILE=Outlook\nPROFILE=Alt\nPROFILE_DEFAULT=Outlook\n";
        let inv = parse(text);
        assert_eq!(inv.products.len(), 2);
        assert_eq!(inv.channel.as_deref(), Some("Monthly Enterprise Channel"));
        assert!(inv.running("outlook") && inv.running("ms-teams") && !inv.running("WINWORD"));
        assert_eq!(inv.accounts.len(), 2, "duplicates removed");
        assert_eq!(domains(&inv), ["outlook.com", "praxis-meier.ch"]);
        assert_eq!(inv.profiles, ["Outlook", "Alt"]);
    }

    #[test]
    fn domains_reject_odd_values() {
        let inv = Inventory { accounts: vec![("x@evil;calc".into(), String::new()), ("nodomain".into(), String::new())], ..Default::default() };
        assert!(domains(&inv).is_empty());
    }

    #[test]
    fn unknown_channel_shows_url() {
        assert_eq!(channel_name("http://x/abc"), "http://x/abc");
    }
}
