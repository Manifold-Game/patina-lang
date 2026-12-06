//! The core names no host's game: a guard that Manifold's words stay out of the core
//! crates' code (the agnostic-core proposal, stage 4).
//!
//! Patina's core (`patina-syntax`, `-host`, `-sema`, `-ir`, `-wasm`, `-interp`,
//! `-backend`, `-db` and `-lsp`) knows a host only through its profile and its
//! plug-ins. Every place its code still names one of Manifold's words is counted,
//! by crate and word, against an exact allowlist (`game_words.allow`, beside this
//! file) that may only shrink: a new place fails, and so does a place removed
//! without lowering the list. `PATINA_REGEN_GAME_WORDS=1` writes the counts found,
//! and refuses to raise one.
//!
//! # What counts
//!
//! Only code in `src/` counts: comments and doc comments are prose, and may say
//! what Manifold does. In code, a word counts where it is
//!
//! - **a string literal that is the word** (`"block"`, `"items"`), or **one of
//!   Manifold's host targets** (`"guest:spawn"`, any literal starting `guest:`,
//!   counted under `guest:`);
//! - **a segment of an identifier**: `is_block` and `block_property` (snake case),
//!   `BlockSig` and `ThisBlock` (camel case), `BLOCK_STATES` (screaming case), each
//!   split into its words, lowercased. A plural (`blocks`) counts as its word.
//!
//! A message that uses a word in its prose (`"a block's events stay on the
//! server"`) is no literal that *is* the word, and doesn't count: a message's
//! words are its rule's, and move with it.
//!
//! The rules are lexical, so a word the core also uses in a sense of its own counts
//! in that sense too: `block` is also a code block (`Block` in the syntax tree),
//! `item` a declaration or a list's element, `component` a wasm component, `server`
//! and `request` the language server's. Those counts overstate the debt; new code
//! of the core's own spells its sense distinctly (`body`, `decl`, `element`)
//! rather than raise the list.
//!
//! # The words
//!
//! Manifold's profile words (`patina-manifold/prelude/surface.json`): its kinds,
//! modifiers, sides, receivers and host forms ([`WORDS`]). Left out, each for a
//! reason:
//!
//! - `entity` and `holder`: the core's own neutral nouns for a carrier and a unit
//!   (`patina_sema::surface::NOUNS`), and `Holder` is the core's;
//! - `data`, `unique`, `sum`, `any`: plain words the core uses for its own things
//!   (data files, linear values, `any` of a list);
//! - `player`: a handle type, which stage 5 makes the host's (`Ty::Host`) with
//!   the rest of the profile's types.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// The core crates the guard reads.
const CRATES: &[&str] = &[
    "patina-syntax",
    "patina-host",
    "patina-sema",
    "patina-ir",
    "patina-wasm",
    "patina-interp",
    "patina-backend",
    "patina-db",
    "patina-lsp",
];

/// Manifold's words (module docs): kinds, modifiers, sides, receivers and the words
/// of its host forms.
const WORDS: &[&str] = &[
    // Kinds.
    "component",
    "block",
    "item",
    "brush",
    "gizmo",
    "amount",
    // Modifiers and sides.
    "client",
    "predicted",
    "sync",
    "server",
    "editor",
    // Receivers and names its dialect resolves.
    "team",
    "realm",
    // Host forms.
    "spawn",
    "screen",
    "request",
    "loot",
    "analytics",
];

/// What a literal that is one of Manifold's host targets counts under.
const TARGET: &str = "guest:";

/// The count of each word in each crate, as `crate.word`.
type Counts = BTreeMap<String, usize>;

#[test]
fn the_core_names_no_more_of_manifolds_words() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut found = Counts::new();
    for krate in CRATES {
        let mut files = Vec::new();
        rust_files(&root.join(krate).join("src"), &mut files);
        for file in files {
            let text = std::fs::read_to_string(&file).expect("a source file reads");
            for word in words_in(&text) {
                *found.entry(format!("{krate}.{word}")).or_default() += 1;
            }
        }
    }
    let list = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/game_words.allow");
    let allowed = read_list(&std::fs::read_to_string(&list).unwrap_or_default());
    if std::env::var_os("PATINA_REGEN_GAME_WORDS").is_some() {
        let raised: Vec<String> = found
            .iter()
            .filter(|(k, n)| allowed.get(*k).is_none_or(|a| *n > a))
            .map(|(k, n)| format!("{k}: {} -> {n}", allowed.get(k).copied().unwrap_or(0)))
            .collect();
        assert!(
            raised.is_empty() || allowed.is_empty(),
            "the allowlist only shrinks; these would rise:\n{}",
            raised.join("\n")
        );
        std::fs::write(&list, write_list(&found)).expect("the allowlist writes");
        return;
    }
    let mut wrong = String::new();
    for key in found.keys().chain(allowed.keys()) {
        let (n, a) = (
            found.get(key).copied().unwrap_or(0),
            allowed.get(key).copied().unwrap_or(0),
        );
        if n > a {
            let _ = writeln!(
                wrong,
                "{key}: {n} places, {a} allowed: the core names a word of Manifold's it didn't"
            );
        } else if n < a {
            let _ = writeln!(
                wrong,
                "{key}: {n} places, {a} allowed: lower the list (PATINA_REGEN_GAME_WORDS=1)"
            );
        }
    }
    let wrong: String = {
        let mut seen = std::collections::BTreeSet::new();
        wrong
            .lines()
            .filter(|l| seen.insert(*l))
            .map(|l| format!("{l}\n"))
            .collect()
    };
    assert!(wrong.is_empty(), "game words in the core's code:\n{wrong}");
}

/// The rules on small pieces of code.
#[test]
fn what_counts_as_a_word() {
    let found = |code: &str| words_in(code);
    assert_eq!(found(r#"let k = "block";"#), ["block"]);
    assert_eq!(found(r#"let k = "items";"#), ["item"]);
    assert_eq!(found(r#"let t = "guest:spawn";"#), ["guest:"]);
    assert_eq!(
        found(r#"let m = "a block's events";"#),
        Vec::<String>::new()
    );
    assert_eq!(found("fn is_block() {}"), ["block"]);
    assert_eq!(found("struct ThisBlock;"), ["block"]);
    assert_eq!(found("const BLOCK_STATES: u8 = 0;"), ["block"]);
    assert_eq!(
        found("// a block\n/// an item\nlet x = 1;"),
        Vec::<String>::new()
    );
    assert_eq!(
        found("/* a block */ let blockade = 'b';"),
        Vec::<String>::new()
    );
    assert_eq!(found(r##"let r = r#"block"#;"##), ["block"]);
    assert_eq!(found("fn f<'a>(x: &'a str) {}"), Vec::<String>::new());
}

/// Every `.rs` file under `dir`.
fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|e| e == "rs") {
            out.push(p);
        }
    }
}

/// The words of [`WORDS`] (and [`TARGET`]) the code `text` names, in order.
fn words_in(text: &str) -> Vec<String> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'/' && b.get(i + 1) == Some(&b'/') {
            i = text[i..].find('\n').map_or(b.len(), |n| i + n);
        } else if c == b'/' && b.get(i + 1) == Some(&b'*') {
            i = text[i + 2..].find("*/").map_or(b.len(), |n| i + 2 + n + 2);
        } else if c == b'r' && matches!(b.get(i + 1), Some(b'"' | b'#')) && raw_start(b, i) {
            let hashes = b[i + 1..].iter().take_while(|&&h| h == b'#').count();
            let open = i + 1 + hashes + 1;
            let close = format!("\"{}", "#".repeat(hashes));
            let end = text[open..].find(&close).map_or(b.len(), |n| open + n);
            literal(&text[open..end], &mut out);
            i = (end + close.len()).min(b.len());
        } else if c == b'"' {
            let mut j = i + 1;
            while j < b.len() && b[j] != b'"' {
                j += if b[j] == b'\\' { 2 } else { 1 };
            }
            literal(&text[i + 1..j.min(b.len())], &mut out);
            i = j + 1;
        } else if c == b'\'' {
            // A char literal ('b', '\n', '\u{1}'); a lifetime ('a) is a word.
            match (b.get(i + 1), b.get(i + 2)) {
                (Some(b'\\'), _) => i = text[i + 2..].find('\'').map_or(b.len(), |n| i + 3 + n),
                (Some(_), Some(b'\'')) => i += 3,
                _ => {
                    i += 1;
                    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                        i += 1;
                    }
                }
            }
        } else if c.is_ascii_alphabetic() || c == b'_' {
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            identifier(&text[start..i], &mut out);
        } else if c.is_ascii_digit() {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out
}

/// Whether the `r` at `i` opens a raw string (not the end of an identifier).
fn raw_start(b: &[u8], i: usize) -> bool {
    let after = &b[i + 1..];
    let hashes = after.iter().take_while(|&&h| h == b'#').count();
    let opens = after.get(hashes) == Some(&b'"');
    let alone = i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_');
    opens && alone
}

/// A string literal's content: the word it is, or a host target.
fn literal(s: &str, out: &mut Vec<String>) {
    if s.starts_with(TARGET) {
        out.push(TARGET.to_string());
    } else if let Some(w) = word(s) {
        out.push(w.to_string());
    }
}

/// An identifier's words: split at `_` and at each upper-case letter after a lower
/// one, lowercased.
fn identifier(id: &str, out: &mut Vec<String>) {
    let mut parts: Vec<String> = Vec::new();
    for piece in id.split('_') {
        let mut cur = String::new();
        let mut prev_lower = false;
        for ch in piece.chars() {
            if ch.is_ascii_uppercase() && prev_lower && !cur.is_empty() {
                parts.push(std::mem::take(&mut cur));
            }
            prev_lower = ch.is_ascii_lowercase() || ch.is_ascii_digit();
            cur.push(ch.to_ascii_lowercase());
        }
        if !cur.is_empty() {
            parts.push(cur);
        }
    }
    for p in parts {
        if let Some(w) = word(&p) {
            out.push(w.to_string());
        }
    }
}

/// The word of [`WORDS`] `s` is, or its plural.
fn word(s: &str) -> Option<&'static str> {
    WORDS
        .iter()
        .copied()
        .find(|w| s == *w || s.strip_suffix('s') == Some(w))
}

/// The allowlist's lines: `crate.word = count`, `#` starting a comment.
fn read_list(text: &str) -> Counts {
    text.lines()
        .map(|l| l.split('#').next().unwrap_or("").trim())
        .filter(|l| !l.is_empty())
        .filter_map(|l| {
            let (k, v) = l.split_once('=')?;
            Some((k.trim().to_string(), v.trim().parse().ok()?))
        })
        .collect()
}

/// The allowlist's text for `counts`.
fn write_list(counts: &Counts) -> String {
    let mut out = String::from(
        "# Manifold's words in the core crates' code, by crate and word: an exact list\n\
         # that only shrinks. Written by `PATINA_REGEN_GAME_WORDS=1 cargo test -p\n\
         # patina-syntax --test game_words`; see that test for what counts.\n",
    );
    let mut last = "";
    for (k, n) in counts {
        let krate = k.split('.').next().unwrap_or("");
        if krate != last {
            let _ = writeln!(out, "\n# {krate}: {}", total(counts, krate));
            last = krate;
        }
        let _ = writeln!(out, "{k} = {n}");
    }
    out
}

/// A crate's count, every word together.
fn total(counts: &Counts, krate: &str) -> usize {
    counts
        .iter()
        .filter(|(k, _)| k.split('.').next() == Some(krate))
        .map(|(_, n)| n)
        .sum()
}
