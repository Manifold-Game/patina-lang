//! Data files of a kind the mod declares: `pub data Chapter in "quests/"` [Q2, Q6].
//!
//! Every `.ron` file under `data/quests/` is one `Chapter`. The compiler checks each
//! like code, against the mod's own structs, at the line and column of every
//! mistake: values of the right type, every field the struct needs and none it
//! hasn't, a trait's field filled by a struct of the mod that offers it, asset keys
//! the catalog knows, and the entry's id in the mod's own namespace. Then what only
//! the compiler knows: ids are unique per record type in an entry, each `ref` names a
//! record, and records of one type don't name each other in a circle (u2).
//!
//! A dependency's `pub data` kind is checked the same way in the mod's own files
//! (`data/quests/` of a game that depends on the questbook's pack) [K5]: against the
//! dependency's structs, as its surface declares them, the entry's id in the mod's
//! own namespace, as the engine keys it. A trait's field there takes the
//! dependency's structs that offer the trait and the mod's own; what one of the
//! mod's own structs holds is the mod's, as the engine reads it in the mod's own
//! schema ([`offering`]).
//!
//! The engine checks the same files again at load against the schema the compiler
//! writes (`data/declarations/data_kinds.ron`): the backstop for another mod's
//! patches, which this checker does not see.

use std::collections::{BTreeMap, BTreeSet};

use patina_syntax::TextRange;

use crate::Diagnostic;
use crate::items::{Assets, closest};
use crate::prelude::{HostPrelude, StructSig};
use crate::ty::{Repr, Ty};

/// What a data file's time is written as: code's spelling, in a string.
const TIME_HELP: &str = "a time in a data file is written as code writes one, in a string: a number and `ms`, `s`, `min`, `h` or `d`, as \"1d\", \"12h\" or \"1.5s\"";

/// A time as a data file writes it, in seconds: a number (digits, `_` between them
/// as code allows, and at most one `.`) and a unit, `ms`, `s`, `min`, `h` or `d`
/// (`"1d"`, `"12h"`, `"1.5s"`); none for any other text. Ticks (`t`) are the world's,
/// so no time a file can hold. The guest reads the same spelling
/// (`patina_manifold::data_time`) [R8-5].
pub fn data_time(text: &str) -> Option<f64> {
    let split = text.find(|c: char| c.is_ascii_alphabetic())?;
    let (num, unit) = text.split_at(split);
    let well_formed = num.chars().any(|c| c.is_ascii_digit())
        && num.chars().filter(|c| *c == '.').count() <= 1
        && num
            .chars()
            .all(|c| c.is_ascii_digit() || c == '_' || c == '.')
        && !num.starts_with(['_', '.']);
    if !well_formed {
        return None;
    }
    let n: f64 = num.replace('_', "").parse().ok()?;
    let per = match unit {
        "ms" => 0.001,
        "s" => 1.0,
        "min" => 60.0,
        "h" => 3600.0,
        "d" => 86400.0,
        _ => return None,
    };
    Some(n * per)
}

/// A value of a data file, where it is written.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub range: TextRange,
    pub value: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// `Name(field: value, …)` or `(field: value, …)`.
    Record {
        name: Option<(String, TextRange)>,
        fields: Vec<(String, TextRange, Node)>,
    },
    /// `Name(value, …)`: `Some(x)`.
    Call {
        name: (String, TextRange),
        items: Vec<Node>,
    },
    /// `(a, b)`.
    Tuple(Vec<Node>),
    /// `[a, b]`.
    List(Vec<Node>),
    /// A string; its range covers the quotes.
    Str(String),
    Int(i64),
    Float(f64),
    /// `true`, `None`, a case.
    Ident(String),
}

impl Node {
    /// The text inside a string's quotes; the whole value for anything else.
    pub fn inner(&self) -> TextRange {
        match self.value {
            Value::Str(_) if self.range.len() >= 2 => {
                TextRange::new(self.range.start + 1, self.range.end - 1)
            }
            _ => self.range,
        }
    }
}

/// A mistake in a data file's text, where it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadError {
    pub range: TextRange,
    pub message: String,
}

/// Read a data file: one value, written as RON.
pub fn read(text: &str) -> Result<Node, ReadError> {
    let toks = tokens(text)?;
    let mut r = Reader {
        toks,
        at: 0,
        end: text.len() as u32,
    };
    let v = r.value()?;
    if let Some(t) = r.toks.get(r.at) {
        return Err(ReadError {
            range: t.range,
            message: format!("expected the end of the file, found {}", t.shown()),
        });
    }
    Ok(v)
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Punct(char),
    Ident(String),
    Str(String),
    Int(i64),
    Float(f64),
}

#[derive(Clone, Debug)]
struct Token {
    tok: Tok,
    range: TextRange,
    text: String,
}

impl Token {
    fn shown(&self) -> String {
        format!("`{}`", self.text)
    }
}

fn tokens(text: &str) -> Result<Vec<Token>, ReadError> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    let range = |s: usize, e: usize| TextRange::new(s as u32, e as u32);
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if c == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if c == b'/' && b.get(i + 1) == Some(&b'*') {
            let start = i;
            i += 2;
            while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                i += 1;
            }
            if i + 1 >= b.len() {
                return Err(ReadError {
                    range: range(start, start + 2),
                    message: "this comment is never closed".into(),
                });
            }
            i += 2;
            continue;
        }
        let start = i;
        if c == b'"' {
            let mut s = String::new();
            i += 1;
            loop {
                let Some(&d) = b.get(i) else {
                    return Err(ReadError {
                        range: range(start, start + 1),
                        message: "this string is never closed".into(),
                    });
                };
                match d {
                    b'"' => {
                        i += 1;
                        break;
                    }
                    b'\\' => {
                        let e = b.get(i + 1).copied().unwrap_or(b'\\');
                        s.push(match e {
                            b'n' => '\n',
                            b't' => '\t',
                            other => other as char,
                        });
                        i += 2;
                    }
                    _ => {
                        let ch = text[i..].chars().next().unwrap_or('?');
                        s.push(ch);
                        i += ch.len_utf8();
                    }
                }
            }
            out.push(Token {
                tok: Tok::Str(s),
                range: range(start, i),
                text: text[start..i].to_string(),
            });
            continue;
        }
        if c.is_ascii_digit() || (c == b'-' && b.get(i + 1).is_some_and(u8::is_ascii_digit)) {
            i += 1;
            let mut float = false;
            while i < b.len()
                && (b[i].is_ascii_digit()
                    || b[i] == b'_'
                    || (b[i] == b'.' && b.get(i + 1).is_some_and(u8::is_ascii_digit))
                    || ((b[i] == b'e' || b[i] == b'E') && float))
            {
                if b[i] == b'.' {
                    float = true;
                }
                i += 1;
            }
            let written: String = text[start..i].chars().filter(|c| *c != '_').collect();
            let tok = if float {
                written.parse().map(Tok::Float).ok()
            } else {
                written.parse().map(Tok::Int).ok()
            };
            let Some(tok) = tok else {
                return Err(ReadError {
                    range: range(start, i),
                    message: format!("`{}` isn't a number this file can hold", &text[start..i]),
                });
            };
            out.push(Token {
                tok,
                range: range(start, i),
                text: text[start..i].to_string(),
            });
            continue;
        }
        if c.is_ascii_alphabetic() || c == b'_' {
            // A name, qualified by its mod or not: `Pos`, `one.Pos` [X1].
            while i < b.len()
                && (b[i].is_ascii_alphanumeric()
                    || b[i] == b'_'
                    || (b[i] == b'.'
                        && b.get(i + 1)
                            .is_some_and(|n| n.is_ascii_alphabetic() || *n == b'_')))
            {
                i += 1;
            }
            out.push(Token {
                tok: Tok::Ident(text[start..i].to_string()),
                range: range(start, i),
                text: text[start..i].to_string(),
            });
            continue;
        }
        if "()[]{},:".contains(c as char) {
            out.push(Token {
                tok: Tok::Punct(c as char),
                range: range(start, start + 1),
                text: (c as char).to_string(),
            });
            i += 1;
            continue;
        }
        let ch = text[i..].chars().next().unwrap_or('?');
        return Err(ReadError {
            range: range(start, start + ch.len_utf8()),
            message: format!("`{ch}` can't be in a data file here"),
        });
    }
    Ok(out)
}

struct Reader {
    toks: Vec<Token>,
    at: usize,
    end: u32,
}

impl Reader {
    fn peek(&self, n: usize) -> Option<&Tok> {
        self.toks.get(self.at + n).map(|t| &t.tok)
    }

    fn here(&self) -> TextRange {
        self.toks
            .get(self.at)
            .map_or(TextRange::new(self.end, self.end), |t| t.range)
    }

    fn found(&self) -> String {
        self.toks
            .get(self.at)
            .map_or_else(|| "the end of the file".into(), Token::shown)
    }

    fn expect(&mut self, c: char, what: &str) -> Result<TextRange, ReadError> {
        if self.peek(0) == Some(&Tok::Punct(c)) {
            let r = self.here();
            self.at += 1;
            return Ok(r);
        }
        Err(ReadError {
            range: self.here(),
            message: format!("expected {what}, found {}", self.found()),
        })
    }

    fn value(&mut self) -> Result<Node, ReadError> {
        let start = self.here();
        let Some(tok) = self.peek(0).cloned() else {
            return Err(ReadError {
                range: start,
                message: "expected a value, found the end of the file".into(),
            });
        };
        match tok {
            Tok::Str(s) => {
                self.at += 1;
                Ok(Node {
                    range: start,
                    value: Value::Str(s),
                })
            }
            Tok::Int(n) => {
                self.at += 1;
                Ok(Node {
                    range: start,
                    value: Value::Int(n),
                })
            }
            Tok::Float(f) => {
                self.at += 1;
                Ok(Node {
                    range: start,
                    value: Value::Float(f),
                })
            }
            Tok::Ident(name) => {
                self.at += 1;
                if self.peek(0) == Some(&Tok::Punct('(')) {
                    self.parens(start, Some((name, start)))
                } else {
                    Ok(Node {
                        range: start,
                        value: Value::Ident(name),
                    })
                }
            }
            Tok::Punct('(') => self.parens(start, None),
            Tok::Punct('[') => {
                self.at += 1;
                let mut items = Vec::new();
                while self.peek(0) != Some(&Tok::Punct(']')) {
                    items.push(self.value()?);
                    if self.peek(0) != Some(&Tok::Punct(']')) {
                        self.expect(',', "`,` or `]`")?;
                    }
                }
                let end = self.expect(']', "`]`")?;
                Ok(Node {
                    range: start.cover(end),
                    value: Value::List(items),
                })
            }
            Tok::Punct('{') => Err(ReadError {
                range: start,
                message: "a map can't be written in a data file in this compiler".into(),
            }),
            Tok::Punct(_) => Err(ReadError {
                range: start,
                message: format!("expected a value, found {}", self.found()),
            }),
        }
    }

    /// `(…)` after a name or alone: fields when the first is `name:`, else values.
    fn parens(
        &mut self,
        start: TextRange,
        name: Option<(String, TextRange)>,
    ) -> Result<Node, ReadError> {
        self.expect('(', "`(`")?;
        let fields = matches!(
            (self.peek(0), self.peek(1)),
            (Some(Tok::Ident(_)), Some(Tok::Punct(':')))
        );
        if fields {
            let mut out: Vec<(String, TextRange, Node)> = Vec::new();
            while self.peek(0) != Some(&Tok::Punct(')')) {
                let Some(Tok::Ident(f)) = self.peek(0).cloned() else {
                    return Err(ReadError {
                        range: self.here(),
                        message: format!("expected a field's name, found {}", self.found()),
                    });
                };
                let frange = self.here();
                self.at += 1;
                self.expect(':', "`:` after the field's name")?;
                let v = self.value()?;
                out.push((f, frange, v));
                if self.peek(0) != Some(&Tok::Punct(')')) {
                    self.expect(',', "`,` or `)`")?;
                }
            }
            let end = self.expect(')', "`)`")?;
            return Ok(Node {
                range: start.cover(end),
                value: Value::Record { name, fields: out },
            });
        }
        let mut items = Vec::new();
        while self.peek(0) != Some(&Tok::Punct(')')) {
            items.push(self.value()?);
            if self.peek(0) != Some(&Tok::Punct(')')) {
                self.expect(',', "`,` or `)`")?;
            }
        }
        let end = self.expect(')', "`)`")?;
        let range = start.cover(end);
        Ok(match name {
            // `Name()`: a record with every field left to its default.
            Some(name) if items.is_empty() => Node {
                range,
                value: Value::Record {
                    name: Some(name),
                    fields: Vec::new(),
                },
            },
            Some(name) => Node {
                range,
                value: Value::Call { name, items },
            },
            None => Node {
                range,
                value: Value::Tuple(items),
            },
        })
    }
}

/// The case of enum `enum_name` that was called `old` (its `was`) [O5; versioning-1].
fn renamed_case(prelude: &HostPrelude, enum_name: &str, old: &str) -> Option<String> {
    prelude
        .case_were
        .iter()
        .find(|(e, _, olds)| e == enum_name && olds.iter().any(|o| o == old))
        .map(|(_, now, _)| now.clone())
}

/// The struct that was called `old` (its `was`) [Q7; versioning-1].
pub fn renamed_struct(prelude: &HostPrelude, old: &str) -> Option<String> {
    prelude
        .struct_were
        .iter()
        .find(|(_, olds)| olds.iter().any(|o| o == old))
        .map(|(now, _)| now.clone())
}

/// One entry of a data kind the build read: the kind, by index in the prelude's
/// [`HostPrelude::data_kinds`], its key and its file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataEntry {
    pub kind: usize,
    pub key: String,
    pub file: String,
}

/// What [`check`] found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DataCheck {
    pub diagnostics: Vec<Diagnostic>,
    pub entries: Vec<DataEntry>,
    /// Every `text` value the files write, all the way down, trait values among
    /// them: words for players, which the build keys by their words in the mod's
    /// catalog, as the engine keys them at load as their writer's [data-text-keys].
    pub texts: Vec<DataText>,
    /// Every `Script("…")` the files write: checked against the mod's components
    /// once they are known ([`check_scripts`]) [Q1].
    pub scripts: Vec<ScriptUse>,
}

/// The dependency's struct that holds a `Script`, and the dependency: none for the
/// mod's own struct [Q1].
type HeldBy = Option<(String, String)>;

/// A `Script("world.Homes.has_bed")` a data file writes: the name, inside its quotes,
/// and the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptUse {
    pub name: String,
    pub range: TextRange,
    pub file: String,
    /// The struct that holds it and the dependency it is from, when it is a
    /// dependency's: that dependency's code calls it through the engine
    /// (`calls.call-script`), so this mod offers the function for it [Q1; the
    /// owner's decision, 2026-12-05].
    pub held_by: HeldBy,
}

/// Words a data file writes for a `text` field, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataText {
    pub words: String,
    /// The file, as the mod names it (`data/quests/harvest.ron`).
    pub file: String,
    /// The line the words are written on, from 1.
    pub line: u32,
}

/// The components the mod's data lists for a realm's scope, by key
/// (`data/scope_components/<name>.ron`: `ScopeComponents(scope: Realm(…),
/// components: ["game:questbook"])`, one or a list). A realm component hears
/// `player_joined` on the carrier of the realm the player is in [O8; rung 13]. A
/// file that doesn't read lists nothing here; the engine reports it at load.
pub fn realm_listed(data: &BTreeMap<String, String>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for (path, text) in data {
        if !is_entry_file("scope_components", path) {
            continue;
        }
        let Ok(node) = read(text) else { continue };
        let records = match node.value {
            Value::List(items) => items,
            _ => vec![node],
        };
        for r in records {
            let Value::Record { fields, .. } = r.value else {
                continue;
            };
            let realm = fields.iter().any(|(n, _, v)| {
                n == "scope" && matches!(&v.value, Value::Call { name, .. } if name.0 == "Realm")
            });
            for (n, _, v) in fields.iter().filter(|_| realm) {
                if let ("components", Value::List(items)) = (n.as_str(), &v.value) {
                    for i in items {
                        if let Value::Str(key) = &i.value {
                            out.insert(key.clone());
                        }
                    }
                }
            }
        }
    }
    out
}

/// Whether `path` (under `data/`) is a file of the kind in `dir`: a `.ron` in it,
/// not another mod's patch (`*.update.ron`, `*.final.ron`).
pub fn is_entry_file(dir: &str, path: &str) -> bool {
    path.strip_prefix(dir)
        .and_then(|rest| rest.strip_prefix('/'))
        .is_some_and(|rest| {
            rest.ends_with(".ron")
                && !rest.ends_with(".update.ron")
                && !rest.ends_with(".final.ron")
        })
}

/// A record with an id, as one entry holds it.
struct Rec {
    ty: String,
    id: String,
    /// The ids it had, from a `was: [string]` (or `[string]?`) field: the questbook's
    /// convention for a renamed id, which a `ref` to an old id names [Q7].
    was: Vec<String>,
    range: TextRange,
    /// How many records it is inside.
    depth: usize,
}

/// The `id` a record in a list writes, when it writes one as a string.
fn written_id(item: &Node) -> Option<String> {
    let Value::Record { fields, .. } = &item.value else {
        return None;
    };
    fields.iter().find_map(|(f, _, v)| match &v.value {
        Value::Str(s) if f == "id" => Some(s.clone()),
        _ => None,
    })
}

/// The id a record that leaves its out is given by P0613's fix, made once from what
/// it writes [Q7]: its `title` (`"Seeds of Change"` is `seeds_of_change`), else the
/// struct of its first value of a trait's (a task's `kind: Collect(…)` is
/// `collect`), else its own struct's name. Letters and digits are kept, in lower
/// case; an apostrophe goes; anything else separates words.
fn made_id(fields: &[(String, TextRange, Node)], struct_name: &str) -> Option<String> {
    let from_title = fields.iter().find_map(|(f, _, v)| match &v.value {
        Value::Str(s) if f == "title" => Some(s.clone()),
        _ => None,
    });
    let from_kind = || {
        fields.iter().find_map(|(_, _, v)| match &v.value {
            Value::Record {
                name: Some((n, _)), ..
            } => Some(n.clone()),
            Value::Call { name, .. } if name.0 != "Some" => Some(name.0.clone()),
            _ => None,
        })
    };
    [
        from_title,
        from_kind(),
        Some(HostPrelude::bare(struct_name).to_string()),
    ]
    .into_iter()
    .flatten()
    .map(|words| slug(&words))
    .find(|s| !s.is_empty())
}

/// `words` as an id: ASCII letters and digits in lower case, a capital starting a
/// new word (`CoinReward` is `coin_reward`), an apostrophe dropped, and any other
/// run of characters one `_`.
fn slug(words: &str) -> String {
    let mut out = String::new();
    let mut gap = false;
    let mut prev_lower = false;
    for c in words.chars() {
        if c == '\'' || c == '\u{2019}' {
            continue;
        }
        if c.is_ascii_alphanumeric() {
            if (gap || (c.is_ascii_uppercase() && prev_lower)) && !out.is_empty() {
                out.push('_');
            }
            gap = false;
            prev_lower = c.is_ascii_lowercase() || c.is_ascii_digit();
            out.push(c.to_ascii_lowercase());
        } else {
            gap = true;
            prev_lower = false;
        }
    }
    out
}

/// [`Diagnostic`] `d` with the fix that writes `id: "<id>"` first in `node`'s record,
/// when it is one written in brackets.
fn with_made_id(d: Diagnostic, node: &Node, id: &str) -> Diagnostic {
    let (at, text) = match &node.value {
        Value::Record { fields, .. } if !fields.is_empty() => {
            (fields[0].1.start, format!("id: \"{id}\", "))
        }
        Value::Record {
            name: Some((_, r)), ..
        } => (r.end + 1, format!("id: \"{id}\"")),
        Value::Record { name: None, .. } => (node.range.start + 1, format!("id: \"{id}\"")),
        _ => return d,
    };
    d.help("an id is made once, from the title, and kept when the title changes: progress is saved by it")
        .fix(
            format!("Add `id: \"{id}\"`"),
            TextRange::new(at, at),
            text,
        )
}

fn plural(words: &str) -> String {
    match words.strip_suffix('y') {
        Some(stem) => format!("{stem}ies"),
        None => format!("{words}s"),
    }
}

/// A `ref` as written: in which record, which field, to what.
struct RefUse {
    file: String,
    entry: String,
    /// The entry's root struct, in words (`chapter`).
    root: String,
    from_ty: String,
    from_id: Option<String>,
    field: String,
    target: String,
    id: String,
    range: TextRange,
    /// Written in a field marked `any`: one of the field's records is enough [Q39].
    any: bool,
}

struct Cx<'a> {
    prelude: &'a HostPrelude,
    assets: &'a Assets,
    namespace: &'a str,
    /// Whose schema the record being read is in: the dependency whose kind the
    /// file is and whose struct it is, or none for the mod's own [K5].
    origin: Option<String>,
    file: String,
    entry: String,
    root: String,
    diags: Vec<Diagnostic>,
    recs: Vec<Rec>,
    refs: Vec<RefUse>,
    /// The words of each `text` value read, and where [data-text-keys].
    texts: Vec<(String, TextRange)>,
    /// Each `Script("…")`'s name, and where, inside its quotes, and the
    /// dependency's struct that holds it, when it is one's [Q1].
    scripts: Vec<(String, TextRange, HeldBy)>,
    /// How many records the value being read is inside.
    depth: usize,
    /// The ids written in each list being read, innermost last: an id a missing
    /// one's fix makes is none of its siblings' [Q7].
    taken: Vec<Vec<String>>,
    /// Whether the field being read is marked `any` [Q39].
    any: bool,
}

/// The kinds a data file of the mod may be: its own, then its dependencies'
/// ([`HostPrelude::dep_data_kinds`]). A [`DataEntry`]'s `kind` counts in this order.
pub fn kinds(prelude: &HostPrelude) -> impl Iterator<Item = &crate::prelude::DataKindSig> {
    prelude.data_kinds.iter().chain(&prelude.dep_data_kinds)
}

/// The structs a field of trait `t` takes, in a record of `origin`'s schema (the
/// dependency whose kind and struct it is; none for the mod's own): the mod's own
/// structs that offer it, and the dependency's, as its surface says. The engine
/// reads a dependency's kind's trait field in its schema and in the schema of the
/// mod that wrote the file, so a third mod's struct is in neither [K5].
pub fn offering<'p>(prelude: &'p HostPrelude, origin: Option<&str>, t: u16) -> Vec<&'p StructSig> {
    // A record of the mod's own kind takes, for a dependency's trait, that
    // dependency's structs offering it too: the engine reads them in its schema,
    // keyed by its namespace (base-lib-4 E19) [Q2; trait-remainders].
    let owner = prelude.origins.get(&prelude.traits[t as usize].name);
    prelude
        .structs
        .iter()
        .filter(|s| {
            !s.file.is_empty()
                && s.traits.contains(&t)
                && match prelude.origins.get(&s.name) {
                    None => true,
                    Some(m) => Some(m.as_str()) == origin || (origin.is_none() && Some(m) == owner),
                }
        })
        .collect()
}

/// The traits a field of the mod's own kinds takes, all the way down (through the
/// structs that may fill them): a `pub` one's `pub` structs are called by the
/// dependents whose data holds them, through the host, as a dependent's are by a
/// library [Q2; trait-remainders].
pub fn own_kind_traits(prelude: &HostPrelude) -> BTreeSet<u16> {
    let mut out = BTreeSet::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut todo: Vec<Ty> = prelude
        .data_kinds
        .iter()
        .map(|k| prelude.structs[k.root as usize].ty)
        .collect();
    while let Some(ty) = todo.pop() {
        match ty {
            Ty::Opt(t) | Ty::List(t) => todo.push(*t),
            Ty::Struct(s) => {
                if seen.insert(s.name.clone()) {
                    todo.extend(s.fields.iter().map(|(_, t)| *t));
                }
            }
            Ty::Payload(p) => {
                if seen.insert(p.name.clone()) {
                    for (_, fields) in &p.cases {
                        todo.extend(fields.iter().map(|(_, t)| *t));
                    }
                }
            }
            Ty::Trait(t) if out.insert(t) => {
                for s in offering(prelude, None, t) {
                    todo.push(s.ty);
                }
            }
            _ => {}
        }
    }
    out
}

/// The traits a field of a dependency's kind takes, all the way down, each with the
/// dependencies whose kinds take it (by id): those the mod's own structs may offer
/// for the dependency's data, where the engine reads them in the dependency's
/// schema as `<its namespace>::<Trait>`, and its `calls.call-struct` reaches them
/// [K5].
pub fn dependency_traits(prelude: &HostPrelude) -> BTreeMap<u16, BTreeSet<String>> {
    let mut out: BTreeMap<u16, BTreeSet<String>> = BTreeMap::new();
    let mut todo: Vec<(Ty, String)> = prelude
        .dep_data_kinds
        .iter()
        .filter_map(|k| Some((prelude.structs[k.root as usize].ty, k.origin.clone()?)))
        .collect();
    let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
    while let Some((ty, origin)) = todo.pop() {
        match ty {
            Ty::Opt(t) | Ty::List(t) => todo.push((*t, origin)),
            Ty::Struct(s) => {
                if seen.insert((origin.clone(), s.name.clone())) {
                    todo.extend(s.fields.iter().map(|(_, t)| (*t, origin.clone())));
                }
            }
            Ty::Payload(p) => {
                if seen.insert((origin.clone(), p.name.clone())) {
                    for (_, fields) in &p.cases {
                        todo.extend(fields.iter().map(|(_, t)| (*t, origin.clone())));
                    }
                }
            }
            // A dependency's trait, first met for this kind's mod: its offering
            // structs' fields are the dependency's too.
            Ty::Trait(t)
                if prelude.is_foreign(&prelude.traits[t as usize].name)
                    && out.entry(t).or_default().insert(origin.clone()) =>
            {
                for s in offering(prelude, Some(origin.as_str()), t)
                    .into_iter()
                    .filter(|s| prelude.is_foreign(&s.name))
                {
                    todo.push((s.ty, origin.clone()));
                }
            }
            _ => {}
        }
    }
    out
}

/// Check every file of every kind the mod declares, and of its dependencies' `pub`
/// kinds [K5]. `files` are the mod's data files, by their path under `data/`;
/// `namespace` is the one the mod declares its keys in (its id, or its `mod.toml`'s
/// `namespace`).
pub fn check(
    prelude: &HostPrelude,
    assets: &Assets,
    files: &BTreeMap<String, String>,
    namespace: &str,
) -> DataCheck {
    let mut out = DataCheck::default();
    // Each entry's records, for the `ref`s that cross entries: by (entry key, type).
    let mut ids: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
    // A record's old ids, from its `was`, by (entry key, type): old id to today's.
    let mut aliases: Aliases = BTreeMap::new();
    let mut refs: Vec<RefUse> = Vec::new();
    for (k, kind) in kinds(prelude).enumerate() {
        let root = &prelude.structs[kind.root as usize];
        for (path, text) in files.iter().filter(|(p, _)| is_entry_file(&kind.dir, p)) {
            let file = format!("data/{path}");
            let node = match read(text) {
                Ok(n) => n,
                Err(e) => {
                    out.diagnostics
                        .push(Diagnostic::error("P0610", e.range, e.message).in_file(&file));
                    continue;
                }
            };
            let mut cx = Cx {
                prelude,
                assets,
                namespace,
                origin: kind.origin.clone(),
                file: file.clone(),
                entry: String::new(),
                root: lower_words(&root.name),
                diags: Vec::new(),
                recs: Vec::new(),
                refs: Vec::new(),
                texts: Vec::new(),
                scripts: Vec::new(),
                depth: 0,
                taken: Vec::new(),
                any: false,
            };
            if let Some(key) = cx.root(&node, root) {
                cx.entry = key.clone();
                for r in &mut cx.refs {
                    r.entry = key.clone();
                }
                for r in &cx.recs {
                    ids.entry((key.clone(), r.ty.clone()))
                        .or_default()
                        .insert(r.id.clone());
                    for old in &r.was {
                        aliases
                            .entry((key.clone(), r.ty.clone()))
                            .or_default()
                            .entry(old.clone())
                            .or_insert_with(|| r.id.clone());
                    }
                }
                if out.entries.iter().any(|e| e.kind == k && e.key == key) {
                    cx.diags.push(
                        Diagnostic::error(
                            "P0616",
                            node.range,
                            format!("two files of `{}` have the id `{key}`", kind.dir),
                        )
                        .in_file(&file),
                    );
                }
                out.entries.push(DataEntry {
                    kind: k,
                    key,
                    file: file.clone(),
                });
            }
            out.diagnostics
                .extend(cx.diags.into_iter().map(|d| d.in_file(&file)));
            refs.extend(cx.refs);
            out.scripts.extend(
                cx.scripts
                    .into_iter()
                    .map(|(name, range, held_by)| ScriptUse {
                        name,
                        range,
                        file: file.clone(),
                        held_by,
                    }),
            );
            out.texts
                .extend(cx.texts.into_iter().map(|(words, at)| DataText {
                    words,
                    file: file.clone(),
                    line: line_of(text, at.start),
                }));
        }
    }
    resolve_refs(&ids, &aliases, &refs, &mut out.diagnostics);
    circles(&refs, &ids, &mut out.diagnostics);
    out
}

/// The line, from 1, that byte `at` of `text` is on.
fn line_of(text: &str, at: u32) -> u32 {
    let at = (at as usize).min(text.len());
    1 + text.as_bytes()[..at]
        .iter()
        .filter(|b| **b == b'\n')
        .count() as u32
}

fn lower_words(name: &str) -> String {
    crate::predict::snake(name).replace('_', " ")
}

impl Cx<'_> {
    fn err(
        &mut self,
        code: &'static str,
        range: TextRange,
        msg: impl Into<String>,
    ) -> &mut Diagnostic {
        self.diags.push(Diagnostic::error(code, range, msg));
        self.diags.last_mut().expect("just pushed")
    }

    /// The entry's root: its `id` (the entry's key, `<mod>:<name>`), then its
    /// struct's fields. The key, when the id is there and right.
    fn root(&mut self, node: &Node, root: &StructSig) -> Option<String> {
        let Value::Record { name, fields } = &node.value else {
            self.err(
                "P0611",
                node.range,
                format!(
                    "a file in this folder is one `{}(…)`",
                    HostPrelude::bare(&root.name)
                ),
            );
            return None;
        };
        // Named by its own name, as the engine's schema names it, though the mod
        // holds it as `mod.Name` [X1].
        if let Some((n, r)) = name
            && *n != HostPrelude::bare(&root.name)
        {
            self.err(
                "P0611",
                *r,
                format!(
                    "a file in this folder is one `{}(…)`, and this is `{n}`",
                    HostPrelude::bare(&root.name)
                ),
            );
            return None;
        }
        let module = self.namespace.to_string();
        let key = match fields.iter().find(|(f, _, _)| f == "id") {
            None => {
                let at = name.as_ref().map_or(node.range, |(_, r)| *r);
                let made = made_id(fields, &root.name).map(|id| format!("{module}:{id}"));
                let d = self.err(
                    "P0613",
                    at,
                    format!(
                        "`{}` needs its `id`: `\"{module}:<name>\"`",
                        HostPrelude::bare(&root.name)
                    ),
                );
                if let Some(id) = made {
                    *d = with_made_id(d.clone(), node, &id);
                }
                None
            }
            Some((_, _, v)) => {
                match &v.value {
                    Value::Str(id) => match id.split_once(':') {
                        // `/` joins an entry's key to a record's id [rung 13].
                        Some((ns, rest)) if ns == module && rest.contains('/') => {
                            self.err(
                                "P0620",
                                v.inner(),
                                "an id can't hold `/`: it joins an entry's key to a record's id",
                            );
                            None
                        }
                        Some((ns, rest)) if ns == module && !rest.is_empty() => Some(id.clone()),
                        _ => {
                            self.err(
                            "P0616",
                            v.inner(),
                            format!("an entry's id is `{module}:<name>`, in this mod's own namespace"),
                        );
                            None
                        }
                    },
                    _ => {
                        self.err(
                            "P0611",
                            v.range,
                            "an entry's id is a string, `\"<mod>:<name>\"`",
                        );
                        None
                    }
                }
            }
        };
        self.record(node, root, true);
        key
    }

    /// A record of struct `sig`: every field it needs and none it hasn't. A struct of
    /// one field may be written with its value alone, `Every("1d")` [Q6].
    fn record(&mut self, node: &Node, sig: &StructSig, root: bool) {
        let one: Vec<(String, TextRange, Node)>;
        let fields: &[(String, TextRange, Node)] = match &node.value {
            Value::Record { fields, .. } => fields,
            Value::Ident(n) if *n == HostPrelude::bare(&sig.name) => &[],
            Value::Call { name, items } if name.0 == HostPrelude::bare(&sig.name) => {
                let shape = sig.shape();
                match (shape.fields.as_slice(), items.as_slice()) {
                    ([(field, _)], [value]) if !(root && field == "id") => {
                        one = vec![(field.clone(), name.1, value.clone())];
                        &one
                    }
                    _ => {
                        let want = HostPrelude::bare(&sig.name).to_string();
                        let named: Vec<String> = shape
                            .fields
                            .iter()
                            .map(|(f, _)| format!("{f}: …"))
                            .collect();
                        let d = self.err(
                            "P0611",
                            node.range,
                            format!(
                                "`{want}` has {} fields: write each by name, `{want}({})`",
                                shape.fields.len(),
                                named.join(", ")
                            ),
                        );
                        *d = d
                            .clone()
                            .help("a struct of one field may be written with its value alone");
                        return;
                    }
                }
            }
            _ => {
                let want = HostPrelude::bare(&sig.name).to_string();
                self.err(
                    "P0611",
                    node.range,
                    format!("expected a `{want}`, written `{want}(…)` or `(…)`"),
                );
                return;
            }
        };
        let shape = sig.shape();
        let mut seen: Vec<&str> = Vec::new();
        let mut id: Option<(String, TextRange)> = None;
        let mut was: Vec<String> = Vec::new();
        self.depth += 1;
        for (fname, frange, v) in fields {
            if seen.contains(&fname.as_str()) {
                self.err("P0612", *frange, format!("`{fname}` is written twice"));
                continue;
            }
            seen.push(fname);
            if root && fname == "id" && shape.field("id").is_none_or(|(_, t)| t == Ty::Str) {
                // The entry's key: [`Self::root`] read it.
                continue;
            }
            let Some((i, ty)) = shape.field(fname) else {
                let near = closest(fname, shape.fields.iter().map(|(f, _)| f.as_str()))
                    .map(str::to_string);
                let sname = HostPrelude::bare(&sig.name).to_string();
                let d = self.err(
                    "P0612",
                    *frange,
                    format!("`{sname}` has no field `{fname}`"),
                );
                if let Some(c) = near {
                    *d = d.clone().help(format!("did you mean `{c}`?"));
                }
                continue;
            };
            if fname == "id"
                && ty == Ty::Str
                && let Value::Str(s) = &v.value
            {
                id = Some((s.clone(), v.inner()));
            }
            // `was: ["…"]`, or `Some([…])` where it may be missing.
            let list = match &v.value {
                Value::Call { name, items } if name.0 == "Some" && items.len() == 1 => {
                    &items[0].value
                }
                other => other,
            };
            if fname == "was"
                && (ty == Ty::list(Ty::Str) || ty == Ty::opt(Ty::list(Ty::Str)))
                && let Value::List(items) = list
            {
                was = items
                    .iter()
                    .filter_map(|i| match &i.value {
                        Value::Str(s) => Some(s.clone()),
                        _ => None,
                    })
                    .collect();
            }
            if sig.scripts.get(i).copied().unwrap_or(false) {
                let held_by = self
                    .prelude
                    .origins
                    .get(&sig.name)
                    .map(|m| (sig.name.clone(), m.clone()));
                self.script(v, ty, fname, held_by.as_ref());
                continue;
            }
            let target = sig.refs.get(i).cloned().flatten();
            let any = sig.any_of.get(i).copied().unwrap_or(false);
            let outer = std::mem::replace(&mut self.any, any);
            self.value(v, ty, fname, target.as_deref(), sig);
            self.any = outer;
        }
        for (i, (fname, ty)) in shape.fields.iter().enumerate() {
            if seen.contains(&fname.as_str()) || (root && fname == "id") {
                continue;
            }
            let has_default = sig.defaults.get(i).is_some_and(Option::is_some);
            if has_default || matches!(ty, Ty::Opt(_)) {
                continue;
            }
            let at = match &node.value {
                Value::Record {
                    name: Some((_, r)), ..
                } => *r,
                _ => TextRange::new(node.range.start, node.range.start + 1),
            };
            let sname = HostPrelude::bare(&sig.name).to_string();
            // A record's id, made once from its title (or its kind) by the fix and
            // kept in the file, so a retitle changes nothing [Q7].
            let made = (fname == "id" && *ty == Ty::Str)
                .then(|| made_id(fields, &sig.name))
                .flatten()
                .map(|id| {
                    let taken = self.taken.last().cloned().unwrap_or_default();
                    let mut unique = id.clone();
                    let mut n = 2;
                    while taken.contains(&unique) {
                        unique = format!("{id}_{n}");
                        n += 1;
                    }
                    if let Some(t) = self.taken.last_mut() {
                        t.push(unique.clone());
                    }
                    unique
                });
            let d = self.err("P0613", at, format!("`{sname}` needs `{fname}`"));
            if let Some(id) = made {
                *d = with_made_id(d.clone(), node, &id);
            }
        }
        self.depth -= 1;
        if let Some((id, range)) = &id
            && id.contains('/')
        {
            self.err(
                "P0620",
                *range,
                "an id can't hold `/`: it joins an entry's key to a record's id",
            );
        }
        if let Some((id, range)) = id {
            self.recs.push(Rec {
                // By its own name, as a `ref` to it is written [X1].
                ty: HostPrelude::bare(&sig.name).to_string(),
                id: id.clone(),
                was,
                range,
                depth: self.depth + 1,
            });
            // The `ref`s written inside this record are from it.
            for r in self
                .refs
                .iter_mut()
                .filter(|r| r.from_ty == HostPrelude::bare(&sig.name) && r.from_id.is_none())
            {
                r.from_id = Some(id.clone());
            }
        }
    }

    fn value(&mut self, v: &Node, ty: Ty, field: &str, target: Option<&str>, owner: &StructSig) {
        let wrong = |cx: &mut Self, want: &str| {
            cx.err("P0611", v.range, format!("`{field}` is {want}"));
        };
        match ty {
            Ty::Opt(inner) => match &v.value {
                Value::Ident(n) if n == "None" => {}
                Value::Call { name, items } if name.0 == "Some" && items.len() == 1 => {
                    self.value(&items[0], *inner, field, target, owner);
                }
                _ => self.value(v, *inner, field, target, owner),
            },
            Ty::List(inner) => match &v.value {
                Value::List(items) => {
                    let from = self.recs.len();
                    self.taken
                        .push(items.iter().filter_map(written_id).collect());
                    for item in items {
                        self.value(item, *inner, field, target, owner);
                    }
                    self.taken.pop();
                    self.siblings(from, &owner.name);
                }
                _ => wrong(self, "a list, `[…]`"),
            },
            Ty::Int => {
                if !matches!(v.value, Value::Int(_)) {
                    wrong(self, "a whole number");
                }
            }
            Ty::Float => {
                if !matches!(v.value, Value::Int(_) | Value::Float(_)) {
                    wrong(self, "a number");
                }
            }
            Ty::Bool => {
                if !matches!(&v.value, Value::Ident(b) if b == "true" || b == "false") {
                    wrong(self, "`true` or `false`");
                }
            }
            // A time, written as code writes one, in a string: `"1d"`, `"12h"`,
            // `"1.5s"`. A spelling that is no time is an error here, never a value
            // the reading code finds wrong at run time [R8-5; the owner's decision,
            // 2026-12-05].
            Ty::Time => match &v.value {
                Value::Str(s) if data_time(s).is_some() => {}
                Value::Str(s) => {
                    let d = self.err(
                        "P0611",
                        v.inner(),
                        format!("`{field}` is a time, and `{s}` is no time"),
                    );
                    *d = d.clone().help(TIME_HELP);
                }
                _ => {
                    let d = self.err(
                        "P0611",
                        v.range,
                        format!("`{field}` is a time, as a string"),
                    );
                    *d = d.clone().help(TIME_HELP);
                }
            },
            Ty::Str | Ty::Text => match &v.value {
                Value::Str(s) => {
                    // Words for players: the catalog's, keyed by their words. An
                    // empty one is no message [data-text-keys].
                    if ty == Ty::Text && target.is_none() && !s.is_empty() {
                        self.texts.push((s.clone(), v.range));
                    }
                    if let Some(t) = target {
                        self.refs.push(RefUse {
                            file: self.file.clone(),
                            entry: self.entry.clone(),
                            root: self.root.clone(),
                            from_ty: HostPrelude::bare(&owner.name).to_string(),
                            from_id: None,
                            field: field.to_string(),
                            target: t.to_string(),
                            id: s.clone(),
                            range: v.inner(),
                            any: self.any,
                        });
                    }
                }
                _ if target.is_some() => wrong(self, "the id of a record, as a string"),
                _ => wrong(self, "text, as a string"),
            },
            Ty::Host(h) if h.repr == Repr::Asset => {
                let kind = self
                    .prelude
                    .types
                    .get(h.id as usize)
                    .and_then(|t| t.asset_kind.clone())
                    .unwrap_or_default();
                match &v.value {
                    // A tag is written as the engine keys it, `ns:a.b`, its only
                    // identity; `ns:tag/a/b` is source's spelling of it, not data's
                    // (owner, 2026-11-22; item 657).
                    Value::Str(key) if kind == "tag" && key.contains(":tag/") => {
                        let engine = crate::items::tag_engine_key(key);
                        let d = self.err(
                            "P0615",
                            v.inner(),
                            format!("a data file names a tag by its key, `{engine}`, not `{key}`"),
                        );
                        *d = d
                            .clone()
                            .help("`@ns:tag/a/b` is how scripts write a tag; its key is `ns:a.b`")
                            .fix(
                                format!("Use \"{engine}\""),
                                v.inner(),
                                format!("\"{engine}\""),
                            );
                    }
                    Value::Str(written) => {
                        // The catalog keys a tag as source spells it; a message names
                        // it as the data does.
                        let tag = kind == "tag";
                        let key = &if tag {
                            crate::items::tag_source_key(written)
                        } else {
                            written.clone()
                        };
                        let shown = |k: &str| {
                            if tag {
                                crate::items::tag_engine_key(k)
                            } else {
                                k.to_string()
                            }
                        };
                        // A key the entry was released under: the engine reads it as
                        // the entry, with a warning [X6, renamed data keys].
                        if let Some(now) = self.assets.renamed_as(key, &kind) {
                            let now = shown(now);
                            let d = Diagnostic::warning(
                                "P0449",
                                v.inner(),
                                format!("`{written}` was renamed `{now}`"),
                            )
                            .help(format!(
                                "name it `{now}`: the old key works until its mod's next major version"
                            ));
                            self.diags.push(d);
                        } else if !self.assets.has(key, &kind) {
                            let near = closest(
                                key,
                                self.assets.keys().filter(|k| self.assets.has(k, &kind)),
                            )
                            .map(shown);
                            let d = self.err(
                                "P0615",
                                v.inner(),
                                format!("there is no {kind} `{written}`"),
                            );
                            if let Some(c) = near {
                                *d = d.clone().help(format!("did you mean `{c}`?"));
                            }
                        }
                    }
                    _ => wrong(self, &format!("the key of {kind}, as a string")),
                }
            }
            Ty::Enum(e) => {
                let cases = self.prelude.enums[e as usize].cases.clone();
                match &v.value {
                    Value::Ident(c) if cases.contains(c) => {}
                    Value::Ident(c) => {
                        let ename = self.prelude.enums[e as usize].name.clone();
                        let near = closest(c, cases.iter().map(String::as_str)).map(str::to_string);
                        let now = renamed_case(self.prelude, &ename, c);
                        let d = self.err("P0611", v.range, format!("`{ename}` has no case `{c}`"));
                        // An old name: the data says the case's name now [O5].
                        if let Some(now) = now {
                            *d = d
                                .clone()
                                .help(format!(
                                    "`{c}` is `{now}` now: the engine reads data by today's names"
                                ))
                                .fix(format!("Use {now}"), v.range, now);
                        } else if let Some(n) = near {
                            *d = d.clone().help(format!("did you mean `{n}`?"));
                        }
                    }
                    _ => wrong(self, "one of its cases, by name"),
                }
            }
            Ty::Payload(p) => {
                let (case, fields): (&str, &[(String, TextRange, Node)]) = match &v.value {
                    Value::Ident(c) => (c, &[]),
                    Value::Record {
                        name: Some((c, _)),
                        fields,
                    } => (c, fields),
                    _ => {
                        wrong(self, "one of its cases, `case` or `case(value: …)`");
                        return;
                    }
                };
                let Some(ci) = p.cases.iter().position(|(c, _)| c == case) else {
                    let near =
                        closest(case, p.cases.iter().map(|(c, _)| c.as_str())).map(str::to_string);
                    let pname = p.name.clone();
                    let now = renamed_case(self.prelude, &pname, case);
                    // Where the case's name is written: the value, or its record's name.
                    let at = match &v.value {
                        Value::Record {
                            name: Some((_, r)), ..
                        } => *r,
                        _ => v.range,
                    };
                    let d = self.err("P0611", v.range, format!("`{pname}` has no case `{case}`"));
                    if let Some(now) = now {
                        *d = d
                            .clone()
                            .help(format!(
                                "`{case}` is `{now}` now: the engine reads data by today's names"
                            ))
                            .fix(format!("Use {now}"), at, now);
                    } else if let Some(n) = near {
                        *d = d.clone().help(format!("did you mean `{n}`?"));
                    }
                    return;
                };
                let defaults = self
                    .prelude
                    .case_defaults
                    .iter()
                    .find(|(t, c, _)| *t == ty && usize::from(*c) == ci)
                    .map(|(_, _, d)| d.clone())
                    .unwrap_or_default();
                for (i, (vname, vty)) in p.cases[ci].1.iter().enumerate() {
                    match fields.iter().find(|(f, _, _)| f == vname) {
                        Some((_, _, x)) => self.value(x, *vty, vname, None, owner),
                        None if defaults.get(i).is_some_and(Option::is_some) => {}
                        None => {
                            self.err("P0613", v.range, format!("`.{case}` needs `{vname}`"));
                        }
                    }
                }
                for (f, fr, _) in fields {
                    if !p.cases[ci].1.iter().any(|(n, _)| n == f) {
                        self.err("P0612", *fr, format!("`.{case}` has no value `{f}`"));
                    }
                }
            }
            Ty::Struct(s) => {
                let Some(sig) = self.prelude.structs.iter().find(|x| x.ty == Ty::Struct(s)) else {
                    return;
                };
                self.record(v, sig, false);
            }
            Ty::Trait(t) => {
                let tname = self.prelude.traits[t as usize].name.clone();
                let name = match &v.value {
                    Value::Record {
                        name: Some((n, r)), ..
                    } => Some((n.clone(), *r)),
                    Value::Ident(n) => Some((n.clone(), v.range)),
                    // A struct of one field with its value alone: `Check(Script(…))`.
                    Value::Call { name, .. } if name.0 != "Some" => Some(name.clone()),
                    _ => None,
                };
                let Some((n, r)) = name else {
                    wrong(
                        self,
                        &format!("a struct that offers `{tname}`, written `Name(…)`"),
                    );
                    return;
                };
                let prelude = self.prelude;
                let offering: Vec<&StructSig> = offering(prelude, self.origin.as_deref(), t);
                // A data file names a struct by its own name: the engine reads the
                // file as it is, its reader has no name qualified by a mod, and it
                // takes the struct of the name in the kind's mod's schema first,
                // then the others the field takes [X1; K5].
                if let Some((q, bare)) = n.split_once('.') {
                    let d = self.err(
                        "P0610",
                        r,
                        format!("a data file names a struct by its own name: `{bare}`, not `{n}`"),
                    );
                    *d = d.clone().help(format!(
                        "the engine reads `{bare}` in the schema of the kind's mod first, then in this mod's and the trait's; `{q}.` is no name to it"
                    ));
                    return;
                }
                let schemas = |s: &StructSig| match self.origin.as_deref() {
                    Some(kind) => prelude.is_foreign(&s.name) && prelude.mod_of(&s.name) == kind,
                    None => !prelude.is_foreign(&s.name),
                };
                let named: Vec<&StructSig> = prelude
                    .structs
                    .iter()
                    .filter(|x| !x.file.is_empty() && HostPrelude::bare(&x.name) == n)
                    .collect();
                let taken: Vec<&StructSig> = named
                    .iter()
                    .copied()
                    .filter(|x| offering.iter().any(|o| o.name == x.name))
                    .collect();
                // Two the field takes, neither the kind's mod's: the engine can't say
                // which, and neither can this [X1].
                if taken.len() > 1 && !taken.iter().any(|x| schemas(x)) {
                    let d = crate::items::clash_error(
                        &n,
                        "struct",
                        prelude.mod_of(&taken[0].name),
                        prelude.mod_of(&taken[1].name),
                        r,
                    )
                    .help("a data file has no way to say which: one of the two has to be renamed");
                    self.diags.push(d);
                    return;
                }
                let pick = taken
                    .iter()
                    .find(|x| schemas(x))
                    .or(taken.first())
                    .or(named.first())
                    .copied();
                match pick {
                    Some(sig) if offering.iter().any(|o| o.name == sig.name) => {
                        // The mod's own struct is read in the mod's own schema, and
                        // what it holds is the mod's [K5]; a dependency's in the mod's
                        // own kind, in that dependency's [Q2; trait-remainders].
                        let outer = match prelude.is_foreign(&sig.name) {
                            true if self.origin.is_none() => {
                                Some(self.origin.replace(prelude.mod_of(&sig.name).to_string()))
                            }
                            true => None,
                            false => Some(self.origin.take()),
                        };
                        self.record(v, sig, false);
                        if let Some(o) = outer {
                            self.origin = o;
                        }
                    }
                    found => {
                        let names: Vec<String> = offering
                            .iter()
                            .map(|s| format!("`{}`", HostPrelude::bare(&s.name)))
                            .collect();
                        let near = closest(&n, offering.iter().map(|s| HostPrelude::bare(&s.name)))
                            .map(str::to_string);
                        let msg = match found {
                            // Another mod's: the engine reads this field in the
                            // schema of the kind's mod and of the file's, and the
                            // struct is in neither [K5].
                            Some(sig) if sig.traits.contains(&t) => match self.origin.as_deref() {
                                Some(kind) => format!(
                                    "`{n}` is `{}`'s: here `{tname}` is a struct of `{kind}`'s or of this mod's",
                                    prelude.mod_of(&sig.name)
                                ),
                                // A struct of a third mod: the engine reads the
                                // field in this mod's schema and the trait's mod's.
                                None if prelude.is_foreign(&tname) => format!(
                                    "`{n}` is `{}`'s: here `{tname}` is a struct of this mod's or of `{}`'s",
                                    prelude.mod_of(&sig.name),
                                    prelude.mod_of(&tname)
                                ),
                                None => format!(
                                    "`{n}` is `{}`'s: here `{tname}` is a struct of this mod's",
                                    prelude.mod_of(&sig.name)
                                ),
                            },
                            Some(_) => format!("`{n}` doesn't offer `{tname}`"),
                            None => format!("there is no struct `{n}`"),
                        };
                        // A struct's old name: the data says its name now [Q7].
                        let now = renamed_struct(self.prelude, &n)
                            .filter(|now| offering.iter().any(|s| s.name == *now));
                        let help = match (&now, near) {
                            (Some(now), _) => format!(
                                "`{n}` is `{now}` now: the engine reads data by today's names"
                            ),
                            (None, Some(c)) => format!("did you mean `{c}`?"),
                            (None, None) if names.is_empty() => {
                                format!("no struct of this mod offers `{tname}`")
                            }
                            (None, None) => format!(
                                "`{field}` takes a struct that offers `{tname}`: {}",
                                names.join(", ")
                            ),
                        };
                        let d = self.err("P0614", r, msg);
                        *d = d.clone().help(help);
                        if let Some(now) = now {
                            *d = d.clone().fix(format!("Use {now}"), r, now);
                        }
                    }
                }
            }
            _ => {
                let what = crate::items::a_type(self.prelude, ty);
                self.err(
                    "P0611",
                    v.range,
                    format!("`{field}` is {what}, which a data file can't hold in this compiler"),
                );
            }
        }
    }

    /// A field of type `Script`: `Script("world.Homes.has_bed")`, a world component's
    /// function, whose name is checked once the components are known [Q1].
    fn script(&mut self, v: &Node, ty: Ty, field: &str, held_by: Option<&(String, String)>) {
        match (ty, &v.value) {
            (Ty::Opt(_), Value::Ident(n)) if n == "None" => {}
            (Ty::Opt(inner), Value::Call { name, items })
                if name.0 == "Some" && items.len() == 1 =>
            {
                self.script(&items[0], *inner, field, held_by);
            }
            (Ty::Opt(inner), _) => self.script(v, *inner, field, held_by),
            (Ty::List(inner), Value::List(items)) => {
                for item in items {
                    self.script(item, *inner, field, held_by);
                }
            }
            (Ty::List(_), _) => {
                self.err("P0611", v.range, format!("`{field}` is a list, `[…]`"));
            }
            (_, Value::Call { name, items })
                if name.0 == crate::prelude::SCRIPT && items.len() == 1 =>
            {
                match &items[0].value {
                    Value::Str(s) => {
                        self.scripts
                            .push((s.clone(), items[0].inner(), held_by.cloned()))
                    }
                    _ => {
                        self.err(
                            "P0611",
                            items[0].range,
                            "`Script(…)` names a function in a string: `Script(\"world.Homes.has_bed\")`",
                        );
                    }
                }
            }
            _ => {
                self.err(
                    "P0611",
                    v.range,
                    format!(
                        "`{field}` is a world component's function, written `Script(\"world.<Component>.<function>\")`"
                    ),
                );
            }
        }
    }

    /// The records a list just added (from `from` on, its own items only, not
    /// what they hold): their ids unique among them, the second the mistake. A
    /// quest's id is its chapter's, a task's its quest's [Q7].
    fn siblings(&mut self, from: usize, parent: &str) {
        let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
        let mut twice = Vec::new();
        for r in &self.recs[from..] {
            if r.depth != self.depth + 1 {
                continue;
            }
            if !seen.insert((r.ty.clone(), r.id.clone())) {
                twice.push((
                    r.range,
                    format!(
                        "two {} have the id `{}` in this {}",
                        plural(&lower_words(&r.ty)),
                        r.id,
                        lower_words(parent)
                    ),
                ));
            }
        }
        for (range, msg) in twice {
            self.err("P0617", range, msg);
        }
    }
}

/// A function of the mod's own a `Script` can name: one its source writes (not one
/// the build makes).
fn own_script_fn(f: &crate::items::FnSig) -> bool {
    f.getter.is_none() && f.held.is_none() && f.default_of.is_none() && f.of_handler.is_none()
}

/// Whether `f` is what code calls a `Script` as: given a `Player`, it gives a `bool`
/// [Q1; the owner's decision, 2026-12-04].
fn script_shaped(f: &crate::items::FnSig) -> bool {
    f.ret == Ty::Bool && matches!(f.params.as_slice(), [p] if p.ty == Ty::Player)
}

/// The functions a `Script` value can be in a run of this build: each name the mod's
/// data writes (`world.Homes.has_bed`) that is one of its own components' functions
/// given a `Player` and giving a `bool`, as `(name, component, function)` by index,
/// in name order, once each. What code calls a `Script` with is one of these, or a
/// function another mod's data names, which the engine calls in that mod
/// (`calls.call-script`) [Q1; the owner's decisions, 2026-12-04 and 2026-12-05].
pub fn script_targets(
    names: &[String],
    components: &[crate::items::ComponentSig],
) -> Vec<(String, usize, usize)> {
    let mut out: Vec<(String, usize, usize)> = Vec::new();
    for written in names {
        let Some((comp, name)) = written
            .strip_prefix("world.")
            .and_then(|r| r.split_once('.'))
        else {
            continue;
        };
        let Some(ci) = components
            .iter()
            .position(|c| c.is_component() && c.foreign.is_none() && c.name == comp)
        else {
            continue;
        };
        let Some(fi) = components[ci]
            .fns
            .iter()
            .position(|f| own_script_fn(f) && f.name == name && script_shaped(f))
        else {
            continue;
        };
        if !out.iter().any(|(w, ..)| w == written) {
            out.push((written.clone(), ci, fi));
        }
    }
    out.sort();
    out
}

/// What calling a `Script` value is in a run (`condition(player)`): the value's name,
/// held in local `name`, against each of `targets` ([`script_targets`]) in turn; the
/// one it is, called on the world's carrier with the player in local `player`, as
/// `world.Homes.has_bed(player)` would be. A name none of them is goes to the host
/// ([`crate::thir::ExprKind::ScriptCall`]): a name another mod's data wrote, keyed by
/// that mod (`<mod>::world.Farm.ripe`), is that mod's function, which the engine
/// calls in it; any other gives `false`. None on a host whose world has no carrier
/// [Q1; the owner's decisions, 2026-12-04 and 2026-12-05].
pub fn script_call(
    prelude: &HostPrelude,
    components: &[crate::items::ComponentSig],
    targets: &[(String, usize, usize)],
    name: crate::thir::LocalId,
    player: crate::thir::LocalId,
    at: TextRange,
) -> Option<crate::thir::Expr> {
    use crate::thir::{BinOp, Expr, ExprKind};
    let world = prelude.global("world")?;
    let carrier = prelude.member(world.result, "carrier")?;
    let expr = |kind, ty| Expr {
        kind,
        ty,
        range: at,
    };
    let mut out = expr(
        ExprKind::ScriptCall {
            name: Box::new(expr(ExprKind::Local(name), Ty::Str)),
            player: Box::new(expr(ExprKind::Local(player), Ty::Player)),
        },
        Ty::Bool,
    );
    for (written, ci, fi) in targets.iter().rev() {
        let f = &components[*ci].fns[*fi];
        let world = expr(
            ExprKind::HostCall {
                binding: world.id,
                receiver: Box::new(expr(ExprKind::Error, Ty::Unit)),
                args: Vec::new(),
                missing: None,
            },
            world.result,
        );
        let on = expr(
            ExprKind::HostCall {
                binding: carrier.id,
                receiver: Box::new(world),
                args: Vec::new(),
                missing: None,
            },
            Ty::Entity,
        );
        let call = expr(
            ExprKind::RemoteCall {
                entity: Box::new(on),
                component: *ci as u16,
                func: *fi,
                qualified: f.qualified.clone(),
                args: vec![expr(ExprKind::Local(player), Ty::Player)],
                fails: f.fails,
                waits: None,
            },
            Ty::Bool,
        );
        let cond = expr(
            ExprKind::Binary(
                BinOp::Eq,
                Box::new(expr(ExprKind::Local(name), Ty::Str)),
                Box::new(expr(ExprKind::Str(written.clone()), Ty::Str)),
            ),
            Ty::Bool,
        );
        out = expr(
            ExprKind::If {
                cond: Box::new(cond),
                then: Vec::new(),
                then_value: Box::new(call),
                otherwise: Vec::new(),
                else_value: Box::new(out),
            },
            Ty::Bool,
        );
    }
    Some(out)
}

/// Each `Script("…")` the mod's data files write, against its components [Q1]: a
/// world component's function (`world.Homes.has_bed`) that computes only, by H3's
/// rule, as `computes_only` says, `(component, function)` by index, given a `Player`
/// and giving a `bool`, as code calls it [the owner's decision, 2026-12-04]. The
/// data file is checked against the scripts it names, both ways: a function deleted
/// or renamed is an error in the data file. Errors are P0624, at the name. A `Script`
/// in a dependency's struct is checked alike: it names this mod's function, which the
/// dependency's code calls through the engine [Q1; the owner's decision,
/// 2026-12-05].
pub fn check_scripts(
    uses: &[ScriptUse],
    components: &[crate::items::ComponentSig],
    computes_only: &BTreeSet<(usize, usize)>,
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let comps: Vec<usize> = (0..components.len())
        .filter(|&i| components[i].is_component() && components[i].foreign.is_none())
        .collect();
    let own = own_script_fn;
    for u in uses {
        let (written, at) = (u.name.as_str(), u.range);
        let mut say = |d: Diagnostic| out.push(d.in_file(&u.file));
        let Some(rest) = written.strip_prefix("world.") else {
            // A bare name: the world component that has it, when one does.
            let has: Vec<&str> = comps
                .iter()
                .filter(|&&ci| {
                    components[ci]
                        .fns
                        .iter()
                        .any(|f| own(f) && f.name == written)
                })
                .map(|&ci| components[ci].name.as_str())
                .collect();
            let d = Diagnostic::error(
                "P0624",
                at,
                format!(
                    "`{written}` isn't a world component's function: data names one `world.<Component>.<function>`"
                ),
            );
            say(match has.as_slice() {
                [c] => d.fix(
                    format!("Use world.{c}.{written}"),
                    at,
                    format!("world.{c}.{written}"),
                ),
                _ => d,
            });
            continue;
        };
        let Some((comp, name)) = rest.split_once('.') else {
            say(Diagnostic::error(
                "P0624",
                at,
                format!(
                    "`{written}` names no function: data names one `world.<Component>.<function>`"
                ),
            ));
            continue;
        };
        let Some(&ci) = comps.iter().find(|&&ci| components[ci].name == comp) else {
            let close = closest(comp, comps.iter().map(|&ci| components[ci].name.as_str()));
            let d = Diagnostic::error("P0624", at, format!("this mod has no component `{comp}`"));
            say(match close {
                Some(c) => d.help(format!("did you mean `{c}`?")).fix(
                    format!("Use world.{c}.{name}"),
                    at,
                    format!("world.{c}.{name}"),
                ),
                None => d,
            });
            continue;
        };
        let c = &components[ci];
        let Some(fi) = c.fns.iter().position(|f| own(f) && f.name == name) else {
            let close = closest(
                name,
                c.fns.iter().filter(|f| own(f)).map(|f| f.name.as_str()),
            );
            let d = Diagnostic::error("P0624", at, format!("`{comp}` has no function `{name}`"))
                .help("data files are checked against the scripts they name, both ways");
            say(match close {
                Some(f) => d
                    .help(format!("did you mean `{f}`? Data files are checked against the scripts they name, both ways."))
                    .fix(format!("Use world.{comp}.{f}"), at, format!("world.{comp}.{f}")),
                None => d,
            });
            continue;
        };
        let f = &c.fns[fi];
        if !script_shaped(f) && !f.ret.is_error() && f.params.iter().all(|p| !p.ty.is_error()) {
            say(
                Diagnostic::error(
                    "P0624",
                    at,
                    format!(
                        "code calls a `Script` with a player for a `bool`, and `{comp}.{name}` isn't `fn {name}(player: Player) -> bool`"
                    ),
                )
                .help("give it one parameter, a `Player`, and make it return a `bool`"),
            );
            continue;
        }
        if !computes_only.contains(&(ci, fi)) {
            say(
                Diagnostic::error(
                    "P0624",
                    at,
                    format!("`{comp}.{name}` changes something, and a function data names may only work things out"),
                )
                .help("it is asked whenever its holder looks, so its answer can't depend on how often: read the world and change nothing (no `wait`, var changes, `emit`, `start` or `random`)"),
            );
        }
    }
    out
}

/// Old ids to today's, by (entry key, type).
type Aliases = BTreeMap<(String, String), BTreeMap<String, String>>;

/// Each `ref` names a record: in its own entry by id, or in another of the kind's
/// entries as `<entry key>/<id>`. A record's old id, listed in its `was`, is still an
/// error, since the engine resolves refs by today's ids, but it names today's, with
/// a fix [Q7].
fn resolve_refs(
    ids: &BTreeMap<(String, String), BTreeSet<String>>,
    aliases: &Aliases,
    refs: &[RefUse],
    diags: &mut Vec<Diagnostic>,
) {
    for r in refs {
        let (entry, id) = match r.id.split_once('/') {
            Some((e, id)) => (e.to_string(), id.to_string()),
            None => (r.entry.clone(), r.id.clone()),
        };
        let known = ids.get(&(entry.clone(), r.target.clone()));
        if known.is_some_and(|k| k.contains(&id)) {
            continue;
        }
        let what = lower_words(&r.target);
        let place = if entry == r.entry {
            format!("in this {}", r.root)
        } else {
            format!("in `{entry}`")
        };
        let mut d = Diagnostic::error(
            "P0618",
            r.range,
            format!("there is no {what} `{id}` {place}"),
        );
        let now = aliases
            .get(&(entry.clone(), r.target.clone()))
            .and_then(|a| a.get(&id))
            .filter(|now| known.is_some_and(|k| k.contains(*now)));
        if let Some(now) = now {
            let written = match r.id.split_once('/') {
                Some((e, _)) => format!("{e}/{now}"),
                None => now.clone(),
            };
            d = d
                .help(format!(
                    "`{id}` is `{now}` now: it lists the old id in `was`"
                ))
                .fix(format!("Use {written}"), r.range, written);
        } else if let Some(c) = known.and_then(|k| closest(&id, k.iter().map(String::as_str))) {
            d = d.help(format!("did you mean `{c}`?"));
        }
        diags.push(d.in_file(&r.file));
    }
}

/// Records of one type that name each other through their `ref`s in a circle: each
/// waits on the next, so none could be first. Reported once a circle, at its first
/// `ref` in file order, the circle said from there.
fn circles(
    refs: &[RefUse],
    ids: &BTreeMap<(String, String), BTreeSet<String>>,
    diags: &mut Vec<Diagnostic>,
) {
    // Edges between records of one type, in file order: (from, to, ref index).
    type Rec = (String, String, String);
    let node = |entry: &str, ty: &str, id: &str| -> Rec {
        match id.split_once('/') {
            Some((e, i)) => (e.to_string(), ty.to_string(), i.to_string()),
            None => (entry.to_string(), ty.to_string(), id.to_string()),
        }
    };
    let mut edges: Vec<(Rec, Rec, usize)> = Vec::new();
    for (i, r) in refs.iter().enumerate() {
        let Some(from) = &r.from_id else { continue };
        if r.target != r.from_ty {
            continue;
        }
        let to = node(&r.entry, &r.target, &r.id);
        if !ids
            .get(&(to.0.clone(), to.1.clone()))
            .is_some_and(|k| k.contains(&to.2))
        {
            continue;
        }
        edges.push((node(&r.entry, &r.from_ty, from), to, i));
    }
    // A field marked `any` waits on one of its records, not all [Q39]: a record can
    // come first once every other `ref` of it can and one of each `any` field's.
    // Those that never can are stuck, and only the edges that hold them (every
    // other `ref` to a stuck record, and an `any` field's whose records are all
    // stuck) can make a circle; a circle with a way out is none. With no `any`
    // field the stuck records are those in a circle or waiting on one, and the
    // circles found are the same.
    let group = |i: usize| refs[i].any.then(|| refs[i].field.as_str());
    let froms: BTreeSet<Rec> = edges.iter().map(|(f, _, _)| f.clone()).collect();
    // Records that can come first: at the start, those that wait on nothing.
    let mut can: BTreeSet<Rec> = edges
        .iter()
        .map(|(_, t, _)| t)
        .filter(|t| !froms.contains(*t))
        .cloned()
        .collect();
    // Each record's `ref`s: the record each names, and its `any` field, if marked.
    let mut out: BTreeMap<&Rec, Vec<(&Rec, Option<&str>)>> = BTreeMap::new();
    for (f, t, i) in &edges {
        out.entry(f).or_default().push((t, group(*i)));
    }
    loop {
        let ready: Vec<Rec> = out
            .iter()
            .filter(|(from, _)| !can.contains(**from))
            .filter(|(_, named)| {
                let all_of = named
                    .iter()
                    .filter(|(_, g)| g.is_none())
                    .all(|(t, _)| can.contains(*t));
                let one_of = named
                    .iter()
                    .filter_map(|(_, g)| *g)
                    .all(|g| named.iter().any(|(t, h)| *h == Some(g) && can.contains(*t)));
                all_of && one_of
            })
            .map(|(from, _)| (*from).clone())
            .collect();
        if ready.is_empty() {
            break;
        }
        can.extend(ready);
    }
    drop(out);
    let stuck = |r: &Rec| !can.contains(r);
    let holding: Vec<bool> = edges
        .iter()
        .map(|(f, t, i)| {
            stuck(f)
                && match group(*i) {
                    None => stuck(t),
                    Some(g) => edges
                        .iter()
                        .filter(|(f2, _, i2)| f2 == f && group(*i2) == Some(g))
                        .all(|(_, t2, _)| stuck(t2)),
                }
        })
        .collect();
    let edges: Vec<(Rec, Rec, usize)> = edges
        .into_iter()
        .zip(holding)
        .filter_map(|(e, h)| h.then_some(e))
        .collect();
    // The path from `a` to `b` along the edges, earliest edges first: the refs taken.
    let path = |a: &Rec, b: &Rec| -> Option<Vec<usize>> {
        let mut prev: BTreeMap<Rec, usize> = BTreeMap::new();
        let mut queue = std::collections::VecDeque::from([a.clone()]);
        let mut seen = BTreeSet::from([a.clone()]);
        while let Some(x) = queue.pop_front() {
            if x == *b {
                let mut out = Vec::new();
                let mut at = x;
                while at != *a {
                    let e = prev[&at];
                    out.push(e);
                    at = edges
                        .iter()
                        .find(|(_, _, i)| *i == e)
                        .map(|(f, _, _)| f.clone())?;
                }
                out.reverse();
                return Some(out);
            }
            for (f, t, i) in &edges {
                if *f == x && seen.insert(t.clone()) {
                    prev.insert(t.clone(), *i);
                    queue.push_back(t.clone());
                }
            }
        }
        None
    };
    let mut done: BTreeSet<Rec> = BTreeSet::new();
    for (from, to, i) in &edges {
        if done.contains(from) {
            continue;
        }
        let back = if from == to {
            Some(Vec::new())
        } else {
            path(to, from)
        };
        let Some(back) = back else { continue };
        let first = &refs[*i];
        let mut words = format!("{} {} {}", from.2, first.field, to.2);
        let mut on = vec![from.clone(), to.clone()];
        for e in &back {
            let r = &refs[*e];
            let t = node(&r.entry, &r.target, &r.id);
            words.push_str(&format!(", which {} {}", r.field, t.2));
            on.push(t);
        }
        words.push('.');
        let many = on.len() > 3;
        let kind = lower_words(&first.from_ty);
        let help = format!(
            "{}{}s can't depend on each other in a circle: {} could ever come first.",
            kind[..1].to_uppercase(),
            &kind[1..],
            if many { "none of them" } else { "neither" }
        );
        diags.push(
            Diagnostic::error("P0619", first.range, words)
                .help(help)
                .in_file(&first.file),
        );
        done.extend(on);
    }
}
