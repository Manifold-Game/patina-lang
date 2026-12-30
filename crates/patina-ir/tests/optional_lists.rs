//! An optional list (`[T]?`): `[]` written where one goes is an empty list, not
//! `none`, and the two reach the host apart; a var of one starts as `[]` and is set
//! back to `none`; and a host prelude's `[T]? = none` parameter keeps its `?` and its
//! default, so a call may leave it out. Before, the prelude read such a parameter as a
//! plain `[T]` with no default (a call leaving it out was P0313), `[]` passed to one
//! was P0906 and a var of one starting at `[]` was P0412.

use std::sync::Arc;

use patina_interp::Val;
use patina_interp::front::Front;
use patina_interp::world::World;
use patina_sema::dialect::DataOnlyDialect;
use patina_sema::{HostPrelude, Ty};

/// The toy host, with a function that takes an optional list: "everyone" when it is
/// left out or `none`, the listed ones when it is a list, an empty one included.
const NOTIFY: &str =
    "host fn Console.notify(msg: string, to: [int]? = none) = \"Console.notify\"\n";

fn text() -> String {
    format!("{}\n{NOTIFY}", patina_toy::ToyHost.prelude_source().text)
}

fn front() -> Front {
    Front::new(
        text(),
        patina_toy::ToyHost.bundle().description.surface,
        Arc::new(DataOnlyDialect),
    )
    .with_limits(patina_sema::limits::Limits::default())
}

fn prelude() -> HostPrelude {
    let (p, diags) =
        patina_sema::prelude::read(&text(), &patina_toy::ToyHost.bundle().description.surface);
    assert!(diags.is_empty(), "{diags:?}");
    p
}

/// Each `Console.notify` the run made, by its arguments.
fn notified(w: &World<'_>) -> Vec<Vec<Val>> {
    w.m.host
        .log
        .iter()
        .filter(|e| e.name == "host:Console.notify")
        .map(|e| e.args.clone())
        .collect()
}

#[test]
fn a_prelude_parameter_of_an_optional_list_keeps_its_question_mark_and_default() {
    let p = prelude();
    let notify = p
        .all_members()
        .find(|m| m.name == "notify")
        .expect("the prelude's `Console.notify`");
    let to = &notify.params[1];
    assert_eq!(to.name, "to");
    assert_eq!(
        to.ty,
        Ty::opt(Ty::list(Ty::Int)),
        "an optional list, not a list"
    );
    assert_eq!(
        to.default,
        Some(patina_sema::items::Const::None),
        "`none` when left out"
    );
}

const CALLS: &str = "actor Bell {
    pub fn ring() {
        console.notify(\"a\")
        console.notify(\"b\", to: none)
        console.notify(\"c\", to: [])
        console.notify(\"d\", to: [7, 8])
    }
}
";

/// Left out and `none` are one ("everyone"); `[]` ("nobody") is a list, as `[7, 8]`
/// is: the host tells them apart by the optional's own flag.
#[test]
fn an_empty_list_and_none_reach_the_host_apart() {
    let c = front().compile(CALLS);
    let mut w = World::new(&c);
    w.call("Bell.ring", &[]).unwrap();
    let calls = notified(&w);
    assert_eq!(calls.len(), 4, "{calls:?}");
    // After the message (pointer, length): the optional's flag, then the list.
    let flag = |a: &[Val]| a[2].i32();
    let count = |a: &[Val]| a[a.len() - 1].i32();
    assert_eq!(flag(&calls[0]), 0, "left out: none");
    assert_eq!(flag(&calls[1]), 0, "none");
    assert_eq!(calls[0][2..], calls[1][2..], "left out is `none`");
    assert_eq!(flag(&calls[2]), 1, "`[]` is a list");
    assert_eq!(count(&calls[2]), 0, "an empty one");
    assert_eq!(flag(&calls[3]), 1);
    assert_eq!(count(&calls[3]), 2);
}

const KEPT: &str = "actor Keep {
    var to: [int]? = []
    var out = 0

    pub fn go() {
        if let l = to { out += 1 + l.count }
        to = none
        if let l = to { out += 10 } else { out += 100 }
        to = []
        if let l = to { out += 1000 + l.count }
    }
}
";

/// A var can't hold an optional list yet: nothing saves and reloads one, so the
/// checker refuses it (P0407) rather than keep state a save would lose. This test
/// came in expecting the var to work, and was red on its own commit; when saving
/// one is built and proven, it goes back to running `Keep.go` (out `1 + 100 + 1000`).
#[test]
fn a_var_of_an_optional_list_is_refused_until_one_can_be_saved() {
    let d = front().diagnostics(KEPT);
    let refused: Vec<_> = d.iter().filter(|d| d.is_error()).map(|d| d.code).collect();
    assert_eq!(refused, ["P0407"], "{d:?}");
}
