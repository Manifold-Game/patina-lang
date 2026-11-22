//! A release's interface graded against the last release's [X6; crossmod-1].
//!
//! Each release publishes its `pub` surface ([`crate::interface::Interface`]), and the
//! next is graded against it:
//!
//! - **breaking:** something a dependent built against the last one could be using is
//!   gone or changed: a `pub` item, a function's signature or what its surface marks
//!   (`// waits`, `// computes only`, `// predicted` lost), an enum's case, a struct's field, a trait's
//!   function; or a trait function or a struct field added with no default, which an
//!   offerer or a data file must now write;
//! - **compatible:** only additions: an item, a function, an event, an enum's case (a
//!   `match` on another mod's enum needs `else`), a field or a trait function with a
//!   default, a `pub var`;
//! - **internal:** the surface is the same.
//!
//! Marking something `deprecated("…")` is compatible: it still works, with a warning
//! where a dependent uses it, until the mod's next major version.
//!
//! A version that understates the grade is refused at publish: a breaking change needs
//! a new major version (a new minor one below 1.0), a compatible one a new minor one (a
//! new patch below 1.0), and any release a version above the last.

use std::collections::BTreeMap;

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
    kind: &'static str,
    /// Its parts by name: a struct's fields, an enum's cases, a trait's functions and
    /// events, a component's functions, events and vars. A part's text is what is
    /// compared; whether it has a default says whether adding it breaks.
    parts: BTreeMap<String, (String, bool)>,
    /// The rest of its head (what a component offers, an amount's line).
    head: String,
}

fn words(n: &SyntaxNode) -> String {
    n.text().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The surface's declarations by name (`Short`, `Ledger`).
fn items(text: &str) -> BTreeMap<String, Item> {
    let parse = parse_file(text);
    let mut out = BTreeMap::new();
    let Some(sf) = ast::SourceFile::cast(&parse.tree) else {
        return out;
    };
    for e in sf.enums() {
        let Some(name) = e.name() else { continue };
        let mut item = Item {
            kind: "enum",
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
            kind: "struct",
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
            kind: "trait",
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
    for a in sf.amounts() {
        let Some(name) = a.name() else { continue };
        out.insert(
            name.text.clone(),
            Item {
                kind: "amount",
                head: words(a.syntax()),
                ..Item::default()
            },
        );
    }
    // A component, with what it offers, and each line of its body: a function's
    // signature with its marks, an event, a var.
    for c in sf.components() {
        let Some(name) = c.name() else { continue };
        let mut item = Item {
            kind: "component",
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
            let key = if let Some(rest) = line.strip_prefix("pub fn ") {
                rest.split('(').next().map(|n| format!("fn {}", n.trim()))
            } else if line.starts_with("pub event ")
                || line.starts_with("pub sync") && line.contains(" event ")
            {
                line.split(" event ").nth(1).map(|r| {
                    format!(
                        "event {}",
                        r.split(|c: char| !c.is_alphanumeric() && c != '_')
                            .next()
                            .unwrap_or("")
                    )
                })
            } else if let Some(rest) = line.strip_prefix("let ") {
                // A setting: a dependent's gizmo ties handles to it, and its data sets
                // it [E5; ladder-on-base C2].
                rest.split(|c: char| !c.is_alphanumeric() && c != '_')
                    .next()
                    .map(|n| format!("let {n}"))
            } else if line.starts_with("pub var ") || line.starts_with("pub sync") {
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
    out
}

/// The marks a function's surface line `new` gained over `old`, when that is all
/// that changed: `// computes only` [H3] and the predicted marks [K3], each kept by
/// a dependent built against `old`. None when anything else changed or one was lost.
fn gained_marks_only(old: &str, new: &str) -> Option<()> {
    const GAINABLE: [&str; 3] = [
        crate::interface::COMPUTES_ONLY,
        "// predicted on its first",
        "// predicted",
    ];
    let strip = |line: &str| {
        GAINABLE
            .iter()
            .fold(line.to_string(), |l, m| l.replace(&format!(" {m}"), ""))
    };
    let kept = GAINABLE.iter().all(|m| !old.contains(m) || new.contains(m));
    // `// predicted` is in `// predicted on its first`: one becoming the other is a
    // change of what is asked of the first parameter.
    let same_predicted = !old.contains("// predicted")
        || crate::items::Predictable::of_line(old) == crate::items::Predictable::of_line(new);
    (kept && same_predicted && strip(old) == strip(new)).then_some(())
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
fn deprecated_in(text: &str) -> BTreeMap<String, String> {
    let parse = parse_file(text);
    let mut out = BTreeMap::new();
    if let Some(sf) = ast::SourceFile::cast(&parse.tree) {
        crate::prelude::deprecations(sf, &mut out);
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

/// Grade the surface `new` against the last release's, `old`.
pub fn grade(old: &str, new: &str) -> Graded {
    let newly: Vec<String> = {
        let (was, is) = (deprecated_in(old), deprecated_in(new));
        is.into_keys().filter(|k| !was.contains_key(k)).collect()
    };
    let (old, new) = (
        items(&without_deprecations(old)),
        items(&without_deprecations(new)),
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
        for (part, (text, _)) in &o.parts {
            match n.parts.get(part) {
                None => note(
                    Grade::Breaking,
                    format!("`{name}`'s `{part}` is gone"),
                    &mut grade,
                ),
                // A function that keeps its signature and gains `// computes only` or
                // a predicted mark (K3: predicted code in another mod may call it now)
                // is still what a dependent was built against.
                Some((t, _)) if t != text && gained_marks_only(text, t).is_none() => note(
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
            if !default && matches!(o.kind, "struct" | "trait") {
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
    match graded.grade {
        Grade::Breaking if !big => Some(format!(
            "the interface changed in a way that breaks dependents ({why}), which needs a new {} version",
            if o.0 == 0 { "minor" } else { "major" }
        )),
        Grade::Compatible if !small => Some(format!(
            "the interface grew ({why}), which needs a new {} version",
            if o.0 == 0 { "patch" } else { "minor" }
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{Grade, grade, understated};

    const V1: &str = "pub enum Short { empty, few(left: int) }

pub struct Line {
    name: string
    count: int = 1
}

pub trait Watched {
    fn poke() acts
    fn seen() -> int => 0
    event changed()
}

pub component Ledger: Watched {
    pub var stock = 3
    pub fn take(n: int) -> int fails Short
    pub fn slow() // waits
}
";

    #[test]
    fn the_same_surface_is_internal() {
        assert_eq!(grade(V1, V1).grade, Grade::Internal);
    }

    #[test]
    fn additions_are_compatible() {
        for (from, to) in [
            ("empty, few(left: int) }", "empty, few(left: int), lost }"),
            (
                "    count: int = 1\n",
                "    count: int = 1\n    note: string = \"\"\n",
            ),
            (
                "    event changed()\n",
                "    event changed()\n    event moved()\n",
            ),
            (
                "    fn seen() -> int => 0\n",
                "    fn seen() -> int => 0\n    fn rank() -> int => 1\n",
            ),
            (
                "    pub fn slow() // waits\n",
                "    pub fn slow() // waits\n    pub fn tally() -> int\n",
            ),
        ] {
            let v2 = V1.replace(from, to);
            assert_ne!(v2, V1);
            assert_eq!(grade(V1, &v2).grade, Grade::Compatible, "{to}");
        }
        let v2 = format!("{V1}\npub enum Extra {{ a }}\n");
        assert_eq!(grade(V1, &v2).grade, Grade::Compatible);
    }

    #[test]
    fn a_function_gaining_a_mark_is_what_dependents_used() {
        for (from, to) in [
            (
                "pub fn slow() // waits",
                "pub fn slow() // waits // computes only",
            ),
            (
                "pub fn take(n: int) -> int fails Short",
                "pub fn take(n: int) -> int fails Short // predicted on its first",
            ),
            (
                "pub fn take(n: int) -> int fails Short",
                "pub fn take(n: int) -> int fails Short // computes only // predicted",
            ),
        ] {
            let v2 = V1.replace(from, to);
            assert_ne!(v2, V1, "{from}");
            assert_eq!(grade(V1, &v2).grade, Grade::Internal, "{from} -> {to}");
        }
        // Losing one, or one becoming the other, is a change.
        for (from, to) in [
            (
                "pub fn take(n: int) -> int fails Short // predicted",
                "pub fn take(n: int) -> int fails Short",
            ),
            (
                "pub fn take(n: int) -> int fails Short // predicted",
                "pub fn take(n: int) -> int fails Short // predicted on its first",
            ),
        ] {
            let v1 = V1.replace("pub fn take(n: int) -> int fails Short", from);
            let v2 = V1.replace("pub fn take(n: int) -> int fails Short", to);
            assert_eq!(grade(&v1, &v2).grade, Grade::Breaking, "{from} -> {to}");
        }
    }

    #[test]
    fn what_a_dependent_used_changing_breaks() {
        for (from, to) in [
            ("empty, few(left: int) }", "empty }"),
            ("    count: int = 1\n", ""),
            (
                "    count: int = 1\n",
                "    count: int = 1\n    note: string\n",
            ),
            (
                "    fn poke() acts\n",
                "    fn poke() acts\n    fn rank() -> int\n",
            ),
            (
                "pub fn take(n: int) -> int fails Short",
                "pub fn take(n: int) -> int",
            ),
            ("pub fn slow() // waits", "pub fn slow()"),
            ("pub var stock = 3", "pub var stock = 3.0"),
            ("pub component Ledger: Watched", "pub component Ledger"),
        ] {
            let v2 = V1.replace(from, to);
            assert_ne!(v2, V1, "{from}");
            let g = grade(V1, &v2);
            assert_eq!(g.grade, Grade::Breaking, "{from} -> {to}: {g:?}");
            assert!(g.why.is_some());
        }
    }

    /// `internal fn`: the surface names it in a comment, never as a declaration, so
    /// a released `pub fn` made internal is gone (breaking), and an internal one
    /// added changes nothing a dependent sees.
    #[test]
    fn a_pub_fn_made_internal_is_gone_and_an_internal_one_added_is_nothing() {
        let made = V1.replace(
            "    pub fn take(n: int) -> int fails Short\n",
            "    // internal fn take\n",
        );
        assert_ne!(made, V1);
        let g = grade(V1, &made);
        assert_eq!(g.grade, Grade::Breaking, "{g:?}");
        assert!(g.why.is_some());
        let added = V1.replace(
            "    pub fn slow() // waits\n",
            "    pub fn slow() // waits\n    // internal fn tell\n",
        );
        assert_ne!(added, V1);
        assert_eq!(grade(V1, &added).grade, Grade::Internal);
        // Made `pub` again, it is one more function: compatible.
        assert_eq!(grade(&made, V1).grade, Grade::Compatible);
    }

    /// A `pub component`'s settings on its surface [ladder-on-base C2]: a dependent's
    /// gizmo ties handles to them and its data sets them, so one gone or retyped
    /// breaks it. One added changes nothing a dependent named.
    #[test]
    fn a_setting_gone_or_retyped_breaks_and_one_added_is_internal() {
        let with = V1.replace(
            "    pub var stock = 3\n",
            "    let limit: int = 5 in 1...9\n    pub var stock = 3\n",
        );
        assert_eq!(grade(&with, &with).grade, Grade::Internal);
        for to in [
            V1.to_string(),
            with.replace("let limit: int = 5 in 1...9", "let limit: float = 5.0"),
            with.replace("let limit: int = 5 in 1...9", "let cap: int = 5 in 1...9"),
        ] {
            let g = grade(&with, &to);
            assert_eq!(g.grade, Grade::Breaking, "{to}: {g:?}");
            assert!(g.why.is_some());
        }
        assert_eq!(grade(V1, &with).grade, Grade::Internal);
    }

    #[test]
    fn deprecating_is_compatible_and_keeps_what_it_marks() {
        let marked = V1.replace(
            "pub enum Short",
            "deprecated(\"use `Lack`\") pub enum Short",
        );
        let g = grade(V1, &marked);
        assert_eq!(g.grade, Grade::Compatible, "{g:?}");
        assert!(
            g.why
                .as_deref()
                .is_some_and(|w| w.contains("`Short` is deprecated")),
            "{g:?}"
        );
        assert_eq!(grade(&marked, &marked).grade, Grade::Internal);
        // Taking it away is still breaking.
        let gone = marked.replace(
            "deprecated(\"use `Lack`\") pub enum Short { empty, few(left: int) }",
            "",
        );
        assert_eq!(grade(&marked, &gone).grade, Grade::Breaking);
    }

    #[test]
    fn a_version_that_understates_its_grade_is_refused() {
        let breaking = grade(V1, &V1.replace("empty, few(left: int) }", "empty }"));
        let compatible = grade(
            V1,
            &V1.replace(
                "    event changed()\n",
                "    event changed()\n    event moved()\n",
            ),
        );
        let internal = grade(V1, V1);
        assert!(understated("1.2.0", "1.3.0", &breaking).is_some());
        assert!(understated("1.2.0", "2.0.0", &breaking).is_none());
        assert!(understated("0.2.0", "0.3.0", &breaking).is_none());
        assert!(understated("0.2.0", "0.2.1", &breaking).is_some());
        assert!(understated("1.2.0", "1.2.1", &compatible).is_some());
        assert!(understated("1.2.0", "1.3.0", &compatible).is_none());
        assert!(understated("1.2.0", "1.2.1", &internal).is_none());
        assert!(understated("1.2.0", "1.2.0", &internal).is_none());
        assert!(understated("1.2.0", "1.2.0", &compatible).is_some());
        assert!(understated("1.2.0", "1.1.9", &internal).is_some());
        assert!(understated("1.2.0", "one", &internal).is_some());
    }
}
