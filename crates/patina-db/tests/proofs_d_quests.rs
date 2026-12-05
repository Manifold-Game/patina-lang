//! Quests (proofs-d): no component var holds a tag as text, so a saved tag is
//! always the engine's key: a var of a list, a map or a struct holding one is
//! refused (P0407). Fails without an engine.

mod review_backend_support;

use review_backend_support::*;

#[test]
fn a_struct_map_or_list_var_refuses_a_tag() {
    let Some(backend) = backend() else { return };
    for var in [
        "var seen: [Tag] = []",
        "var by_round: [int: Tag] = [:]",
        "var held: Pair? = none",
    ] {
        let src = format!(
            "struct Pair {{\n    tag: Tag\n    n: int\n}}\n\ncomponent Log {{\n    {var}\n}}\n"
        );
        let b = build(&backend, &[("log.pta", &src)]);
        let (code, msg) = first_error(&b);
        assert_eq!(code, "P0407", "{var}: {msg}");
    }
    // A tag as a map's key is no key a map takes.
    let b = build(
        &backend,
        &[(
            "log.pta",
            "component Log {\n    var counts: [Tag: int] = [:]\n}\n",
        )],
    );
    assert_ne!(first_error(&b).0, "", "refused");
    // The same values in a handler, which saves nothing, build.
    let b = build(
        &backend,
        &[(
            "log.pta",
            "component Log {\n    on use(by: Player) {\n        let seen: [Tag] = [@base:tag/opens_doors]\n        let n = seen.count\n    }\n}\n",
        )],
    );
    linked(b);
}
