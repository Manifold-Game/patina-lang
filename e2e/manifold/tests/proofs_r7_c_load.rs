//! Decided rules of mods working together that only the engine's load shows
//! (decision-proofs, unit r7/proofs-4, fork C), on mods each test writes
//! (`patina-r7-proofs-4-c…`):
//!
//! - `an_optional_dependency_loads_first_and_its_data_patch_applies_only_when_there`
//!   [X5]: a data pack whose id sorts first has an optional dependency, the pump's
//!   mod, and patches the pump's archetype (`Patch(optional: true)`). With the pump's
//!   mod installed, it loads first, and the dependent's patch lands after the pump's
//!   own; without it, the pack loads and its patch is skipped.
//! - `a_dependent_is_checked_at_load_by_exactly_what_it_uses` [X6]: the clerk's
//!   package lists the ledger's functions it calls, with the signature it was built
//!   against. A change to a function it doesn't call loads; a changed signature of
//!   one it calls refuses it in words naming the function and the rebuild, never
//!   failing mid-game; rebuilt, it loads. An optional dependency that is absent counts
//!   as absent: its dependent loads.
//! - `a_provider_built_before_f_is_refused_until_rebuilt` [F]: what a function fails
//!   with is part of its signature. A ledger whose `take` is spelled as before F
//!   (no failure) is refused against a clerk built for the failing `take`; the ledger
//!   rebuilt with its failure loads, and the failure is the clerk's to handle.
//! - `a_provider_edit_swaps_alone_or_with_its_dependents_or_is_refused` [X6]: in a
//!   development session, an edit to the ledger that changes nothing the clerk uses
//!   swaps in alone; one that changes a signature the clerk uses is refused while the
//!   world keeps the code it had; the two saved together swap in at one tick.

mod proofs_r7_c_rig;
mod support;

use std::path::PathBuf;

use proofs_r7_c_rig::{PLAYERS, World, a_mod, boot, build, players, serve};
use support::{reload, write};

const DEPENDENT: &str = "patina-r7-proofs-4-c";
const PUMPS: &str = "patina-r7-proofs-4-c2";

#[test]
fn an_optional_dependency_loads_first_and_its_data_patch_applies_only_when_there() {
    support::home();
    let tmp = tempfile::tempdir().unwrap();
    let pumps = tmp.path().join(PUMPS);
    a_mod(
        &pumps,
        PUMPS,
        "0.1.0",
        "",
        "pub component Pump {\n    pub sync var rate = 1\n}\n",
        false,
    );
    write(
        &pumps,
        "data/archetypes/pump.ron",
        &format!(
            "Archetype(id: \"{PUMPS}:pump\", persistence: External,
    components: {{
        \"manifold-sim:position\": (),
        \"{PUMPS}:pump\": (rate: 1),
    }})
"
        ),
    );
    // The pump's own mod sets its rate to 2 in its update stage.
    write(
        &pumps,
        "data/archetypes/pump.update.ron",
        &format!(
            "[
    Patch(target: \"{PUMPS}:pump\", ops: [
        Set(path: [\"components\", \"{PUMPS}:pump\", \"rate\"], value: 2),
    ]),
]
"
        ),
    );
    // The dependent: a data pack whose id sorts before the pump's, with an optional
    // patch setting the rate to 3.
    let dependent = tmp.path().join(DEPENDENT);
    a_mod(
        &dependent,
        DEPENDENT,
        "0.1.0",
        &format!("{PUMPS} = {{ version = \"^0.1\", optional = true }}\n"),
        "",
        false,
    );
    write(
        &dependent,
        "data/archetypes/pump.update.ron",
        &format!(
            "[
    Patch(target: \"{PUMPS}:pump\", optional: true, ops: [
        Set(path: [\"components\", \"{PUMPS}:pump\", \"rate\"], value: 3),
    ]),
]
"
        ),
    );
    build(&pumps, &[]);
    let players = players(tmp.path(), &[]);

    // Installed: the optional dependency loads first, though the dependent's id
    // sorts before it, and the dependent's patch lands after the pump's own.
    let booted = boot(&[&dependent, &pumps], &players).expect("the mods boot");
    let order = booted.mod_ids();
    let at = |id: &str| order.iter().position(|m| m == id).unwrap();
    assert!(
        DEPENDENT < PUMPS && at(PUMPS) < at(DEPENDENT),
        "the optional dependency loads first: {order:?}"
    );
    let mut w = serve(booted, None, PLAYERS);
    let pump = w.spawn(&format!("{PUMPS}:pump"), 1.0);
    assert_eq!(
        w.ints(pump, &format!("{PUMPS}:pump--public")),
        Some(vec![3]),
        "the dependent's optional patch applied, after the pump's own"
    );
    w.no_problems();
    w.stop();

    // Missing: the dependent loads, its optional patch skipped.
    let booted = boot(&[&dependent], &players).expect("the dependent boots without the pump");
    assert!(!booted.mod_ids().iter().any(|m| m == PUMPS));
    let mut w = serve(booted, None, PLAYERS);
    w.no_problems();
    w.stop();
}

const LEDGER: &str = "patina-r7-proofs-4-c3";
const CLERK: &str = "patina-r7-proofs-4-c4";
const ASKER: &str = "patina-r7-proofs-4-c5";

/// The ledger, with `add`'s parameters, `take`'s failure and `spare`'s parameters as
/// given.
fn ledger_src(add: &str, take_fails: bool, spare: &str) -> String {
    let take = if take_fails {
        "    pub fn take(n: int) -> int fails Short {
        if n > stock {
            fail .few(stock)
        }
        stock -= n
        return n
    }
"
    } else {
        "    pub fn take(n: int) -> int {
        if n > stock {
            return -100
        }
        stock -= n
        return n
    }
"
    };
    format!(
        "pub enum Short {{ few(left: int) }}

pub component Ledger {{
    pub sync var stock = 3

    pub fn add({add}) -> int {{
        stock += n
        return stock
    }}

{take}
    pub fn spare({spare}) -> int {{
        return 1
    }}
}}
"
    )
}

const CLERK_SRC: &str = "component Clerk {
    needs ledger: Ledger
    sync var got = 0
    sync var short = 0

    on use(user: Entity) {
        got = ledger.add(2)
        match ledger.take(9) {
            n: int => { got += n }
            .few(left) => { short = left }
            else => { short = -1 }
        }
    }
}
";

struct Pair {
    tmp: tempfile::TempDir,
    ledger: PathBuf,
    clerk: PathBuf,
    players: PathBuf,
}

/// The ledger built as `ledger_src(add, take_fails, spare)`, and the clerk built
/// against it.
fn pair(add: &str, take_fails: bool, spare: &str) -> Pair {
    support::home();
    let tmp = tempfile::tempdir().unwrap();
    let ledger = tmp.path().join(LEDGER);
    a_mod(
        &ledger,
        LEDGER,
        "0.1.0",
        "",
        &ledger_src(add, take_fails, spare),
        false,
    );
    let clerk = tmp.path().join(CLERK);
    a_mod(
        &clerk,
        CLERK,
        "0.1.0",
        &format!("{LEDGER} = \"^0.1\"\n"),
        CLERK_SRC,
        false,
    );
    build(&ledger, &[]);
    build(&clerk, std::slice::from_ref(&ledger));
    let names = [
        format!("{LEDGER}:ledger"),
        format!("{LEDGER}:ledger--public"),
        format!("{CLERK}:clerk"),
        format!("{CLERK}:clerk--public"),
    ];
    let parts: Vec<&str> = names.iter().map(String::as_str).collect();
    let players = players(tmp.path(), &parts);
    Pair {
        tmp,
        ledger,
        clerk,
        players,
    }
}

impl Pair {
    /// The ledger written again as `ledger_src(…)` and built.
    fn rebuild_ledger(&self, add: &str, take_fails: bool, spare: &str) {
        write(
            &self.ledger,
            "scripts/main.pta",
            &ledger_src(add, take_fails, spare),
        );
        build(&self.ledger, &[]);
    }

    /// The clerk built again against the ledger as it is now.
    fn rebuild_clerk(&self) {
        build(&self.clerk, std::slice::from_ref(&self.ledger));
    }

    /// Boot both and have ada use the rig once: the clerk's `got` and `short`
    /// (`None` when the rig carries no clerk), and the server's problems.
    fn used_once(&self) -> (Option<Vec<i64>>, Vec<String>) {
        let booted = boot(&[&self.clerk, &self.ledger], &self.players)
            .unwrap_or_else(|e| panic!("the mods boot: {e}"));
        let mut w = serve(booted, None, PLAYERS);
        let rig = w.spawn(&format!("{PLAYERS}:rig"), 1.0);
        w.use_on(rig);
        w.step(2);
        let got = w.ints(rig, &format!("{CLERK}:clerk--public"));
        let problems = w.notices();
        let warnings = w.warnings();
        eprintln!("problems: {problems:#?}\nwarnings: {warnings:#?}");
        w.stop();
        let mut all = problems;
        all.extend(warnings);
        (got, all)
    }
}

/// The clerk's use with the ledger as built: `add(2)` gives 5, and `take(9)` fails
/// `.few(5)`.
const USED: [i64; 2] = [5, 5];

#[test]
fn a_dependent_is_checked_at_load_by_exactly_what_it_uses() {
    let p = pair("n: int", true, "");
    let (got, problems) = p.used_once();
    assert_eq!(got, Some(USED.to_vec()), "{problems:#?}");

    // A change to a function the clerk doesn't call: it loads, its calls as before.
    p.rebuild_ledger("n: int", true, "x: int");
    let (got, problems) = p.used_once();
    assert_eq!(
        got,
        Some(USED.to_vec()),
        "a change to what the clerk doesn't use loads: {problems:#?}"
    );
    assert!(
        !problems.iter().any(|p| p.contains("signature")),
        "{problems:#?}"
    );

    // `add` gains a parameter: the clerk, built against the one before, is refused
    // at load in words, and its use runs nothing of it.
    p.rebuild_ledger("n: int, m: int = 0", true, "x: int");
    let (got, problems) = p.used_once();
    assert!(
        problems
            .iter()
            .any(|p| p.contains("Ledger.add` changed its signature")
                && p.contains(&format!("needs a rebuild against `{LEDGER}`"))),
        "the refusal names the function and the rebuild: {problems:#?}"
    );
    assert_ne!(
        got,
        Some(USED.to_vec()),
        "the refused clerk didn't run: {problems:#?}"
    );

    // Rebuilt against the ledger as it is: it loads, and calls it.
    p.rebuild_clerk();
    let (got, problems) = p.used_once();
    assert_eq!(got, Some(USED.to_vec()), "rebuilt, it loads: {problems:#?}");
    assert!(
        !problems.iter().any(|p| p.contains("signature")),
        "{problems:#?}"
    );
}

/// An optional dependency counts as absent: a mod built against the ledger, which
/// it lists as optional, loads without it, and its `if mod` block is skipped.
#[test]
fn a_dependent_of_an_absent_optional_dependency_loads() {
    let p = pair("n: int", true, "");
    let asker = p.tmp.path().join(ASKER);
    a_mod(
        &asker,
        ASKER,
        "0.1.0",
        &format!("{LEDGER} = {{ version = \"^0.1\", optional = true }}\n"),
        &format!(
            "component Asker {{
    sync var got = 0

    on use(user: Entity) {{
        if mod {} {{
            if let l = entity.Ledger {{
                got = l.add(2)
            }}
        }} else {{
            got = -1
        }}
    }}
}}
",
            LEDGER.replace('-', "_")
        ),
        false,
    );
    build(&asker, std::slice::from_ref(&p.ledger));
    let names = [format!("{ASKER}:asker"), format!("{ASKER}:asker--public")];
    let parts: Vec<&str> = names.iter().map(String::as_str).collect();
    let players = players(&p.tmp.path().join("alone"), &parts);
    let booted = boot(&[&asker], &players).expect("the asker boots without the ledger");
    let mut w = serve(booted, None, PLAYERS);
    let rig = w.spawn(&format!("{PLAYERS}:rig"), 1.0);
    w.use_on(rig);
    assert_eq!(
        w.ints(rig, &format!("{ASKER}:asker--public")),
        Some(vec![-1]),
        "loaded, its block skipped"
    );
    let problems = w.notices();
    assert!(
        !problems.iter().any(|p| p.contains("needs a rebuild")),
        "not refused: {problems:#?}"
    );
    w.stop();
}

#[test]
fn a_provider_built_before_f_is_refused_until_rebuilt() {
    // The clerk is built against the ledger whose `take` fails `Short`.
    let p = pair("n: int", true, "");
    // The ledger as a build before F spells it: `take` with no failure.
    p.rebuild_ledger("n: int", false, "");
    let (got, problems) = p.used_once();
    assert!(
        problems
            .iter()
            .any(|p| p.contains("Ledger.take` changed its signature")
                && p.contains(&format!("needs a rebuild against `{LEDGER}`"))),
        "refused at load, in words: {problems:#?}"
    );
    assert_ne!(got, Some(USED.to_vec()), "{problems:#?}");
    // Rebuilt with its failure: it loads, and the clerk handles the failure.
    p.rebuild_ledger("n: int", true, "");
    let (got, problems) = p.used_once();
    assert_eq!(got, Some(USED.to_vec()), "{problems:#?}");
}

/// Wait, without a tick, until the server's code watch holds `n` saved folders.
fn staged(server: &mut manifold_mod_test::Server, n: usize) {
    let started = std::time::Instant::now();
    loop {
        let held = server
            .read_world(|world| {
                world
                    .resource::<manifold_server::code_watch::StagedCodeReloads>()
                    .0
            })
            .unwrap();
        if held >= n {
            return;
        }
        assert!(
            started.elapsed() < std::time::Duration::from_secs(120),
            "the watch holds {held} of {n} saves"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn a_provider_edit_swaps_alone_or_with_its_dependents_or_is_refused() {
    let p = pair("n: int", true, "");
    let mut ledger = support::Session::open(&p.ledger, &[]);
    let mut clerk = support::Session::open(&p.clerk, std::slice::from_ref(&p.ledger));
    let booted = boot(&[&p.clerk, &p.ledger], &p.players).expect("the mods boot");
    let mut w = serve(booted, None, PLAYERS);
    let public = format!("{CLERK}:clerk--public");
    let mut use_rig = |w: &mut World| -> Option<Vec<i64>> {
        let rig = w.spawn(&format!("{PLAYERS}:rig"), 1.0);
        w.use_on(rig);
        w.ints(rig, &public)
    };
    assert_eq!(use_rig(&mut w), Some(USED.to_vec()));

    // An edit that changes nothing the clerk uses swaps in alone.
    let clerk_code = reload::code_of(&mut w.server, CLERK);
    ledger
        .save(
            "main.pta",
            &ledger_src("n: int", true, "").replace("return 1", "return 2"),
        )
        .unwrap_or_else(|e| panic!("{e:#?}"));
    reload::reloaded_with(&mut w.server, &mut [&mut w.ada], LEDGER);
    assert_eq!(reload::code_of(&mut w.server, CLERK), clerk_code, "alone");
    assert_eq!(use_rig(&mut w), Some(USED.to_vec()));

    // One that changes `add`, which the clerk calls, saved alone: refused, and the
    // world keeps the code it had.
    let ledger_code = reload::code_of(&mut w.server, LEDGER);
    ledger
        .save("main.pta", &ledger_src("n: int, m: int = 0", true, ""))
        .unwrap_or_else(|e| panic!("{e:#?}"));
    let (answer, _) = reload::answer(&mut w.server, LEDGER, |s| {
        s.step(1).unwrap();
    });
    assert_eq!(answer, reload::Answer::Refused, "{:#?}", w.warnings());
    assert_eq!(reload::code_of(&mut w.server, LEDGER), ledger_code);
    assert_eq!(use_rig(&mut w), Some(USED.to_vec()), "the last code runs");

    // The ledger and the clerk rebuilt against it, saved together: both swap in at
    // one tick.
    ledger
        .save(
            "main.pta",
            &ledger_src("n: int, m: int = 0", true, "").replace("stock += n\n", "stock += n + m\n"),
        )
        .unwrap_or_else(|e| panic!("{e:#?}"));
    write(
        &p.clerk,
        "scripts/main.pta",
        &CLERK_SRC.replace("ledger.add(2)", "ledger.add(2, m: 1)"),
    );
    clerk.build().unwrap_or_else(|e| panic!("{e:#?}"));
    staged(&mut w.server, 2);
    let (ledger_code, clerk_code) = (
        reload::code_of(&mut w.server, LEDGER),
        reload::code_of(&mut w.server, CLERK),
    );
    w.step(1);
    assert_ne!(
        reload::code_of(&mut w.server, LEDGER),
        ledger_code,
        "{:#?}",
        w.warnings()
    );
    assert_ne!(
        reload::code_of(&mut w.server, CLERK),
        clerk_code,
        "at the same tick"
    );
    // `add(2, m: 1)` gives 6; `take(9)` fails `.few(6)`.
    assert_eq!(use_rig(&mut w), Some(vec![6, 6]));
    w.no_problems();
    w.stop();
}
