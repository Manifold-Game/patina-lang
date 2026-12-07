//! A release's interface graded against the last release's [X6; crossmod-1].
//!
//! Each release publishes its `pub` surface ([`crate::interface::Interface`]), and the
//! next is graded against it:
//!
//! - **breaking:** something a dependent built against the last one could be using is
//!   gone or changed: a `pub` item, a function's signature or what its surface marks
//!   (`@waits`, `@computes_only`, `@predicted` lost), an enum's case, a struct's field
//!   (or its `any` mark, Q39), a trait's
//!   function; or a trait function or a struct field added with no default, which an
//!   offerer or a data file must now write;
//! - **compatible:** only additions: an item, a function, an event, an enum's case (a
//!   `match` on another mod's enum needs `else`), a field or a trait function with a
//!   default, a `pub var`, a struct field's `any` mark (a way out of a circle: data
//!   that built still builds, Q39);
//! - **internal:** the surface is the same.
//!
//! A `pub type` alias is graded by the type it spells out, every alias it names
//! spelled out and its components a set [F12, F16]: one gone (or no longer `pub`) or
//! naming another type is breaking, one added compatible, and one written another way
//! that spells out the same type (`Entity with Mood, Stats` for `Entity with Stats,
//! Mood`) compatible.
//!
//! A release's public data keys are graded too (decisions.md X6, "public data keys"):
//! the record of a release ([`data_keys_lines`]) lists each key its own data declares,
//! with its kind. A key gone is breaking, unless the entry that took its place lists it
//! as an alias (`was`), which is compatible; a key added is compatible. A record
//! written before keys were listed has no `// data keys` line, and its keys are not
//! compared.
//!
//! Marking something `deprecated("…")` is compatible: it still works, with a warning
//! where a dependent uses it, until the mod's next major version.
//!
//! A version that understates the grade is refused at publish: a breaking change needs
//! a new major version (a new minor one below 1.0), a compatible one a new minor one (a
//! new patch below 1.0), and any release a version above the last.

use std::collections::{BTreeMap, BTreeSet};

use crate::interface::marks;
use crate::surface::{KindClass, Words};
use patina_syntax::{SyntaxKind as K, SyntaxNode, ast, parse_file};

/// What a release's surface is to the last one's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Grade {
    Internal,
    Compatible,
    Breaking,
}

/// The grade and the first change that made it, in words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Graded {
    pub grade: Grade,
    pub why: Option<String>,
}

/// One declaration of a surface, as parts its grade compares: each part's text,
/// spaces collapsed, by name.
#[derive(Debug, Default)]
struct Item {
    /// What it is, as said in words (`struct`, `enum`).
    kind: String,
    /// Its parts by name: a struct's fields, an enum's cases, a trait's functions and
    /// events, a component's functions, events and vars. A part's text is what is
    /// compared; whether it has a default says whether adding it breaks.
    parts: BTreeMap<String, (String, bool)>,
    /// The rest of its head (what a component offers, an amount's line, the type an
    /// alias spells out).
    head: String,
    /// A type alias as written, spaces collapsed: written another way, with the same
    /// head, it is compatible.
    written: String,
}

fn words(n: &SyntaxNode) -> String {
    n.text().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `text` with each mod a type is qualified by named by its id, however written:
/// `base_logic.Zone` and `base-logic.Zone` are one type of `base-logic`, code
/// writing a `-` of an id as `_` [X1; the owner's decision, 2026-12-04]. A
/// qualifier is a name run straight up to a `.` and a type's capital.
fn by_id(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut run = 0;
    for (i, c) in text.char_indices() {
        let name = c.is_ascii_alphanumeric() || c == '_' || c == '-';
        if !name {
            let word = &text[run..i];
            let qualifier = c == '.'
                && word.contains('-')
                && word.starts_with(|c: char| c.is_ascii_alphabetic())
                && b.get(i + 1).is_some_and(u8::is_ascii_uppercase);
            match qualifier {
                true => out.push_str(&word.replace('-', "_")),
                false => out.push_str(word),
            }
            out.push(c);
            run = i + c.len_utf8();
        }
    }
    out.push_str(&text[run..]);
    out
}

/// The surface's declarations by name (`Short`, `Ledger`), each mod a type is
/// qualified by named by its id ([`by_id`]).
fn items(text: &str, host: Words<'_>) -> BTreeMap<String, Item> {
    // Every mark on its declaration's line, a version 1 surface's as version 2's,
    // without what a released interface says a function reads and changes: those
    // marks are for readers, and grading ignores them [Q40].
    let text = marks::without(&marks::normalize(text), &[marks::READS, marks::CHANGES]);
    let parse = parse_file(&by_id(&text));
    let mut out = BTreeMap::new();
    let Some(sf) = ast::SourceFile::cast(&parse.tree) else {
        return out;
    };
    for e in sf.enums() {
        let Some(name) = e.name() else { continue };
        let mut item = Item {
            kind: "enum".into(),
            ..Item::default()
        };
        for (i, case) in e.cases().enumerate() {
            let key = case
                .name()
                .map_or_else(|| format!("#{i}"), |t| t.text.clone());
            item.parts.insert(key, (words(case.syntax()), true));
        }
        out.insert(name.text.clone(), item);
    }
    for s in sf.structs() {
        let Some(name) = s.name() else { continue };
        let mut item = Item {
            kind: "struct".into(),
            ..Item::default()
        };
        for f in s.fields() {
            let Some(n) = f.name() else { continue };
            let default = f.syntax().token_text("=").is_some();
            item.parts
                .insert(n.text.clone(), (words(f.syntax()), default));
        }
        out.insert(name.text.clone(), item);
    }
    for t in sf.traits() {
        let Some(name) = t.name() else { continue };
        let mut item = Item {
            kind: "trait".into(),
            ..Item::default()
        };
        for m in t.syntax().nodes() {
            match m.kind {
                K::FnMember => {
                    let f = ast::FnMember::cast(m);
                    let Some(n) = f.and_then(|f| f.name()) else {
                        continue;
                    };
                    let default =
                        f.is_some_and(|f| f.body().is_some() || f.arrow_value().is_some());
                    // Its signature: the text before its body or its `=>`.
                    let sig = signature_of(m);
                    item.parts.insert(n.text.clone(), (sig, default));
                }
                // An event an offerer raises only if it writes `emit`: adding one
                // breaks nothing (crossmod-1, Q3).
                K::EventMember => {
                    let n = ast::EventMember::cast(m).and_then(|e| e.name());
                    if let Some(n) = n {
                        item.parts
                            .insert(format!("event {}", n.text), (words(m), true));
                    }
                }
                _ => {}
            }
        }
        out.insert(name.text.clone(), item);
    }
    // A type alias, by the type it spells out [F12, F16].
    let aliases: BTreeMap<String, ast::TypeRef<'_>> = sf
        .type_aliases()
        .filter_map(|a| Some((a.name()?.text.clone(), a.ty()?)))
        .collect();
    for a in sf.type_aliases() {
        let Some(name) = a.name() else { continue };
        out.insert(
            name.text.clone(),
            Item {
                kind: "type alias".into(),
                head: a.ty().map(|t| spelled(&aliases, t, 0)).unwrap_or_default(),
                written: words(a.syntax()),
                ..Item::default()
            },
        );
    }
    let word_of = |k: ast::KindItem<'_>| k.word().map(|w| w.text.clone()).unwrap_or_default();
    for a in host.items(sf, KindClass::Conserved) {
        let Some(name) = a.name() else { continue };
        out.insert(
            name.text.clone(),
            Item {
                kind: word_of(a),
                head: words(a.syntax()),
                ..Item::default()
            },
        );
    }
    // A component, with what it offers, and each line of its body: a function's
    // signature with its marks, an event, a var.
    for c in host.items(sf, KindClass::Attached) {
        let Some(name) = c.name() else { continue };
        let mut item = Item {
            kind: word_of(c),
            head: c
                .traits()
                .iter()
                .map(|t| t.text.as_str())
                .collect::<Vec<_>>()
                .join(", "),
            ..Item::default()
        };
        let src = c.syntax().text();
        for line in src.lines().map(str::trim) {
            // Its marks before it (`@computes_only pub fn`) are compared with it.
            let (_, line_code) = marks::split_line(line);
            // A `pub` member after the host's modifiers (`pub sync(owner) var`).
            let bare = line
                .strip_prefix("pub ")
                .map(|rest| after_modifiers(host, rest));
            let key = if let Some(rest) = line_code.strip_prefix("pub fn ") {
                rest.split('(').next().map(|n| format!("fn {}", n.trim()))
            } else if bare.is_some_and(|b| b.starts_with("event ")) {
                line.split(" event ").nth(1).map(|r| {
                    format!(
                        "event {}",
                        r.split(|c: char| !c.is_alphanumeric() && c != '_')
                            .next()
                            .unwrap_or("")
                    )
                })
            } else if let Some(rest) = line
                .strip_prefix("let ")
                .or_else(|| line.strip_prefix("pub let "))
            {
                // A setting: a dependent's gizmo ties handles to it, and its data sets
                // it [E5; ladder-on-base C2].
                rest.split(|c: char| !c.is_alphanumeric() && c != '_')
                    .next()
                    .map(|n| format!("let {n}"))
            } else if bare.is_some_and(|b| b.starts_with("var ")) {
                line.split(" var ").nth(1).map(|r| {
                    format!(
                        "var {}",
                        r.split(|c: char| !c.is_alphanumeric() && c != '_')
                            .next()
                            .unwrap_or("")
                    )
                })
            } else {
                None
            };
            if let Some(key) = key {
                item.parts.insert(
                    key,
                    (line.split_whitespace().collect::<Vec<_>>().join(" "), true),
                );
            }
        }
        out.insert(name.text.clone(), item);
    }
    // A `pub block`, with what it offers, and its type's key: a dependent asks a
    // found block by it, so another key is breaking, and one first named (by a
    // surface written before keys were) compatible [X5].
    for b in host.items(sf, KindClass::PerHandle) {
        let Some(name) = b.name() else { continue };
        let mut parts = BTreeMap::new();
        if let Some(k) = marks::key(b.syntax()) {
            parts.insert("key".to_string(), (k, true));
        }
        out.insert(
            name.text.clone(),
            Item {
                kind: word_of(b),
                head: b
                    .traits()
                    .iter()
                    .map(|t| t.text.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
                parts,
                ..Item::default()
            },
        );
    }
    out
}

/// `rest` of a member's line after the host's modifiers that start it: `var load`
/// of `sync(owner) var load`.
fn after_modifiers<'a>(host: Words<'_>, mut rest: &'a str) -> &'a str {
    loop {
        let word_end = rest
            .find(|c: char| !c.is_alphanumeric() && c != '_')
            .unwrap_or(rest.len());
        if host.0.modifier(&rest[..word_end]).is_none() {
            return rest;
        }
        let mut after = &rest[word_end..];
        if after.starts_with('(') {
            after = after.find(')').map_or("", |i| &after[i + 1..]);
        }
        rest = after.trim_start();
    }
}

/// Written type `t` spelled out: each alias of `aliases` it names replaced by the
/// type that alias names, its components and theirs a set, sorted (`Critter with
/// Stone` is `Entity with Mood, Stats, Stone`). An alias naming itself stays a name.
fn spelled(
    aliases: &BTreeMap<String, ast::TypeRef<'_>>,
    t: ast::TypeRef<'_>,
    depth: usize,
) -> String {
    fn parts(
        aliases: &BTreeMap<String, ast::TypeRef<'_>>,
        t: ast::TypeRef<'_>,
        depth: usize,
    ) -> (String, std::collections::BTreeSet<String>, bool) {
        let mut with: std::collections::BTreeSet<String> =
            t.with().iter().map(|w| w.text.clone()).collect();
        let inner =
            |t: Option<ast::TypeRef<'_>>| t.map(|t| spelled(aliases, t, depth)).unwrap_or_default();
        let base = if t.is_map() {
            format!("[{}: {}]", inner(t.item()), inner(t.map_value()))
        } else if t.is_list() {
            format!("[{}]", inner(t.item()))
        } else if let Some(n) = t.name().filter(|_| t.range_type().is_none()) {
            match (t.qualifier(), aliases.get(&n.text)) {
                (Some(q), _) => format!("{}.{}", q.text, n.text),
                (None, Some(at)) if depth < aliases.len() => {
                    let (base, named, optional) = parts(aliases, *at, depth + 1);
                    with.extend(named);
                    return (base, with, optional || t.optional());
                }
                (None, _) => n.text.clone(),
            }
        } else {
            words(t.syntax())
        };
        (base, with, t.optional())
    }
    let (base, with, optional) = parts(aliases, t, depth);
    let mut out = base;
    if !with.is_empty() {
        out.push_str(" with ");
        out.push_str(&with.into_iter().collect::<Vec<_>>().join(", "));
    }
    if optional {
        out.push('?');
    }
    out
}

/// The marks a function's surface line `new` gained over `old`, when that is all
/// that changed: `@computes_only` [H3] and the host's surface marks the profile
/// declares (Manifold's `@predicted`, K3), each kept by a dependent built against
/// `old`. None when anything else changed or a mark that breaks when lost was lost.
fn gained_marks_only(old: &str, new: &str, host: Words<'_>) -> Option<()> {
    let known: Vec<(&str, bool)> = std::iter::once((marks::COMPUTES_ONLY, true))
        .chain(host.fn_marks())
        .collect();
    // The line's code, with any other mark (`@waits`) part of it, and its marks the
    // profile declares.
    let split = |line: &str| {
        let (written, code) = marks::split_line(line);
        let mut other = Vec::new();
        let mut has = BTreeSet::new();
        for m in written {
            match known.iter().find(|(w, _)| *w == m) {
                Some(&(w, breaking)) => {
                    has.insert((w, breaking));
                }
                None => other.push(m),
            }
        }
        (format!("{} {code}", other.join(" ")), has)
    };
    let ((old_code, old_marks), (new_code, new_marks)) = (split(old), split(new));
    let kept = old_marks.iter().all(|m| !m.1 || new_marks.contains(m));
    (kept && old_code == new_code).then_some(())
}

/// Whether struct field `new` is `old` marked `any` (Q39), and nothing else changed
/// but its comment. Losing the mark is breaking: a circle the field was a way out of
/// is refused.
fn gained_any_only(old: &str, new: &str) -> bool {
    let code = |f: &str| f.split("//").next().unwrap_or("").trim().to_string();
    let (old, new) = (code(old), code(new));
    !old.starts_with("any ") && new.strip_prefix("any ") == Some(old.as_str())
}

/// A function's signature as written: its text up to its body or its `=>`.
fn signature_of(f: &SyntaxNode) -> String {
    let text = f.text();
    let end = [text.find('{'), text.find("=>")]
        .into_iter()
        .flatten()
        .min()
        .unwrap_or(text.len());
    text[..end].split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What a surface marks `deprecated("…")`, by name (`Component.member` for a
/// member).
fn deprecated_in(text: &str, host: Words<'_>) -> BTreeMap<String, String> {
    let parse = parse_file(text);
    let mut out = BTreeMap::new();
    if let Some(sf) = ast::SourceFile::cast(&parse.tree) {
        crate::prelude::deprecations(sf, host, &mut out);
    }
    out
}

/// `text` without its `deprecated("…")` marks, which grade apart from what they mark.
fn without_deprecations(text: &str) -> String {
    const MARK: &str = "deprecated(";
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(MARK) {
        out.push_str(&rest[..at]);
        let after = &rest[at + MARK.len()..];
        let mut chars = after.char_indices();
        let mut in_string = false;
        let mut end = None;
        while let Some((i, c)) = chars.next() {
            match c {
                BACKSLASH if in_string => {
                    chars.next();
                }
                '"' => in_string = !in_string,
                ')' if !in_string => {
                    end = Some(i + 1);
                    break;
                }
                _ => {}
            }
        }
        let Some(end) = end else {
            out.push_str(&rest[at..]);
            return out;
        };
        rest = after[end..].trim_start_matches(' ');
    }
    out.push_str(rest);
    out
}

const BACKSLASH: char = '\\';

/// The line a release record's data keys follow, even when there are none.
const DATA_KEYS: &str = "// data keys";

/// What a release record's data-key line starts with: `// data key <kind> <key>`,
/// then ` was <old key>, <old key>` for the keys the entry was released under.
const DATA_KEY: &str = "// data key ";

/// A mod's public data keys as its release record lists them, after its surface:
/// one comment line each, `(kind, key, aliases)` sorted, so the record reads the same
/// on every machine. Comments, so the record still parses as the surface it holds.
pub fn data_keys_lines<'a>(
    keys: impl IntoIterator<Item = (&'a str, &'a str, &'a [String])>,
) -> String {
    let mut lines: Vec<String> = keys
        .into_iter()
        .map(|(kind, key, was)| {
            let mut line = format!("{DATA_KEY}{kind} {key}");
            if !was.is_empty() {
                let mut was = was.to_vec();
                was.sort();
                line.push_str(&format!(" was {}", was.join(", ")));
            }
            line
        })
        .collect();
    lines.sort();
    lines.dedup();
    std::iter::once(DATA_KEYS.to_string())
        .chain(lines)
        .map(|l| l + "\n")
        .collect()
}

/// The data keys a release record lists, `(kind, key)` to the keys it was released
/// under; none when the record lists no keys at all (written before they were).
fn data_keys(text: &str) -> Option<BTreeMap<(String, String), Vec<String>>> {
    if !text.lines().any(|l| l.trim() == DATA_KEYS) {
        return None;
    }
    let keys = text
        .lines()
        .filter_map(|l| l.trim().strip_prefix(DATA_KEY))
        .filter_map(|rest| {
            let (head, was) = match rest.split_once(" was ") {
                Some((head, was)) => (head, was.split(", ").map(str::to_string).collect()),
                None => (rest, Vec::new()),
            };
            let (kind, key) = head.trim().split_once(' ')?;
            Some(((kind.to_string(), key.trim().to_string()), was))
        })
        .collect();
    Some(keys)
}

/// Grade the surface `new` against the last release's, `old`.
pub fn grade(old: &str, new: &str, host: Words<'_>) -> Graded {
    // Both records' keys, or neither's: one written before keys were listed
    // compares none.
    let (old_keys, new_keys) = match (data_keys(old), data_keys(new)) {
        (Some(o), Some(n)) => (o, n),
        _ => Default::default(),
    };
    let newly: Vec<String> = {
        let (was, is) = (deprecated_in(old, host), deprecated_in(new, host));
        is.into_keys().filter(|k| !was.contains_key(k)).collect()
    };
    let (old, new) = (
        items(&without_deprecations(old), host),
        items(&without_deprecations(new), host),
    );
    let mut grade = Grade::Internal;
    let mut why = None;
    let mut note = |g: Grade, w: String, grade: &mut Grade| {
        if g > *grade {
            *grade = g;
            why = Some(w);
        }
    };
    for (name, o) in &old {
        let Some(n) = new.get(name) else {
            note(
                Grade::Breaking,
                format!("the {} `{name}` is gone", o.kind),
                &mut grade,
            );
            continue;
        };
        if n.kind != o.kind || n.head != o.head {
            note(
                Grade::Breaking,
                format!("the {} `{name}` changed", o.kind),
                &mut grade,
            );
            continue;
        }
        // An alias written another way that spells out the same type.
        if n.written != o.written {
            note(
                Grade::Compatible,
                format!("the {} `{name}` is written another way", o.kind),
                &mut grade,
            );
        }
        for (part, (text, _)) in &o.parts {
            match n.parts.get(part) {
                None => note(
                    Grade::Breaking,
                    format!("`{name}`'s `{part}` is gone"),
                    &mut grade,
                ),
                // A function that keeps its signature and gains `@computes_only` or
                // a predicted mark (K3: predicted code in another mod may call it now)
                // is still what a dependent was built against.
                // A struct's field marked `any` (Q39) is a way out of a circle: a
                // dependent's data that built still builds.
                Some((t, _)) if o.kind == "struct" && gained_any_only(text, t) => note(
                    Grade::Compatible,
                    format!("`{name}`'s `{part}` gained `any`"),
                    &mut grade,
                ),
                Some((t, _)) if t != text && gained_marks_only(text, t, host).is_none() => note(
                    Grade::Breaking,
                    format!("`{name}`'s `{part}` changed"),
                    &mut grade,
                ),
                _ => {}
            }
        }
        for (part, (_, default)) in &n.parts {
            if o.parts.contains_key(part) {
                continue;
            }
            // A setting added is no change to what a dependent named: its data and
            // gizmos name only the settings it had [ladder-on-base C2].
            if part.starts_with("let ") {
                continue;
            }
            // A struct's field, or a trait's function, a dependent must now write.
            if !default && matches!(o.kind.as_str(), "struct" | "trait") {
                note(
                    Grade::Breaking,
                    format!("`{name}` gained `{part}`, with no default"),
                    &mut grade,
                );
            } else {
                note(
                    Grade::Compatible,
                    format!("`{name}` gained `{part}`"),
                    &mut grade,
                );
            }
        }
    }
    for (name, n) in &new {
        if !old.contains_key(name) {
            note(
                Grade::Compatible,
                format!("the {} `{name}` is new", n.kind),
                &mut grade,
            );
        }
    }
    for name in newly {
        note(
            Grade::Compatible,
            format!("`{name}` is deprecated"),
            &mut grade,
        );
    }
    // Its public data keys: one gone breaks a dependent's data and saves that name
    // it, unless the entry that replaced it keeps it as an alias.
    // An old key an alias kept, dropped before the next major version.
    for ((kind, key), was) in &old_keys {
        for old in was {
            let kept = new_keys
                .iter()
                .any(|((k, n), w)| k == kind && (n == old || w.contains(old)));
            if !kept {
                note(
                    Grade::Breaking,
                    format!("`{key}` ({kind}) no longer keeps its old key `{old}`"),
                    &mut grade,
                );
            }
        }
    }
    for (kind, key) in old_keys.keys() {
        if new_keys.contains_key(&(kind.clone(), key.clone())) {
            continue;
        }
        let renamed = new_keys
            .iter()
            .find(|((k, _), was)| k == kind && was.contains(key))
            .map(|((_, to), _)| to);
        match renamed {
            Some(to) => note(
                Grade::Compatible,
                format!("the {kind} `{key}` is renamed `{to}`, which keeps it as an alias"),
                &mut grade,
            ),
            None => note(
                Grade::Breaking,
                format!("the data key `{key}` ({kind}) is gone"),
                &mut grade,
            ),
        }
    }
    for (kind, key) in new_keys.keys() {
        if !old_keys.contains_key(&(kind.clone(), key.clone())) {
            note(
                Grade::Compatible,
                format!("the data key `{key}` ({kind}) is new"),
                &mut grade,
            );
        }
    }
    Graded { grade, why }
}

/// A version `major.minor.patch`.
fn version(v: &str) -> Option<(u64, u64, u64)> {
    let mut it = v.trim().split('.').map(|p| p.parse::<u64>().ok());
    Some((it.next()??, it.next()??, it.next().flatten().unwrap_or(0)))
}

/// Why releasing `new` after `old` understates `graded`, when it does: the version
/// the release needs at least, in words.
pub fn understated(old: &str, new: &str, graded: &Graded) -> Option<String> {
    let (Some(o), Some(n)) = (version(old), version(new)) else {
        return Some(format!("`{new}` is not a version like `1.2.0`"));
    };
    // The same version packed again is the same release, if its interface is.
    if n < o {
        return Some(format!("{new} is below the last release's {old}"));
    }
    // Below 1.0 the minor version is the breaking one, as cargo reads it.
    let (big, small) = if o.0 == 0 {
        (n.1 > o.1 || n.0 > 0, n.2 > o.2 || n.1 > o.1 || n.0 > 0)
    } else {
        (n.0 > o.0, n.1 > o.1 || n.0 > o.0)
    };
    let why = graded.why.clone().unwrap_or_default();
    // The least version that says it: below 1.0 a break is a minor bump and an
    // addition a patch one [Q44; the owner's decision, 2026-12-05].
    let (o0, o1, o2) = o;
    match graded.grade {
        Grade::Breaking if !big => Some(format!(
            "the interface changed in a way that breaks dependents ({why}), which needs a new {} version: {} at least",
            if o0 == 0 { "minor" } else { "major" },
            if o0 == 0 {
                format!("0.{}.0", o1 + 1)
            } else {
                format!("{}.0.0", o0 + 1)
            }
        )),
        Grade::Compatible if !small => Some(format!(
            "the interface grew ({why}), which needs a new {} version: {} at least",
            if o0 == 0 { "patch" } else { "minor" },
            if o0 == 0 {
                format!("0.{o1}.{}", o2 + 1)
            } else {
                format!("{o0}.{}.0", o1 + 1)
            }
        )),
        _ => None,
    }
}
