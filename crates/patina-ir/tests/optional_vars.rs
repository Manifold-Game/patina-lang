//! lang-core-1, item 5: a component var may be optional of any plain type, text, a
//! moment or a player (dec:226-234), run by the interpreter; and what stays refused.

mod support;

use crate::support::compile;
use patina_interp::world::World;

const SRC: &str = "component Keep {
    var best: int? = none
    var ratio: float? = 0.5
    var name: string? = \"first\"
    var flag: bool? = none
    var wait_for: time? = none
    var out = 0

    pub fn go() {
        if let b = best { out += b } else { best = 7 }
        if let r = ratio { ratio = r * 4.0 }
        if let n = name { if n == \"first\" { out += 100 } }
        name = none
        flag = out >= 0
        wait_for = 3s
        let w = wait_for ?? 0s
        out += round(w / 1s) * 1000 + round((ratio ?? 0.0) * 10000)
        if let f = flag { if f { out += 100000 } }
    }
}
";

#[test]
fn optional_vars_are_written_and_read() {
    let c = compile(SRC);
    let mut w = World::new(&c);
    w.call("Keep.go", &[]).unwrap();
    // best was none (now 7), "first", 3s, ratio 2.0, flag true.
    assert_eq!(w.int("Keep", "out"), 100 + 3000 + 20000 + 100000);
    w.call("Keep.go", &[]).unwrap();
    // best 7, name none, 3s, ratio 8.0, flag true.
    assert_eq!(w.int("Keep", "out"), 123100 + 7 + 3000 + 80000 + 100000);
}

#[test]
fn what_stays_refused() {
    let src = "pub amount Coins
component Bad {
    var coins: Coins? = none
    var many: [int]? = none
}
";
    let got = patina_interp::front::render(src, &crate::support::diagnostics(src));
    assert!(got.contains("3:"), "{got}");
    assert!(got.contains("4:"), "{got}");
}
