//! A host's type marked with its words reads as the host says it, in a message, in
//! code and shown plain.

use patina_syntax::TextRange;

use super::*;

const ENGINE: HostWords<'static> = HostWords {
    possessive: "engine's",
    qualifier: "engine",
};

#[test]
fn a_marked_name_reads_in_the_hosts_words() {
    let aim = host_named(ENGINE, "Aim");
    assert!(is_host_named(&aim));
    let d = Diagnostic::error("P0301", TextRange::default(), format!("this is a `{aim}`"));
    assert_eq!(d.message, "this is the engine's `Aim`");
    let d = Diagnostic::error(
        "P0301",
        TextRange::default(),
        format!("a list of `[{aim}]`"),
    );
    assert_eq!(d.message, "a list of `[engine's Aim]`");
    assert_eq!(as_code(&aim), "engine.Aim");
    assert_eq!(plain(&format!("[{aim}]")), "[engine's Aim]");
}

#[test]
fn a_host_that_gives_no_words_reads_the_cores() {
    let aim = host_named(HostWords::NEUTRAL, "Aim");
    let d = Diagnostic::error("P0301", TextRange::default(), format!("an `{aim}`"));
    assert_eq!(d.message, "the host's `Aim`");
    assert_eq!(as_code(&aim), "host.Aim");
}

#[test]
fn a_list_is_said_with_and() {
    let l = |xs: &[&str]| common::and_list(&xs.iter().map(|x| x.to_string()).collect::<Vec<_>>());
    assert_eq!(l(&[]), "");
    assert_eq!(l(&["a"]), "a");
    assert_eq!(l(&["a", "b"]), "a and b");
    assert_eq!(l(&["a", "b", "c"]), "a, b and c");
}
