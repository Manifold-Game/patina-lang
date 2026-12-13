//! A long run doesn't grow the module's memory: each run makes its frames fresh,
//! keeps its units' vars as bytes, and resets the heap when it ends.

use patina_toy::run::Tier;
use patina_toy::run::wasm::Wasm;

const SCRIPT: &str = r#"
actor Busy {
    var count = 0
    var name = "busy"
    var seen: [int] = []
    var by_name: [string: int] = [:]

    on tick {
        count += 1
        name = "busy {count}"
        seen.add(count)
        if seen.count > 8 {
            seen = []
        }
        by_name[name] = count
        if by_name.count > 8 {
            by_name = [:]
        }
    }

    fn total() -> int {
        return count + seen.count + by_name.count
    }
}
"#;

#[test]
fn a_hundred_thousand_runs_keep_memory_bounded() {
    let built = patina_toy::build::build("busy", &[("scripts/busy.pta".into(), SCRIPT.into())])
        .unwrap_or_else(|d| panic!("{d:?}"));
    let mut wasm = Wasm::new(&built.linked.core, Default::default(), Default::default())
        .expect("instantiates");
    for _ in 0..1_000 {
        wasm.run("Busy.tick").expect("a tick");
    }
    let warm = wasm.memory_bytes();
    for _ in 1_000..100_000 {
        wasm.run("Busy.tick").expect("a tick");
    }
    assert_eq!(wasm.memory_bytes(), warm, "the memory grew");
    // The state survived every reset: 100,000 ticks, and the list and the map
    // emptied at every ninth item, 100,000 being one past a multiple of nine.
    let total = wasm.run("Busy.total").expect("the total");
    assert_eq!(total, 100_000 + 1 + 1);
}
