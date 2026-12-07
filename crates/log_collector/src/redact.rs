//! Best-effort redaction of personal data in collected text files.
//!
//! Replaces: the Windows user and computer name, `C:\Users\<name>` profile
//! paths, e-mail addresses, MAC addresses and public IPv4 addresses.
//! Private/diagnostic ranges stay visible (192.168.x, 10.x, 172.16-31.x,
//! 127.x, 169.254.x) — supporters need them. This is a best effort, not a
//! guarantee: it cannot know customer names written into free text.

/// Case-insensitive literal replace, boundary-aware for ASCII needles.
fn replace_ci(text: &str, needle: &str, replacement: &str) -> String {
    if needle.len() < 3 {
        return text.to_string();
    }
    let hay = text.to_lowercase();
    let needle = needle.to_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut pos = 0usize;
    let mut search = 0usize;
    while let Some(found) = hay[search..].find(&needle) {
        let at = search + found;
        // Byte positions must align with the original text. They do for
        // ASCII/Latin-1 content, which is all we redact; otherwise skip.
        if !text.is_char_boundary(at) || !text.is_char_boundary(at + needle.len()) {
            search = at + needle.len();
            continue;
        }
        out.push_str(&text[pos..at]);
        out.push_str(replacement);
        pos = at + needle.len();
        search = pos;
    }
    out.push_str(&text[pos..]);
    out
}

/// Scans ASCII patterns with a matcher. `scan(byte_slice, pos)` returns
/// `(end, is_match)` for a candidate starting at `pos`.
fn scan_patterns(text: &str, start: impl Fn(u8) -> bool, end_char: impl Fn(u8) -> bool, scan: impl Fn(&[u8], usize) -> usize) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut hits = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if start(bytes[i]) && (i == 0 || end_char(bytes[i - 1])) {
            let end = scan(bytes, i);
            if end > i && text.is_char_boundary(end) {
                hits.push((i, end));
                i = end;
                continue;
            }
        }
        i += 1;
    }
    hits
}

fn apply_hits(text: &str, hits: &[(usize, usize)], replacement: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut pos = 0;
    for &(a, b) in hits {
        out.push_str(&text[pos..a]);
        out.push_str(replacement);
        pos = b;
    }
    out.push_str(&text[pos..]);
    out
}

// ---------------------------------------------------------------- ipv4

/// Parses an IPv4 literal starting at `pos`; returns its end and octets.
fn ipv4_at(bytes: &[u8], pos: usize) -> Option<(usize, [u8; 4])> {
    let mut octets = [0u8; 4];
    let mut i = pos;
    for (n, oct) in octets.iter_mut().enumerate() {
        let start = i;
        let mut val: u32 = 0;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            val = val * 10 + u32::from(bytes[i] - b'0');
            if val > 255 {
                return None;
            }
            i += 1;
        }
        if i == start {
            return None;
        }
        *oct = val as u8;
        if n < 3 {
            if bytes.get(i) != Some(&b'.') {
                return None;
            }
            i += 1;
        }
    }
    // Not part of a longer digit/letter run.
    if bytes.get(i).is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'.') {
        return None;
    }
    Some((i, octets))
}

/// Private/diagnostic ranges supporters need for analysis.
fn ip_is_private(o: [u8; 4]) -> bool {
    o[0] == 10
        || o[0] == 127
        || o[0] == 0
        || (o[0] == 172 && (16..=31).contains(&o[1]))
        || (o[0] == 192 && o[1] == 168)
        || (o[0] == 169 && o[1] == 254)
        // CGNAT and documentation ranges can't identify the customer either.
        || (o[0] == 100 && (64..=127).contains(&o[1]))
        || o[0] == 255
}

fn redact_public_ipv4(text: &str) -> String {
    let hits = scan_patterns(
        text,
        |b| b.is_ascii_digit(),
        |b| !b.is_ascii_alphanumeric() && b != b'.',
        |bytes, pos| ipv4_at(bytes, pos).filter(|(_, o)| !ip_is_private(*o)).map(|(end, _)| end).unwrap_or(pos),
    );
    apply_hits(text, &hits, "x.x.x.x")
}

// ------------------------------------------------------------------ mac

fn mac_at(bytes: &[u8], pos: usize) -> Option<usize> {
    let hex2 = |i: usize| i + 1 < bytes.len() && bytes[i].is_ascii_hexdigit() && bytes[i + 1].is_ascii_hexdigit();
    if !hex2(pos) {
        return None;
    }
    let sep = *bytes.get(pos + 2)?;
    if sep != b':' && sep != b'-' {
        return None;
    }
    let mut i = pos + 3;
    for _ in 0..5 {
        if !hex2(i) {
            return None;
        }
        i += 2;
        if i != pos + 17 && bytes.get(i) != Some(&sep) {
            return None;
        }
        if i < pos + 17 {
            i += 1;
        }
    }
    if pos + 17 != i {
        return None;
    }
    // A seventh group or a leading one means it's something else (a GUID…).
    if bytes.get(i).is_some_and(|b| b.is_ascii_hexdigit() || *b == sep) {
        return None;
    }
    Some(i)
}

fn redact_macs(text: &str) -> String {
    let hits = scan_patterns(
        text,
        |b| b.is_ascii_hexdigit(),
        |b| !b.is_ascii_hexdigit() && b != b':' && b != b'-',
        |bytes, pos| mac_at(bytes, pos).unwrap_or(pos),
    );
    apply_hits(text, &hits, "xx-xx-xx-xx-xx-xx")
}

// ---------------------------------------------------------------- email

fn email_end(bytes: &[u8], pos: usize) -> usize {
    // pos points at the first local-part char; find the local part start by
    // the caller. Scan forward: local@domain.tld
    let local_ok = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'%' | b'+' | b'-');
    let mut i = pos;
    while i < bytes.len() && local_ok(bytes[i]) {
        i += 1;
    }
    if i == pos || bytes.get(i) != Some(&b'@') {
        return pos;
    }
    i += 1;
    let dom_start = i;
    let dom_ok = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-');
    while i < bytes.len() && dom_ok(bytes[i]) {
        i += 1;
    }
    let dom = &bytes[dom_start..i];
    // Needs a dot with at least 2 letters at the end (the TLD).
    let Some(dot) = dom.iter().rposition(|&b| b == b'.') else { return pos };
    let tld = &dom[dot + 1..];
    if tld.len() < 2 || !tld.iter().all(|b| b.is_ascii_alphabetic()) {
        return pos;
    }
    dom_start + dot + 1 + tld.len()
}

fn redact_emails(text: &str) -> String {
    let hits = scan_patterns(
        text,
        |b| b.is_ascii_alphanumeric(),
        |b| !b.is_ascii_alphanumeric() && !matches!(b, b'.' | b'_' | b'%' | b'+' | b'-' | b'@'),
        email_end,
    );
    apply_hits(text, &hits, "x@x.x")
}

// ---------------------------------------------------------------- paths

fn redact_user_profiles(text: &str) -> String {
    let mut out = text.to_string();
    for prefix in ["c:\\users\\", "/users/"] {
        let mut result = String::with_capacity(out.len());
        let mut rest = out.as_str();
        loop {
            let lower = rest.to_lowercase();
            let Some(found) = lower.find(prefix) else {
                result.push_str(rest);
                break;
            };
            let start = found + prefix.len();
            if !rest.is_char_boundary(found) || !rest.is_char_boundary(start) {
                result.push_str(rest);
                break;
            }
            result.push_str(&rest[..start]);
            let tail = &rest[start..];
            // Folder names may contain spaces ("Kunde Meier") — scan to the
            // next path separator or hard delimiter. Eating a few extra
            // words after a bare mention is acceptable over-redaction.
            let end = tail
                .char_indices()
                .find(|(_, c)| matches!(c, '\\' | '/' | '\r' | '\n' | '"' | '\'' | '|' | '<' | '>' | '\t'))
                .map(|(i, _)| i)
                .unwrap_or(tail.len())
                .min(tail.len());
            let end = tail[..end].trim_end().len();
            // A missing/one-char folder name is no real profile path —
            // stop scanning this prefix rather than risking wrong cuts.
            if end < 2 {
                result.push_str(tail);
                break;
            }
            result.push('x');
            rest = &tail[end..];
        }
        out = result;
    }
    out
}

// ----------------------------------------------------------------- main

/// Redacts personal data in `text`. Names come from the environment of the
/// machine the package was collected on (user + computer name).
pub fn redact(text: &str, user: &str, computer: &str) -> String {
    let mut out = text.to_string();
    out = redact_user_profiles(&out);
    // Longer name first: when one name is a prefix of the other (user
    // "matth" in computer "MATTH-PC"), the short one must not eat into it.
    let mut names: Vec<&str> = [user, computer].into_iter().filter(|n| !n.is_empty()).collect();
    names.sort_by_key(|n| std::cmp::Reverse(n.len()));
    for name in names {
        out = replace_ci(&out, name, "x");
    }
    out = redact_emails(&out);
    out = redact_macs(&out);
    redact_public_ipv4(&out)
}

/// Applies redaction to a UTF-8 text file's bytes; non-UTF-8 input is
/// returned unchanged (better leak-free garbage than corrupt data).
pub fn redact_bytes(bytes: &[u8], user: &str, computer: &str) -> Vec<u8> {
    match std::str::from_utf8(bytes) {
        Ok(text) => redact(text, user, computer).into_bytes(),
        Err(_) => bytes.to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_names_case_insensitively() {
        let out = redact("Matth logged in on MATTH-PC, user matth", "Matth", "MATTH-PC");
        assert_eq!(out, "x logged in on x, user x");
    }

    #[test]
    fn replaces_profile_paths() {
        let out = redact("file in C:\\Users\\Kunde Meier\\Documents and c:\\users\\admin\\x.txt", "u", "c");
        assert!(out.contains("C:\\Users\\x\\Documents"), "{out}");
        assert!(out.contains("c:\\users\\x\\x.txt"), "{out}");
    }

    #[test]
    fn replaces_emails_and_macs() {
        let out = redact("mail kunde.meier@example-shop.ch or support@hema.ch, mac 3C-EF-A5-B5-55-17 / a0:b5:49:48:23:a0", "u", "c");
        assert!(!out.contains("hema.ch") && !out.contains("example-shop.ch"), "{out}");
        assert!(!out.contains("3C-EF-A5") && !out.contains("a0:b5:49"), "{out}");
        assert!(out.contains("x@x.x") && out.contains("xx-xx-xx-xx-xx-xx"), "{out}");
    }

    #[test]
    fn keeps_private_ips_redacts_public() {
        let out = redact(
            "gw 192.168.1.1 dns 8.8.8.8 apipa 169.254.1.5 lan 10.0.0.5 vpn 172.16.3.3 loop 127.0.0.1 pub 203.0.113.9 wan 85.195.200.1",
            "u",
            "c",
        );
        assert!(out.contains("192.168.1.1") && out.contains("10.0.0.5") && out.contains("172.16.3.3"), "{out}");
        assert!(out.contains("169.254.1.5") && out.contains("127.0.0.1"), "{out}");
        assert!(!out.contains("8.8.8.8") && !out.contains("85.195.200.1"), "{out}");
        // 203.0.113.x is a documentation range, redacted like any non-private one.
        assert!(!out.contains("203.0.113.9"), "{out}");
    }

    #[test]
    fn no_false_positives() {
        let keep = "version 1.2.3.4.5 time 12:30:45 guid d7e58a4c-8c78-4b7f-b428-9e5b4290b182 file a.b mailto noone";
        assert_eq!(redact(keep, "u", "c"), keep);
    }

    #[test]
    fn umlaut_names_are_redacted() {
        let out = redact("Benutzer Müller-Meier angemeldet", "Müller-Meier", "c");
        assert!(!out.contains("Müller"), "{out}");
    }

    #[test]
    fn handles_realistic_ipconfig_fragment() {
        let fragment = "   Hostname . . . . . . . . . . . . : TESTPC\n   IPv4-Adresse . . . . . : 192.168.1.111(Bevorzugt)\n   DNS-Server . . . . . : 192.168.1.2\n                                       8.8.8.8\n   Physische Adresse . . : 3C-EF-A5-B5-55-17";
        let out = redact(fragment, "Matth", "TESTPC");
        assert!(out.contains("192.168.1.111") && out.contains("192.168.1.2"), "{out}");
        assert!(!out.contains("8.8.8.8") && !out.contains("3C-EF-A5") && !out.contains("TESTPC"), "{out}");
    }
}
