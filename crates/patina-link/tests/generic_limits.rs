//! What the generic backend can't carry is refused by the checker where a script writes
//! it, with its own code, so a script that checks links: the backend puts its limits
//! in the prelude it gives the checker (`GenericBackend::limits`). Each test builds a
//! script with the database over a small host written here, and reads the build's
//! errors; none reaches the link (P0990).

use std::sync::Arc;

use patina_backend::{PreludeSource, ShapeLedger};
use patina_host::{HostBundle, WitSources};
use patina_link::generic::GenericBackend;
use patina_sema::limits::{Lack, Persisted};

const WIT: &str = r#"
package test:limits@0.1.0;

interface console {
    print: func(msg: string);
}

world guest {
    import console;
    export run: func(entry: string) -> s64;
}
"#;

/// A host of singletons that prints, resumes no paused call, keeps no persisted var,
/// and declares a conserved kind (`coin`) it can't keep.
const HOST_JSON: &str = r#"{
  "contract_version": "0.1.0",
  "types": {
    "Console": { "members": {
      "print": { "function": "test:limits/console#print", "sides": "host", "call_modes": ["write"] }
    } }
  },
  "guest": {
    "world": "test:limits/guest",
    "entry": "run",
    "print": "Console.print"
  },
  "surface": {
    "version": 1,
    "kinds": {
      "thing": { "class": "attached", "shape": "body" },
      "coin": { "class": "conserved", "shape": "bare" }
    },
    "sides": { "host": { "role": "authority" } },
    "lowering": { "members": { "test:console": { "inline": "nothing" } } }
  }
}"#;

const PRELUDE: &str = r#"
host type Console: unit
host let console: Console = "test:console"
host fn Console.print(msg: string) = "Console.print"
"#;

fn backend(host_json: &str) -> GenericBackend {
    let wit = WitSources {
        packages: vec![(
            "limits".into(),
            vec![("limits/limits.wit".into(), WIT.into())],
        )],
    };
    let bundle = HostBundle::from_texts(host_json, None, None, wit).expect("the bundle");
    let prelude = PreludeSource {
        name: "limits.pta".into(),
        text: PRELUDE.into(),
    };
    GenericBackend::new("limits", bundle, prelude).expect("the host loads")
}

/// A line's end.
const NL: char = '\n';

/// The build's errors for `script` on the host `host_json` describes, each as
/// `line:col CODE message`; none when it links.
fn errors(host_json: &str, script: &str) -> Vec<String> {
    let mut db = patina_db::Db::new(Arc::new(backend(host_json)));
    db.set_file("scripts/main.pta", script.into());
    let build = db.build("main", &ShapeLedger::default());
    let errors: Vec<String> = build
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| {
            let before = &script[..d.range.start as usize];
            let line = before.matches(NL).count() + 1;
            let col = before.len() - before.rfind(NL).map_or(0, |i| i + 1) + 1;
            format!("{line}:{col} {} {}", d.code, d.message)
        })
        .collect();
    if errors.is_empty() {
        assert!(build.linked.is_some(), "a script that checks links");
    }
    errors
}

#[test]
fn the_backend_says_what_it_cant_carry() {
    let limits = backend(HOST_JSON).limits().clone();
    for lack in [
        Lack::Pausing,
        Lack::EventWaits,
        Lack::CarrierEventWaits,
        Lack::CarrierCallWaits,
        Lack::ModCallWaits,
        Lack::Random,
        Lack::Conserved,
        Lack::ModCalls,
        Lack::Events,
        Lack::ModEventWaits,
        Lack::OtherCarriers,
        Lack::Finding,
        Lack::FindingNear,
        Lack::KeptVars,
        Lack::KeptUnique,
        Lack::Upgrades,
        Lack::StructDefaults,
    ] {
        assert!(limits.lacks(lack), "{lack:?}");
    }
    assert!(
        !limits.lacks(Lack::Printing),
        "the host names `guest.print`"
    );
    assert_eq!(
        limits.mod_event_waits,
        patina_sema::limits::ModEventWaits::Sent,
        "the backend builds a wait for another mod's event, carrying it itself"
    );
    assert_eq!(limits.persisted, Persisted::Nothing);
    assert_ne!(limits.persisted, Persisted::Values);
}

#[test]
fn an_amount_type_is_refused_where_it_is_declared() {
    let script = "
coin Gems

thing Purse {
    var count = 0
}
";
    assert_eq!(
        errors(HOST_JSON, script),
        ["2:6 P0983 `Gems` is a conserved type, and this host keeps no ledger to keep one in"],
    );
}

#[test]
fn print_is_refused_on_a_host_with_nowhere_to_print() {
    let quiet = HOST_JSON.replace(
        r#""entry": "run",
    "print": "Console.print""#,
        r#""entry": "run""#,
    );
    assert!(!quiet.contains("\"print\": \"Console.print\""));
    let script = r#"
thing Greeter {
    fn greet() {
        print("hello")
    }
}
"#;
    assert_eq!(
        errors(&quiet, script),
        ["4:9 P0988 `print` writes a line to the host's log, and this host keeps none"],
    );
    // The host's own member still prints.
    let own = "
thing Greeter {
    fn greet() {
        console.print(\"hello\")
    }
}
";
    assert_eq!(errors(&quiet, own), Vec::<String>::new());
}

#[test]
fn a_persisted_var_is_refused_on_a_host_that_keeps_none() {
    let with_saved = HOST_JSON.replace(
        r#""sides": { "host": { "role": "authority" } },"#,
        r#""sides": { "host": { "role": "authority" } },
    "modifiers": { "kept": { "class": "persist", "on": ["var"] } },"#,
    );
    let script = "
thing Counter {
    kept var count = 0
}
";
    assert_eq!(
        errors(&with_saved, script),
        ["3:14 P0987 `Counter.count` is marked `kept`, and this host has no store to keep it in"],
    );
}

/// The ledger interface a host names in `guest.ledger`, with `take` of the shape
/// `take` gives, and the transactions it is changed in (`guest.transactions`).
fn ledger_wit(take: &str) -> String {
    WIT.replace(
        "world guest {",
        &format!(
            "interface transactions {{
    begin: func();
    end: func(keep: bool) -> bool;
}}

interface ledger {{
    mint: func(kind: string, count: s64, reason: string) -> u32;
    take: func(handle: u64, cell: string, count: s64) -> {take};
    put: func(handle: u64, cell: string, held: u32);
    value: func(handle: u64, cell: string) -> s64;
    split: func(held: u32, count: s64) -> option<u32>;
    merge: func(into: u32, other: u32);
    burn: func(held: u32, reason: string);
    held-value: func(held: u32) -> s64;
}}

world guest {{
    import transactions;
    import ledger;"
        ),
    )
}

/// The test host, keeping a ledger of the WIT `wit`.
fn with_ledger(wit: &str) -> Result<GenericBackend, String> {
    with_guest(
        wit,
        r#",
    "transactions": "test:limits/transactions",
    "ledger": "test:limits/ledger""#,
    )
}

/// The test host of the WIT `wit`, `lines` added to its `guest` section.
fn with_guest(wit: &str, lines: &str) -> Result<GenericBackend, String> {
    let host_json = HOST_JSON.replace(
        r#""print": "Console.print""#,
        &format!(r#""print": "Console.print"{lines}"#),
    );
    let wit = WitSources {
        packages: vec![(
            "limits".into(),
            vec![("limits/limits.wit".into(), wit.into())],
        )],
    };
    let bundle = HostBundle::from_texts(&host_json, None, None, wit).expect("the bundle");
    let prelude = PreludeSource {
        name: "limits.pta".into(),
        text: PRELUDE.into(),
    };
    GenericBackend::new("limits", bundle, prelude)
}

#[test]
fn a_ledger_keeps_amounts_and_unique_values() {
    let be = with_ledger(&ledger_wit("option<u32>")).expect("the host loads");
    assert!(!be.limits().lacks(Lack::Conserved));
    assert!(!be.limits().lacks(Lack::KeptUnique));
    assert!(
        be.limits().lacks(Lack::KeptVars),
        "a trait value still isn't kept"
    );
    let script = "
coin Gems

thing Purse {
    var gems: Gems = Gems.zero
    var boxes: [int: Gems] = [:]

    fn fill() {
        gems.merge(Gems.mint(3, reason: \"found\"))
    }
}
";
    let mut db = patina_db::Db::new(Arc::new(be));
    db.set_file("scripts/main.pta", script.into());
    let build = db.build("main", &ShapeLedger::default());
    let errors: Vec<_> = build.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "{errors:?}");
    let linked = build.linked.expect("a script that checks links");
    let imports = String::from_utf8_lossy(&linked.core).into_owned();
    assert!(
        imports.contains("test:limits/ledger@0.1.0"),
        "the module imports the ledger"
    );
}

#[test]
fn a_ledger_of_the_wrong_shape_is_refused_when_the_host_loads() {
    let Err(why) = with_ledger(&ledger_wit("s64")) else {
        panic!("a ledger whose `take` gives no option loads");
    };
    assert!(
        why.contains("`guest.ledger.take`") && why.contains("option<u32>"),
        "{why}"
    );
}

#[test]
fn a_ledger_needs_transactions() {
    let Err(why) = with_guest(
        &ledger_wit("option<u32>"),
        r#",
    "ledger": "test:limits/ledger""#,
    ) else {
        panic!("a ledger with no transactions loads");
    };
    assert!(why.contains("`guest.transactions`"), "{why}");
}

/// The test host with a member `Console.take` the host may refuse, its function
/// answering `answer`.
fn with_refusing(answer: &str) -> Result<GenericBackend, String> {
    let host_json = HOST_JSON.replace(
        r#""call_modes": ["write"] }"#,
        r#""call_modes": ["write"] },
      "take": { "function": "test:limits/console#take", "sides": "host", "call_modes": ["write"], "refuses": true }"#,
    );
    let wit = WIT.replace(
        "print: func(msg: string);",
        &format!("print: func(msg: string);\n    take: func(count: s64) -> {answer};"),
    );
    let wit = WitSources {
        packages: vec![("limits".into(), vec![("limits/limits.wit".into(), wit)])],
    };
    let bundle = HostBundle::from_texts(&host_json, None, None, wit).expect("the bundle");
    let prelude = PreludeSource {
        name: "limits.pta".into(),
        text: format!("{PRELUDE}host fn Console.take(count: int) -> int = \"Console.take\"\n"),
    };
    GenericBackend::new("limits", bundle, prelude)
}

#[test]
fn a_refusing_member_answers_a_result_with_a_reason() {
    let be = with_refusing("result<s64, string>").expect("the host loads");
    let refused = &be.plans().values().find(|p| p.member == "Console.take");
    let plan = refused.expect("the member's plan");
    assert_eq!(
        plan.refused_at,
        Some(8),
        "the reason follows the case, at 8"
    );
    for wrong in ["s64", "result<s64, u32>"] {
        let Err(why) = with_refusing(wrong) else {
            panic!("a refusing member answering `{wrong}` loads");
        };
        assert!(
            why.contains("`Console.take` refuses") && why.contains("`string`"),
            "{why}"
        );
    }
}

/// A handler runs in a run of its own that the host starts, so a host that names no
/// `guest.mods.raise` and `hear` refuses it where it is written, whoever raises the
/// event. Raising one that nothing hears is no mistake.
#[test]
fn a_handler_of_an_event_is_refused_on_a_host_that_runs_none() {
    let script = "thing Door {\n    event opened\n\n    fn open() {\n        emit opened\n    }\n";
    let refused = |more: &str, at: &str| {
        let errors = errors(HOST_JSON, &format!("{script}{more}"));
        assert_eq!(errors.len(), 1, "{errors:?}");
        let want =
            format!("{at} P0984 this host runs no handlers of events, so nothing would hear");
        assert!(errors[0].starts_with(&want), "{errors:?}");
    };
    assert_eq!(errors(HOST_JSON, &format!("{script}}}\n")), [""; 0]);
    refused("    on opened { }\n}\n", "7:8");
    refused(
        "}\nthing Bell {\n    needs door: Door\n    on door.opened { }\n}\n",
        "10:8",
    );
    refused(
        "}\ntrait Rings { event rang }\nthing Bell {\n    on Rings.rang(r) { }\n}\n",
        "10:8",
    );
}
