use super::{CallTo, body_calls};

/// The calls the body of the file's first function makes, as written.
fn calls_of(body: &str) -> (bool, Vec<CallTo>) {
    let src = format!("fn f() {{\n{body}\n}}\n");
    let parse = patina_syntax::parse_file(&src);
    let sf = patina_syntax::ast::SourceFile::cast(&parse.tree).expect("a file");
    let f = sf.top_fns().next().expect("a function");
    body_calls(f.body().expect("a body").syntax())
}

fn own(f: &str) -> CallTo {
    CallTo::Own(f.into())
}

fn named(n: &str, f: &str) -> CallTo {
    CallTo::Named(n.into(), f.into())
}

fn through(f: &str) -> CallTo {
    CallTo::Through(f.into())
}

#[test]
fn a_call_names_its_unit_where_it_is_written_with_one() {
    let (waits, calls) = calls_of("count()\nhinge.toggle()\nbell.Bell.toll(3)");
    assert!(!waits);
    assert_eq!(
        calls,
        [
            own("count"),
            named("Bell", "toll"),
            named("hinge", "toggle")
        ]
    );
}

#[test]
fn a_call_through_a_value_names_only_its_function() {
    let (_, calls) = calls_of("e.Bell?.toll(1)\nfound[0].ring()\nkept?.toll(2)\nmade().ring()");
    assert_eq!(
        calls,
        [own("made"), through("ring"), through("toll")],
        "the receiver of each is a value: only the check knows whose function it is"
    );
}

#[test]
fn a_started_call_is_no_call_and_a_wait_is_the_bodys_own() {
    let (waits, calls) = calls_of("start ring()\nwait 1s");
    assert!(waits);
    assert!(calls.is_empty(), "{calls:?}");
}
