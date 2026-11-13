//! Review findings that crashed the compiler: a `wait` in a struct's or an `extend`
//! function (S2). Each case is a reviewer's probe.

mod review_sema_support;
use review_sema_support::probe;

#[test]
fn s2_a_struct_s_function_cannot_wait() {
    // The backend panicked on it (`tasks.rs`), called or not.
    let Some(o) = probe(
        "struct V2 {
    x: int
    fn idle() {
        wait 1s
    }
}
component H1 {
    var n = 0
    on use(user: Player) {
        V2(x: 1).idle()
    }
}
",
    ) else {
        return;
    };
    let e = o.only();
    assert_eq!((e.code, e.line, e.token.as_str()), ("P0815", 4, "wait"));
    assert_eq!(
        e.message,
        "`wait` pauses here, and a struct's function only computes: it can't wait"
    );
}

#[test]
fn s2_a_function_added_with_extend_cannot_wait() {
    let Some(o) = probe(
        "extend Motions {
    pub fn slowly() {
        wait 1s
        stop()
    }
}
component H1b {
    var n = 0
}
",
    ) else {
        return;
    };
    let e = o.only();
    assert_eq!((e.code, e.line, e.token.as_str()), ("P0815", 3, "wait"));
    assert_eq!(
        e.message,
        "`wait` pauses here, and a function added with `extend` can't wait in this compiler yet"
    );
}
