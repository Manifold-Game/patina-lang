//! A call to another mod's `pub fn` runs as that mod (decision-proofs, unit
//! r7/proofs-4, part b): its permissions are the callee's, a crash is counted against
//! the callee's function and never the caller's, calls nest at most 32 deep, and a
//! chain comes back into a mod already in it at most twice [X4; the mod-calls and
//! script-host-access engine specs].
//!
//! - `a_call_runs_under_the_callees_permissions`: a caller listing no permission calls
//!   a maker that lists `entity.spawn`, and the spawn goes through.
//! - `a_callee_without_the_permission_is_refused_whatever_the_caller_holds`: the maker's
//!   `entity.spawn` taken away after its build, the caller listing it: the spawn is
//!   refused, in the maker's run.
//! - `a_crash_is_counted_against_the_callees_function`: three crashes of the maker's
//!   function strike it out (strikes 1, 2 and 3 of 3, the maker's problems); the
//!   caller's own `use` keeps running.
//! - `calls_nest_at_most_32_deep`: a chain of 34 mods; 32 nested calls answer, a 33rd
//!   is refused and fails the caller's run.
//! - `a_chain_comes_back_into_a_mod_at_most_twice`: two mods calling each other through
//!   a trait; the chain re-enters each twice, and a third re-entry is refused.

mod proofs_r7_b_rig;
mod support;

use proofs_r7_b_rig::{Mod, PACK, archetype, rig, rig_between};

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

/// [X4] The same call when the maker doesn't hold `entity.spawn` (its `mod.toml`
/// stripped of it after the build) and the clerk does: refused, the clerk's run
/// undone, and nothing spawned. What the caller holds lends the callee nothing.
#[test]
fn a_callee_without_the_permission_is_refused_whatever_the_caller_holds() {
    let mut r = rig_between(
        &[
            maker("[permissions]\nuses = [\"entity.spawn\"]\n"),
            clerk("[permissions]\nuses = [\"entity.spawn\"]\n"),
        ],
        &[],
        &desks(),
        |tmp| {
            let toml = tmp.join(MAKER).join("mod.toml");
            let text = std::fs::read_to_string(&toml).unwrap();
            let stripped = text.replace("uses = [\"entity.spawn\"]", "uses = []");
            assert_ne!(stripped, text);
            std::fs::write(&toml, stripped).unwrap();
        },
    );
    let desk = r.spawn("desk", 1.0);
    r.ticks(2);
    for m in [MAKER, CLERK] {
        let held = r
            .server
            .with_world(move |world| {
                manifold_server_state::permissions::mod_self_has_node(world, m, "entity.spawn")
            })
            .unwrap();
        eprintln!("DIAG {m} holds entity.spawn: {held}");
    }
    r.use_on(desk);
    let problems = r.problems();
    for p in &problems {
        eprintln!("{} [{}]", p.notice(), p.module);
    }
    assert_eq!(pebbles(&mut r), 0, "nothing spawned");
    assert_eq!(
        r.ints(desk, &format!("{CLERK}:clerk--public")),
        [0],
        "the clerk's run undone"
    );
    assert_eq!(
        r.ints(desk, &format!("{MAKER}:maker--public")),
        [0],
        "and the maker's call with it"
    );
    assert!(
        problems.iter().any(|p| p.notice().contains("entity.spawn")),
        "the refusal names the node the maker lacks: {problems:#?}"
    );
    r.server.shutdown().unwrap();
}

/// [X4] A crash in the callee undoes the caller's whole run and counts against the
/// callee's function: three in a row strike `crack` out (the maker's problems, strike
/// 1 and 2 of 3, then disabled), while the clerk's `use` is never struck and keeps
/// running for its other components.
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
    let makers: Vec<_> = problems.iter().filter(|p| p.module == MAKER).collect();
    assert_eq!(
        makers.len(),
        3,
        "three problems of the maker's: {problems:#?}"
    );
    assert_eq!(makers[0].outcome.strike, Some((1, 3)));
    assert_eq!(makers[1].outcome.strike, Some((2, 3)));
    assert!(makers[2].outcome.entry_disabled, "the third strikes it out");
    assert!(
        makers.iter().all(|p| p.reason.contains("zero")),
        "{makers:#?}"
    );
    assert!(
        problems
            .iter()
            .filter(|p| p.module == CLERK)
            .all(|p| p.outcome.strike.is_none() && !p.outcome.entry_disabled),
        "nothing of the clerk's is struck: {problems:#?}"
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

const ECHO: &str = "patina-r7-proofs-4-b-echo";
const PING: &str = "patina-r7-proofs-4-b-ping";

/// [X4] A chain may come back into a mod already in it at most twice: the pinger's
/// `use` calls the relay, which calls the pinger back through `Echo`, which calls the
/// relay back through `Back`, and so on, each call one hop less. Four hops come back
/// into each mod twice and are answered; five would come back into the pinger a third
/// time, and that call is refused, naming the pinger.
#[test]
fn a_chain_comes_back_into_a_mod_at_most_twice() {
    let echo = Mod {
        id: ECHO,
        deps: &[],
        toml: "",
        script: "pub trait Echo {
    fn echo(n: int) -> int acts
}

pub trait Back {
    fn back(n: int) -> int acts
}

pub component Relay: Back {
    pub fn relay(n: int) -> int {
        if n == 0 {
            return 0
        }
        for t in world.all(Echo) {
            return t.echo(n - 1) + 1
        }
        return -100
    }

    fn back(n: int) -> int acts {
        if n == 0 {
            return 0
        }
        for t in world.all(Echo) {
            return t.echo(n - 1) + 1
        }
        return -100
    }
}
",
        files: &[],
    };
    let ping = Mod {
        id: PING,
        deps: &[ECHO],
        toml: "",
        script: "component Pinger: Echo {
    needs relay: Relay
    sync var tries = 0
    sync var depth = 0

    fn echo(n: int) -> int acts {
        if n == 0 {
            return 0
        }
        for b in world.all(Back) {
            return b.back(n - 1) + 1
        }
        return -100
    }

    on use(user: Entity) {
        tries += 1
        depth = relay.relay(tries + 3)
    }
}
",
        files: &[],
    };
    let mut r = rig(
        &[echo, ping],
        &[],
        &[archetype(
            "bounce",
            &[
                "patina-r7-proofs-4-b-echo:relay",
                "patina-r7-proofs-4-b-ping:pinger",
                "patina-r7-proofs-4-b-ping:pinger--public",
            ],
        )],
    );
    let bounce = r.spawn("bounce", 1.0);
    r.ticks(2);
    let key = format!("{PING}:pinger--public");
    r.use_on(bounce);
    let n = r.notices();
    assert!(n.is_empty(), "twice back into each is answered: {n:#?}");
    assert_eq!(r.ints(bounce, &key), [1, 4], "tries, and the hops answered");
    r.use_on(bounce);
    let problems = r.problems();
    for p in &problems {
        eprintln!("{} [{}]", p.notice(), p.module);
    }
    assert_eq!(
        r.ints(bounce, &key),
        [1, 4],
        "the third re-entry's run undone"
    );
    assert!(
        problems[0]
            .reason
            .contains(&format!("re-enters `{PING}` more than 2 times")),
        "the refusal names the mod re-entered: {problems:#?}"
    );
    let _ = PACK;
    r.server.shutdown().unwrap();
}

/// DIAG (not a proof): a function another mod called through a trait calls through
/// `needs` with its own entity.
#[test]
fn diag_a_needs_call_inside_a_trait_offer() {
    let echo = Mod {
        id: ECHO,
        deps: &[],
        toml: "",
        script: "pub trait Echo {
    fn echo(n: int) -> int acts
}

pub component Relay {
    pub fn relay(n: int) -> int {
        return n + 1
    }

    pub fn ask() -> int {
        for t in world.all(Echo) {
            return t.echo(5)
        }
        return -100
    }
}
",
        files: &[],
    };
    let ping = Mod {
        id: PING,
        deps: &[ECHO],
        toml: "",
        script: "component Pinger: Echo {
    needs relay: Relay
    sync var got = 0

    fn echo(n: int) -> int acts {
        return relay.relay(n)
    }

    on use(user: Entity) {
        got = relay.ask()
    }
}
",
        files: &[],
    };
    let mut r = rig(
        &[echo, ping],
        &[],
        &[archetype(
            "bounce",
            &[
                "patina-r7-proofs-4-b-echo:relay",
                "patina-r7-proofs-4-b-ping:pinger",
                "patina-r7-proofs-4-b-ping:pinger--public",
            ],
        )],
    );
    let bounce = r.spawn("bounce", 1.0);
    r.ticks(2);
    r.use_on(bounce);
    let n = r.notices();
    eprintln!("DIAG notices {n:#?}");
    eprintln!(
        "DIAG got {:?}",
        r.ints(bounce, &format!("{PING}:pinger--public"))
    );
    r.server.shutdown().unwrap();
}
