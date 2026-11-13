//! Reading a text literal: where it ends, its escapes, and its `{…}` pieces.
//!
//! One reader, used by everything that looks inside a literal, so they cannot disagree:
//! the lexer (where the token ends), the parser (the errors) and `ast` (the value and
//! the pieces the checker interpolates).
//!
//! The rules [C11; review 2026-11-11, call L]:
//!
//! - A literal is on one line. It ends at the first `"` that is neither escaped nor
//!   inside an interpolation.
//! - In text, `\` starts an escape: `\n`, `\t`, `\"`, `\\`, `\{`, `\}`, or `\u{…}` with
//!   one to six hex digits naming a character. Anything else is an error at the escape.
//!   A `\` that is the last thing on its line ends the literal there, unclosed: text
//!   never continues on the next line.
//! - An unescaped `{` in text opens an interpolation, which is code. It closes at the
//!   `}` that balances it. A `"` in it opens a literal of its own, read by these same
//!   rules, so braces and quotes inside that literal do not count. `//` in it starts a
//!   comment, which runs to the end of the line, so the literal never closes.
//! - A `}` in text with no `{` to close is text.

/// Why an escape is wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BadEscape {
    /// `\q`: not one of the escapes.
    Unknown(char),
    /// `\u` without `{1 to 6 hex digits}`.
    UnicodeShape,
    /// `\u{110000}`, `\u{D800}`: well formed, but no character has that number.
    NotACharacter,
}

/// Why a literal did not close on its line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unclosed {
    /// No closing `"`. The offset is the opening quote's.
    Quote,
    /// A `{` opened an interpolation that never closed. The offset is that brace's.
    Brace,
    /// A `\` was the last thing on the line. The offset is the backslash's.
    Backslash,
}

/// Where a literal ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct End {
    /// Its length in bytes, from the opening quote: through the closing quote, or up
    /// to the line's end (or through the final `\`) when it never closed.
    pub len: usize,
    /// Why it did not close, and the byte offset in the literal of what to point at.
    pub unclosed: Option<(Unclosed, usize)>,
}

/// What a reader of a literal is told about its own text. Offsets are bytes from the
/// opening quote. Literals nested inside an interpolation are skipped whole: whoever
/// parses the interpolation reads them as tokens of their own.
pub(crate) trait Sink {
    /// A character of the text, escapes applied.
    fn text(&mut self, _ch: char) {}
    /// An interpolation: the offsets of its `{` and of the `}` that closes it.
    fn interpolation(&mut self, _open: usize, _close: usize) {}
    /// A wrong escape, from its `\` to its end.
    fn bad_escape(&mut self, _start: usize, _end: usize, _why: BadEscape) {}
}

/// A reader that only wants to know where the literal ends.
pub(crate) struct OnlyTheEnd;

impl Sink for OnlyTheEnd {}

/// What stands open above the literal's own text.
enum Open {
    /// An interpolation: where its `{` is, and how many `{` are open inside it.
    Code { at: usize, braces: usize },
    /// A literal inside an interpolation.
    Text,
}

/// Read the literal that starts at `s`'s first byte, which is its opening `"`.
pub(crate) fn scan(s: &str, sink: &mut impl Sink) -> End {
    let b = s.as_bytes();
    debug_assert_eq!(b.first(), Some(&b'"'));
    let mut open: Vec<Open> = Vec::new();
    let mut i = 1;
    let unclosed = loop {
        let line_ends =
            i >= b.len() || b[i] == b'\n' || (b[i] == b'\r' && b.get(i + 1) == Some(&b'\n'));
        if line_ends {
            // Name what was left open: the innermost `{` that never closed (the one
            // nearest the mistake), or the opening quote.
            let brace = open.iter().rev().find_map(|o| match o {
                Open::Code { at, .. } => Some(*at),
                Open::Text => None,
            });
            break match brace {
                Some(at) => (Unclosed::Brace, at),
                None => (Unclosed::Quote, 0),
            };
        }
        let top = open.is_empty();
        match open.last_mut() {
            // In text: the literal's own, or a nested literal's.
            None | Some(Open::Text) => match b[i] {
                b'\\' => {
                    let Some((len, value)) = escape(&s[i..]) else {
                        return End {
                            len: i + 1,
                            unclosed: Some((Unclosed::Backslash, i)),
                        };
                    };
                    if top {
                        match value {
                            Ok(ch) => sink.text(ch),
                            Err((why, kept)) => {
                                sink.bad_escape(i, i + len, why);
                                if let Some(ch) = kept {
                                    sink.text(ch);
                                }
                            }
                        }
                    }
                    i += len;
                }
                b'"' => {
                    i += 1;
                    if open.pop().is_none() {
                        return End {
                            len: i,
                            unclosed: None,
                        };
                    }
                }
                b'{' => {
                    open.push(Open::Code { at: i, braces: 0 });
                    i += 1;
                }
                _ => {
                    let ch = s[i..].chars().next().unwrap_or('\u{fffd}');
                    if top {
                        sink.text(ch);
                    }
                    i += ch.len_utf8();
                }
            },
            // In an interpolation: code.
            Some(Open::Code { at, braces }) => {
                match b[i] {
                    b'{' => *braces += 1,
                    b'}' if *braces > 0 => *braces -= 1,
                    b'}' => {
                        let at = *at;
                        open.pop();
                        if open.is_empty() {
                            sink.interpolation(at, i);
                        }
                    }
                    b'"' => open.push(Open::Text),
                    b'/' if b.get(i + 1) == Some(&b'/') => {
                        // A comment: the rest of the line is not code, so nothing
                        // closes the interpolation.
                        i = line_end(b, i);
                        continue;
                    }
                    _ => {}
                }
                // Every byte tested above is ASCII, so stepping a byte at a time never
                // stops inside a character.
                i += 1;
            }
        }
    };
    End {
        len: i,
        unclosed: Some(unclosed),
    }
}

/// The offset at or after `i` where the line ends.
fn line_end(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && b[i] != b'\n' && !(b[i] == b'\r' && b.get(i + 1) == Some(&b'\n')) {
        i += 1;
    }
    i
}

/// The escape at the start of `s` (its first byte is the `\`): how many bytes it is,
/// and its character, or why it is wrong and the character it is kept as. `None` when
/// the backslash is the last thing on its line.
#[allow(clippy::type_complexity)]
fn escape(s: &str) -> Option<(usize, Result<char, (BadEscape, Option<char>)>)> {
    let rest = &s[1..];
    let next = rest.chars().next()?;
    if next == '\n' || rest.starts_with("\r\n") {
        return None;
    }
    let plain = |ch: char| Some((2, Ok(ch)));
    match next {
        'n' => plain('\n'),
        't' => plain('\t'),
        '"' | '\\' | '{' | '}' => plain(next),
        'u' => {
            // `\u{…}`: the braces belong to the escape when a run of letters and
            // digits between them closes; otherwise only `\u` is the (wrong) escape.
            let Some(body) = rest.strip_prefix("u{") else {
                return Some((2, Err((BadEscape::UnicodeShape, Some('u')))));
            };
            let digits = body
                .find(|c: char| !c.is_ascii_alphanumeric())
                .unwrap_or(body.len());
            if body.as_bytes().get(digits) != Some(&b'}') {
                return Some((2, Err((BadEscape::UnicodeShape, Some('u')))));
            }
            let len = "\\u{".len() + digits + 1;
            let hex = &body[..digits];
            if hex.is_empty() || hex.len() > 6 || !hex.bytes().all(|d| d.is_ascii_hexdigit()) {
                return Some((len, Err((BadEscape::UnicodeShape, None))));
            }
            let value = u32::from_str_radix(hex, 16)
                .ok()
                .and_then(char::from_u32)
                .ok_or((BadEscape::NotACharacter, None));
            Some((len, value))
        }
        other => Some((
            1 + other.len_utf8(),
            Err((BadEscape::Unknown(other), Some(other))),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Seen {
        text: String,
        pieces: Vec<(usize, usize)>,
        bad: Vec<(usize, usize, BadEscape)>,
    }

    impl Sink for Seen {
        fn text(&mut self, ch: char) {
            self.text.push(ch);
        }
        fn interpolation(&mut self, open: usize, close: usize) {
            self.pieces.push((open, close));
        }
        fn bad_escape(&mut self, start: usize, end: usize, why: BadEscape) {
            self.bad.push((start, end, why));
        }
    }

    fn read(s: &str) -> (End, Seen) {
        let mut seen = Seen::default();
        let end = scan(s, &mut seen);
        (end, seen)
    }

    #[test]
    fn text_pieces_and_the_end() {
        let s = r#""a {b("}")} c" tail"#;
        let (end, seen) = read(s);
        assert_eq!(&s[..end.len], r#""a {b("}")} c""#);
        assert_eq!(end.unclosed, None);
        assert_eq!(seen.text, "a  c");
        assert_eq!(seen.pieces, [(3, 10)]);
        assert_eq!(&s[3 + 1..10], r#"b("}")"#);
    }

    #[test]
    fn what_is_left_open() {
        assert_eq!(read("\"abc").0.unclosed, Some((Unclosed::Quote, 0)));
        assert_eq!(read("\"abc\ndef\"").0.len, 4);
        assert_eq!(read("\"a { b\"").0.unclosed, Some((Unclosed::Brace, 3)));
        assert_eq!(read("\"a\\").0.unclosed, Some((Unclosed::Backslash, 2)));
        assert_eq!(read("\"a\\\r\nb\"").0.len, 3);
        assert_eq!(read("\"{a // b}\"").0.unclosed, Some((Unclosed::Brace, 1)));
    }

    #[test]
    fn escapes() {
        let (_, seen) = read(r#""\n\t\"\\\{\}\u{e9}\q\u{}\u{110000}\uz""#);
        assert_eq!(seen.text, "\n\t\"\\{}équz");
        let why: Vec<BadEscape> = seen.bad.iter().map(|b| b.2).collect();
        assert_eq!(
            why,
            [
                BadEscape::Unknown('q'),
                BadEscape::UnicodeShape,
                BadEscape::NotACharacter,
                BadEscape::UnicodeShape
            ]
        );
    }
}
