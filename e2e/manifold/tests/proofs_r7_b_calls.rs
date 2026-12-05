//! A call to another mod's `pub fn` runs as that mod (decision-proofs, unit
//! r7/proofs-4, part b): its permissions are the callee's, a crash is counted against
//! the callee's function and never the caller's, and calls nest at most 32 deep [X4;
//! the mod-calls and script-host-access engine specs].
//!
//! - `a_call_runs_under_the_callees_permissions`: a caller listing no permission calls
//!   a maker that lists `entity.spawn`, and the spawn goes through.
//! - `a_crash_is_counted_against_the_callees_function`: three crashes of the maker's
//!   function are its one problem counted three times (strike 1 of 3 first), none the
//!   clerk's, and the clerk's own `use` keeps running.
//! - `calls_nest_at_most_32_deep`: a chain of 34 mods; 32 nested calls answer, a 33rd
//!   is refused and fails the caller's run.

mod proofs_r7_b_rig;
mod support;

use proofs_r7_b_rig::{Mod, archetype, rig};

const MAKER: &str = "patina-r7-proofs-4-b-maker";
const CLERK: &str = "patina-r7-proofs-4-b-clerk";

const MAKER_SCRIPT: &str = "pub component Maker {
    sync var made = 0

    pub fn make() -> int {
        world.spawn(@patina-r7-proofs-4-b-maker:pebble, at: entity.position + 2m * .east)
        made += 1
        return made
    }

    pub fn crack() -> int {
        var zero = made
        return 1 div zero
    }
}
";

const PEBBLE: (&str, &str) = (
    "data/archetypes/pebble.ron",
    "Archetype(id: \"patina-r7-proofs-4-b-maker:pebble\", persistence: Session,
    components: {
        \"manifold-sim:position\": (),
    })
",
);

const CLERK_SCRIPT: &str = "component Clerk {
    needs maker: Maker
    sync var got = 0

    on use(user: Entity) {
        got = maker.make()
    }
}

component Cracker {
    needs maker: Maker
    sync var tried = 0

    on use(user: Entity) {
        tried += 1
        tried += maker.crack()
    }
}

component Tally {
    sync var uses = 0

    on use(user: Entity) {
        uses += 1
    }
}
";

fn maker<'a>(toml: &'a str) -> Mod<'a> {
    Mod {
        id: MAKER,
        deps: &[],
        toml,
        script: MAKER_SCRIPT,
        files: &[PEBBLE],
    }
}

fn clerk<'a>(toml: &'a str) -> Mod<'a> {
    Mod {
        id: CLERK,
        deps: &[MAKER],
        toml,
        script: CLERK_SCRIPT,
        files: &[],
    }
}

fn desks() -> Vec<(String, String)> {
    let maker_parts = [
        "patina-r7-proofs-4-b-maker:maker",
        "patina-r7-proofs-4-b-maker:maker--public",
    ];
    let with = |more: &[&'static str]| {
        let mut v: Vec<&str> = maker_parts.to_vec();
        v.extend_from_slice(more);
        v
    };
    vec![
        archetype(
            "desk",
            &with(&[
                "patina-r7-proofs-4-b-clerk:clerk",
                "patina-r7-proofs-4-b-clerk:clerk--public",
            ]),
        ),
        archetype(
            "anvil",
            &with(&[
                "patina-r7-proofs-4-b-clerk:cracker",
                "patina-r7-proofs-4-b-clerk:cracker--public",
            ]),
        ),
        archetype(
            "tally",
            &[
                "patina-r7-proofs-4-b-clerk:tally",
                "patina-r7-proofs-4-b-clerk:tally--public",
            ],
        ),
    ]
}

/// The entities of archetype `key` in the world.
fn pebbles(r: &mut proofs_r7_b_rig::Rig) -> usize {
    r.server
        .with_world(|world| {
            let templates = std::sync::Arc::clone(
                &world.resource::<std::sync::Arc<manifold_engine::archetype::ArchetypeTemplates>>(),
            );
            let id = templates.id("patina-r7-proofs-4-b-maker:pebble").unwrap();
            world
                .hecs_ref()
                .query::<&manifold_engine::archetype::ArchetypeRef>()
                .iter()
                .filter(|(_, a)| a.id == id)
                .count()
        })
        .unwrap()
}

/// [X4] The call runs as the maker, under its permissions: the clerk lists none, and
/// the maker's spawn goes through.
#[test]
fn a_call_runs_under_the_callees_permissions() {
    let mut r = rig(
        &[
            maker("[permissions]\nuses = [\"entity.spawn\"]\n"),
            clerk(""),
        ],
        &[],
        &desks(),
    );
    let desk = r.spawn("desk", 1.0);
    r.ticks(2);
    assert_eq!(pebbles(&mut r), 0);
    r.use_on(desk);
    let n = r.notices();
    assert!(n.is_empty(), "no problem: {n:#?}");
    assert_eq!(r.ints(desk, &format!("{CLERK}:clerk--public")), [1]);
    assert_eq!(pebbles(&mut r), 1, "the maker spawned its pebble");
    r.server.shutdown().unwrap();
}

/// [X4] A crash in the callee undoes the caller's whole run and counts against the
/// callee's function: three in a row are the maker's one problem on `crack`, counted
/// three times from strike 1 of 3, and none is the clerk's, whose `use` keeps running
/// for its other components.
#[test]
fn a_crash_is_counted_against_the_callees_function() {
    let mut r = rig(
        &[
            maker(
                "[permissions]
uses = [\"entity.spawn\"]
",
            ),
            clerk(""),
        ],
        &[],
        &desks(),
    );
    let anvil = r.spawn("anvil", 1.0);
    let tally = r.spawn("tally", -1.0);
    r.ticks(2);
    for _ in 0..3 {
        r.use_on(anvil);
    }
    let problems = r.problems();
    for p in &problems {
        eprintln!("{} [{}] {:?}", p.notice(), p.module, p.outcome);
    }
    assert_eq!(
        r.ints(anvil, &format!("{CLERK}:cracker--public")),
        [0],
        "each crash undid the clerk's run"
    );
    // One problem of the maker's function, repeated: the feed folds the same failure
    // at the same line into one record and counts it.
    let makers: Vec<_> = problems.iter().filter(|p| p.module == MAKER).collect();
    assert_eq!(makers.len(), 1, "{problems:#?}");
    assert_eq!(
        makers[0].entry,
        manifold_wasm_host_core::diagnostics::EntryLabel::Call(
            format!("{MAKER}::Maker.crack").into()
        )
    );
    assert_eq!(makers[0].outcome.strike, Some((1, 3)));
    assert!(makers[0].reason.contains("by zero"), "{makers:#?}");
    assert_eq!(times(&mut r, makers[0].id), 3, "each crash counted");
    assert!(
        problems.iter().all(|p| p.module != CLERK),
        "nothing of the clerk's: {problems:#?}"
    );
    // The clerk's `use` still runs.
    r.use_on(tally);
    r.use_on(tally);
    assert_eq!(r.ints(tally, &format!("{CLERK}:tally--public")), [2]);
    r.server.shutdown().unwrap();
}

/// The `n`th mod of the chain (0, the caller, to 33, the last): its id and component.
fn hop(n: usize) -> (String, String) {
    let a = (b'a' + (n / 26) as u8) as char;
    let b = (b'a' + (n % 26) as u8) as char;
    (
        format!("patina-r7-proofs-4-b-hop{a}{b}"),
        format!("Hop{a}{b}"),
    )
}

/// [X4] Calls nest at most 32 deep: a chain of mods each calling the next's `hop`; the
/// caller's first use goes 32 deep and is answered, its second goes 33 deep, and the
/// 33rd call is refused, failing the caller's run.
#[test]
fn calls_nest_at_most_32_deep() {
    const LAST: usize = 33;
    let mut scripts: Vec<(String, Vec<String>, String)> = Vec::new();
    for n in (0..=LAST).rev() {
        let (id, comp) = hop(n);
        let script = if n == LAST {
            format!(
                "pub component {comp} {{\n    pub fn hop(n: int) -> int {{\n        return 0\n    }}\n}}\n"
            )
        } else if n == 0 {
            let (_, next) = hop(1);
            format!(
                "component {comp} {{
    needs next: {next}
    sync var tries = 0
    sync var got = 0

    on use(user: Entity) {{
        tries += 1
        got = next.hop(30 + tries)
    }}
}}
"
            )
        } else {
            let (_, next) = hop(n + 1);
            format!(
                "pub component {comp} {{
    needs next: {next}

    pub fn hop(n: int) -> int {{
        if n == 0 {{
            return 0
        }}
        return next.hop(n - 1) + 1
    }}
}}
"
            )
        };
        let deps = if n == LAST {
            vec![]
        } else {
            vec![hop(n + 1).0]
        };
        scripts.push((id, deps, script));
    }
    let deps: Vec<Vec<&str>> = scripts
        .iter()
        .map(|(_, d, _)| d.iter().map(String::as_str).collect())
        .collect();
    let mods: Vec<Mod<'_>> = scripts
        .iter()
        .zip(&deps)
        .map(|((id, _, script), deps)| Mod {
            id,
            deps,
            toml: "",
            script,
            files: &[],
        })
        .collect();
    let mut parts: Vec<String> = Vec::new();
    for n in 0..=LAST {
        let (id, comp) = hop(n);
        parts.push(format!("{id}:{}", comp.to_lowercase()));
    }
    let (id0, comp0) = hop(0);
    let public = format!("{id0}:{}--public", comp0.to_lowercase());
    parts.push(public.clone());
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    let mut r = rig(&mods, &[], &[archetype("stack", &parts)]);
    let stack = r.spawn("stack", 1.0);
    r.ticks(2);
    r.use_on(stack);
    let n = r.notices();
    assert!(n.is_empty(), "32 deep is answered: {n:#?}");
    assert_eq!(
        r.ints(stack, &public),
        [1, 31],
        "tries, and 31 hops counted"
    );
    r.use_on(stack);
    let problems = r.problems();
    for p in &problems {
        eprintln!("{} [{}]", p.notice(), p.module);
    }
    assert_eq!(r.ints(stack, &public), [1, 31], "the 33-deep run undone");
    // The 33rd call is refused in the 32nd mod's run, which names the limit; the
    // failure comes back out through every call of the chain, each a failed run of
    // its own function, and the first caller's `use` is never one of them.
    let (deepest, _) = hop(32);
    assert_eq!(problems.len(), 32, "{problems:#?}");
    assert_eq!(problems[0].module, deepest, "{problems:#?}");
    assert!(
        problems[0].reason.contains("more than 32 deep"),
        "it says the limit: {problems:#?}"
    );
    for (i, p) in problems.iter().enumerate() {
        let (id, comp) = hop(32 - i);
        assert_eq!(p.module, id);
        assert_eq!(
            p.entry,
            manifold_wasm_host_core::diagnostics::EntryLabel::Call(
                format!("{id}::{comp}.hop").into()
            ),
        );
    }
    assert!(!problems.iter().any(|p| p.module == id0), "{problems:#?}");
    r.server.shutdown().unwrap();
}

/// How many times the feed has problem `id`: one, or its latest repeat's count.
fn times(r: &mut proofs_r7_b_rig::Rig, id: u64) -> u32 {
    use manifold_wasm_host_core::diagnostics::FeedRecord;
    r.server
        .with_world(move |world| {
            world
                .resource::<manifold_wasm_host_core::diagnostics::ScriptFeedLog>()
                .backlog()
                .into_iter()
                .filter_map(|(_, rec)| match rec {
                    FeedRecord::Repeated { problem, count, .. } if problem == id => Some(count),
                    _ => None,
                })
                .max()
                .unwrap_or(1)
        })
        .unwrap()
}
