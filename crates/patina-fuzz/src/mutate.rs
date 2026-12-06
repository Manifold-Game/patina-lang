//! What the never-crash tests feed the compiler: random bytes, token soup and
//! mutations of real files.

use crate::rng::Rng;

/// Characters a random input is drawn from, beyond plain ASCII: the language's
/// punctuation, line ends of every kind, characters wider than a byte (UTF-16 pairs
/// for the language server's positions), a zero and a byte order mark.
const SPICE: &[&str] = &[
    "{", "}", "(", ")", "[", "]", "\"", "\n", "\r\n", "\r", "\t", ":", ";", ".", ",", "=", "+",
    "-", "*", "/", "<", ">", "!", "?", "@", "#", "%", "&", "|", "\\", "'", "`", "~", "=>", "..",
    "?.", "??", "//", "/*", "é", "世", "😀", "\u{0}", "\u{feff}", "\u{2028}", "ﬁ", "\u{301}",
];

/// Random text: mostly ASCII, some of the language's punctuation, some wide
/// characters, and some bytes that are not UTF-8 (read as the replacement character,
/// as an editor would hand them over).
pub fn random_text(rng: &mut Rng) -> String {
    let len = rng.below(400) as usize;
    let mut bytes = Vec::with_capacity(len);
    for _ in 0..len {
        match rng.below(10) {
            0..=4 => bytes.push(b' ' + rng.below(95) as u8),
            5..=7 => bytes.extend_from_slice(rng.pick(SPICE).as_bytes()),
            8 => bytes.push(rng.below(256) as u8),
            _ => bytes.push(b'\n'),
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Words of the corpus in a random order: text that lexes as Patina and rarely
/// parses.
pub fn soup(rng: &mut Rng, vocab: &[String]) -> String {
    let n = 1 + rng.below(250);
    let mut out = String::new();
    for _ in 0..n {
        out.push_str(rng.pick(vocab));
        out.push_str(match rng.below(8) {
            0..=3 => " ",
            4 | 5 => "",
            6 => "\n",
            _ => "\n    ",
        });
    }
    out
}

/// The shapes that nest, each as (open, filler, close): run `k` deep they probe the
/// language's nesting limit (`MAX_NESTING`) and the stack of every stage.
const NESTS: &[(&str, &str, &str)] = &[
    ("(", "1", ")"),
    ("[", "1", "]"),
    ("-", "1", ""),
    ("!", "true", ""),
    ("if true { ", "x", " }"),
    ("{ ", "", " }"),
    ("x => ", "x", ""),
    ("f(", "", ")"),
    ("Some(", "1", ")"),
    ("\"{", "1", "}\""),
    ("match x { _ => ", "1", " }"),
    ("try ", "f()", ""),
];

/// Long chains that do not nest in the source but make deep trees: left-leaning
/// operators, member and call chains, `else if` ladders.
const CHAINS: &[(&str, &str)] = &[
    ("1", " + 1"),
    ("a", ".b"),
    ("a", "?.b"),
    ("f", "()"),
    ("xs", "[0]"),
    ("x", " ?? x"),
    ("true", " && true"),
    ("if a { }", " else if a { }"),
    ("1", " * 2 - 3 div 4 % 5"),
    ("a", ".b(1)"),
];

fn nest(rng: &mut Rng) -> String {
    let (open, fill, close) = *rng.pick(NESTS);
    // Around the limit (256) most often: just under, at and past it.
    let k = match rng.below(4) {
        0 => rng.below(64) as usize,
        1 => 240 + rng.below(40) as usize,
        2 => 250 + rng.below(12) as usize,
        _ => rng.below(2000) as usize,
    };
    format!("{}{}{}", open.repeat(k), fill, close.repeat(k))
}

fn chain(rng: &mut Rng) -> String {
    let (head, link) = *rng.pick(CHAINS);
    let k = match rng.below(3) {
        0 => rng.below(100) as usize,
        1 => rng.below(3000) as usize,
        _ => 5000 + rng.below(20000) as usize,
    };
    format!("{head}{}", link.repeat(k))
}

/// A piece of code that stresses depth, to put somewhere in a file.
pub fn deep(rng: &mut Rng) -> String {
    if rng.chance(1, 2) {
        nest(rng)
    } else {
        chain(rng)
    }
}

/// Where a char boundary is at or before `at`.
fn floor_boundary(s: &str, mut at: usize) -> usize {
    at = at.min(s.len());
    while !s.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// `text` changed by one to five random edits: tokens (as the lossless lexer splits
/// them) and lines deleted, duplicated, swapped or replaced with words of the corpus,
/// characters dropped in, the text cut short, a piece of another file spliced in, or
/// something deep put in place.
pub fn mutate(rng: &mut Rng, text: &str, vocab: &[String], other: &str) -> String {
    let mut out = text.to_string();
    for _ in 0..1 + rng.below(5) {
        out = mutate_once(rng, &out, vocab, other);
    }
    out
}

fn mutate_once(rng: &mut Rng, text: &str, vocab: &[String], other: &str) -> String {
    match rng.below(16) {
        // Tokens.
        0..=6 => {
            let mut toks: Vec<String> = patina_syntax::lex::lex(text)
                .into_iter()
                .map(|t| t.text)
                .collect();
            if toks.is_empty() {
                return rng.pick(vocab).clone();
            }
            let i = rng.index(toks.len());
            let j = rng.index(toks.len());
            match rng.below(7) {
                0 => {
                    toks.remove(i);
                }
                1 => {
                    let t = toks[i].clone();
                    toks.insert(i, t);
                }
                2 => toks.swap(i, j),
                3 => toks[i] = rng.pick(vocab).clone(),
                4 => toks.insert(i, rng.pick(vocab).clone()),
                5 => {
                    let (a, b) = (i.min(j), i.max(j));
                    toks.drain(a..b.min(a + 12));
                }
                _ => {
                    let (a, b) = (i.min(j), i.max(j).min(i.min(j) + 30));
                    let piece: Vec<String> = toks[a..b].to_vec();
                    let at = rng.index(toks.len() + 1);
                    for (k, t) in piece.into_iter().enumerate() {
                        toks.insert((at + k).min(toks.len()), t);
                    }
                }
            }
            toks.concat()
        }
        // Lines.
        7..=10 => {
            let mut lines: Vec<&str> = text.split_inclusive('\n').collect();
            if lines.is_empty() {
                return text.to_string();
            }
            let i = rng.index(lines.len());
            let j = rng.index(lines.len());
            match rng.below(4) {
                0 => {
                    lines.remove(i);
                }
                1 => lines.insert(i, lines[i]),
                2 => lines.swap(i, j),
                _ => {
                    let l = lines.remove(i);
                    lines.insert(j.min(lines.len()), l);
                }
            }
            lines.concat()
        }
        // A character dropped in or taken out, or the text cut short.
        11 => {
            let at = floor_boundary(text, rng.index(text.len() + 1));
            let mut s = text.to_string();
            match rng.below(3) {
                0 => s.insert_str(at, rng.pick(SPICE)),
                1 => {
                    if let Some(c) = s[at..].chars().next() {
                        s.replace_range(at..at + c.len_utf8(), "");
                    }
                }
                _ => s.truncate(at),
            }
            s
        }
        // A piece of another file.
        12 | 13 => {
            let a = floor_boundary(other, rng.index(other.len() + 1));
            let b = floor_boundary(other, a + rng.index(400));
            let at = floor_boundary(text, rng.index(text.len() + 1));
            format!("{}{}{}", &text[..at], &other[a..b], &text[at..])
        }
        // Something deep, in place of a token or between two.
        _ => {
            let toks: Vec<String> = patina_syntax::lex::lex(text)
                .into_iter()
                .map(|t| t.text)
                .collect();
            let i = rng.index(toks.len() + 1);
            let deep = deep(rng);
            let replace = rng.chance(1, 2) && i < toks.len();
            let mut out = toks[..i].concat();
            out.push_str(&deep);
            out.push_str(&toks[(if replace { i + 1 } else { i })..].concat());
            out
        }
    }
}
