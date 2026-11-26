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
