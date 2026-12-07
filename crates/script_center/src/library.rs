//! The local script library: editing, saving, backups and the sync index.
//!
//! Layout under `%APPDATA%\hema_scriptCenter\`:
//!
//! ```text
//! scripts\     own scripts (created, copied or imported here)
//! overrides\   local replacements of bundled hema scripts, same file name
//! backups\     own\<file>\<unix_ms>.<ext>, override\<file>\... (last 5)
//! library.json sync index: hash + timestamp of every local change
//! ```
//!
//! Bundled hema scripts next to the exe are never written: "replacing" one
//! stores the new version in `overrides\`, which shadows the original. That
//! survives app updates and keeps the original restorable. The sync index
//! is the hook for the future hema cloud — it records what changed locally
//! (delta principle) without needing any network today.

use crate::scripts::{self, Origin, ScriptEntry, ScriptKind};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const BACKUPS_KEPT: usize = 5;
const UTF8_BOM: &[u8] = b"\xEF\xBB\xBF";

// ----------------------------------------------------------------- encoding

/// How a script file was stored on disk, so saving keeps it working.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    Utf8Bom,
    /// OEM codepage — what Notepad/cmd typically produce for batch files.
    Cp850,
    /// Windows ANSI — what Windows PowerShell 5.1 assumes without a BOM.
    Cp1252,
}

/// Decodes a script file for editing. Line endings become `\n`.
pub fn decode(bytes: &[u8], kind: ScriptKind) -> (String, Encoding) {
    let (text, enc) = if let Some(rest) = bytes.strip_prefix(UTF8_BOM) {
        (String::from_utf8_lossy(rest).into_owned(), Encoding::Utf8Bom)
    } else if let Ok(s) = std::str::from_utf8(bytes) {
        (s.to_string(), Encoding::Utf8)
    } else if kind == ScriptKind::Batch {
        (hema_ui::process::decode_cp850(bytes), Encoding::Cp850)
    } else {
        (decode_cp1252(bytes), Encoding::Cp1252)
    };
    (text.replace("\r\n", "\n"), enc)
}

/// Encodes editor text for disk, CRLF line endings.
///
/// PowerShell files are always written as UTF-8 *with* BOM: Windows
/// PowerShell 5.1 reads BOM-less files as ANSI and turns "ü" into "Ã¼".
/// Batch files must not get a BOM (cmd would choke on the first line), so
/// they keep UTF-8 or cp850 as loaded. `Err(c)`: char not representable.
pub fn encode(text: &str, kind: ScriptKind, enc: Encoding) -> Result<Vec<u8>, char> {
    let text = text.replace("\r\n", "\n").replace('\n', "\r\n");
    match (kind, enc) {
        (ScriptKind::PowerShell, _) => Ok([UTF8_BOM, text.as_bytes()].concat()),
        (ScriptKind::Batch, Encoding::Utf8 | Encoding::Utf8Bom) => Ok(text.into_bytes()),
        (ScriptKind::Batch, Encoding::Cp850 | Encoding::Cp1252) => hema_ui::process::encode_cp850(&text),
    }
}

fn decode_cp1252(bytes: &[u8]) -> String {
    hema_ui::process::decode_cp1252(bytes)
}

/// Stable content hash (FNV-1a 64) for the sync index and run history.
pub fn content_hash(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

fn now_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or_default()
}

// --------------------------------------------------------------- sync index

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncEntry {
    /// "own" or "override".
    pub kind: String,
    pub file: String,
    pub hash: String,
    /// Unix seconds of the last local change.
    pub updated_at: u64,
    /// Removed locally (e.g. override reverted) — the cloud must learn it too.
    pub deleted: bool,
    /// Hash the cloud last confirmed; `None` = never synced.
    pub synced_hash: Option<String>,
}

impl SyncEntry {
    pub fn pending(&self) -> bool {
        self.synced_hash.as_deref() != Some(self.hash.as_str())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncIndex {
    pub schema_version: u32,
    pub entries: BTreeMap<String, SyncEntry>,
}

// ------------------------------------------------------------------ library

#[derive(Debug, Clone)]
pub struct Backup {
    pub path: PathBuf,
    /// Unix milliseconds.
    pub taken_ms: u128,
}

#[derive(Debug, Clone)]
pub struct Library {
    /// `scripts\` next to the exe (read-only by convention).
    pub bundled: Option<PathBuf>,
    /// `%APPDATA%\hema_scriptCenter`.
    pub root: PathBuf,
}

impl Library {
    /// The real locations. Debug builds read the bundled scripts straight
    /// from the source tree, so edits to them show up without copying.
    pub fn system() -> Option<Self> {
        let bundled = if cfg!(debug_assertions) {
            Some(PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/scripts")))
        } else {
            std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join("scripts")))
        };
        Some(Self { bundled, root: crate::settings::data_dir()? })
    }

    pub fn user_dir(&self) -> PathBuf {
        self.root.join("scripts")
    }
    pub fn overrides_dir(&self) -> PathBuf {
        self.root.join("overrides")
    }
    fn backups_dir(&self) -> PathBuf {
        self.root.join("backups")
    }
    fn index_path(&self) -> PathBuf {
        self.root.join("library.json")
    }
    pub fn history_dir(&self) -> PathBuf {
        self.root.join("history")
    }
    pub fn temp_dir(&self) -> PathBuf {
        std::env::temp_dir().join("hema_scriptCenter")
    }

    /// Bundled scripts (with local overrides applied) first, then own ones.
    pub fn scan(&self) -> Vec<ScriptEntry> {
        let mut overrides: BTreeMap<String, ScriptEntry> = scripts::scan_dir(&self.overrides_dir(), Origin::Bundled)
            .into_iter()
            .map(|e| (file_key(&e.path), ScriptEntry { overridden: true, ..e }))
            .collect();
        let mut out: Vec<ScriptEntry> = self
            .bundled
            .as_deref()
            .map(|d| scripts::scan_dir(d, Origin::Bundled))
            .unwrap_or_default()
            .into_iter()
            .map(|b| overrides.remove(&file_key(&b.path)).unwrap_or(b))
            .collect();
        // Overrides whose original vanished in an update stay visible.
        out.extend(overrides.into_values());
        out.sort_by_key(|e| e.title.to_lowercase());
        out.extend(scripts::scan_dir(&self.user_dir(), Origin::User));
        out
    }

    /// Stable identity of an entry: "own/<file>" or "override/<file>".
    pub fn key(entry: &ScriptEntry) -> String {
        let kind = match entry.origin {
            Origin::User => "own",
            Origin::Bundled => "override",
        };
        format!("{kind}/{}", file_key(&entry.path))
    }

    /// Identity for the run history: "hema/<file>" or "own/<file>". A hema
    /// script and its local replacement share one history.
    pub fn item_key(entry: &ScriptEntry) -> String {
        let kind = match entry.origin {
            Origin::User => "own",
            Origin::Bundled => "hema",
        };
        format!("{kind}/{}", file_key(&entry.path))
    }

    /// The untouched bundled file behind an override.
    pub fn original_of(&self, entry: &ScriptEntry) -> Option<PathBuf> {
        let name = entry.path.file_name()?;
        let p = self.bundled.as_ref()?.join(name);
        (entry.overridden && p.is_file()).then_some(p)
    }

    pub fn load(&self, entry: &ScriptEntry) -> Result<(String, Encoding)> {
        let bytes = std::fs::read(&entry.path).with_context(|| format!("{}", entry.path.display()))?;
        Ok(decode(&bytes, entry.kind))
    }

    /// Writes the editor buffer to a temp file so unsaved changes can run.
    pub fn write_temp(&self, entry: &ScriptEntry, text: &str, enc: Encoding) -> Result<PathBuf> {
        let dir = self.temp_dir().join("edit");
        std::fs::create_dir_all(&dir)?;
        let name = entry.path.file_name().context("script without file name")?;
        let path = dir.join(name);
        std::fs::write(&path, encode_or_err(text, entry.kind, enc)?)?;
        Ok(path)
    }

    /// Replaces the script. Own scripts are overwritten in place; bundled
    /// hema scripts get a local override. The previous version is backed
    /// up first. Returns the path that now holds the script.
    pub fn save_replace(&self, entry: &ScriptEntry, text: &str, enc: Encoding) -> Result<PathBuf> {
        let bytes = encode_or_err(text, entry.kind, enc)?;
        self.replace_bytes(entry, &bytes)
    }

    fn replace_bytes(&self, entry: &ScriptEntry, bytes: &[u8]) -> Result<PathBuf> {
        let target = match entry.origin {
            Origin::User => entry.path.clone(),
            Origin::Bundled => {
                let name = entry.path.file_name().context("script without file name")?;
                self.overrides_dir().join(name)
            }
        };
        if target.is_file() {
            self.backup(&Library::key(entry), &target)?;
        }
        write_file(&target, bytes)?;
        self.touch(&Library::key(entry), Some(bytes));
        Ok(target)
    }

    /// Saves the buffer as a new own script titled `title`.
    pub fn save_copy(&self, kind: ScriptKind, title: &str, text: &str, enc: Encoding) -> Result<PathBuf> {
        let text = set_meta(text, kind, "title", title);
        let bytes = encode_or_err(&text, kind, enc)?;
        let path = unique_path(&self.user_dir(), &slug(title), ext(kind));
        write_file(&path, &bytes)?;
        self.touch(&format!("own/{}", file_key(&path)), Some(&bytes));
        Ok(path)
    }

    /// New own script from the hema template.
    pub fn create(&self, title: &str, kind: ScriptKind) -> Result<PathBuf> {
        let (template, enc) = match kind {
            ScriptKind::PowerShell => (TEMPLATE_PS1, Encoding::Utf8Bom),
            ScriptKind::Batch => (TEMPLATE_CMD, Encoding::Cp850),
        };
        self.save_copy(kind, title, template, enc)
    }

    /// Copies an existing .ps1/.bat/.cmd into the own scripts folder.
    pub fn import(&self, src: &Path) -> Result<PathBuf> {
        let kind = scripts::kind_of(src).context("only .ps1, .bat and .cmd files can be imported")?;
        let stem = src.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let bytes = std::fs::read(src).with_context(|| format!("{}", src.display()))?;
        let path = unique_path(&self.user_dir(), &slug(&stem), ext(kind));
        write_file(&path, &bytes)?;
        self.touch(&format!("own/{}", file_key(&path)), Some(&bytes));
        Ok(path)
    }

    /// Backups of an entry, newest first.
    pub fn backups(&self, entry: &ScriptEntry) -> Vec<Backup> {
        let dir = self.backups_dir().join(Library::key(entry));
        let mut out: Vec<Backup> = std::fs::read_dir(dir)
            .map(|rd| {
                rd.flatten()
                    .filter_map(|e| {
                        let path = e.path();
                        let taken_ms = path.file_stem()?.to_str()?.parse().ok()?;
                        Some(Backup { path, taken_ms })
                    })
                    .collect()
            })
            .unwrap_or_default();
        out.sort_by_key(|b| std::cmp::Reverse(b.taken_ms));
        out
    }

    /// Restores a backup; the current version is backed up before.
    pub fn restore_backup(&self, entry: &ScriptEntry, backup: &Backup) -> Result<PathBuf> {
        let bytes = std::fs::read(&backup.path)?;
        self.replace_bytes(entry, &bytes)
    }

    /// Drops the local override of a bundled script (backed up first) —
    /// the hema original is active again. Returns the original's path.
    pub fn restore_original(&self, entry: &ScriptEntry) -> Result<PathBuf> {
        anyhow::ensure!(entry.overridden, "not a replaced hema script");
        let key = Library::key(entry);
        self.backup(&key, &entry.path)?;
        std::fs::remove_file(&entry.path)?;
        self.touch(&key, None);
        self.original_of(entry).context("original hema script no longer exists")
    }

    fn backup(&self, key: &str, current: &Path) -> Result<()> {
        let dir = self.backups_dir().join(key);
        std::fs::create_dir_all(&dir)?;
        let ext = current.extension().and_then(|e| e.to_str()).unwrap_or("txt");
        let mut ms = now_ms();
        // Two saves within one millisecond must not overwrite each other.
        while dir.join(format!("{ms}.{ext}")).exists() {
            ms += 1;
        }
        std::fs::copy(current, dir.join(format!("{ms}.{ext}"))).context("backup failed")?;
        let mut all: Vec<_> = std::fs::read_dir(&dir)?.flatten().map(|e| e.path()).collect();
        all.sort();
        while all.len() > BACKUPS_KEPT {
            let _ = std::fs::remove_file(all.remove(0));
        }
        Ok(())
    }

    pub fn index(&self) -> SyncIndex {
        std::fs::read_to_string(self.index_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    /// Records a local change in the sync index; `None` = deleted.
    fn touch(&self, key: &str, bytes: Option<&[u8]>) {
        let mut index = self.index();
        index.schema_version = 1;
        let (kind, file) = key.split_once('/').unwrap_or(("own", key));
        let entry = index.entries.entry(key.to_string()).or_default();
        entry.kind = kind.to_string();
        entry.file = file.to_string();
        entry.updated_at = (now_ms() / 1000) as u64;
        entry.deleted = bytes.is_none();
        entry.hash = bytes.map(content_hash).unwrap_or_default();
        if let Err(e) = hema_ui::storage::write_json(&self.index_path(), &index) {
            crate::settings::log(&format!("sync index write failed: {e:#}"));
        }
    }
}

fn encode_or_err(text: &str, kind: ScriptKind, enc: Encoding) -> Result<Vec<u8>> {
    encode(text, kind, enc).map_err(|c| anyhow::anyhow!(UnencodableChar(c)))
}

/// The character cannot be stored in the file's codepage (cp850).
#[derive(Debug)]
pub struct UnencodableChar(pub char);

impl std::fmt::Display for UnencodableChar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "character {:?} cannot be stored in this batch file (cp850)", self.0)
    }
}

impl std::error::Error for UnencodableChar {}

fn write_file(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Write-then-rename: a crash mid-save never leaves a half script.
    let tmp = path.with_extension("tmp-save");
    std::fs::write(&tmp, bytes).with_context(|| format!("{}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("{}", path.display()))?;
    Ok(())
}

fn file_key(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn ext(kind: ScriptKind) -> &'static str {
    match kind {
        ScriptKind::PowerShell => "ps1",
        ScriptKind::Batch => "cmd",
    }
}

/// File-system safe name: "Drucker prüfen!" -> "drucker-pruefen".
pub fn slug(title: &str) -> String {
    let mut out = String::new();
    for c in title.trim().to_lowercase().chars() {
        match c {
            'ä' => out.push_str("ae"),
            'ö' => out.push_str("oe"),
            'ü' => out.push_str("ue"),
            'ß' => out.push_str("ss"),
            c if c.is_ascii_alphanumeric() => out.push(c),
            _ if !out.ends_with('-') => out.push('-'),
            _ => {}
        }
    }
    let s: String = out.trim_matches('-').chars().take(60).collect();
    if s.is_empty() { "script".into() } else { s }
}

fn unique_path(dir: &Path, stem: &str, ext: &str) -> PathBuf {
    let mut path = dir.join(format!("{stem}.{ext}"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{stem}-{n}.{ext}"));
        n += 1;
    }
    path
}

/// Sets (or inserts) a `hema-<key>:` metadata line.
pub fn set_meta(text: &str, kind: ScriptKind, key: &str, value: &str) -> String {
    let marker = format!("hema-{key}:");
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    for line in lines.iter_mut().take(40) {
        if let Some(pos) = line.find(&marker)
            && matches!(line[..pos].trim().to_ascii_lowercase().as_str(), "#" | "::" | "rem")
        {
            *line = format!("{}{marker} {value}", &line[..pos]);
            return lines.join("\n") + if text.ends_with('\n') { "\n" } else { "" };
        }
    }
    let prefix = match kind {
        ScriptKind::PowerShell => "#",
        ScriptKind::Batch => "::",
    };
    let at = usize::from(
        kind == ScriptKind::Batch && lines.first().is_some_and(|l| l.trim().to_lowercase().starts_with("@echo")),
    );
    lines.insert(at, format!("{prefix} {marker} {value}"));
    lines.join("\n") + "\n"
}

const TEMPLATE_PS1: &str = "\
# hema-title: Neues Script
# hema-description: Was macht dieses Script?
# hema-category: Eigene
# hema-admin: false
# hema-param: Name | Beschreibung des Werts | Standardwert

param(
    [string]$Name = 'Standardwert'
)

Write-Output \"Hallo $Name\"
";

const TEMPLATE_CMD: &str = "\
@echo off
:: hema-title: Neues Script
:: hema-description: Was macht dieses Script?
:: hema-category: Eigene
:: hema-admin: false
:: hema-param: Name | Beschreibung des Werts | Standardwert

echo Hallo %~1
";

#[cfg(test)]
mod tests {
    use super::*;

    fn lib() -> (tempfile::TempDir, Library) {
        let t = tempfile::tempdir().unwrap();
        let bundled = t.path().join("bundled");
        std::fs::create_dir_all(&bundled).unwrap();
        std::fs::write(bundled.join("net.ps1"), "# hema-title: Netz\nWrite-Output 'a'\n").unwrap();
        let lib = Library { bundled: Some(bundled), root: t.path().join("data") };
        (t, lib)
    }

    fn find<'a>(all: &'a [ScriptEntry], title: &str) -> &'a ScriptEntry {
        all.iter().find(|e| e.title == title).unwrap()
    }

    #[test]
    fn ps1_is_saved_with_bom_and_crlf() {
        let bytes = encode("Write-Output 'ü'\nx", ScriptKind::PowerShell, Encoding::Utf8).unwrap();
        assert!(bytes.starts_with(UTF8_BOM));
        assert_eq!(&bytes[3..], "Write-Output 'ü'\r\nx".as_bytes());
        let (text, enc) = decode(&bytes, ScriptKind::PowerShell);
        assert_eq!((text.as_str(), enc), ("Write-Output 'ü'\nx", Encoding::Utf8Bom));
    }

    #[test]
    fn batch_keeps_cp850_and_never_gets_a_bom() {
        let (text, enc) = decode(b"echo Gr\x81sse\r\n", ScriptKind::Batch);
        assert_eq!((text.as_str(), enc), ("echo Grüsse\n", Encoding::Cp850));
        assert_eq!(encode(&text, ScriptKind::Batch, enc).unwrap(), b"echo Gr\x81sse\r\n");
        assert!(encode("€", ScriptKind::Batch, Encoding::Cp850).is_err());
        assert!(!encode("echo", ScriptKind::Batch, Encoding::Utf8Bom).unwrap().starts_with(UTF8_BOM));
    }

    #[test]
    fn ansi_powershell_is_decoded_as_cp1252() {
        let (text, enc) = decode(b"Write-Output 'Gr\xfcsse \x80'", ScriptKind::PowerShell);
        assert_eq!((text.as_str(), enc), ("Write-Output 'Grüsse €'", Encoding::Cp1252));
    }

    #[test]
    fn replacing_hema_script_creates_override_and_restores_original() {
        let (_t, lib) = lib();
        let all = lib.scan();
        let net = find(&all, "Netz").clone();
        let original = net.path.clone();

        let saved = lib.save_replace(&net, "# hema-title: Netz\nWrite-Output 'b'\n", Encoding::Utf8).unwrap();
        assert!(saved.starts_with(lib.overrides_dir()));
        assert!(std::fs::read_to_string(&original).unwrap().contains("'a'"), "original untouched");

        let all = lib.scan();
        assert_eq!(all.len(), 1, "override shadows the original");
        let over = find(&all, "Netz").clone();
        assert!(over.overridden && over.path == saved);
        assert_eq!(lib.original_of(&over), Some(original.clone()));

        assert_eq!(lib.restore_original(&over).unwrap(), original);
        let all = lib.scan();
        assert!(!find(&all, "Netz").overridden);
        assert_eq!(lib.backups(&over).len(), 1, "override was backed up before removal");
        assert!(lib.index().entries["override/net.ps1"].deleted);
    }

    #[test]
    fn copy_gets_new_title_and_unique_name() {
        let (_t, lib) = lib();
        let net = find(&lib.scan(), "Netz").clone();
        let (text, enc) = lib.load(&net).unwrap();
        let a = lib.save_copy(net.kind, "Netz für Kunde", &text, enc).unwrap();
        let b = lib.save_copy(net.kind, "Netz für Kunde", &text, enc).unwrap();
        assert_eq!(a.file_name().unwrap(), "netz-fuer-kunde.ps1");
        assert_eq!(b.file_name().unwrap(), "netz-fuer-kunde-2.ps1");
        let all = lib.scan();
        assert_eq!(all.iter().filter(|e| e.title == "Netz für Kunde").count(), 2);
        assert!(all.iter().any(|e| e.title == "Netz" && e.origin == Origin::Bundled));
    }

    #[test]
    fn backups_keep_last_five_and_restore() {
        let (_t, lib) = lib();
        let path = lib.create("Mein Test", ScriptKind::PowerShell).unwrap();
        let mine = find(&lib.scan(), "Mein Test").clone();
        assert_eq!(mine.path, path);
        for i in 0..7 {
            lib.save_replace(&mine, &format!("# hema-title: Mein Test\nWrite-Output {i}\n"), Encoding::Utf8Bom)
                .unwrap();
        }
        let backups = lib.backups(&mine);
        assert_eq!(backups.len(), BACKUPS_KEPT);
        // Newest backup = version before the last save (i = 5).
        lib.restore_backup(&mine, &backups[0]).unwrap();
        let (text, _) = lib.load(&mine).unwrap();
        assert!(text.contains("Write-Output 5"), "{text}");
    }

    #[test]
    fn sync_index_tracks_pending_changes() {
        let (_t, lib) = lib();
        lib.create("Sync", ScriptKind::Batch).unwrap();
        let entry = &lib.index().entries["own/sync.cmd"];
        assert_eq!(entry.kind, "own");
        assert!(!entry.hash.is_empty() && entry.pending() && !entry.deleted);
    }

    #[test]
    fn template_scripts_parse_with_params() {
        let (_t, lib) = lib();
        lib.create("Vorlage PS", ScriptKind::PowerShell).unwrap();
        lib.create("Vorlage CMD", ScriptKind::Batch).unwrap();
        let all = lib.scan();
        for title in ["Vorlage PS", "Vorlage CMD"] {
            let e = find(&all, title);
            assert_eq!(e.params.len(), 1, "{title}");
            assert_eq!(e.params[0].name, "Name");
            assert_eq!(e.category, "Eigene");
        }
    }

    #[test]
    fn import_copies_into_own_folder() {
        let (t, lib) = lib();
        let src = t.path().join("Mein Script.bat");
        std::fs::write(&src, "@echo off\necho hi\n").unwrap();
        let p = lib.import(&src).unwrap();
        assert_eq!(p, lib.user_dir().join("mein-script.cmd"));
        assert!(lib.import(&t.path().join("x.txt")).is_err());
    }

    #[test]
    fn set_meta_replaces_or_inserts() {
        let ps = set_meta("# hema-title: Alt\nWrite-Output 1\n", ScriptKind::PowerShell, "title", "Neu");
        assert_eq!(ps, "# hema-title: Neu\nWrite-Output 1\n");
        let bat = set_meta("@echo off\necho 1\n", ScriptKind::Batch, "title", "Neu");
        assert_eq!(bat, "@echo off\n:: hema-title: Neu\necho 1\n");
    }

    #[test]
    fn slug_is_filesystem_safe() {
        assert_eq!(slug("Drucker prüfen!"), "drucker-pruefen");
        assert_eq!(slug("  ../..\\x  "), "x");
        assert_eq!(slug("???"), "script");
    }
}
