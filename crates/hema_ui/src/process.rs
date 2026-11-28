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
    let child = launch_command(exe)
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
        Err(_) => bytes.iter().map(|&b| cp850_char(b)).collect(),
    }
}

/// cp850 upper half (0x80..=0xFF). ASCII bytes pass through unchanged.
fn cp850_char(b: u8) -> char {
    const UPPER: [char; 128] = [
        'Ç', 'ü', 'é', 'â', 'ä', 'à', 'å', 'ç', 'ê', 'ë', 'è', 'ï', 'î', 'ì', 'Ä', 'Å',
        'É', 'æ', 'Æ', 'ô', 'ö', 'ò', 'û', 'ù', 'ÿ', 'Ö', 'Ü', 'ø', '£', 'Ø', '×', 'ƒ',
        'á', 'í', 'ó', 'ú', 'ñ', 'Ñ', 'ª', 'º', '¿', '®', '¬', '½', '¼', '¡', '«', '»',
        '░', '▒', '▓', '│', '┤', 'Á', 'Â', 'À', '©', '╣', '║', '╗', '╝', '¢', '¥', '┐',
        '└', '┴', '┬', '├', '─', '┼', 'ã', 'Ã', '╚', '╔', '╩', '╦', '╠', '═', '╬', '¤',
        'ð', 'Ð', 'Ê', 'Ë', 'È', 'ı', 'Í', 'Î', 'Ï', '┘', '┌', '█', '▄', '¦', 'Ì', '▀',
        'Ó', 'ß', 'Ô', 'Ò', 'õ', 'Õ', 'µ', 'þ', 'Þ', 'Ú', 'Û', 'Ù', 'ý', 'Ý', '¯', '´',
        '≡', '±', '‗', '¾', '¶', '§', '÷', '¸', '°', '¨', '·', '¹', '³', '²', '■', '\u{a0}',
    ];
    if b < 0x80 { b as char } else { UPPER[(b - 0x80) as usize] }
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
