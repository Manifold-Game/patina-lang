use super::*;

fn ctx(s: &str) -> Option<Context> {
    let at = s.find('|').unwrap();
    let text = s.replace('|', "");
    context(&text, at as u32)
}

#[test]
fn the_context_is_read_from_the_text() {
    assert_eq!(
        ctx("    player.inv|"),
        Some(Context::Member {
            recv: (4, 10),
            from: 11
        })
    );
    assert_eq!(
        ctx("    x = a.b(c).d[1].|"),
        Some(Context::Member {
            recv: (8, 19),
            from: 20
        })
    );
    assert_eq!(
        ctx("    match m {\n        .co|"),
        Some(Context::Case { dot: 22, from: 23 })
    );
    assert_eq!(ctx("    give(@base:wh|"), Some(Context::Asset { from: 10 }));
    assert_eq!(ctx("    on us|"), Some(Context::Event { from: 7 }));
    assert_eq!(
        ctx("        if mod pu|"),
        Some(Context::Dependency { from: 15 })
    );
    assert_eq!(
        ctx("    } else if mod |"),
        Some(Context::Dependency { from: 18 })
    );
    assert_eq!(ctx("    if mod|"), Some(Context::Name { from: 7 }));
    assert_eq!(ctx("    if modx|"), Some(Context::Name { from: 7 }));
    assert_eq!(ctx("    let n = co|"), Some(Context::Name { from: 12 }));
    assert_eq!(ctx("    // player.|"), None);
    assert_eq!(ctx("    tell(\"a.|"), None);
}

#[test]
fn the_code_in_text_completes_and_the_text_does_not() {
    // A `{…}` of text is code (FL C33).
    assert_eq!(
        ctx("    tell(\"Wave {spawn.|"),
        Some(Context::Member {
            recv: (16, 21),
            from: 22
        })
    );
    assert_eq!(
        ctx("    tell(\"Wave {wa|}\")"),
        Some(Context::Name { from: 16 })
    );
    // Text again: after the `}`, an escaped brace, and a literal inside the code.
    assert_eq!(ctx("    tell(\"{n} and.|"), None);
    assert_eq!(ctx("    tell(\"\\{n.|"), None);
    assert_eq!(ctx("    tell(\"{pick(\"a.|"), None);
    // Braces of the code itself don't close it.
    assert_eq!(
        ctx("    tell(\"{if b { 1 } else { x.|"),
        Some(Context::Member {
            recv: (29, 30),
            from: 31
        })
    );
    assert_eq!(ctx("    tell(\"{n} // not a comment|"), None);
}

#[test]
fn the_call_around_the_cursor_is_found() {
    let text = "    player.give(@base:x, count: 3|)";
    let at = text.find('|').unwrap() as u32;
    let text = text.replace('|', "");
    let call = call_at(&text, at).unwrap();
    assert_eq!(call.name, "give");
    assert_eq!(call.recv, Some((4, 10)));
    assert_eq!(call.arg, 1);
    assert_eq!(call.label.as_deref(), Some("count"));
    let text = "    f(g(1, 2), |";
    let at = text.find('|').unwrap() as u32;
    let call = call_at(&text.replace('|', ""), at).unwrap();
    assert_eq!((call.name.as_str(), call.arg, call.recv), ("f", 1, None));
}
