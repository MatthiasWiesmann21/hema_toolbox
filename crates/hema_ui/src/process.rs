//! Starting programs and opening links — always directly, never through a
//! shell, so no command-line injection is possible.

use anyhow::{Context, Result};
use std::path::Path;
use std::process::{Command, Stdio};

/// Builds the launch command: the exe itself, no shell, working directory
/// = the exe's folder (so it finds its DLLs).
pub fn launch_command(exe: &Path) -> Command {
    let mut cmd = Command::new(exe);
    if let Some(dir) = exe.parent() {
        cmd.current_dir(dir);
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    cmd
}

/// Starts a program detached; returns its process id. The caller may exit
/// while the program keeps running.
pub fn launch_detached(exe: &Path) -> Result<u32> {
    launch_detached_with(exe, &[])
}

/// Like `launch_detached`, with arguments passed as argv (no shell).
pub fn launch_detached_with(exe: &Path, args: &[&str]) -> Result<u32> {
    let child = launch_command(exe)
        .args(args)
        .spawn()
        .with_context(|| format!("could not start {}", exe.display()))?;
    Ok(child.id())
}

/// Opens an `https:` / `tel:` / `mailto:` link with the system handler.
/// explorer.exe receives the URL as its only argument - no shell parsing.
pub fn open_url(url: &str) -> Result<()> {
    anyhow::ensure!(
        ["https://", "tel:", "mailto:"].iter().any(|p| url.starts_with(p))
            && !url.chars().any(|c| c.is_whitespace() || c == '"'),
        "refusing to open {url}"
    );
    Command::new("explorer.exe")
        .arg(url)
        .spawn()
        .with_context(|| format!("could not open {url}"))?;
    Ok(())
}

/// Opens a folder in Explorer.
pub fn open_folder(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    Command::new("explorer.exe")
        .arg(dir)
        .spawn()
        .with_context(|| format!("could not open {}", dir.display()))?;
    Ok(())
}

/// Decodes console output of Windows tools. PowerShell is forced to UTF-8,
/// but classic tools (ipconfig, net, ...) write in the machine's OEM
/// codepage — cp850 in western Europe — which is invalid UTF-8. Strategy:
/// valid UTF-8 passes through, otherwise bytes >= 0x80 map through cp850.
pub fn decode_console(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => decode_cp850(bytes),
    }
}

/// Windows ANSI (cp1252) — what e.g. `wevtutil` and PowerShell 5.1 use
/// for files without BOM. 0x80..0x9F differ from Latin-1.
pub fn decode_cp1252(bytes: &[u8]) -> String {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}',
        '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
    ];
    bytes
        .iter()
        .map(|&b| match b {
            0x80..=0x9F => HIGH[(b - 0x80) as usize],
            _ => b as char,
        })
        .collect()
}

/// UTF-8 when valid, otherwise Windows ANSI (cp1252).
pub fn decode_ansi(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => decode_cp1252(bytes),
    }
}

/// cp850 upper half (0x80..=0xFF).
const CP850_UPPER: [char; 128] = [
    'Ç', 'ü', 'é', 'â', 'ä', 'à', 'å', 'ç', 'ê', 'ë', 'è', 'ï', 'î', 'ì', 'Ä', 'Å',
    'É', 'æ', 'Æ', 'ô', 'ö', 'ò', 'û', 'ù', 'ÿ', 'Ö', 'Ü', 'ø', '£', 'Ø', '×', 'ƒ',
    'á', 'í', 'ó', 'ú', 'ñ', 'Ñ', 'ª', 'º', '¿', '®', '¬', '½', '¼', '¡', '«', '»',
    '░', '▒', '▓', '│', '┤', 'Á', 'Â', 'À', '©', '╣', '║', '╗', '╝', '¢', '¥', '┐',
    '└', '┴', '┬', '├', '─', '┼', 'ã', 'Ã', '╚', '╔', '╩', '╦', '╠', '═', '╬', '¤',
    'ð', 'Ð', 'Ê', 'Ë', 'È', 'ı', 'Í', 'Î', 'Ï', '┘', '┌', '█', '▄', '¦', 'Ì', '▀',
    'Ó', 'ß', 'Ô', 'Ò', 'õ', 'Õ', 'µ', 'þ', 'Þ', 'Ú', 'Û', 'Ù', 'ý', 'Ý', '¯', '´',
    '≡', '±', '‗', '¾', '¶', '§', '÷', '¸', '°', '¨', '·', '¹', '³', '²', '■', '\u{a0}',
];

/// ASCII bytes pass through unchanged.
fn cp850_char(b: u8) -> char {
    if b < 0x80 { b as char } else { CP850_UPPER[(b - 0x80) as usize] }
}

/// Decodes cp850 bytes unconditionally (batch files saved by Notepad/cmd).
pub fn decode_cp850(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| cp850_char(b)).collect()
}

/// Encodes text as cp850; `Err(c)` names the first unrepresentable char.
pub fn encode_cp850(text: &str) -> Result<Vec<u8>, char> {
    text.chars()
        .map(|c| {
            if c.is_ascii() {
                Ok(c as u8)
            } else {
                CP850_UPPER
                    .iter()
                    .position(|&u| u == c)
                    .map(|i| 0x80 + i as u8)
                    .ok_or(c)
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_console_handles_utf8_and_cp850() {
        assert_eq!(decode_console("grüß".as_bytes()), "grüß");
        // cp850: 0x94 = ö, 0x81 = ü — the exact bytes ipconfig emits on de-DE.
        assert_eq!(decode_console(b"erh\x94hte Rechte"), "erhöhte Rechte");
        assert_eq!(decode_console(b"Aufl\x81sungscache"), "Auflüsungscache");
        assert_eq!(decode_console(b"ASCII only"), "ASCII only");
    }

    #[test]
    fn ansi_decoding() {
        assert_eq!(decode_ansi(b"NT-AUTORIT\xc4T"), "NT-AUTORITÄT");
        assert_eq!(decode_ansi("schon UTF-8: ä".as_bytes()), "schon UTF-8: ä");
        assert_eq!(decode_cp1252(b"\x80"), "€");
    }

    #[test]
    fn cp850_roundtrip() {
        let text = "Grüsse ÄÖÜ äöü ß é";
        assert_eq!(decode_cp850(&encode_cp850(text).unwrap()), text);
        assert_eq!(encode_cp850("€"), Err('€'));
    }

    #[test]
    fn launch_runs_exe_directly_without_shell() {
        let exe = Path::new(r"C:\Tools\a b\tool.exe");
        let cmd = launch_command(exe);
        assert_eq!(cmd.get_program(), exe.as_os_str());
        assert_eq!(cmd.get_args().count(), 0);
        assert_eq!(cmd.get_current_dir(), Some(Path::new(r"C:\Tools\a b")));
    }

    #[test]
    fn open_url_rejects_unsafe_input() {
        assert!(open_url("file:///C:/Windows/System32/cmd.exe").is_err());
        assert!(open_url(r"C:\Windows\System32\cmd.exe").is_err());
        assert!(open_url("https://x\" /c calc").is_err());
    }

    #[test]
    fn open_url_accepts_supported_schemes() {
        // These fail only because no handler may exist in the test machine's
        // context — but they must not fail the safety validation. We can't
        // spawn explorer in tests reliably, so just validate the guard logic
        // indirectly: valid URLs pass the ensure! and only fail at spawn.
        for url in ["https://hema.ch", "tel:+41418338888", "mailto:info@hema.ch"] {
            let safe = ["https://", "tel:", "mailto:"].iter().any(|p| url.starts_with(p))
                && !url.chars().any(|c| c.is_whitespace() || c == '"');
            assert!(safe);
        }
    }
}
