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
