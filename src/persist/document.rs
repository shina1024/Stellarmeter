use super::Change;
use anyhow::{Result, ensure};
use windows::{
    Win32::Globalization::{CP_ACP, WC_NO_BEST_FIT_CHARS, WideCharToMultiByte},
    core::{BOOL, PCSTR},
};

pub(super) fn edit(original: &[u8], changes: &[Change]) -> Result<Vec<u8>> {
    let mut text = crate::ini::decode(original)?;
    ensure!(!text.contains('\0'), "not an INI text file");
    for change in changes {
        apply(&mut text, change);
    }
    encode(original, text)
}

pub(super) fn replace_section(
    original: &[u8],
    section: &str,
    entries: &[(String, String)],
) -> Result<Vec<u8>> {
    let text = crate::ini::decode(original)?;
    ensure!(!text.contains('\0'), "not an INI text file");
    ensure!(
        !section.is_empty() && !section.contains(['[', ']', '\r', '\n', '\0']),
        "invalid INI section"
    );
    for (key, value) in entries {
        ensure!(
            !key.is_empty()
                && !key.starts_with(['[', ';'])
                && !key.contains(['=', '\r', '\n', '\0']),
            "invalid INI key"
        );
        ensure!(!value.contains(['\r', '\n', '\0']), "invalid INI value");
    }
    let mut output = String::new();
    let mut offset = 0;
    let mut skipping = false;
    while offset < text.len() {
        let rest = &text[offset..];
        let end = offset + rest.find(['\r', '\n']).unwrap_or(rest.len());
        let mut next = end;
        if text.as_bytes().get(next) == Some(&b'\r') {
            next += 1;
        }
        if text.as_bytes().get(next) == Some(&b'\n') {
            next += 1;
        }
        let line = text[offset..end].trim();
        if let Some(name) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            skipping = name.trim().eq_ignore_ascii_case(section);
        }
        if !skipping {
            output.push_str(&text[offset..next]);
        }
        offset = next;
    }
    if !output.is_empty() {
        if !output.ends_with(['\r', '\n']) {
            output.push_str("\r\n");
        }
        if !output.ends_with("\r\n\r\n") && !output.ends_with("\n\n") {
            output.push_str("\r\n");
        }
    }
    output.push_str(&format!("[{section}]\r\n"));
    for (key, value) in entries {
        output.push_str(&format!("{key}={value}\r\n"));
    }
    encode(original, output)
}

fn encode(original: &[u8], mut text: String) -> Result<Vec<u8>> {
    if original.starts_with(&[0xff, 0xfe]) {
        return Ok(std::iter::once(0xfeff)
            .chain(text.encode_utf16())
            .flat_map(u16::to_le_bytes)
            .collect());
    }
    if original.starts_with(&[0xef, 0xbb, 0xbf]) {
        text.insert(0, '\u{feff}');
    } else if std::str::from_utf8(original).is_err() {
        return ansi(&text, CP_ACP);
    }
    Ok(text.into_bytes())
}

pub(super) fn ansi(text: &str, page: u32) -> Result<Vec<u8>> {
    let units: Vec<_> = text.encode_utf16().collect();
    ensure!(
        units.len() <= i32::MAX as usize / 4,
        "text too large for Windows"
    );
    let mut bytes = vec![0; units.len() * 4];
    let mut substituted = BOOL::default();
    // SAFETY: Input and output lengths fit Win32 signed counts. Both slices and
    // the substitution flag remain valid, and the buffers do not overlap.
    let count = unsafe {
        WideCharToMultiByte(
            page,
            WC_NO_BEST_FIT_CHARS,
            &units,
            Some(&mut bytes),
            PCSTR::null(),
            Some(&mut substituted),
        )
    };
    ensure!(
        count > 0 && !substituted.as_bool(),
        "value cannot be represented in the original ANSI encoding"
    );
    bytes.truncate(count as usize);
    Ok(bytes)
}

fn apply(text: &mut String, change: &Change) {
    let mut offset = 0;
    let mut insert = None;
    while offset < text.len() {
        let rest = &text[offset..];
        let end = offset + rest.find(['\r', '\n']).unwrap_or(rest.len());
        let mut next = end;
        if text.as_bytes().get(next) == Some(&b'\r') {
            next += 1;
        }
        if text.as_bytes().get(next) == Some(&b'\n') {
            next += 1;
        }
        let raw = &text[offset..end];
        let line = raw.trim();
        if let Some(name) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            if insert.is_some() {
                break;
            }
            if name.trim().eq_ignore_ascii_case(&change.section) {
                insert = Some(next);
            }
        } else if insert.is_some() && !line.is_empty() {
            if let Some((key, _)) = raw.split_once('=')
                && key.trim().eq_ignore_ascii_case(&change.key)
            {
                let from = offset + key.len() + 1;
                text.replace_range(from..next, &format!("{}\r\n", change.value));
                return;
            }
            insert = Some(next);
        }
        offset = next;
    }
    let entry = format!("{}={}\r\n", change.key, change.value);
    if let Some(at) = insert {
        let needs_newline = !text[..at].ends_with(['\n', '\r']);
        text.insert_str(at, &entry);
        if needs_newline {
            text.insert_str(at, "\r\n");
        }
    } else {
        if !text.is_empty() {
            let before_end = text
                .strip_suffix("\r\n")
                .or_else(|| text.strip_suffix(['\n', '\r']));
            match before_end {
                None => text.push_str("\r\n\r\n"),
                Some(before) if !before.ends_with(['\n', '\r']) => text.push_str("\r\n"),
                _ => {}
            }
        }
        text.push_str(&format!("[{}]\r\n{entry}", change.section));
    }
}
