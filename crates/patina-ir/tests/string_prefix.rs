//! `string.starts_with(prefix)` and `string.after(prefix)` (decided after rung 13's
//! stage 6), run by the interpreter: the rest of a key after a prefix, or `none`.

mod support;

use crate::support::compile;
use patina_interp::Val;
use patina_interp::world::World;

const SRC: &str = "component Keys {
    var starts = 0
    var found = 0

    pub fn look(k: int) {
        let key: string = \"game:harvest/first/{k}\"
        if key.starts_with(\"game:harvest/\") { starts += 1 }
        if key.starts_with(\"game:harvest/first/{k}/more\") { starts += 100 }
        if key.starts_with(\"\") { starts += 10 }
        if let who = key.after(\"game:harvest/first/\") {
            if who == \"{k}\" { found += 10 }
        }
        if let none_here = key.after(\"game:winter/\") { found += 1000 }
        if let all = key.after(\"\") { if all == key { found += 1 } }
    }
}
";

#[test]
fn a_prefix_is_tested_and_the_rest_given() {
    let c = compile(SRC);
    let mut w = World::new(&c);
    for k in [7, 42] {
        w.call("Keys.look", &[Val::I64(k)]).unwrap();
    }
    // Starts with the chapter twice, never with something longer than itself, and
    // always with nothing.
    assert_eq!(w.int("Keys", "starts"), 22);
    // The rest of each key (its number), none for another chapter's prefix, and all
    // of it after nothing.
    assert_eq!(w.int("Keys", "found"), 22);
}
