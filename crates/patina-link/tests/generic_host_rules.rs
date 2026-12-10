//! Rules a host states in its profile's data, which the checker applies to any host:
//! the most bytes a struct offering one of its traits may take (`types.traits`,
//! P0851), and a member that gives a handle only in a local side's code, kept
//! elsewhere (`lowering.members`' `local_gives`, P0303's help). Each test builds a
//! script with the database over a small host written here, and reads the build's
//! diagnostics.

use std::sync::Arc;

use patina_backend::{PreludeSource, ShapeLedger};
use patina_host::{HostBundle, WitSources};
use patina_link::generic::GenericBackend;

const WIT: &str = r#"
package test:rules@0.1.0;

interface console {
    print: func(msg: string);
    flash: func(x: f64);
}

world guest {
    import console;
    export run: func(entry: string) -> s64;
}
"#;

/// A host whose `Gait` it takes as at most 16 bytes, and whose `flash` gives a
/// `Flash` in local code alone.
const HOST_JSON: &str = r#"{
  "contract_version": "0.1.0",
  "types": {
    "Console": { "members": {
      "print": { "function": "test:rules/console#print", "sides": "host", "call_modes": ["write"] },
      "flash": { "function": "test:rules/console#flash", "sides": "host", "call_modes": ["write"] }
    } }
  },
  "guest": {
    "world": "test:rules/guest",
    "entry": "run",
    "print": "Console.print"
  },
  "surface": {
    "version": 1,
    "kinds": { "thing": { "class": "attached", "shape": "body" } },
    "sides": { "host": { "role": "authority" } },
    "types": { "traits": { "Gait": { "bytes": 16 } } },
    "lowering": { "members": {
      "test:console": { "inline": "nothing" },
      "Console.flash": { "local_gives": "Flash" }
    } }
  }
}"#;

const PRELUDE: &str = r#"
host type Console: unit
host let console: Console = "test:console"
host fn Console.print(msg: string) = "Console.print"
host fn Console.flash(x: float) = "Console.flash"
host type Flash: handle

value trait Gait {
    fn pace() -> float
}
"#;

fn backend() -> GenericBackend {
    let wit = WitSources {
        packages: vec![("rules".into(), vec![("rules/rules.wit".into(), WIT.into())])],
    };
    let bundle = HostBundle::from_texts(HOST_JSON, None, None, wit).expect("the bundle");
    let prelude = PreludeSource {
        name: "rules.pta".into(),
        text: PRELUDE.into(),
    };
    GenericBackend::new("rules", bundle, prelude).expect("the host loads")
}

/// The build's diagnostics for `script` with `code`, each as `CODE message` and its
/// help, if it has one.
fn said(script: &str, code: &str) -> Vec<(String, Option<String>)> {
    let mut db = patina_db::Db::new(Arc::new(backend()));
    db.set_file("scripts/main.pta", script.into());
    let build = db.build("main", &ShapeLedger::default());
    build
        .diagnostics
        .iter()
        .filter(|d| d.code == code)
        .map(|d| (d.message.clone(), d.help.clone()))
        .collect()
}

#[test]
fn a_struct_past_its_traits_limit_is_refused_at_its_name() {
    // Two ints at their largest take 20 bytes, past the host's 16 for a `Gait`.
    let wide = said(
        "struct Stride: Gait {\n    a: int\n    b: int\n    fn pace() -> float { return 1.0 }\n}\n",
        "P0851",
    );
    assert_eq!(wide.len(), 1, "{wide:?}");
    assert_eq!(
        wide[0].0,
        "`Stride`'s values can take up to 20 bytes, and the host takes a `Gait` of at most 16"
    );
    let help = wide[0].1.as_deref().expect("its help");
    assert!(
        help.starts_with("At their largest, in bytes: `a` 10, `b` 10."),
        "{help}"
    );
    // One fits.
    let narrow = said(
        "struct Step: Gait {\n    a: int\n    fn pace() -> float { return 1.0 }\n}\n",
        "P0851",
    );
    assert!(narrow.is_empty(), "{narrow:?}");
}

#[test]
fn a_call_that_gives_a_handle_only_in_local_code_says_so_where_it_is_kept() {
    let kept = said(
        "thing Lamp {\n    on start {\n        let f = console.flash(1.0)\n    }\n}\n",
        "P0303",
    );
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(kept[0].0, "this gives no value to keep");
    assert_eq!(
        kept[0].1.as_deref(),
        Some(
            "`flash` gives a `Flash` to keep only in local code, where it acts on that machine alone; here it gives nothing"
        )
    );
}
