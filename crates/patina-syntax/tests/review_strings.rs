//! Review 2026-11-11, SY5, SY8 and SY9: text literals.
//!
//! - SY5: an unknown escape was kept as its character with no error, and `\u{41}` was
//!   the letter `u` followed by an interpolation of the number 41.
//! - SY8: the lexer and the checker each found the end of a `{…}` their own way.
//! - SY9: a backslash before a line end carried the string onto the next line in an LF
//!   file and was an error in a CRLF file.
//!
//! Call L: text knows `\n`, `\t`, `\"`, `\\`, `\{`, `\}` and `\u{hex}`; anything else is
//! an error at the escape; a backslash never continues text onto the next line.

use patina_syntax::lex::lex;
use patina_syntax::{Parse, SyntaxElement, SyntaxKind as K, SyntaxToken, ast, parse_file};

/// The tokens of `src` that are not trivia or line ends.
fn significant(src: &str) -> Vec<SyntaxToken> {
    lex(src)
        .into_iter()
        .filter(|t| !t.kind.is_trivia() && t.kind != K::Newline)
        .collect()
}

/// `literal` (as written in a file, quotes included) as one string token.
fn token(literal: &str) -> SyntaxToken {
    let tokens = significant(literal);
    assert_eq!(tokens.len(), 1, "not one token: {tokens:?}");
    assert_eq!(tokens[0].kind, K::Str, "{:?}", tokens[0]);
    tokens.into_iter().next().unwrap()
}

fn in_handler(line: &str) -> String {
    format!(
        "component C {{\n    on use(by: Player) {{\n        {line}\n        after()\n    }}\n}}\n"
    )
}

fn parse_line(line: &str) -> (String, Parse) {
    let src = in_handler(line);
    let p = parse_file(&src);
    assert_eq!(p.tree.text(), src);
    (src, p)
}

/// The source text each error points at.
fn pointed<'a>(src: &'a str, p: &Parse) -> Vec<&'a str> {
    p.errors
        .iter()
        .map(|e| &src[e.range.start as usize..e.range.end as usize])
        .collect()
}

fn after_survived(p: &Parse) -> bool {
    p.tree
        .descendants()
        .iter()
        .any(|n| n.kind == K::NameRef && n.tokens().next().is_some_and(|t| t.text == "after"))
}

#[test]
fn sy5_the_known_escapes_give_their_characters() {
    assert_eq!(
        ast::string_value(&token(r#""a\nb\tc\"d\\e\{f\}g""#)),
        "a\nb\tc\"d\\e{f}g"
    );
    assert_eq!(ast::string_value(&token(r#""\u{41}""#)), "A");
    assert_eq!(
        ast::string_value(&token(r#""caf\u{e9} \u{1F600}!""#)),
        "café 😀!"
    );
    assert_eq!(
        ast::string_value(&token(r#""\u{0}\u{10FFFF}""#)),
        "\0\u{10FFFF}"
    );
    assert_eq!(ast::string_value(&token(r#""\u{00e9}\u{E9}""#)), "éé");
    let (_, p) = parse_line(r#"by.tell("a\nb\tc\"d\\e\{f\}g\u{41}")"#);
    assert!(p.errors.is_empty(), "{:?}", p.errors);
}

#[test]
fn sy5_an_unknown_escape_is_an_error_at_the_escape() {
    let (src, p) = parse_line(r#"by.tell("a\rb\0c\qd")"#);
    assert_eq!(pointed(&src, &p), [r"\r", r"\0", r"\q"], "{:?}", p.errors);
    assert!(p.errors[0].message.contains(r"`\r`"), "{:?}", p.errors);
    assert!(after_survived(&p));
    // The literal is still a string: the call and its argument are in the tree.
    let nodes = p.tree.descendants();
    assert!(
        nodes
            .iter()
            .any(|n| n.kind == K::Literal && n.tokens().next().is_some_and(|t| t.kind == K::Str))
    );

    // A character wider than a byte, and a space.
    let (src, p) = parse_line(r#"by.tell("a\éb\ c")"#);
    assert_eq!(pointed(&src, &p), [r"\é", r"\ "], "{:?}", p.errors);
}

#[test]
fn sy5_a_malformed_unicode_escape_is_an_error_at_the_escape() {
    for (text, at) in [
        (r#""x\u{}y""#, r"\u{}"),
        (r#""x\u{zz}y""#, r"\u{zz}"),
        (r#""x\u{1234567}y""#, r"\u{1234567}"),
        (r#""x\u{110000}y""#, r"\u{110000}"),
        (r#""x\u{D800}y""#, r"\u{D800}"),
        (r#""x\u41y""#, r"\u"),
        (r#""x\u""#, r"\u"),
    ] {
        let (src, p) = parse_line(&format!("by.tell({text})"));
        assert_eq!(pointed(&src, &p), [at], "{text}: {:?}", p.errors);
        assert!(after_survived(&p), "{text}");
    }
}

#[test]
fn sy5_escapes_are_checked_wherever_a_string_stands() {
    // A host target, a pattern, a setting: not only where an expression is read.
    let src = "host fn Player.tell(message: text) = \"Player\\qtell\"\ncomponent C {\n    let name = \"a\\qb\"\n    on use() {\n        match name {\n            \"x\\qy\" => 1\n            else => 0\n        }\n    }\n}\n";
    let p = parse_file(src);
    assert_eq!(pointed(src, &p), [r"\q", r"\q", r"\q"], "{:?}", p.errors);
}

#[test]
fn sy8_the_end_of_a_literal_and_of_each_interpolation() {
    // One string token each: the closing quote is the first that is neither escaped
    // nor inside a `{…}`.
    for literal in [
        r#""plain""#,
        r#""{clicks} left""#,
        r#""{if clicks > 3 { 1 } else { 2 }}""#,
        r#""{pick("}")} done""#,
        r#""{pick("\{")} done""#,
        r#""{a("{b("{c}")}")}""#,
        r#""a \" b""#,
        r#""a \\""#,
        r#""a \{ b""#,
        r#""a \} b""#,
        r#""} {clicks} }""#,
        r#""{pick("\"")}""#,
        r#""{pick("\\")}""#,
        r#""{}""#,
        r#""{ }{ }""#,
        r#""\u{41}{a}""#,
        r#""é{日本}é""#,
    ] {
        token(literal);
        // And in a file it is one argument. The parser reads the code in each `{…}`
        // where it stands (FL C33), so code that doesn't read is its error (an empty
        // `{}`, a name that isn't one), and nothing else is.
        let (src, p) = parse_line(&format!("by.tell({literal})"));
        let empty = literal.matches("{ }").count() + literal.matches("{}").count();
        let want = match literal {
            // Not a name: names are ASCII words.
            r#""é{日本}é""# => vec!["expected an expression, found `日`"],
            _ => vec!["expected an expression, found `}`"; empty],
        };
        let errors: Vec<&str> = p.errors.iter().map(|e| e.message.as_str()).collect();
        assert_eq!(errors, want, "{literal}: {:?}", pointed(&src, &p));
        assert!(after_survived(&p), "{literal}");
    }
    // What follows the literal on the line is code again.
    let tokens = significant(r#"f("{pick("}")} done", next)"#);
    let texts: Vec<&str> = tokens.iter().map(|t| t.text.as_str()).collect();
    assert_eq!(texts, ["f", "(", r#""{pick("}")} done""#, ",", "next", ")"]);
}

#[test]
fn sy8_a_brace_that_never_closes_is_one_error_at_the_brace() {
    for (line, at) in [
        (r#"by.tell("open { only")"#, "{"),
        (r#"by.tell("a {b} c { d")"#, "{"),
        (r#"by.tell("{pick("x")")"#, "{"),
        (r#"by.tell("{a // b}")"#, "{"),
        // A literal inside a `{…}` follows the same rules: its `{` opens a value too.
        (r#"by.tell("{pick("{")} done")"#, "{"),
    ] {
        let (src, p) = parse_line(line);
        assert_eq!(p.errors.len(), 1, "{line}: {:?}", p.errors);
        assert_eq!(pointed(&src, &p), [at], "{line}");
        assert!(p.errors[0].message.contains("never ends"), "{:?}", p.errors);
        assert!(after_survived(&p), "{line}");
    }
    // The second brace is the one that is open.
    let (src, p) = parse_line(r#"by.tell("a {b} c { d")"#);
    assert_eq!(p.errors[0].range.start as usize, src.find("{ d").unwrap());
    // And of two that are open, the inner one, nearest the mistake.
    let (src, p) = parse_line(r#"by.tell("{pick("{")} done")"#);
    assert_eq!(
        p.errors[0].range.start as usize,
        src.find(r#"{")"#).unwrap()
    );
}

#[test]
fn text_with_no_closing_quote_is_one_error_at_the_quote() {
    for line in [
        r#"by.tell("Ten more!)"#,
        r#"let x = "abc"#,
        r#"f(a, [1, "abc"#,
        r#"by.tell("abc" + "def)"#,
    ] {
        let (src, p) = parse_line(line);
        assert_eq!(p.errors.len(), 1, "{line}: {:?}", p.errors);
        assert_eq!(pointed(&src, &p), ["\""], "{line}");
        assert!(p.errors[0].message.contains("never ends"), "{:?}", p.errors);
        // The next line is its own statement, whatever brackets the broken line left.
        assert!(after_survived(&p), "{line}: {:?}", p.tree);
    }
}

#[test]
fn sy9_a_backslash_never_carries_text_onto_the_next_line() {
    let lf = "component C {\n    on use(by: Player) {\n        by.tell(\"abc\\\n        def\")\n        after()\n    }\n}\n";
    let crlf = lf.replace('\n', "\r\n");
    let line_of = |src: &str, at: u32| src[..at as usize].matches('\n').count() + 1;
    let mut seen = Vec::new();
    for src in [lf, crlf.as_str()] {
        let p = parse_file(src);
        assert_eq!(p.tree.text(), src);
        // The token stops at the backslash; the line break after it is a line break.
        let broken: Vec<SyntaxToken> = lex(src)
            .into_iter()
            .filter(|t| t.text.starts_with("\"abc"))
            .collect();
        assert_eq!(broken.len(), 1);
        assert_eq!(broken[0].text, "\"abc\\");
        assert_eq!(broken[0].kind, K::ErrorToken);
        let first = &p.errors[0];
        assert_eq!(
            &src[first.range.start as usize..first.range.end as usize],
            "\\"
        );
        assert_eq!(line_of(src, first.range.start), 3);
        seen.push(
            p.errors
                .iter()
                .map(|e| (line_of(src, e.range.start), e.message.clone()))
                .collect::<Vec<_>>(),
        );
    }
    assert_eq!(seen[0], seen[1], "LF and CRLF files differ");
    // A backslash as the file's last character.
    let p = parse_file("let x = \"abc\\");
    assert!(
        p.errors
            .iter()
            .any(|e| e.message.contains("last thing on a line"))
    );
}

// What the checker is handed (pt-sema's half of SY5 and SY8 reads text through these).

use patina_syntax::ast::StrPart;
use patina_syntax::{MAX_NESTING, TextRange, parse_expr, parse_expr_at};

/// The pieces of the one string literal in `line`, with the file it is in.
fn parts_in(line: &str) -> (String, Vec<(String, Option<TextRange>)>) {
    let src = in_handler(line);
    let token = lex(&src)
        .into_iter()
        .find(|t| t.kind == K::Str)
        .expect("a string");
    let parts = ast::string_parts(&token)
        .into_iter()
        .map(|p| match p {
            StrPart::Text(t) => (t, None),
            StrPart::Interp { range, src } => (src.to_string(), Some(range)),
        })
        .collect();
    (src, parts)
}

#[test]
fn sy8_the_pieces_are_the_lexers_own_reading() {
    let texts = |line: &str| -> Vec<String> {
        let (src, parts) = parts_in(line);
        parts
            .into_iter()
            .map(|(text, range)| match range {
                // An interpolation's range is where its source is in the file.
                Some(r) => {
                    assert_eq!(&src[r.start as usize..r.end as usize], text, "{line}");
                    format!("{{{text}}}")
                }
                None => text,
            })
            .collect()
    };
    assert_eq!(texts(r#"f("plain")"#), ["plain"]);
    assert_eq!(texts(r#"f("")"#), [""; 0]);
    assert_eq!(texts(r#"f("{clicks} left")"#), ["{clicks}", " left"]);
    assert_eq!(
        texts(r#"f("{if clicks > 3 { 1 } else { 2 }}")"#),
        ["{if clicks > 3 { 1 } else { 2 }}"]
    );
    assert_eq!(
        texts(r#"f("{pick("}")} done")"#),
        [r#"{pick("}")}"#, " done"]
    );
    assert_eq!(
        texts(r#"f("a{b("{c("{d}")}")}e")"#),
        ["a", r#"{b("{c("{d}")}")}"#, "e"]
    );
    assert_eq!(texts(r#"f("{}")"#), ["{}"]);
    assert_eq!(texts(r#"f("{a}{b}")"#), ["{a}", "{b}"]);
    assert_eq!(texts(r#"f("} {clicks} }")"#), ["} ", "{clicks}", " }"]);
    // Escapes are applied in text, and an escaped brace opens nothing.
    assert_eq!(
        texts(r#"f("a\{b\}c\n\u{41}{d}\"")"#),
        ["a{b}c\nA", "{d}", "\""]
    );
    assert_eq!(texts(r#"f("é{日本}é")"#), ["é", "{日本}", "é"]);
    // A constant's value keeps an interpolation as written.
    assert_eq!(
        ast::string_value(&token(r#""a\{b {c("}")} \u{41}""#)),
        r#"a{b {c("}")} A"#
    );
}

#[test]
fn sy8_a_piece_parses_with_the_files_ranges() {
    let (src, parts) = parts_in(r#"by.tell("{clicks} of {limit + nope}")"#);
    let (text, range) = &parts[2];
    let range = range.expect("an interpolation");
    let p = parse_expr_at(text, range.start, 3);
    assert!(p.errors.is_empty(), "{:?}", p.errors);
    assert_eq!(p.tree.range, range);
    let nope = p
        .tree
        .descendant_tokens()
        .into_iter()
        .find(|t| t.text == "nope")
        .expect("the name")
        .range;
    assert_eq!(&src[nope.start as usize..nope.end as usize], "nope");
    assert_eq!(p.tree.text(), *text);
}

#[test]
fn sy8_an_empty_or_cut_off_piece_says_what_stands_there() {
    // `"{}"` used to say "found the end of the file" in the middle of a line.
    for piece in ["", "  ", "a +", "f("] {
        for (offset, p) in [(100, parse_expr_at(piece, 100, 0)), (0, parse_expr(piece))] {
            assert_eq!(p.errors.len(), 1, "{piece:?}: {:?}", p.errors);
            assert!(p.errors[0].message.ends_with("found `}`"), "{:?}", p.errors);
            // The error points at the `}` that closes the piece: just past its source.
            assert_eq!(p.errors[0].range.start as usize, offset + piece.len());
            assert_eq!(p.tree.text(), piece);
        }
    }
}

#[test]
fn nesting_counts_through_a_piece() {
    // A piece starts as deep as the text it came from.
    let piece = "((1))";
    assert!(parse_expr_at(piece, 0, MAX_NESTING - 3).errors.is_empty());
    for depth in [MAX_NESTING - 2, MAX_NESTING, MAX_NESTING + 10] {
        let p = parse_expr_at(piece, 0, depth);
        assert_eq!(p.errors.len(), 1, "{depth}: {:?}", p.errors);
        assert!(p.errors[0].message.contains("nested"));
        assert_eq!(p.tree.text(), piece);
    }
    // Text in a value in text in a value…: whoever recurses through the pieces,
    // passing its depth, stops within the limit.
    let mut literal = String::from("1");
    for _ in 0..1000 {
        literal = format!("f(\"{{{literal}}}\")");
    }
    fn descend(src: &str, offset: u32, depth: usize, deepest: &mut usize) -> usize {
        *deepest = (*deepest).max(depth);
        let p = parse_expr_at(src, offset, depth);
        let mut errors = p.errors.len();
        let nodes = p.tree.descendants();
        for node in nodes.iter().filter(|n| n.kind == K::Literal) {
            let Some(t) = node.tokens().next().filter(|t| t.kind == K::Str) else {
                continue;
            };
            // How deep this literal is: the piece's own depth plus the levels above it
            // inside the piece. Here each piece is `f("…")`: a call, then the literal.
            for part in ast::string_parts(t) {
                if let StrPart::Interp { range, src } = part {
                    errors += descend(src, range.start, depth + 2, deepest);
                }
            }
        }
        errors
    }
    let mut deepest = 0;
    let errors = descend(&literal, 0, 0, &mut deepest);
    assert_eq!(errors, 1, "one error where it goes too deep");
    assert!(deepest <= MAX_NESTING, "{deepest}");
}

#[test]
fn c33_the_code_in_text_is_in_the_tree_where_it_stands() {
    // FL C33: a `{…}` of text where a value stands is a node of the tree, its code
    // parsed in place (the checker once parsed each one on its own, so nothing read
    // the tree there: no hover or completion inside text).
    let (src, p) = parse_line(r#"by.tell("Bought {count} of {pick("{n}")}.")"#);
    assert!(p.errors.is_empty(), "{:?}", p.errors);
    let at = |n: &patina_syntax::SyntaxNode| &src[n.range.start as usize..n.range.end as usize];
    let all = p.tree.descendants();
    let texts: Vec<_> = all.iter().filter(|n| n.kind == K::Text).collect();
    assert_eq!(texts.len(), 2, "the text, and the one in its code");
    let kinds: Vec<K> = texts[0]
        .children
        .iter()
        .map(|c| match c {
            SyntaxElement::Node(n) => n.kind,
            SyntaxElement::Token(t) => t.kind,
        })
        .collect();
    assert_eq!(
        kinds,
        [
            K::TextPiece,
            K::Interp,
            K::TextPiece,
            K::Interp,
            K::TextPiece
        ]
    );
    // Each `{…}` holds its braces and its code, at the file's offsets.
    let interps: Vec<&str> = all
        .iter()
        .filter(|n| n.kind == K::Interp)
        .map(|n| at(n))
        .collect();
    assert_eq!(interps, ["{count}", r#"{pick("{n}")}"#, "{n}"]);
    let names: Vec<&str> = all
        .iter()
        .filter(|n| n.kind == K::NameRef)
        .map(|n| at(n))
        .collect();
    assert_eq!(names, ["by", "tell", "count", "pick", "n", "after"]);
    // The ast reads its pieces: the text with escapes applied, and each `{…}`'s code.
    let lit = all
        .iter()
        .find_map(|n| match ast::Expr::cast(n).map(|e| e.kind()) {
            Some(ast::ExprKind::Text(t)) => Some(t),
            _ => None,
        })
        .expect("text");
    let parts: Vec<String> = lit
        .parts()
        .iter()
        .map(|p| match p {
            ast::TextPart::Lit(s) => format!("text {s:?}"),
            ast::TextPart::Interp { value, .. } => {
                format!("code {}", value.map_or("", |e| at(e.0)))
            }
        })
        .collect();
    assert_eq!(
        parts,
        [
            r#"text "Bought ""#,
            "code count",
            r#"text " of ""#,
            r#"code pick("{n}")"#,
            r#"text ".""#
        ]
    );
    assert_eq!(lit.token().text, r#""Bought {count} of {pick("{n}")}.""#);
    // Text with no `{…}` is the one token it always was.
    let (_, p) = parse_line(r#"by.tell("plain \{ and \}")"#);
    assert!(p.errors.is_empty(), "{:?}", p.errors);
    assert!(!p.tree.descendants().iter().any(|n| n.kind == K::Text));
    // A mistake in the code is the parser's, where it stands.
    let (src, p) = parse_line(r#"by.tell("{count +}")"#);
    let errors: Vec<(&str, u32)> = p
        .errors
        .iter()
        .map(|e| (e.message.as_str(), e.range.start))
        .collect();
    let brace = src.find("+}").unwrap() as u32 + 1;
    assert_eq!(errors, [("expected an expression, found `}`", brace)]);
}
