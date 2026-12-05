//! A `string`'s operations [C02], run by the interpreter: `length`, `trimmed`,
//! `lowercased`, `uppercased`, `ends_with`, `before`, `contains`, `first(n)`,
//! `last(n)`, `split(by:)`, beside rung 13's `starts_with` and `after`, and a
//! character by its place, `s[i]`.
//!
//! Three readings:
//! - through the real parser, checker and lowering, on cases picked by hand;
//! - against Rust's own string functions, over generated strings that mix ASCII,
//!   two-, three- and four-byte characters and every white-space character (the
//!   oracle: `chars().count()`, `trim()`, `split()`, `strip_suffix()`…);
//! - the runtime functions alone, on bytes that aren't UTF-8, laid at the very end
//!   of memory: nothing traps, and nothing is read past the string.

use patina_interp::front::compile;
use patina_interp::world::World;
use patina_interp::{Machine, NoHost, Val};
use patina_ir::{Module, runtime, strings};

/// `s` as a Patina literal with no `{…}` in it, so a `string`.
fn lit(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '{' => out.push_str("\\{"),
            '}' => out.push_str("\\}"),
            ' '..='~' => out.push(c),
            _ => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
        }
    }
    out.push('"');
    out
}

/// What a function of the probe gives back.
#[derive(Clone, Debug, PartialEq)]
enum Got {
    Int(i64),
    Bool(bool),
    Str(String),
    Opt(Option<String>),
    List(Vec<String>),
}

/// One function of the probe: what it returns, and the expression it returns,
/// over `s` (a `string` local).
struct Case {
    ty: &'static str,
    expr: String,
    want: Got,
}

fn bytes_at(w: &World<'_>, ptr: Val, len: Val) -> String {
    let b = w.m.mem.read(ptr.i32() as u32, len.i32() as u32).unwrap();
    String::from_utf8(b.to_vec()).expect("the operations keep UTF-8 whole")
}

/// Compile one component with a function for each case, over its string, call
/// each, and compare.
fn run(cases: &[(String, Case)]) {
    let mut src = String::from("component S {\n");
    for (i, (s, c)) in cases.iter().enumerate() {
        src.push_str(&format!(
            "    pub fn f{i}() -> {} {{\n        let s: string = {}\n        return {}\n    }}\n",
            c.ty,
            lit(s),
            c.expr
        ));
    }
    src.push_str("}\n");
    let compiled = compile(&src);
    let mut w = World::new(&compiled);
    w.m.fuel = u64::MAX;
    let mut wrong = Vec::new();
    for (i, (s, c)) in cases.iter().enumerate() {
        let out = w
            .call(&format!("S.f{i}"), &[])
            .unwrap_or_else(|t| panic!("`{}` of {s:?} trapped: {t:?}", c.expr));
        let got = match &c.want {
            Got::Int(_) => Got::Int(out[0].i64()),
            Got::Bool(_) => Got::Bool(out[0].i32() != 0),
            Got::Str(_) => Got::Str(bytes_at(&w, out[0], out[1])),
            Got::Opt(_) => Got::Opt((out[0].i32() != 0).then(|| bytes_at(&w, out[1], out[2]))),
            Got::List(_) => {
                let (rows, n) = (out[0].i32() as u32, out[1].i32() as u32);
                Got::List(
                    (0..n)
                        .map(|k| {
                            let at = rows + 16 * k;
                            let p = w.m.mem.load(patina_ir::MemTy::I32, at).unwrap();
                            let l = w.m.mem.load(patina_ir::MemTy::I32, at + 8).unwrap();
                            bytes_at(&w, p, l)
                        })
                        .collect(),
                )
            }
        };
        if got != c.want {
            wrong.push(format!(
                "{s:?}.{}: got {got:?}, wanted {:?}",
                c.expr, c.want
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} wrong:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

fn int(s: &str, expr: &str, n: i64) -> (String, Case) {
    case(s, "int", expr, Got::Int(n))
}
fn yes(s: &str, expr: &str, b: bool) -> (String, Case) {
    case(s, "bool", expr, Got::Bool(b))
}
fn text(s: &str, expr: &str, t: &str) -> (String, Case) {
    case(s, "string", expr, Got::Str(t.into()))
}
fn opt(s: &str, expr: &str, t: Option<&str>) -> (String, Case) {
    case(s, "string?", expr, Got::Opt(t.map(Into::into)))
}
fn list(s: &str, expr: &str, items: &[&str]) -> (String, Case) {
    case(
        s,
        "[string]",
        expr,
        Got::List(items.iter().map(|t| t.to_string()).collect()),
    )
}
fn case(s: &str, ty: &'static str, expr: &str, want: Got) -> (String, Case) {
    (
        s.to_string(),
        Case {
            ty,
            expr: expr.to_string(),
            want,
        },
    )
}

#[test]
fn each_operation_on_cases_picked_by_hand() {
    run(&[
        // Characters, not bytes.
        int("", "s.length", 0),
        int("quest/first_seeds", "s.length", 17),
        int("Zoë", "s.length", 3),
        int("€𝄞a", "s.length", 3),
        int("abcdefghijklmnopqrstuvwxyzé", "s.length", 27),
        // The end, and the rest before it.
        yes("game:harvest/first", "s.ends_with(\"/first\")", true),
        yes("game:harvest/first", "s.ends_with(\"harvest\")", false),
        yes("ab", "s.ends_with(\"xab\")", false),
        yes("ab", "s.ends_with(\"\")", true),
        yes("", "s.ends_with(\"\")", true),
        opt(
            "game:harvest/first",
            "s.before(\"/first\")",
            Some("game:harvest"),
        ),
        opt("game:harvest/first", "s.before(\"/\")", None),
        opt("ab", "s.before(\"ab\")", Some("")),
        opt("ab", "s.before(\"\")", Some("ab")),
        opt("ab", "s.before(\"zab\")", None),
        // Anywhere in it.
        yes("game:harvest/first", "s.contains(\"harv\")", true),
        yes("game:harvest/first", "s.contains(\"/fir\")", true),
        yes("game:harvest/first", "s.contains(\"firsts\")", false),
        yes("aaab", "s.contains(\"aab\")", true),
        yes("", "s.contains(\"\")", true),
        yes("", "s.contains(\"a\")", false),
        yes("Zoë", "s.contains(\"ë\")", true),
        // White space at either end, Unicode's.
        text("  a b \n", "s.trimmed", "a b"),
        text("\t\u{3000}x\u{a0}\u{2029}", "s.trimmed", "x"),
        text("   ", "s.trimmed", ""),
        text("", "s.trimmed", ""),
        text("\u{200b}x\u{200b}", "s.trimmed", "\u{200b}x\u{200b}"),
        text("é ", "s.trimmed", "é"),
        // Counts that clamp.
        text("Zoë!", "s.first(3)", "Zoë"),
        text("Zoë!", "s.first(0)", ""),
        text("Zoë!", "s.first(-4)", ""),
        text("Zoë!", "s.first(4)", "Zoë!"),
        text("Zoë!", "s.first(99)", "Zoë!"),
        text("Zoë!", "s.last(2)", "ë!"),
        text("Zoë!", "s.last(0)", ""),
        text("Zoë!", "s.last(-1)", ""),
        text("Zoë!", "s.last(5)", "Zoë!"),
        text("𝄞𝄞𝄞", "s.last(2)", "𝄞𝄞"),
        text("𝄞𝄞𝄞", "s.first(2)", "𝄞𝄞"),
        text("abcdef", "s.first(5).last(3)", "cde"),
        // A character by its place, from 0 [the owner's decision, 2026-12-05].
        opt("Zoë!", "s[0]", Some("Z")),
        opt("Zoë!", "s[2]", Some("ë")),
        opt("Zoë!", "s[3]", Some("!")),
        opt("Zoë!", "s[4]", None),
        opt("Zoë!", "s[-1]", None),
        opt("Zoë!", "s[5]", None),
        opt("", "s[0]", None),
        opt("€𝄞a", "s[1]", Some("𝄞")),
        opt("abcdefghijklmnopqrstuvwxyzé", "s[26]", Some("é")),
        opt("abcdefghijklmnopqrstuvwxyzé", "s[9]", Some("j")),
        opt("ab", "s[9223372036854775807]", None),
        text("Zoë!", "s[1] ?? \"-\"", "o"),
        text("Zoë!", "s[7] ?? \"-\"", "-"),
        // Pieces.
        list(
            "game:harvest/first",
            "s.split(by: \"/\")",
            &["game:harvest", "first"],
        ),
        list("a,,b", "s.split(by: \",\")", &["a", "", "b"]),
        list(",a,", "s.split(by: \",\")", &["", "a", ""]),
        list("", "s.split(by: \",\")", &[""]),
        list("a--b--c", "s.split(by: \"--\")", &["a", "b", "c"]),
        list("abc", "s.split(by: \"abc\")", &["", ""]),
        list("Zoë", "s.split(by: \"\")", &["Z", "o", "ë"]),
        list("", "s.split(by: \"\")", &[]),
        // ASCII case.
        text("Quest_A1", "s.lowercased", "quest_a1"),
        text("Quest_a1", "s.uppercased", "QUEST_A1"),
        text("ÉcoleZ", "s.lowercased", "Écolez"),
        text("", "s.uppercased", ""),
        // Rung 13's, as they were.
        yes("game:harvest/first", "s.starts_with(\"game:\")", true),
        opt(
            "game:harvest/first",
            "s.after(\"game:\")",
            Some("harvest/first"),
        ),
        opt("game:harvest/first", "s.after(\"x\")", None),
        // Chained.
        int("  Zoë  ", "s.trimmed.length", 3),
        yes(" A/B ", "s.trimmed.lowercased.ends_with(\"/b\")", true),
    ]);
}

/// The characters the oracle's strings are made of: ASCII letters and marks, the
/// separators the cases use, every one of Unicode's 25 white-space characters, and
/// characters that look like white space but aren't (U+200B, U+FEFF, U+180E).
const ALPHABET: &[char] = &[
    'a', 'b', 'Z', '/', ':', '-', '\\', '"', '{', '}', '\u{9}', '\u{a}', '\u{b}', '\u{c}', '\u{d}',
    ' ', '\u{85}', '\u{a0}', '\u{1680}', '\u{2000}', '\u{2001}', '\u{2002}', '\u{2003}',
    '\u{2004}', '\u{2005}', '\u{2006}', '\u{2007}', '\u{2008}', '\u{2009}', '\u{200a}', '\u{2028}',
    '\u{2029}', '\u{202f}', '\u{205f}', '\u{3000}', '\u{200b}', '\u{feff}', '\u{180e}', 'é', 'ß',
    'Ω', '€', '中', '𝄞', '😀',
];

/// A generator of the oracle's strings, the same every run.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn string(&mut self) -> String {
        let n = self.below(14);
        (0..n)
            .map(|_| {
                // Mostly ASCII, as keys are.
                if self.below(3) == 0 {
                    ALPHABET[self.below(ALPHABET.len())]
                } else {
                    ALPHABET[self.below(4)]
                }
            })
            .collect()
    }
}

#[test]
fn every_operation_agrees_with_rusts_strings() {
    let mut rng = Rng(0x5eed);
    let mut cases = Vec::new();
    for _ in 0..70 {
        let s = rng.string();
        let chars: Vec<char> = s.chars().collect();
        // What to look for: a piece of `s`, one character, nothing, something
        // longer than `s`.
        let a = rng.below(chars.len() + 1);
        let b = a + rng.below(chars.len() - a + 1);
        let piece: String = chars[a..b].iter().collect();
        let one = ALPHABET[rng.below(ALPHABET.len())].to_string();
        let longer = format!("{s}a");
        let k = chars.len() as i64;
        for n in [-1, 0, 1, 2, k - 1, k, k + 1, s.len() as i64, 1000] {
            let first: String = chars.iter().take(n.max(0) as usize).collect();
            let last: String = chars[chars.len() - (n.max(0) as usize).min(chars.len())..]
                .iter()
                .collect();
            cases.push(text(&s, &format!("s.first({n})"), &first));
            cases.push(text(&s, &format!("s.last({n})"), &last));
            let at = usize::try_from(n).ok().and_then(|n| chars.get(n));
            let at = at.map(|c| c.to_string());
            cases.push(opt(&s, &format!("s[{n}]"), at.as_deref()));
        }
        cases.push(int(&s, "s.length", k));
        cases.push(text(&s, "s.trimmed", s.trim()));
        cases.push(text(&s, "s.lowercased", &s.to_ascii_lowercase()));
        cases.push(text(&s, "s.uppercased", &s.to_ascii_uppercase()));
        for x in [
            piece.as_str(),
            one.as_str(),
            "",
            longer.as_str(),
            s.as_str(),
        ] {
            let l = lit(x);
            cases.push(yes(&s, &format!("s.ends_with({l})"), s.ends_with(x)));
            cases.push(yes(&s, &format!("s.starts_with({l})"), s.starts_with(x)));
            cases.push(yes(&s, &format!("s.contains({l})"), s.contains(x)));
            cases.push(opt(&s, &format!("s.before({l})"), s.strip_suffix(x)));
            cases.push(opt(&s, &format!("s.after({l})"), s.strip_prefix(x)));
            let pieces: Vec<String> = if x.is_empty() {
                s.chars().map(String::from).collect()
            } else {
                s.split(x).map(String::from).collect()
            };
            let pieces: Vec<&str> = pieces.iter().map(String::as_str).collect();
            cases.push(list(&s, &format!("s.split(by: {l})"), &pieces));
        }
    }
    // A few hundred functions a module, so each compiles quickly.
    for chunk in cases.chunks(400) {
        run(chunk);
    }
}

/// The list `split` gives is a list a run makes: looped over, counted, asked
/// `first`, `last`, `contains` and the closure functions, kept in a `let` and
/// returned [decisions, Lists].
#[test]
fn a_split_list_is_a_list_a_run_makes() {
    const SRC: &str = "component Keys {
    var looped = 0
    var counted = 0
    var firsts = 0
    var found = 0
    var kept = 0

    fn parts(key: string) -> [string] {
        return key.split(by: \"/\")
    }

    pub fn look() {
        let key: string = \"game:harvest/first_seeds/seeds\"
        for p in key.split(by: \"/\") {
            looped += p.length
        }
        counted = key.split(by: \"/\").count
        if let f = key.split(by: \"/\").first {
            if f == \"game:harvest\" { firsts += 1 }
        }
        if let l = key.split(by: \"/\").last {
            if l == \"seeds\" { firsts += 10 }
        }
        let pieces = parts(key)
        if pieces.contains(\"first_seeds\") { found += 1 }
        if pieces.any(p => p.starts_with(\"first\")) { found += 10 }
        found += 100 * pieces.filter(p => p.length > 5).count
        for c in \"Zoë\".split(by: \"\") {
            kept += c.length
        }
        for p in pieces {
            kept += 10
        }
    }
}
";
    let c = compile(SRC);
    let mut w = World::new(&c);
    w.call("Keys.look", &[]).unwrap();
    assert_eq!(w.int("Keys", "looped"), 12 + 11 + 5);
    assert_eq!(w.int("Keys", "counted"), 3);
    assert_eq!(w.int("Keys", "firsts"), 11);
    // `game:harvest` and `first_seeds` are longer than five.
    assert_eq!(w.int("Keys", "found"), 211);
    assert_eq!(w.int("Keys", "kept"), 33);
}

// ---- the runtime functions alone, on any bytes ------------------------------------

fn machine(module: &Module) -> Machine<'_, NoHost> {
    let mut m = Machine::new(module, NoHost);
    m.fuel = u64::MAX;
    m
}

fn module() -> Module {
    Module {
        functions: runtime::functions()
            .into_iter()
            .chain(strings::functions())
            .collect(),
        // The heap pointer and the heap's base, set when the machine lays it out.
        globals: vec![0, 0],
        ..Module::default()
    }
}

/// `bytes` laid at the very end of memory, so a read past them traps: where they
/// are.
fn at_end(m: &mut Machine<'_, NoHost>, bytes: &[u8]) -> i32 {
    let at = m.mem.bytes.len() - bytes.len();
    m.mem.write(at as u32, bytes).unwrap();
    at as i32
}

/// A slice the runtime gave back: inside `[at, at + len]`.
fn inside(what: &str, bytes: &[u8], at: i32, out: &[Val]) {
    let (p, n) = (out[0].i32(), out[1].i32());
    assert!(
        p >= at && n >= 0 && p + n <= at + bytes.len() as i32,
        "{what} of {bytes:02x?} gave ({p}, {n}), outside ({at}, {})",
        bytes.len()
    );
}

#[test]
fn any_bytes_are_read_inside_and_never_trap() {
    let module = module();
    let mut rng = Rng(0xb17e5);
    // Every lead and continuation byte, beside white space's own.
    let palette: Vec<u8> = vec![
        b'a', b' ', b'/', 0x09, 0x80, 0x85, 0xa0, 0xbf, 0xc2, 0xc3, 0xe1, 0xe2, 0xe3, 0x9a, 0x81,
        0xf0, 0x9f, 0xf8, 0xff, 0xc0, b'@', b'A', b'Z', b'[', b'`', b'z', b'{', 0xc1, 0xda, 0xfa,
    ];
    for round in 0..600 {
        let n = rng.below(40);
        let bytes: Vec<u8> = (0..n).map(|_| palette[rng.below(palette.len())]).collect();
        let mut m = machine(&module);
        let at = at_end(&mut m, &bytes);
        let len = Val::I32(bytes.len() as i32);
        let s = [Val::I32(at), len];
        // Length: the bytes that aren't `10xxxxxx`.
        let chars = bytes.iter().filter(|b| *b & 0xc0 != 0x80).count() as i64;
        let got = m.call(strings::LENGTH, &s).unwrap()[0].i64();
        assert_eq!(got, chars, "length of {bytes:02x?}");
        let out = m.call(strings::TRIM, &s).unwrap();
        inside("trim", &bytes, at, &out);
        // Where each character starts: each byte that isn't `10xxxxxx`.
        let leads: Vec<usize> = (0..bytes.len())
            .filter(|i| bytes[*i] & 0xc0 != 0x80)
            .collect();
        for k in [-1i64, 0, 1, 2, 3, 7, 8, 9, 15, 16, 17, 30] {
            let out = m.call(strings::FIRST, &[s[0], s[1], Val::I64(k)]).unwrap();
            inside("first", &bytes, at, &out);
            // Up to the byte that starts character k + 1, or all of it.
            let want = if k <= 0 {
                0
            } else {
                leads.get(k as usize).copied().unwrap_or(bytes.len())
            };
            assert_eq!(out[1].i32() as usize, want, "first({k}) of {bytes:02x?}");
            let out = m.call(strings::LAST, &[s[0], s[1], Val::I64(k)]).unwrap();
            inside("last", &bytes, at, &out);
            // From the byte that starts the kth character from the end, or all of it.
            let from = if k <= 0 {
                bytes.len()
            } else if (k as usize) <= leads.len() && (k as usize) < bytes.len() {
                leads[leads.len() - k as usize]
            } else {
                0
            };
            assert_eq!(
                (out[0].i32() - at) as usize,
                from,
                "last({k}) of {bytes:02x?}"
            );
        }
        let out = m
            .call(
                strings::CASE,
                &[s[0], s[1], Val::I32(65), Val::I32(90), Val::I32(32)],
            )
            .unwrap();
        assert_eq!(out[1].i32(), bytes.len() as i32);
        let lowered = m.mem.read(out[0].i32() as u32, bytes.len() as u32).unwrap();
        assert_eq!(
            lowered,
            bytes.to_ascii_lowercase(),
            "lowercased {bytes:02x?}"
        );
        let out = m
            .call(
                strings::CASE,
                &[s[0], s[1], Val::I32(97), Val::I32(122), Val::I32(-32)],
            )
            .unwrap();
        let raised = m.mem.read(out[0].i32() as u32, bytes.len() as u32).unwrap();
        assert_eq!(
            raised,
            bytes.to_ascii_uppercase(),
            "uppercased {bytes:02x?}"
        );
        // A separator laid at the end of memory instead, the string below the
        // data's base (1024), where nothing is allocated.
        let sep: Vec<u8> = (0..rng.below(3))
            .map(|_| palette[rng.below(palette.len())])
            .collect();
        let mut m = machine(&module);
        let at = 64;
        m.mem.write(at as u32, &bytes).unwrap();
        let xp = at_end(&mut m, &sep);
        let x = [Val::I32(xp), Val::I32(sep.len() as i32)];
        let found = m
            .call(strings::FIND, &[Val::I32(at), len, x[0], x[1], Val::I32(0)])
            .unwrap()[0]
            .i32();
        let want = if sep.is_empty() {
            Some(0)
        } else {
            bytes.windows(sep.len()).position(|w| w == &sep[..])
        };
        assert_eq!(
            found,
            want.map_or(-1, |w| w as i32),
            "find {sep:02x?} in {bytes:02x?}"
        );
        let out = m
            .call(strings::SPLIT, &[Val::I32(at), len, x[0], x[1]])
            .unwrap();
        let rows = out[1].i32();
        assert!(
            rows >= 0,
            "round {round}: split of {bytes:02x?} by {sep:02x?}"
        );
        let mut total = 0;
        for k in 0..rows as u32 {
            let row = out[0].i32() as u32 + 16 * k;
            let p = m.mem.load(patina_ir::MemTy::I32, row).unwrap();
            let l = m.mem.load(patina_ir::MemTy::I32, row + 8).unwrap();
            inside("a piece", &bytes, at, &[p, l]);
            total += l.i32();
        }
        // The pieces and the separators between them are the string.
        if !sep.is_empty() {
            assert_eq!(
                total + (rows - 1) * sep.len() as i32,
                bytes.len() as i32,
                "split of {bytes:02x?} by {sep:02x?}"
            );
        } else {
            // Each character on its own: as many as `length` counts, covering the
            // string (bytes before the first character's are the first piece's).
            assert_eq!(i64::from(rows), chars, "split of {bytes:02x?} by nothing");
            let want = if rows == 0 { 0 } else { bytes.len() as i32 };
            assert_eq!(total, want, "split of {bytes:02x?} by nothing");
        }
    }
}

/// `length` reads eight bytes at a time: every length and every alignment, up to
/// and past a word, against Rust's count.
#[test]
fn length_counts_across_words() {
    let module = module();
    let text = "ab€𝄞cdéfgh中ijk😀lmnopqrstuvwxyz";
    for start in 0..text.len() {
        if !text.is_char_boundary(start) {
            continue;
        }
        for end in start..=text.len() {
            if !text.is_char_boundary(end) {
                continue;
            }
            let s = &text[start..end];
            let mut m = machine(&module);
            let at = at_end(&mut m, s.as_bytes());
            let got = m
                .call(strings::LENGTH, &[Val::I32(at), Val::I32(s.len() as i32)])
                .unwrap()[0]
                .i64();
            assert_eq!(got, s.chars().count() as i64, "length of {s:?}");
        }
    }
}

/// Nothing unused costs a byte: the runtime's string functions a module carries
/// are the ones its code calls (and what those call).
#[test]
fn a_module_carries_only_the_string_functions_it_calls() {
    let names = |fns: Vec<patina_ir::Function>| -> Vec<String> {
        let mut v: Vec<String> = fns.into_iter().map(|f| f.name).collect();
        v.sort();
        v
    };
    // What the code calls: the interpreter's module holds every runtime function,
    // so only the lowered bodies are read.
    let code = |c: &patina_interp::front::Compiled| -> Vec<patina_ir::Function> {
        c.module
            .functions
            .iter()
            .filter(|f| !f.name.starts_with("patina."))
            .cloned()
            .collect()
    };
    assert!(names(strings::used(&runtime::functions())).is_empty());
    let c = compile(
        "component K {
    var n = 0
    pub fn look() {
        let key: string = \"a/b\"
        if key.starts_with(\"a\") { n += 1 }
        if key.ends_with(\"b\") { n += 1 }
        if let r = key.before(\"b\") { n += 1 }
    }
}
",
    );
    assert!(
        names(strings::used(&code(&c))).is_empty(),
        "prefixes and suffixes are lowered in place"
    );
    let c = compile(
        "component K {
    var n = 0
    pub fn look() {
        let key: string = \"a/b\"
        n = key.split(by: \"/\").count + key.length
    }
}
",
    );
    assert_eq!(
        names(strings::used(&code(&c))),
        [strings::FIND, strings::LENGTH, strings::SPLIT]
    );
}

// ---- what the checker refuses -----------------------------------------------------

/// The errors of a component whose `look` runs `body` (with `key`, a string, and
/// `name`, text), each as `(code, message, help)`.
fn refused(body: &str) -> Vec<(&'static str, String, String)> {
    let src = format!(
        "component R {{\n    var n = 0\n    pub fn look() {{\n        let key: string = \"a/b\"\n        let name = \"{{n}} left\"\n{body}\n    }}\n}}\n"
    );
    patina_interp::front::diagnostics(&src)
        .into_iter()
        .filter(|d| d.is_error())
        .map(|d| (d.code, d.message, d.help.unwrap_or_default()))
        .collect()
}

fn one(body: &str) -> (&'static str, String, String) {
    let mut e = refused(body);
    assert_eq!(e.len(), 1, "one error for {body:?}: {e:#?}");
    e.remove(0)
}

#[test]
fn a_string_is_asked_in_its_own_words() {
    // A value is read, a function called.
    let (code, msg, help) = one("        n = key.length()");
    assert_eq!(
        (code, msg.as_str()),
        ("P0224", "`length` is read, not called")
    );
    assert_eq!(help, "write `key.length`, without `()`");
    let (code, msg, _) = one("        if key.contains { n = 1 }");
    assert_eq!(
        (code, msg.as_str()),
        (
            "P0224",
            "`contains` is called: `key.contains(\"{quest}/\")`"
        )
    );
    // What a function takes.
    let (code, msg, _) = one("        for p in key.split(\"/\") { n += 1 }");
    assert_eq!(
        (code, msg.as_str()),
        (
            "P0222",
            "`split` takes what it splits by: `key.split(by: \"/\")`"
        )
    );
    let (code, msg, _) = one("        n = key.first().length");
    assert_eq!(
        (code, msg.as_str()),
        (
            "P0222",
            "`first` takes how many characters: `name.first(3)`"
        )
    );
    let (code, _, _) = one("        n = key.first(\"a\").length");
    assert_eq!(code, "P0301");
    let (code, _, _) = one("        if key.ends_with(3) { n = 1 }");
    assert_eq!(code, "P0301");
    // Another language's name, and what it is here.
    let (code, msg, help) = one("        n = key.trim.length");
    assert_eq!((code, msg.as_str()), ("P0224", "a string has no `trim`"));
    assert_eq!(help, "did you mean `trimmed`?");
    let (_, _, help) = one("        n = key.len");
    assert_eq!(help, "did you mean `length`?");
    let (_, _, help) = one("        n = key.to_lowercase().length");
    assert_eq!(help, "did you mean `lowercased`?");
    let (_, _, help) = one("        n = key.substring(1, 2).length");
    assert!(
        help.starts_with("a string's character at a place is `name[i]`"),
        "{help}"
    );
    let (_, msg, help) = one("        n = key.wibble");
    assert_eq!(msg, "a string has no `wibble`");
    assert!(
        help.starts_with("a string has `length`, `trimmed`"),
        "{help}"
    );
}

#[test]
fn text_is_not_taken_apart() {
    let (code, msg, help) = one("        n = name.length");
    assert_eq!(
        (code, msg.as_str()),
        (
            "P0224",
            "`length` is a string's, and this is text: text is for players and isn't taken apart"
        )
    );
    assert!(help.starts_with("write it as a string"), "{help}");
    let (code, _, _) = one("        if name.contains(\"left\") { n = 1 }");
    assert_eq!(code, "P0224");
}

/// `split`'s list keeps the list rules: an item read by its place is a `string?`
/// (lang-core-2), and the list is kept across a wait since lang-core-2's stage 3.
#[test]
fn a_split_list_keeps_the_list_rules() {
    let (code, _, _) = one("        let parts = key.split(by: \"/\")\n        n = parts[0].length");
    assert_eq!(code, "P0329", "an item by its place may be none");
    let src = "component R {
    var n = 0
    pub fn look() {
        let key: string = \"a/b\"
        let parts = key.split(by: \"/\")
        wait 1s
        n = parts.count
    }
}
";
    let errors: Vec<_> = patina_interp::front::diagnostics(src)
        .into_iter()
        .filter(|d| d.is_error())
        .map(|d| (d.code, d.message))
        .collect();
    assert_eq!(errors, []);
}

/// N08: `str_utf8` decides as Rust's `str::from_utf8` (what the canonical ABI holds a
/// string to on its way to the host): every one- and two-byte sequence; every lead
/// byte followed by bytes at each range's edges, two and three of them, bare and
/// behind a word of ASCII; and generated strings with a byte changed, cut short or
/// put in. Each laid at the very end of memory, so a read past it traps.
#[test]
fn utf8_is_what_rust_says() {
    let module = module();
    let mut m = machine(&module);
    let mut seen = [0usize; 2];
    let mut check = |m: &mut Machine<'_, NoHost>, bytes: &[u8]| {
        let at = at_end(m, bytes);
        let got = m
            .call(strings::UTF8, &[Val::I32(at), Val::I32(bytes.len() as i32)])
            .unwrap()[0]
            .i32();
        let want = std::str::from_utf8(bytes).is_ok();
        assert_eq!(got, i32::from(want), "utf8 of {bytes:02x?}");
        seen[usize::from(want)] += 1;
    };
    check(&mut m, &[]);
    for a in 0..=255u8 {
        check(&mut m, &[a]);
        for b in 0..=255u8 {
            check(&mut m, &[a, b]);
        }
    }
    // Each range's edges, and the lead bytes whose second byte's range is narrower.
    let edges = [
        0x00u8, 0x41, 0x7f, 0x80, 0x8f, 0x90, 0x9f, 0xa0, 0xbf, 0xc0, 0xc1, 0xc2, 0xdf, 0xe0, 0xed,
        0xef, 0xf0, 0xf4, 0xf5, 0xff,
    ];
    let word = b"keys/abc";
    for lead in 0..=255u8 {
        for &b in &edges {
            for &c in &edges {
                check(&mut m, &[lead, b, c]);
                let mut behind = word.to_vec();
                behind.extend([lead, b, c]);
                check(&mut m, &behind);
            }
        }
    }
    for lead in [0xc2u8, 0xe0, 0xed, 0xef, 0xf0, 0xf1, 0xf3, 0xf4, 0xf5] {
        for &b in &edges {
            for &c in &edges {
                for &d in &edges {
                    check(&mut m, &[lead, b, c, d]);
                }
            }
        }
    }
    let mut rng = Rng(0x0f8_0f8);
    for _ in 0..3000 {
        let mut bytes: Vec<u8> = (0..rng.below(6))
            .flat_map(|_| {
                let mut s = rng.string();
                if rng.below(2) == 0 {
                    s.push_str("abcdefghijklmnop");
                }
                s.into_bytes()
            })
            .collect();
        match rng.below(4) {
            0 if !bytes.is_empty() => {
                let i = rng.below(bytes.len());
                bytes[i] = rng.next() as u8;
            }
            1 if !bytes.is_empty() => bytes.truncate(rng.below(bytes.len())),
            2 => {
                let i = rng.below(bytes.len() + 1);
                bytes.insert(i, 0x80 | rng.next() as u8);
            }
            _ => {}
        }
        check(&mut m, &bytes);
    }
    // Both answers were seen often.
    assert!(seen[0] > 100_000 && seen[1] > 10_000, "{seen:?}");
}

/// `s[i]` takes one index, an int alone, and is read, never set [the owner's
/// decision, 2026-12-05].
#[test]
fn a_strings_index_is_one_int_and_is_only_read() {
    assert!(refused("        n = (key[1] ?? \"\").length").is_empty());
    let (code, msg, _) = one("        n = (key[0, 1] ?? \"\").length");
    assert_eq!(
        (code, msg.as_str()),
        ("P0918", "a string takes one index: `name[2]`")
    );
    let (code, msg, _) = one("        n = (key[at: 0] ?? \"\").length");
    assert_eq!(
        (code, msg.as_str()),
        ("P0918", "a string's index stands alone: `name[2]`")
    );
    let (code, _, _) = one("        n = (key[\"a\"] ?? \"\").length");
    assert_eq!(code, "P0301");
    // What it gives is a `string?`: read through `??` or `if let`.
    let (code, _, _) = one("        n = key[0].length");
    assert!(code.starts_with("P0"), "{code}");
    let (code, msg, help) = one("        key[0] = \"x\"");
    assert_eq!(
        (code, msg.as_str()),
        (
            "P0920",
            "only a map is set by a key in brackets, and this is a string"
        )
    );
    assert!(
        help.starts_with("a string's `name[i]` is read, never set"),
        "{help}"
    );
}
