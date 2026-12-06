//! `print(…)`, `print.warn(…)` and `print.error(…)` (debugging decisions,
//! 2026-11-09): a line of text in the script log at its level, run by the
//! interpreter.

mod support;

use crate::support::compile;
use patina_interp::Val;
use patina_interp::world::World;

const SRC: &str = "component Book {
    var n = 0
    pub fn tally(by: int) {
        n += by
        print(\"{n} so far\")
        if n > 3 { print.warn(\"over three: {n}\") }
        if n > 9 { print.error(\"far over\") }
    }
}
";

#[test]
fn print_writes_a_line_at_its_level() {
    let c = compile(SRC);
    let mut w = World::new(&c);
    for by in [2, 3, 7] {
        w.call("Book.tally", &[Val::I64(by)]).unwrap();
    }
    assert_eq!(
        w.m.host.printed,
        [
            (0, "2 so far".to_string()),
            (0, "5 so far".to_string()),
            (1, "over three: 5".to_string()),
            (0, "12 so far".to_string()),
            (1, "over three: 12".to_string()),
            (2, "far over".to_string()),
        ]
    );
}
