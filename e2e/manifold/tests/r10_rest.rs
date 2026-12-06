//! A dependent installed as a package refuses a provider edit that breaks what it
//! uses [X6] (unit r10/rest), on mods this test writes (`patina-r10-rest…`):
//!
//! - `an_installed_dependent_refuses_a_provider_edit_naming_what_it_uses`: the clerk
//!   is installed (loaded from the mods folder, not from its source), the ledger is a
//!   dev mod. In the development session, an edit to the ledger that changes nothing
//!   the clerk uses swaps in alone; one that changes `add`, which the clerk calls, is
//!   refused in words naming the use and saying the clerk is installed and can't be
//!   rebuilt, and the world keeps the code it had. The session waits for no save of
//!   the clerk: the ledger's next edit that keeps `add` swaps in alone.

mod proofs_r7_c_rig;
mod support;

use manifold_mod_test::ModTest;
use proofs_r7_c_rig::{PLAYERS, a_mod, build, players, serve};
use support::reload;

const LEDGER: &str = "patina-r10-rest";
const CLERK: &str = "patina-r10-rest-clerk";

/// The ledger, `add` taking `add`, and `take` returning `taken`.
fn ledger_src(add: &str, taken: &str) -> String {
    format!(
        "pub component Ledger {{
    pub sync var stock = 3

    pub fn add({add}) -> int {{
        stock += n
        return stock
    }}

    pub fn take(n: int) -> int {{
        stock -= n
        return {taken}
    }}
}}
"
    )
}

const CLERK_SRC: &str = "component Clerk {
    needs ledger: Ledger
    sync var got = 0

    on use(user: Entity) {
        got = ledger.add(2) + ledger.take(1)
    }
}
";

#[test]
fn an_installed_dependent_refuses_a_provider_edit_naming_what_it_uses() {
    support::home();
    let tmp = tempfile::tempdir().unwrap();
    let ledger_dir = tmp.path().join(LEDGER);
    a_mod(
        &ledger_dir,
        LEDGER,
        "0.1.0",
        "",
        &ledger_src("n: int", "n"),
        false,
    );
    // The clerk in a mods folder: loaded as the game loads an installed package.
    let installed = tmp.path().join("mods");
    let clerk_dir = installed.join(CLERK);
    a_mod(
        &clerk_dir,
        CLERK,
        "0.1.0",
        &format!("{LEDGER} = \"^0.1\"\n"),
        CLERK_SRC,
        false,
    );
    build(&ledger_dir, &[]);
    build(&clerk_dir, std::slice::from_ref(&ledger_dir));
    let names = [
        format!("{LEDGER}:ledger"),
        format!("{LEDGER}:ledger--public"),
        format!("{CLERK}:clerk"),
        format!("{CLERK}:clerk--public"),
    ];
    let parts: Vec<&str> = names.iter().map(String::as_str).collect();
    let players = players(tmp.path(), &parts);
    let mut ledger = support::Session::open(&ledger_dir, &[]);
    let booted = ModTest::at(&ledger_dir)
        .with_dev_mod(&players)
        .with_base_packs(&installed)
        .boot()
        .unwrap_or_else(|e| panic!("the mods boot: {e:?} {e}"));
    let mut w = serve(booted, None, PLAYERS);
    let public = format!("{CLERK}:clerk--public");
    let rig = w.spawn(&format!("{PLAYERS}:rig"), 1.0);
    let mut use_rig = |w: &mut proofs_r7_c_rig::World| -> Option<Vec<i64>> {
        w.use_on(rig);
        w.ints(rig, &public)
    };
    // `add(2)` gives 5, `take(1)` 1.
    assert_eq!(use_rig(&mut w), Some(vec![6]), "{:#?}", w.warnings());

    // An edit that changes nothing the clerk uses swaps in alone.
    let clerk_code = reload::code_of(&mut w.server, CLERK);
    ledger
        .save("main.pta", &ledger_src("n: int", "n * 10"))
        .unwrap_or_else(|e| panic!("{e:#?}"));
    reload::reloaded_with(&mut w.server, &mut [&mut w.ada], LEDGER);
    assert_eq!(reload::code_of(&mut w.server, CLERK), clerk_code, "alone");
    // `add(2)` gives 6 now (the stock is 4 after the first use), `take(1)` 10.
    assert_eq!(use_rig(&mut w), Some(vec![16]));

    // One that changes `add`, which the installed clerk calls: refused, naming the
    // use and the clerk as installed, and the world keeps the code it had.
    let ledger_code = reload::code_of(&mut w.server, LEDGER);
    ledger
        .save("main.pta", &ledger_src("n: int, m: int = 0", "n * 10"))
        .unwrap_or_else(|e| panic!("{e:#?}"));
    let (answer, _) = reload::answer(&mut w.server, LEDGER, |s| {
        s.step(1).unwrap();
    });
    assert_eq!(answer, reload::Answer::Refused, "{:#?}", w.warnings());
    assert_eq!(reload::code_of(&mut w.server, LEDGER), ledger_code);
    let warnings = w.warnings();
    assert!(
        warnings.iter().any(|m| m.contains(&format!("`{LEDGER}::"))
            && m.contains(&format!("used by `{CLERK}`"))
            && m.contains(&format!(
                "`{CLERK}` installed, not a development mod: the session cannot rebuild it"
            ))),
        "{warnings:#?}"
    );
    assert!(
        !warnings.iter().any(|m| m.contains("when they are saved")),
        "nothing waits for the installed clerk's save: {warnings:#?}"
    );
    // `add(2)` gives 7, `take(1)` 10: the last code runs.
    assert_eq!(use_rig(&mut w), Some(vec![17]), "the last code runs");

    // The ledger's next edit that keeps `add` as the clerk uses it swaps in alone.
    ledger
        .save("main.pta", &ledger_src("n: int", "n"))
        .unwrap_or_else(|e| panic!("{e:#?}"));
    reload::reloaded_with(&mut w.server, &mut [&mut w.ada], LEDGER);
    assert_eq!(reload::code_of(&mut w.server, CLERK), clerk_code);
    // `add(2)` gives 8, `take(1)` 1.
    assert_eq!(use_rig(&mut w), Some(vec![9]));
    w.stop();
}
