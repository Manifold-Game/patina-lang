use super::*;

fn kinds(src: &str) -> Vec<(SyntaxKind, String)> {
    lex(src)
        .into_iter()
        .filter(|t| !matches!(t.kind, SyntaxKind::Whitespace))
        .map(|t| (t.kind, t.text))
        .collect()
}

#[test]
fn lossless() {
    let src = "component C {\r\n  // hi\n  sync var x = 8min + 2 // tail\n}\n\"unterminated";
    let toks = lex(src);
    let joined: String = toks.iter().map(|t| t.text.as_str()).collect();
    assert_eq!(joined, src);
    let mut pos = 0;
    for t in &toks {
        assert_eq!(t.range.start, pos);
        pos = t.range.end;
    }
}

#[test]
fn newlines_end_statements_unless_the_line_continues() {
    let k = kinds("a = 1 +\n  2\nb(\n x)\nc\n  .d()\n");
    let newlines: Vec<_> = k
        .iter()
        .filter(|(k, _)| *k == SyntaxKind::Newline)
        .collect();
    // after `2`, after `)`, after `.d()`: three statement ends.
    assert_eq!(newlines.len(), 3, "{k:?}");
}

#[test]
fn quantities_and_errors() {
    let k = kinds("8min 18m/s 5x 20:00");
    assert_eq!(k[0].0, SyntaxKind::Quantity);
    assert_eq!(k[1].0, SyntaxKind::Quantity);
    assert_eq!(k[2].0, SyntaxKind::ErrorToken);
    assert_eq!(k[3].0, SyntaxKind::Clock);
}
