//! A host prelude parameter's default is taken whatever kind of value it is written
//! as (an empty map `[:]`, an empty list `[]`, a list written out, text), so a call may
//! leave the parameter out; and a default the compiler can't take is an error where
//! the prelude writes it. Before, the prelude kept only a `none`, a bool, an enum case
//! or a number: any other default was dropped without a word, and every call leaving
//! that parameter out was P0313 ("needs its `…`") although the prelude gave one. A
//! map parameter's type (`[string: float]`) was read as nothing, so a map given to it
//! was refused as well.

use std::sync::Arc;

use patina_interp::Val;
use patina_interp::front::Front;
use patina_interp::world::World;
use patina_sema::dialect::DataOnlyDialect;
use patina_sema::items::Const;
use patina_sema::{HostPrelude, Ty};

/// The toy host, with a function whose last four parameters all have defaults of the
/// kinds the prelude used to drop.
const TALLY: &str = "host fn Console.tally(msg: string, weights: [string: float] = [:], \
picks: [int] = [], seeds: [int] = [3, 4], label: string = \"plain\") = \"Console.tally\"\n";

fn text(extra: &str) -> String {
    format!(
        "{}\n{TALLY}{extra}",
        patina_toy::ToyHost.prelude_source().text
    )
}

fn read(extra: &str) -> (HostPrelude, Vec<patina_sema::diag::Diagnostic>) {
    patina_sema::prelude::read(
        &text(extra),
        &patina_toy::ToyHost.bundle().description.surface,
    )
}

fn front() -> Front {
    Front::new(
        text(""),
        patina_toy::ToyHost.bundle().description.surface,
        Arc::new(DataOnlyDialect),
    )
    .with_limits(patina_sema::limits::Limits::default())
}

#[test]
fn a_parameter_keeps_a_default_written_as_a_map_a_list_or_text() {
    let (p, diags) = read("");
    assert!(diags.is_empty(), "{diags:?}");
    let tally = p
        .all_members()
        .find(|m| m.name == "tally")
        .expect("the prelude's `Console.tally`");
    let default = |name: &str| {
        tally
            .params
            .iter()
            .find(|q| q.name == name)
            .unwrap_or_else(|| panic!("a parameter `{name}`"))
            .default
            .clone()
    };
    assert_eq!(default("msg"), None, "no default written");
    assert_eq!(default("weights"), Some(Const::Empty), "`[:]`");
    assert_eq!(default("picks"), Some(Const::List(Vec::new())), "`[]`");
    assert_eq!(
        default("seeds"),
        Some(Const::List(vec![Const::Int(3), Const::Int(4)])),
        "a list written out"
    );
    assert_eq!(default("label"), Some(Const::Str("plain".into())), "text");
}

const CALLS: &str = "actor Till {
    pub fn count() {
        console.tally(\"left out\")
        console.tally(\"written\", weights: [:], picks: [], seeds: [3, 4], label: \"plain\")
    }
}
";

/// Each `Console.tally` the run made, by its arguments.
fn tallied(w: &World<'_>) -> Vec<Vec<Val>> {
    w.m.host
        .log
        .iter()
        .filter(|e| e.name == "host:Console.tally")
        .map(|e| e.args.clone())
        .collect()
}

/// What one `Console.tally` reached the host with: its message, the entries of
/// `weights`, the items of `picks` and `seeds`, and its label. A string is its
/// pointer and length; a list (and a map) ends with its count, a list's items being
/// 8-byte ints at its pointer.
fn arguments(w: &World<'_>, a: &[Val]) -> (String, i32, Vec<i64>, Vec<i64>, String) {
    let n = a.len();
    let ints = |ptr: &Val, count: &Val| -> Vec<i64> {
        let bytes =
            w.m.mem
                .read(ptr.i32() as u32, count.i32() as u32 * 8)
                .expect("a list's items");
        bytes
            .chunks(8)
            .map(|c| i64::from_le_bytes(c.try_into().unwrap()))
            .collect()
    };
    (
        w.text(a[0], a[1]),
        a[n - 7].i32(),
        ints(&a[n - 6], &a[n - 5]),
        ints(&a[n - 4], &a[n - 3]),
        w.text(a[n - 2], a[n - 1]),
    )
}

/// A call leaving the four out compiles (it was P0313 for `weights` and `picks`) and
/// reaches the host with the very values of the call that writes them.
#[test]
fn a_call_may_leave_out_a_parameter_whose_default_is_a_map_or_a_list() {
    let diags = front().diagnostics(CALLS);
    assert!(
        diags.iter().all(|d| d.code != "P0313"),
        "{}",
        patina_interp::front::render(CALLS, &diags)
    );
    let c = front().compile(CALLS);
    let mut w = World::new(&c);
    w.call("Till.count", &[]).unwrap();
    let calls = tallied(&w);
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert_eq!(calls[0].len(), calls[1].len(), "{calls:?}");
    let left_out = arguments(&w, &calls[0]);
    let written = arguments(&w, &calls[1]);
    assert_eq!(
        left_out,
        (
            "left out".to_string(),
            0,
            Vec::new(),
            vec![3, 4],
            "plain".to_string()
        ),
        "the defaults: no entries, no picks, seeds 3 and 4, label `plain`"
    );
    assert_eq!(
        (left_out.1, left_out.2, left_out.3, left_out.4),
        (written.1, written.2, written.3, written.4),
        "left out is the same as written out"
    );
}

/// A map parameter's type is a map: before, the prelude read `[string: float]` as
/// nothing, so a map given to it was P0301 ("must be nothing").
#[test]
fn a_map_given_to_a_map_parameter_is_taken() {
    let src = "actor Scale {
    pub fn weigh() {
        let w: [string: float] = [:]
        console.tally(\"given\", weights: w)
    }
}
";
    let diags = front().diagnostics(src);
    assert!(
        diags.iter().all(|d| !d.is_error()),
        "{}",
        patina_interp::front::render(src, &diags)
    );
}

/// A parameter whose type is wrong is one error, at the type, not a second about its
/// default.
#[test]
fn a_parameter_of_an_unknown_type_is_one_error() {
    let (_, diags) = read("host fn Console.odd(x: Nope = 3) = \"Console.odd\"\n");
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].code, "P0802", "{diags:?}");
}

/// A default the compiler can't take is an error at the parameter: before, the
/// parameter quietly had no default.
#[test]
fn a_default_the_compiler_cannot_take_is_an_error_where_the_prelude_writes_it() {
    let (_, diags) = read("host fn Console.stamp(at: int = clock()) = \"Console.stamp\"\n");
    assert!(
        diags.iter().any(|d| d.code == "P0409"),
        "a call written as a default is refused: {diags:?}"
    );
    let (_, diags) =
        read("host fn Console.weigh(by: [string: float] = [\"a\": 1.0]) = \"Console.weigh\"\n");
    assert!(
        diags.iter().any(|d| d.code == "P0920"),
        "a map default starts empty: {diags:?}"
    );
}

/// The parameter's type is what the prelude writes, its default aside.
#[test]
fn the_parameters_keep_their_types() {
    let (p, _) = read("");
    let tally = p.all_members().find(|m| m.name == "tally").unwrap();
    let ty = |name: &str| tally.params.iter().find(|q| q.name == name).unwrap().ty;
    assert_eq!(ty("picks"), Ty::list(Ty::Int));
    assert_eq!(ty("label"), Ty::Str);
    assert_eq!(
        ty("weights"),
        Ty::map(Ty::Str, Ty::Float),
        "a map, not nothing"
    );
}

/// An unknown case is one error, P0207 as anywhere else, whether the parameter is
/// optional or not.
#[test]
fn an_unknown_case_is_one_error_optional_or_not() {
    let codes = |extra: &str| {
        let (_, diags) = read(extra);
        diags
            .iter()
            .filter(|d| d.is_error())
            .map(|d| d.code.to_string())
            .collect::<Vec<_>>()
    };
    let plain = codes("host fn Console.style(s: StockError = .nope) = \"Console.style\"\n");
    let optional = codes("host fn Console.style(s: StockError? = .nope) = \"Console.style\"\n");
    assert_eq!(plain, ["P0207"]);
    assert_eq!(plain, optional);
}
