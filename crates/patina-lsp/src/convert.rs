//! The compiler's values as the protocol says them: file URIs, diagnostics (spec
//! C-L6: the help joins the message, labels are related information, the code is
//! `P0xxx`), a fix as a workspace edit, and a formatted file as the one edit that
//! changes what differs.

use std::path::{Path, PathBuf};

use patina_sema::{Diagnostic, Fix, Severity};
use patina_syntax::TextRange;
use serde_json::{Value, json};

use crate::text::{Encoding, Lines};

/// A `file://` URI for `path`: each byte outside the unreserved set and `/` is
/// written `%XX` (RFC 3986), as editors write them.
pub fn path_to_uri(path: &Path) -> String {
    let mut s = path.to_string_lossy().replace('\\', "/");
    // `C:/x` on Windows is `/C:/x` in a URI.
    if !s.starts_with('/') {
        s.insert(0, '/');
    }
    let mut out = String::from("file://");
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                out.push(b as char)
            }
            // A drive's colon stays as editors send it.
            b':' => out.push(':'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// The path of a `file://` URI; `None` for any other scheme (an unsaved buffer).
pub fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    // A host before the path (`file://server/share`) is not a local file.
    let rest = if rest.starts_with('/') {
        rest
    } else {
        return None;
    };
    let mut bytes = Vec::with_capacity(rest.len());
    let raw = rest.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        let hex = raw
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (raw[i], hex) {
            (b'%', Some(b)) => {
                bytes.push(b);
                i += 3;
            }
            (b, _) => {
                bytes.push(b);
                i += 1;
            }
        }
    }
    let mut s = String::from_utf8(bytes).ok()?;
    // `/C:/x` is `C:/x` on Windows.
    if cfg!(windows) && s.len() > 2 && s.as_bytes()[2] == b':' {
        s.remove(0);
    }
    Some(PathBuf::from(s))
}

/// One diagnostic. `text_for` gives the URI and text of another file of the mod,
/// by the path the mod names it with.
pub fn diagnostic(
    d: &Diagnostic,
    lines: &Lines<'_>,
    enc: Encoding,
    uri: &str,
    _text_for: &mut dyn FnMut(&str) -> Option<(String, String)>,
) -> Value {
    let mut message = d.message.clone();
    if let Some(help) = &d.help {
        message.push_str("\nhelp: ");
        message.push_str(help);
    }
    // A note in a file named: said in words, with the file.
    for (file, _, said) in &d.elsewhere {
        message.push_str(&format!("\nnote: {said} ({file})"));
    }
    let mut v = json!({
        "range": lines.range_json(d.range, enc),
        "severity": match d.severity {
            Severity::Error => 1,
            Severity::Warning => 2,
        },
        "code": d.code,
        "source": "patina",
        "message": message,
    });
    if !d.labels.is_empty() {
        // A label is in the diagnostic's own file.
        v["relatedInformation"] = Value::Array(
            d.labels
                .iter()
                .map(|(r, said)| {
                    json!({
                        "location": { "uri": uri, "range": lines.range_json(*r, enc) },
                        "message": said,
                    })
                })
                .collect(),
        );
    }
    v
}

/// A fix as a `WorkspaceEdit`: its edits by file, each file's in its own
/// positions. `None` when a file it edits can't be read.
pub fn workspace_edit(
    fix: &Fix,
    uri: &str,
    text: &str,
    enc: Encoding,
    text_for: &mut dyn FnMut(&str) -> Option<(String, String)>,
) -> Option<Value> {
    let mut changes = serde_json::Map::new();
    for e in &fix.edits {
        let (file_uri, edit) = match &e.file {
            None => (
                uri.to_string(),
                text_edit(&Lines::new(text), e.range, &e.insert, enc),
            ),
            Some(f) => {
                let (u, t) = text_for(f)?;
                let edit = text_edit(&Lines::new(&t), e.range, &e.insert, enc);
                (u, edit)
            }
        };
        changes
            .entry(file_uri)
            .or_insert_with(|| Value::Array(Vec::new()))
            .as_array_mut()?
            .push(edit);
    }
    Some(json!({ "changes": changes }))
}

fn text_edit(lines: &Lines<'_>, range: TextRange, insert: &str, enc: Encoding) -> Value {
    json!({ "range": lines.range_json(range, enc), "newText": insert })
}

/// The edits that turn `old` into `new`: none when they are the same, else one edit
/// over the stretch between what they share at the start and at the end, so the
/// editor keeps the cursor and the undo step small.
pub fn whole_edit(old: &str, new: &str, enc: Encoding) -> Value {
    if old == new {
        return json!([]);
    }
    let prefix = old
        .char_indices()
        .zip(new.chars())
        .find(|((_, a), b)| a != b)
        .map_or(old.len().min(new.len()), |((i, _), _)| i);
    let mut suffix = 0;
    for (a, b) in old[prefix..].chars().rev().zip(new[prefix..].chars().rev()) {
        if a != b {
            break;
        }
        suffix += a.len_utf8();
    }
    let suffix = suffix.min(old.len() - prefix).min(new.len() - prefix);
    let lines = Lines::new(old);
    let range = TextRange::new(prefix as u32, (old.len() - suffix) as u32);
    json!([text_edit(
        &lines,
        range,
        &new[prefix..new.len() - suffix],
        enc
    )])
}

#[cfg(test)]
#[path = "../tests/src/convert_test.rs"]
mod tests;
