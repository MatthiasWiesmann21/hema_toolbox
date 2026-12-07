//! Diagnosis: stored Office/Teams credentials and recent Office errors from
//! the event log. Read-only.

#[derive(Debug, Clone, PartialEq)]
pub struct Credential {
    /// Target name as `cmdkey /delete:` expects it.
    pub target: String,
    pub user: Option<String>,
}

/// Credentials that belong to Office / Teams sign-ins.
pub fn is_m365(target: &str) -> bool {
    let t = target.to_lowercase();
    t.contains("microsoftoffice") || t.contains("msteams") || t.contains("microsoft_teams") || t.contains("adalcache")
}

/// `cmdkey /list` is localized ("Ziel:"/"Target:", "Benutzer:"/"User:"),
/// but the value always contains "target=" — that is what we key on. The
/// user line directly follows within the same block.
pub fn parse_cmdkey(text: &str) -> Vec<Credential> {
    let mut out: Vec<Credential> = Vec::new();
    let mut lines = text.lines().map(str::trim).peekable();
    while let Some(line) = lines.next() {
        let Some(idx) = line.find("target=") else { continue };
        let target = line[idx + "target=".len()..].trim().to_string();
        let mut user = None;
        // The next 3 lines of the block may hold "<label>: user".
        for _ in 0..3 {
            match lines.peek() {
                Some(l) if l.contains("target=") || l.is_empty() => break,
                Some(l) => {
                    if let Some((_, v)) = l.split_once(':')
                        && v.contains('@')
                    {
                        user = Some(v.trim().to_string());
                    }
                    lines.next();
                }
                None => break,
            }
        }
        if !target.is_empty() {
            out.push(Credential { target, user });
        }
    }
    out
}

pub fn credentials() -> Result<Vec<Credential>, String> {
    let out = hema_ui::cmd::run("cmdkey.exe", &["/list"]).map_err(|e| format!("{e:#}"))?;
    Ok(parse_cmdkey(&out.stdout).into_iter().filter(|c| is_m365(&c.target)).collect())
}

#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub time: String,
    pub source: String,
    pub id: u32,
    pub message: String,
}

const EVENTS_PS: &str = "Get-WinEvent -FilterHashtable @{ LogName = 'Application'; \
    ProviderName = 'Outlook', 'Microsoft Office 16 Alerts', 'Microsoft Office 16', 'Application Error'; \
    Level = 1, 2, 3; StartTime = (Get-Date).AddDays(-7) } -MaxEvents 200 -ErrorAction SilentlyContinue | \
    Where-Object { $_.ProviderName -ne 'Application Error' -or $_.Message -match 'OUTLOOK|WINWORD|EXCEL|POWERPNT|ms-teams|olk' } | \
    Select-Object -First 30 | ForEach-Object { 'EV=' + $_.TimeCreated.ToString('yyyy-MM-dd HH:mm') + '|' + $_.ProviderName + '|' + $_.Id + '|' + \
    (($_.Message -split \"`n\")[0..2] -join ' ').Trim() }";

pub fn parse_events(text: &str) -> Vec<Event> {
    text.lines()
        .filter_map(|l| {
            let rest = l.trim().strip_prefix("EV=")?;
            let mut p = rest.splitn(4, '|');
            Some(Event {
                time: p.next()?.to_string(),
                source: p.next()?.to_string(),
                id: p.next()?.parse().ok()?,
                message: p.next().unwrap_or_default().chars().take(300).collect(),
            })
        })
        .collect()
}

pub fn events() -> Result<Vec<Event>, String> {
    hema_ui::cmd::powershell(EVENTS_PS).map(|o| parse_events(&o.stdout)).map_err(|e| format!("{e:#}"))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Diagnosis {
    pub credentials: Result<Vec<Credential>, String>,
    pub events: Result<Vec<Event>, String>,
}

pub fn run() -> Diagnosis {
    let ev = std::thread::spawn(events);
    Diagnosis { credentials: credentials(), events: ev.join().unwrap_or_else(|_| Err("thread".into())) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DE: &str = "\r\nAktuell gespeicherte Anmeldeinformationen:\r\n\r\n\
    Ziel: LegacyGeneric:target=MicrosoftOffice16_Data:SSPI:anna@praxis.ch\r\n    Typ: Generisch \r\n    Benutzer: anna@praxis.ch\r\n    Lokal gespeichert für diesen Computer\r\n\r\n\
    Ziel: LegacyGeneric:target=git:https://github.com\r\n    Typ: Generisch \r\n    Benutzer: matthias\r\n\r\n\
    Ziel: LegacyGeneric:target=msteams_adalsso/adal_context_0\r\n    Typ: Generisch \r\n\r\n";

    #[test]
    fn parses_german_cmdkey_and_filters_m365() {
        let all = parse_cmdkey(DE);
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].target, "MicrosoftOffice16_Data:SSPI:anna@praxis.ch");
        assert_eq!(all[0].user.as_deref(), Some("anna@praxis.ch"));
        assert_eq!(all[1].user, None, "non-mail users are not shown");
        let m365: Vec<_> = all.iter().filter(|c| is_m365(&c.target)).collect();
        assert_eq!(m365.len(), 2);
        assert!(!is_m365("git:https://github.com"));
    }

    #[test]
    fn parses_events() {
        let text = "EV=2026-12-01 09:14|Outlook|63|Ein Fehler beim Verbinden.\r\nEV=bad\r\nEV=2026-12-02 10:00|Microsoft Office 16 Alerts|300|x|y\r\n";
        let ev = parse_events(text);
        assert_eq!(ev.len(), 2);
        assert_eq!(ev[0].id, 63);
        assert_eq!(ev[1].message, "x|y");
    }
}
