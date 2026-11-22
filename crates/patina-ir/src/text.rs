//! `text` for each reader [C11; screens-text-1]: when the host translates text on the
//! reader's machine, a `text` value is the host's message, a catalog key and its
//! named arguments, in the host's wire form (postcard): still a pointer and a length,
//! so every other part of the compiler carries it as it carries a string.
//!
//! - A template is a text literal's words, a `{…}` where a value goes. Its key is
//!   the mod's prefix, `.t`, and eight hex digits of a hash of its words and its
//!   values' names, so the same words are one key and an edit elsewhere moves none.
//! - The build writes each template's words into the mod's catalog in the host's
//!   message syntax (Fluent, [`fluent`]), a value as a variable named for what it
//!   shows (`{count}` is `$count`).
//! - A value is an argument of the host's kind ([`ArgKind`]): an int, a float, a
//!   time (a duration), a moment (a timestamp), a string, text, an action (its
//!   binding).

use crate::build::{FnBuilder, i32c, i64c, l};
use crate::{BinOp, Expr, Function, Inst, MemTy, UnOp, ValTy};
use patina_sema::Ty;
use patina_sema::thir::{Expr as TE, ExprKind as TK, InterpPart};

/// How the host makes text, when it translates text for each reader.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct TextForm {
    /// `<mod>.text`: a template's key is this, `.t`, and its hash ([`key`]).
    pub prefix: String,
    /// The message shown as written in every language (`engine.plain`), and the
    /// name of its one argument (`text`).
    pub plain: String,
    pub plain_arg: String,
    /// Each argument kind's number in the host's arguments.
    pub cases: ArgCases,
    /// The host's type of an input action (`{@game:grapple}` shows the reader's
    /// binding), when it has one.
    pub action: Option<Ty>,
}

/// The host's numbers of the argument kinds ([`ArgKind`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ArgCases {
    pub string: u8,
    /// An item kind by its key: its name in the reader's language.
    pub item: u8,
    pub int: u8,
    pub float: u8,
    pub text: u8,
    pub duration: u8,
    pub timestamp: u8,
    pub action: u8,
}

/// What a value in text is to the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArgKind {
    /// Words shown as written (a string, an enum case's name, a time of day).
    Str,
    /// A whole number, written for the reader.
    Int,
    /// A number, written for the reader.
    Float,
    /// Text: translated itself.
    Text,
    /// A `time`: a span, `M:SS` or `H:MM:SS`.
    Duration,
    /// A `Moment`: a date and time, written for the reader.
    Timestamp,
    /// An input action: the reader's own binding.
    Action,
}

impl ArgKind {
    /// The kind of a value of type `ty` in text, as the checker leaves it there.
    pub fn of(ty: Ty, form: &TextForm) -> Option<ArgKind> {
        Some(match ty {
            Ty::Int => ArgKind::Int,
            Ty::Float => ArgKind::Float,
            Ty::Str => ArgKind::Str,
            Ty::Text => ArgKind::Text,
            Ty::Time => ArgKind::Duration,
            Ty::Moment => ArgKind::Timestamp,
            t if Some(t) == form.action => ArgKind::Action,
            _ => return None,
        })
    }

    pub fn case(self, c: &ArgCases) -> u8 {
        match self {
            ArgKind::Str => c.string,
            ArgKind::Int => c.int,
            ArgKind::Float => c.float,
            ArgKind::Text => c.text,
            ArgKind::Duration => c.duration,
            ArgKind::Timestamp => c.timestamp,
            ArgKind::Action => c.action,
        }
    }
}

/// A 32-bit FNV-1a hash.
pub fn hash_bytes(bytes: &[u8]) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in bytes {
        h ^= u32::from(*b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// One template: what its key is made from, and its values' names in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Template {
    /// The words and the values' names, as the hash reads them: each word piece
    /// after `L`, each value's name after `V`, separated by a zero byte. Words with
    /// no value hash as the words themselves, so words read from data find the
    /// literal's key ([`hash_words`]).
    pub hashed: Vec<u8>,
    /// The pieces: words, and each value by its name.
    pub pieces: Vec<Piece>,
}

/// A piece of a [`Template`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Words(String),
    Value(String),
}

impl Template {
    /// The template of text made of `parts`, each value named by `name_of` (its
    /// local's, field's or var's name), else `v1`, `v2`… A name used twice is
    /// numbered (`n`, `n_2`).
    pub fn of(parts: &[InterpPart], name_of: impl Fn(&TE) -> Option<String>) -> Template {
        let mut pieces = Vec::new();
        let mut used: Vec<String> = Vec::new();
        let mut unnamed = 0;
        for p in parts {
            match p {
                InterpPart::Lit(s) => match pieces.last_mut() {
                    Some(Piece::Words(w)) => w.push_str(s),
                    _ => pieces.push(Piece::Words(s.clone())),
                },
                InterpPart::Value(x) => {
                    let base = name_of(x).map(|n| identifier(&n)).unwrap_or_else(|| {
                        unnamed += 1;
                        format!("v{unnamed}")
                    });
                    let mut name = base.clone();
                    let mut k = 1;
                    while used.contains(&name) {
                        k += 1;
                        name = format!("{base}_{k}");
                    }
                    used.push(name.clone());
                    pieces.push(Piece::Value(name));
                }
            }
        }
        Template::from_pieces(pieces)
    }

    /// The template of words alone.
    pub fn words(words: &str) -> Template {
        Template::from_pieces(vec![Piece::Words(words.to_string())])
    }

    fn from_pieces(pieces: Vec<Piece>) -> Template {
        let hashed = match pieces.as_slice() {
            [] => Vec::new(),
            [Piece::Words(w)] => w.as_bytes().to_vec(),
            _ => {
                let mut h = Vec::new();
                for (i, p) in pieces.iter().enumerate() {
                    if i > 0 {
                        h.push(0);
                    }
                    match p {
                        Piece::Words(w) => {
                            h.push(b'L');
                            h.extend_from_slice(w.as_bytes());
                        }
                        Piece::Value(n) => {
                            h.push(b'V');
                            h.extend_from_slice(n.as_bytes());
                        }
                    }
                }
                h
            }
        };
        Template { hashed, pieces }
    }

    /// Its hash.
    pub fn hash(&self) -> u32 {
        hash_bytes(&self.hashed)
    }

    /// Its key under `prefix`: `game.text.t1a2b3c4d`.
    pub fn key(&self, prefix: &str) -> String {
        key_of(prefix, self.hash())
    }

    /// Whether it says nothing: no words and no value.
    pub fn is_empty(&self) -> bool {
        self.pieces
            .iter()
            .all(|p| matches!(p, Piece::Words(w) if w.is_empty()))
    }

    /// Its values' names, in order.
    pub fn names(&self) -> Vec<&str> {
        self.pieces
            .iter()
            .filter_map(|p| match p {
                Piece::Value(n) => Some(n.as_str()),
                Piece::Words(_) => None,
            })
            .collect()
    }

    /// Its words as the catalog writes them (Fluent): a value is `{ $name }`, a
    /// brace is written as a string, white space at either end and at a line's
    /// start is kept, and lines after the first are indented.
    pub fn fluent(&self) -> String {
        let mut out = String::new();
        for p in &self.pieces {
            match p {
                Piece::Value(n) => {
                    out.push_str("{ $");
                    out.push_str(n);
                    out.push_str(" }");
                }
                Piece::Words(w) => {
                    for c in w.chars() {
                        match c {
                            '{' => out.push_str("{\"{\"}"),
                            '}' => out.push_str("{\"}\"}"),
                            '\n' => out.push_str("\n    "),
                            '\r' | '\t' => out.push(' '),
                            c => out.push(c),
                        }
                    }
                }
            }
        }
        // White space Fluent would trim, and a line that would start syntax.
        let mut lines: Vec<String> = out.split("\n    ").map(str::to_string).collect();
        for line in &mut lines {
            if line.starts_with(' ') {
                line.replace_range(..1, "{\" \"}");
            }
            if line.starts_with(['[', '*', '.']) {
                line.insert_str(0, "{\"\"}");
            }
            if line.ends_with(' ') {
                line.pop();
                line.push_str("{\" \"}");
            }
        }
        if lines.len() > 1 {
            // A value of several lines starts on the line after its key.
            format!("\n    {}", lines.join("\n    "))
        } else {
            lines.concat()
        }
    }
}

/// The key of a template with hash `h` under `prefix`.
pub fn key_of(prefix: &str, h: u32) -> String {
    format!("{prefix}.t{h:08x}")
}

/// The hash of words read from data: the hash of their template ([`Template::words`]).
///
/// The engine keys words written in data by the same rule, as their writer's
/// (`<writer mod id>.text.t<8 hex>`, data-text-keys E1 and E2), so it is fixed: the
/// 32-bit FNV-1a of the words' UTF-8 bytes, written as eight lowercase hex digits.
pub fn hash_words(words: &str) -> u32 {
    hash_bytes(words.as_bytes())
}

/// A name as a variable of the host's messages: letters, digits and `_`, starting
/// with a letter.
fn identifier(name: &str) -> String {
    let mut out: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    if !out.starts_with(|c: char| c.is_ascii_alphabetic()) {
        out.insert(0, 'v');
    }
    out
}

/// What [`name_of`] names a value's parts by: a local's name by its id, a var's and
/// a setting's by their place, a host member's by its binding.
pub struct Namer<'a> {
    pub local: &'a dyn Fn(u32) -> Option<String>,
    pub var: &'a dyn Fn(usize) -> Option<String>,
    pub setting: &'a dyn Fn(usize) -> Option<String>,
    pub member: &'a dyn Fn(patina_host::BindingId) -> Option<String>,
}

/// The name a value in text is shown by: a local's or a parameter's, a var's, a
/// setting's, a field's (`{p.name}` is `p_name`), a host property's read (`{kind.name}`
/// is `kind_name`); `None` for anything else.
pub fn name_of(e: &TE, n: &Namer<'_>) -> Option<String> {
    let joined = |base: Option<String>, part: String| match base {
        Some(b) => format!("{b}_{part}"),
        None => part,
    };
    match &e.kind {
        TK::Local(id) => (n.local)(id.0),
        TK::Var(i) => (n.var)(*i),
        TK::Setting(i) => (n.setting)(*i),
        // A case's name: `{winner.name}` and `{winner}` are `$winner_name`.
        TK::EnumName(x) => name_of(x, n).map(|b| format!("{b}_name")),
        TK::Field { base, index } => {
            let field = match base.ty {
                Ty::Struct(s) => s.fields.get(*index).map(|(f, _)| f.clone())?,
                _ => return None,
            };
            Some(joined(name_of(base, n), field))
        }
        TK::HostCall {
            binding,
            receiver,
            args,
            ..
        } if args.is_empty() => Some(joined(name_of(receiver, n), (n.member)(*binding)?)),
        _ => None,
    }
}

/// An unsigned LEB128 number.
pub fn varint(mut n: u64, out: &mut Vec<u8>) {
    loop {
        let b = (n & 0x7f) as u8;
        n >>= 7;
        if n == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

/// Words as the host's wire form writes a string: their length, then the bytes.
fn string(s: &str, out: &mut Vec<u8>) {
    varint(s.len() as u64, out);
    out.extend_from_slice(s.as_bytes());
}

/// The message `key` with `args` arguments to come: its key, then how many.
pub fn head(key: &str, args: usize) -> Vec<u8> {
    let mut out = Vec::new();
    string(key, &mut out);
    varint(args as u64, &mut out);
    out
}

/// An argument's head: its name, then its kind's number.
pub fn arg_head(name: &str, case: u8) -> Vec<u8> {
    let mut out = Vec::new();
    string(name, &mut out);
    varint(u64::from(case), &mut out);
    out
}

/// A template with no value: its key and no arguments; the empty one is shown as
/// written (nothing), since a catalog has no empty message.
pub fn literal(form: &TextForm, t: &Template) -> Vec<u8> {
    if t.is_empty() {
        return plain(form, "");
    }
    head(&t.key(&form.prefix), 0)
}

/// Words shown as written in every language.
pub fn plain(form: &TextForm, words: &str) -> Vec<u8> {
    let mut out = head(&form.plain, 1);
    out.extend(arg_head(&form.plain_arg, form.cases.string));
    string(words, &mut out);
    out
}

/// `(p, v) -> p`: `v` written at `p` as an unsigned LEB128 number.
pub const VARINT: &str = "patina.text.varint";
/// `(p, v) -> p`: `v` written at `p` zigzagged, as the host writes a signed one.
pub const ZIGZAG: &str = "patina.text.zigzag";
/// `(ptr, len) -> (ptr, len)`: the key of a message, its first field.
pub const KEY: &str = "patina.text.key";
/// `(ptr, len) -> (ptr, len)`: words shown as written in every language, as a
/// message: words read from data or a setting.
pub const PLAIN: &str = "patina.text.plain";

/// Every text runtime function, by name: a module carries the ones it calls.
pub const FUNCTIONS: &[&str] = &[VARINT, ZIGZAG, KEY, PLAIN];

/// The text runtime function `name` of [`FUNCTIONS`], for the mod's `form`.
pub fn function(name: &str, form: &TextForm) -> Option<Function> {
    Some(match name {
        VARINT => varint_fn(VARINT, false),
        ZIGZAG => varint_fn(ZIGZAG, true),
        KEY => key_fn(),
        PLAIN => plain_fn(form),
        _ => return None,
    })
}

/// [`PLAIN`]: the verbatim message's head, then the words as a string. A module
/// that calls it carries [`VARINT`] too.
fn plain_fn(form: &TextForm) -> Function {
    let mut head = head(&form.plain, 1);
    head.extend(arg_head(&form.plain_arg, form.cases.string));
    let n = head.len() as i32;
    let mut b = FnBuilder::new(
        PLAIN,
        vec![ValTy::I32, ValTy::I32],
        vec![ValTy::I32, ValTy::I32],
    );
    let (ptr, len) = (b.param(0), b.param(1));
    let size = b.bin32(BinOp::Add, l(len), i32c(n + 5));
    let buf = b.call_fn(crate::runtime::ALLOC, vec![l(size), i32c(1)], &[ValTy::I32])[0];
    // The head, a byte at a time: it is short, and the runtime has no data of its own.
    for (i, byte) in head.iter().enumerate() {
        b.store(MemTy::U8, l(buf), i as u32, i32c(i32::from(*byte)));
    }
    let p = b.bin32(BinOp::Add, l(buf), i32c(n));
    let len64 = b.un(UnOp::ExtendU, ValTy::I32, l(len));
    let p = b.call_fn(VARINT, vec![l(p), l(len64)], &[ValTy::I32])[0];
    b.emit(Inst::Copy {
        dst: l(p),
        src: l(ptr),
        len: l(len),
    });
    let end = b.bin32(BinOp::Add, l(p), l(len));
    let total = b.bin32(BinOp::Sub, l(end), l(buf));
    b.ret(vec![l(buf), l(total)]);
    b.finish()
}

fn varint_fn(name: &str, zigzag: bool) -> Function {
    let mut b = FnBuilder::new(name, vec![ValTy::I32, ValTy::I64], vec![ValTy::I32]);
    let (p, v) = (b.param(0), b.param(1));
    let p = b.set(ValTy::I32, Expr::Op(l(p)));
    let n = if zigzag {
        // (v << 1) ^ (v >> 63)
        let shl = b.bin64(BinOp::Shl, l(v), i64c(1));
        let sign = b.bin64(BinOp::ShrS, l(v), i64c(63));
        b.bin64(BinOp::Xor, l(shl), l(sign))
    } else {
        b.set(ValTy::I64, Expr::Op(l(v)))
    };
    b.loop_(|b| {
        let low = b.bin64(BinOp::And, l(n), i64c(0x7f));
        b.assign(n, Expr::Bin(BinOp::ShrU, ValTy::I64, l(n), i64c(7)));
        let byte = b.un(UnOp::Wrap, ValTy::I64, l(low));
        let more = b.un(UnOp::Eqz, ValTy::I64, l(n));
        b.if_else(
            l(more),
            |b| {
                b.store(MemTy::U8, l(p), 0, l(byte));
                b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(1)));
                b.emit(Inst::Br(2));
            },
            |b| {
                let with = b.bin32(BinOp::Or, l(byte), i32c(0x80));
                b.store(MemTy::U8, l(p), 0, l(with));
                b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(1)));
            },
        );
        b.emit(Inst::Br(0));
    });
    b.ret(vec![l(p)]);
    b.finish()
}

/// The key of a message at `(ptr, len)`: its length, then its bytes. Nothing for
/// bytes that hold no key.
fn key_fn() -> Function {
    let mut b = FnBuilder::new(
        KEY,
        vec![ValTy::I32, ValTy::I32],
        vec![ValTy::I32, ValTy::I32],
    );
    let (ptr, len) = (b.param(0), b.param(1));
    let p = b.set(ValTy::I32, Expr::Op(l(ptr)));
    let n = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let shift = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let end = b.bin32(BinOp::Add, l(ptr), l(len));
    b.loop_(|b| {
        let past = b.bin32(BinOp::GeU, l(p), l(end));
        b.if_(l(past), |b| b.ret(vec![l(ptr), i32c(0)]));
        let byte = b.load(MemTy::U8, l(p), 0);
        b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(1)));
        let low = b.bin32(BinOp::And, l(byte), i32c(0x7f));
        let shifted = b.bin32(BinOp::Shl, l(low), l(shift));
        b.assign(n, Expr::Bin(BinOp::Or, ValTy::I32, l(n), l(shifted)));
        b.assign(shift, Expr::Bin(BinOp::Add, ValTy::I32, l(shift), i32c(7)));
        let more = b.bin32(BinOp::And, l(byte), i32c(0x80));
        b.if_(l(more), |b| b.emit(Inst::Br(1)));
        b.emit(Inst::Br(1));
    });
    let room = b.bin32(BinOp::Sub, l(end), l(p));
    let over = b.bin32(BinOp::LtU, l(room), l(n));
    b.if_(l(over), |b| b.ret(vec![l(ptr), i32c(0)]));
    b.ret(vec![l(p), l(n)]);
    b.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_alone_hash_as_themselves_and_values_by_name() {
        let w = Template::words("Welcome back");
        assert_eq!(w.hash(), hash_words("Welcome back"));
        assert_eq!(
            w.key("game.text"),
            format!("game.text.t{:08x}", hash_words("Welcome back"))
        );
        assert_eq!(w.fluent(), "Welcome back");
        let t = Template::from_pieces(vec![
            Piece::Value("count".into()),
            Piece::Words(" petals {left}".into()),
        ]);
        assert_ne!(t.hash(), hash_words("{count} petals {left}"));
        assert_eq!(t.fluent(), "{ $count } petals {\"{\"}left{\"}\"}");
        assert_eq!(t.names(), ["count"]);
    }

    /// The rule the engine keys data's words by (data-text-keys): FNV-1a's own test
    /// vectors, and the key of words under a writer's id.
    #[test]
    fn the_key_of_words_is_their_fnv1a_under_the_writer() {
        assert_eq!(hash_words(""), 0x811c_9dc5);
        assert_eq!(hash_words("a"), 0xe40c_292c);
        assert_eq!(hash_words("foobar"), 0xbf9c_f968);
        assert_eq!(
            key_of("orchard-game.text", hash_words("a")),
            "orchard-game.text.te40c292c"
        );
        // Words in a script and the same words in data are one message.
        assert_eq!(
            Template::words("The First Harvest").key("game.text"),
            key_of("game.text", hash_words("The First Harvest"))
        );
    }

    #[test]
    fn white_space_and_lines_are_kept() {
        assert_eq!(Template::words(" hi ").fluent(), "{\" \"}hi{\" \"}");
        assert_eq!(Template::words("a\nb").fluent(), "\n    a\n    b");
        assert_eq!(Template::words("[x]").fluent(), "{\"\"}[x]");
    }

    #[test]
    fn the_static_forms() {
        let form = TextForm {
            prefix: "game.text".into(),
            plain: "engine.plain".into(),
            plain_arg: "text".into(),
            cases: ArgCases {
                string: 0,
                ..Default::default()
            },
            action: None,
        };
        let mut want = vec![12];
        want.extend(b"engine.plain");
        want.push(1);
        want.push(4);
        want.extend(b"text");
        want.push(0);
        want.push(2);
        want.extend(b"hi");
        assert_eq!(plain(&form, "hi"), want);
        let t = Template::words("Hi");
        let lit = literal(&form, &t);
        assert_eq!(lit[0] as usize, t.key("game.text").len());
        assert_eq!(*lit.last().unwrap(), 0);
        assert_eq!(literal(&form, &Template::words("")), plain(&form, ""));
    }
}
