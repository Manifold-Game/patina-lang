//! A call that waits, made on another node's part through a handle (`if let b =
//! n.Bell? { b.toll(1) }`), counts as waiting exactly as the same call through a
//! checked node does (`if let b: Node with Bell = n { b.Bell.toll(1) }`): the
//! checker allows and refuses both in the same places, with the same codes, in the
//! database and in the interpreter's front end alike. `conformance/net/
//! carrier_wait_handle.pta` runs one.

use std::sync::Arc;

use patina_db::Db;
use patina_net::NetHost;

const BELL: &str = "part Bell {
    var tolled = 0

    pub fn toll(n: int) -> int {
        wait 0.1s
        tolled += n
        return tolled
    }
}
";

/// The error codes of the build of `BELL` and `asker`, on the database and on the
/// interpreter's front end, which must agree.
fn codes(asker: &str) -> Vec<String> {
    let src = format!("{BELL}\n{asker}");
    let mut db = Db::new(NetHost.backend() as Arc<dyn patina_backend::HostBackend>);
    db.set_file("scripts/a.pta", src.clone());
    let build = db.build("game", &Default::default());
    let mut from_db: Vec<String> = (build.diagnostics.iter())
        .filter(|d| d.is_error())
        .map(|d| d.code.to_string())
        .collect();
    let mut from_front: Vec<String> = (NetHost.front().diagnostics(&src).iter())
        .filter(|d| d.is_error())
        .map(|d| d.code.to_string())
        .collect();
    from_db.sort();
    from_front.sort();
    assert_eq!(
        from_db, from_front,
        "the database and the front end:\n{src}"
    );
    from_db
}

/// `body`, with `CALL` written through a handle and through a checked node: the
/// codes of each.
fn both(body: &str) -> (Vec<String>, Vec<String>) {
    let handle = body.replace(
        "CALL",
        "if let n = world.all(Bell)[0] {
            if let b = n.Bell? {
                total = b.toll(1)
            }
        }",
    );
    let checked = body.replace(
        "CALL",
        "if let b: Node with Bell = world.all(Bell)[0] {
            total = b.Bell.toll(1)
        }",
    );
    (codes(&handle), codes(&checked))
}

#[test]
fn a_function_that_calls_through_a_handle_waits_and_is_started() {
    let (handle, checked) = both(
        "part Asker {
    var total = 0

    fn ask() {
        CALL
    }

    on start {
        start ask()
    }
}
",
    );
    assert_eq!(handle, checked);
    assert!(handle.is_empty(), "both build: {handle:?}");
}

#[test]
fn a_handler_that_calls_through_a_handle_runs_as_a_task() {
    let (handle, checked) = both(
        "part Asker {
    var total = 0

    on start {
        CALL
    }
}
",
    );
    assert_eq!(handle, checked);
    assert!(handle.is_empty(), "both build: {handle:?}");
}

#[test]
fn a_function_that_can_fail_refuses_either_call() {
    let (handle, checked) = both(
        "enum Oops { lost }

part Asker {
    var total = 0

    fn ask() fails Oops {
        CALL
    }
}
",
    );
    assert_eq!(handle, checked);
    assert!(!handle.is_empty(), "a function that can fail can't wait");
}

#[test]
fn a_defer_refuses_either_call() {
    let (handle, checked) = both(
        "part Asker {
    var total = 0

    fn ask() {
        defer {
            CALL
        }
        wait 1s
    }
}
",
    );
    assert_eq!(handle, checked);
    assert!(!handle.is_empty(), "a defer can't wait");
}

#[test]
fn a_function_that_calls_one_through_a_handle_waits_with_it() {
    // `ask` reaches the wait only through `relay`, whose one call goes through a
    // handle: starting `ask` is no mistake (P0813) either way.
    let (handle, checked) = both(
        "part Asker {
    var total = 0

    fn relay() {
        CALL
    }

    fn ask() {
        relay()
    }

    on start {
        start ask()
    }
}
",
    );
    assert_eq!(handle, checked);
    assert!(handle.is_empty(), "both build: {handle:?}");
}
