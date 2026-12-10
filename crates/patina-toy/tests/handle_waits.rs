//! A call that waits, made on another carrier's unit through a handle (`if let b =
//! e.Bell? { b.toll(2) }`), counts as waiting as the same call through a checked
//! carrier does (`c.Bell.toll(3)`). The toy keeps one copy of each actor, so it
//! refuses both calls alike (P0984), and asking whether a spot carries one, through
//! a handle (`e.Bell?`) or a narrowing (`Spot with Bell`); the function making them
//! waits all the same,
//! so starting it is no mistake of its own (no P0813). The net host, which runs
//! them, has the rest (`crates/patina-net/tests/handle_waits.rs`).

const RINGER: &str = "actor Bell {
    var tolled = 0

    pub fn toll(n: int) -> int {
        wait 0.3s
        tolled += n
        return tolled
    }
}

actor Ringer {
    var heard = 0

    fn ask() {
        if let e = world.all(Bell)[0] {
            if let b = e.Bell? {
                heard += b.toll(2)
            }
        }
        if let c: Spot with Bell = world.all(Bell)[0] {
            heard += c.Bell.toll(3)
        }
    }

    on start {
        start ask()
    }
}
";

#[test]
fn a_call_through_a_handle_is_refused_where_a_checked_one_is_and_both_wait() {
    let Err(said) = patina_toy::build::build("core", &[("scripts/main.pta".into(), RINGER.into())])
    else {
        panic!("the toy keeps one copy of each actor: it builds no call onto another");
    };
    let errors: Vec<(String, String)> = (said.iter())
        .filter(|d| d.is_error())
        .map(|d| {
            (
                d.code.to_string(),
                RINGER[d.range.start as usize..d.range.end as usize].to_string(),
            )
        })
        .collect();
    assert_eq!(
        errors,
        [
            ("P0984".to_string(), "e.Bell?".to_string()),
            ("P0984".to_string(), "toll".to_string()),
            ("P0984".to_string(), "Bell".to_string()),
            ("P0984".to_string(), "toll".to_string()),
        ],
        "asking whether a spot carries `Bell`, through a handle and through a narrowing, \
         and each call of `toll`; `start ask()` is no mistake"
    );
    let front = patina_toy::ToyHost.front().diagnostics(RINGER);
    let codes: Vec<&str> = (front.iter())
        .filter(|d| d.is_error())
        .map(|d| d.code)
        .collect();
    assert_eq!(
        codes,
        ["P0984", "P0984", "P0984", "P0984"],
        "the front end says the same"
    );
}
