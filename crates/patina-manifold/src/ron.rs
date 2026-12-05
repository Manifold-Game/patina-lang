//! Manifold's data files, read as RON tokens.
//!
//! The asset catalog and the screen checks need a few facts from data files (an
//! entry's `id`, an archetype's component keys, the paths a screen binds). They
//! are read from tokens, never by searching the text: a comment is not data, text
//! inside a string is not structure, and `id :` is `id:`. The engine stays the
//! authority on what a data file means; this reads only its shape.

/// One token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tok {
    /// A name: `ItemKind`, `id`, `Bind`.
    Ident(String),
    /// A string, with its escapes read.
    Str(String),
    /// A bracket or punctuation mark.
    Punct(char),
    /// A number or anything else: never looked at.
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub tok: Tok,
    /// Where it is in the text. For a string: inside its quotes.
    pub start: usize,
    pub end: usize,
    /// How many brackets were open where it stands.
    pub depth: usize,
    /// The outermost open bracket where it stands (`[` for a file that is a list).
    pub outer: Option<char>,
}

impl Token {
    pub fn ident(&self, name: &str) -> bool {
        matches!(&self.tok, Tok::Ident(n) if n == name)
    }
    pub fn punct(&self, c: char) -> bool {
        self.tok == Tok::Punct(c)
    }
    pub fn text(&self) -> Option<&str> {
        match &self.tok {
            Tok::Str(s) => Some(s),
            _ => None,
        }
    }
}

/// The tokens of `text`, comments and whitespace left out. Never fails: text that
/// is not RON gives whatever tokens it has.
pub fn tokens(text: &str) -> Vec<Token> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut open: Vec<char> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        // Whitespace.
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        // Comments: to the end of the line, or a block (blocks nest).
        if c == b'/' && bytes.get(i + 1) == Some(&b'/') {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if c == b'/' && bytes.get(i + 1) == Some(&b'*') {
            let mut level = 1;
            i += 2;
            while i < bytes.len() && level > 0 {
                if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') {
                    level += 1;
                    i += 2;
                } else if bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/') {
                    level -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        let depth = open.len();
        let outer = open.first().copied();
        let mut push = |tok: Tok, start: usize, end: usize| {
            out.push(Token {
                tok,
                start,
                end,
                depth,
                outer,
            })
        };
        // A raw string: r"…" or r#"…"#.
        if c == b'r' && matches!(bytes.get(i + 1), Some(b'"' | b'#')) {
            let mut j = i + 1;
            let mut hashes = 0;
            while bytes.get(j) == Some(&b'#') {
                hashes += 1;
                j += 1;
            }
            if bytes.get(j) == Some(&b'"') {
                let start = j + 1;
                let mut k = start;
                let end = loop {
                    match bytes.get(k) {
                        None => break k,
                        Some(b'"')
                            if bytes[k + 1..].iter().take(hashes).all(|b| *b == b'#')
                                && bytes.len() >= k + 1 + hashes =>
                        {
                            break k;
                        }
                        Some(_) => k += 1,
                    }
                };
                push(Tok::Str(text[start..end].to_string()), start, end);
                i = (end + 1 + hashes).min(bytes.len());
                continue;
            }
        }
        // A string.
        if c == b'"' {
            let start = i + 1;
            let mut k = start;
            let mut value = String::new();
            let mut run = start;
            while k < bytes.len() && bytes[k] != b'"' {
                if bytes[k] == b'\\' && k + 1 < bytes.len() {
                    value.push_str(&text[run..k]);
                    match bytes[k + 1] {
                        b'n' => value.push('\n'),
                        b't' => value.push('\t'),
                        b'r' => value.push('\r'),
                        b'0' => value.push('\0'),
                        // `\"`, `\\`, `\'` and anything else: the character itself.
                        _ => {
                            let ch = text[k + 1..].chars().next().unwrap_or('\\');
                            value.push(ch);
                            k += ch.len_utf8() - 1;
                        }
                    }
                    k += 2;
                    run = k;
                } else {
                    k += 1;
                }
            }
            let end = k.min(bytes.len());
            value.push_str(&text[run.min(end)..end]);
            push(Tok::Str(value), start, end);
            i = (end + 1).min(bytes.len());
            continue;
        }
        // A character: 'x' or '\n'.
        if c == b'\'' {
            let mut k = i + 1;
            if bytes.get(k) == Some(&b'\\') {
                k += 1;
            }
            k += text[k.min(bytes.len())..]
                .chars()
                .next()
                .map_or(0, char::len_utf8);
            if bytes.get(k) == Some(&b'\'') {
                push(Tok::Other, i, k + 1);
                i = k + 1;
                continue;
            }
        }
        // A name.
        if c.is_ascii_alphabetic() || c == b'_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            push(Tok::Ident(text[start..i].to_string()), start, i);
            continue;
        }
        // A number.
        if c.is_ascii_digit() {
            let start = i;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'.' | b'_'))
            {
                i += 1;
            }
            push(Tok::Other, start, i);
            continue;
        }
        // Brackets and everything else, one character at a time.
        let ch = text[i..].chars().next().unwrap_or(' ');
        let at = i;
        i += ch.len_utf8();
        match ch {
            '(' | '[' | '{' => {
                push(Tok::Punct(ch), at, i);
                open.push(ch);
            }
            ')' | ']' | '}' => {
                open.pop();
                let depth = open.len();
                let outer = open.first().copied();
                out.push(Token {
                    tok: Tok::Punct(ch),
                    start: at,
                    end: i,
                    depth,
                    outer,
                });
            }
            _ => push(Tok::Punct(ch), at, i),
        }
    }
    out
}

/// Every string that is the value of field `name` (`name: "…"`), with its token:
/// the field's name, a colon, a string.
pub fn field_strings<'t>(toks: &'t [Token], name: &str) -> Vec<&'t Token> {
    toks.windows(3)
        .filter(|w| w[0].ident(name) && w[1].punct(':') && w[2].text().is_some())
        .map(|w| &w[2])
        .collect()
}

/// Each component value written as `"<key>": (field: …, …)` (an archetype's
/// `components`, a patch's merged value): the key, and each field directly in it
/// whose value is a string or `Some` of one, with the string's token
/// [data-text-keys].
pub fn component_strings(toks: &[Token]) -> Vec<(&str, Vec<(&str, &Token)>)> {
    let mut out = Vec::new();
    for (i, w) in toks.windows(3).enumerate() {
        let Some(key) = w[0].text() else { continue };
        if !w[1].punct(':') || !w[2].punct('(') || !key.contains(':') {
            continue;
        }
        let depth = w[2].depth;
        let mut fields = Vec::new();
        let mut j = i + 3;
        while j < toks.len() && !(toks[j].depth == depth && toks[j].punct(')')) {
            if let (Tok::Ident(f), Some(colon)) = (&toks[j].tok, toks.get(j + 1))
                && toks[j].depth == depth + 1
                && colon.punct(':')
            {
                let value = match (toks.get(j + 2), toks.get(j + 3), toks.get(j + 4)) {
                    (Some(s), _, _) if s.text().is_some() => Some(s),
                    (Some(some), Some(open), Some(s))
                        if some.ident("Some") && open.punct('(') && s.text().is_some() =>
                    {
                        Some(s)
                    }
                    _ => None,
                };
                if let Some(v) = value {
                    fields.push((f.as_str(), v));
                }
            }
            j += 1;
        }
        out.push((key, fields));
    }
    out
}

/// Every string that names a component in an archetype or a patch of one: a map's
/// key holding a `:` (`"game:crow": ()`, `"game:crow--settings": (…)`), or a path's
/// step after `"components"` (`Remove(path: ["components", "game:crow"])`). The
/// archetype's own id and the keys its components' fields hold are values, not these.
pub fn component_keys(toks: &[Token]) -> Vec<&Token> {
    component_key_at(toks).map(|i| &toks[i]).collect()
}

/// Where [`component_keys`] are, by index into `toks`.
fn component_key_at(toks: &[Token]) -> impl Iterator<Item = usize> + '_ {
    toks.iter().enumerate().filter_map(|(i, t)| {
        let key = t.text()?;
        if !key.contains(':') {
            return None;
        }
        let map_key = toks.get(i + 1).is_some_and(|n| n.punct(':'));
        let path_step = i >= 2
            && toks[i - 1].punct(',')
            && toks[i - 2].text() == Some("components")
            && toks[i - 2].depth == t.depth;
        (map_key || path_step).then_some(i)
    })
}

/// Every field name an archetype or a patch of one writes in a component's value,
/// with the component's key: a field directly in a value written `"<key>": (field:
/// …)` (a `components` map, a `Merge`'s map), directly in an op's value whose path
/// ends at a component (`Set(path: ["components", "<key>"], value: (field: …))`), or
/// a path's step after the component (`Set(path: ["components", "<key>", "field"],
/// …)`). Each is the field's token: a name, or the path's string. What a renamed
/// var's field follows into [the owner's decision, 2026-12-05].
pub fn component_fields(toks: &[Token]) -> Vec<(&str, &Token)> {
    // The names directly in the value that opens at `open`, a `(`.
    fn fields_in<'k>(toks: &[Token], open: usize, key: &'k str, out: &mut Vec<(&'k str, usize)>) {
        let depth = toks[open].depth;
        let mut j = open + 1;
        while j < toks.len() && !(toks[j].depth == depth && toks[j].punct(')')) {
            if matches!(toks[j].tok, Tok::Ident(_))
                && toks[j].depth == depth + 1
                && toks.get(j + 1).is_some_and(|c| c.punct(':'))
                && (j == open + 1 || toks[j - 1].punct(','))
            {
                out.push((key, j));
            }
            j += 1;
        }
    }
    let mut out = Vec::new();
    for i in component_key_at(toks) {
        let t = &toks[i];
        let key = t.text().unwrap_or_default();
        if toks.get(i + 1).is_some_and(|n| n.punct(':')) {
            // A map's key: its value, when it is written `(…)`.
            if toks.get(i + 2).is_some_and(|n| n.punct('(')) {
                fields_in(toks, i + 2, key, &mut out);
            }
            continue;
        }
        match toks.get(i + 1) {
            // A path's step: the field after it.
            Some(comma) if comma.punct(',') => {
                if toks
                    .get(i + 2)
                    .is_some_and(|f| f.text().is_some() && f.depth == t.depth)
                {
                    out.push((key, i + 2));
                }
            }
            // A path that ends at the component: the op's `value: (…)` beside it.
            Some(close) if close.punct(']') => {
                let depth = close.depth;
                let Some(open) = (0..i)
                    .rev()
                    .find(|&j| toks[j].depth + 1 == depth && toks[j].punct('('))
                else {
                    continue;
                };
                let mut j = open + 1;
                while j + 2 < toks.len() && !(toks[j].depth + 1 == depth && toks[j].punct(')')) {
                    if toks[j].depth == depth
                        && toks[j].ident("value")
                        && toks[j + 1].punct(':')
                        && toks[j + 2].punct('(')
                    {
                        fields_in(toks, j + 2, key, &mut out);
                        break;
                    }
                    j += 1;
                }
            }
            _ => {}
        }
    }
    out.into_iter().map(|(k, j)| (k, &toks[j])).collect()
}

/// Whether a token stands directly in an entry of the file: inside the file's one
/// value (`ItemKind(id: …)`), or inside an item of the list the file is
/// (`[ItemKind(id: …), …]`).
pub fn in_entry(t: &Token) -> bool {
    t.depth == 1 && t.outer != Some('[') || t.depth == 2 && t.outer == Some('[')
}
