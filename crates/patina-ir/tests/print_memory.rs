//! `print.memory(…)`: a `print` line with the bytes the run's heap holds after its
//! words, run by the interpreter, which lays the heap out as the wasm backend does.
//! The count is never a value the code holds, so it can't reach a var, an event or a
//! result: the checker refuses it anywhere but as a statement of its own.

mod support;

use crate::support::{compile, diagnostics};
use patina_interp::Val;
use patina_interp::world::World;
use patina_ir::opt;

const SRC: &str = "actor Book {
    var rows = 0

    pub fn fill(n: int) {
        print.memory(\"before {n}\")
        var out: [int] = []
        var i = 0
        while i < n {
            out.add(i)
            i += 1
        }
        print.memory(\"after {n}\")
        print.memory()
        rows = out.count
    }
}
";

/// The count in a `print.memory` line: the number before ` bytes in use`.
fn count(line: &str) -> i64 {
    let head = line
        .strip_suffix(" bytes in use")
        .unwrap_or_else(|| panic!("a memory line: {line:?}"));
    let n = head.rsplit(' ').next().expect("a count");
    n.parse().unwrap_or_else(|_| panic!("a count in {line:?}"))
}

/// `c` with the wasm backend's own allocator in it. A test world's host otherwise
/// serves `patina.rt.alloc` from a heap of its own, and the module's `HEAP`, which
/// `print.memory` reads, gives that heap's top instead; in a game the backend's
/// allocator moves it.
/// With the runtime's `alloc` linked in, the count is the one a game prints.
///
/// The fix is here, not in the interpreter: moving `HEAP` past what the test host
/// gives would turn on a list push's growth in place (a row goes after the rows
/// when the list ends at `HEAP`, lists.rs), which writes past `HEAP` while the
/// host's own heap pointer stays behind, so the host's next value would land on
/// the list.
fn with_alloc(mut c: patina_interp::front::Compiled) -> patina_interp::front::Compiled {
    c.module.functions.extend(
        patina_ir::runtime::functions()
            .into_iter()
            .filter(|f| f.name == patina_ir::runtime::ALLOC),
    );
    c
}

/// The lines `Book.fill(n)` prints, on a fresh world.
fn lines(c: &patina_interp::front::Compiled, n: i64) -> Vec<(u8, String)> {
    let mut w = World::new(c);
    // The world laid its frames out from its own heap; the module's allocator
    // starts past them, as a game's starts past what the host set up.
    w.m.globals[patina_ir::HEAP.0 as usize] = w.m.host.heap as i32;
    w.call("Book.fill", &[Val::I64(n)]).unwrap();
    assert_eq!(w.int("Book", "rows"), n);
    w.m.host.printed.clone()
}

#[test]
fn print_memory_is_accepted_as_a_statement() {
    let errors: Vec<_> = diagnostics(SRC)
        .into_iter()
        .filter(|d| d.is_error())
        .map(|d| (d.code, d.message))
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn the_count_grows_by_a_list_built_and_never_falls() {
    for (label, c) in [
        ("optimised", with_alloc(compile(SRC))),
        ("unoptimised", with_alloc(opt::without(|| compile(SRC)))),
    ] {
        for n in [0, 1, 100, 1000] {
            let printed = lines(&c, n);
            assert_eq!(printed.len(), 3, "{label}: {printed:?}");
            assert!(printed.iter().all(|(level, _)| *level == 0), "{printed:?}");
            let before = &printed[0].1;
            let after = &printed[1].1;
            assert!(before.starts_with(&format!("before {n}: ")), "{before}");
            assert!(after.starts_with(&format!("after {n}: ")), "{after}");
            // `print.memory()` writes the count alone.
            assert!(
                printed[2].1.starts_with(|c: char| c.is_ascii_digit()),
                "{printed:?}"
            );
            let (b, a, last) = (count(before), count(after), count(&printed[2].1));
            // An int takes eight bytes of a list's rows.
            assert!(a - b >= 8 * n, "{label}, {n} ints: {b} then {a}");
            // Nothing is freed during a run: the count never falls, so each is the
            // most the run has held when it is written.
            assert!(b >= 0 && a >= b && last >= a, "{label}: {b}, {a}, {last}");
        }
    }
}

#[test]
fn the_count_is_never_a_value() {
    for (src, why) in [
        (
            "actor A {\n    var used = 0\n    pub fn f() {\n        used = print.memory(\"x\")\n    }\n}\n",
            "into a var",
        ),
        (
            "actor A {\n    fn f() -> int {\n        return print.memory(\"x\")\n    }\n}\n",
            "as a result",
        ),
        (
            "actor A {\n    pub fn f() {\n        let n = print.memory()\n        print(\"{n}\")\n    }\n}\n",
            "into a let",
        ),
    ] {
        let errors = diagnostics(src)
            .into_iter()
            .filter(|d| d.is_error())
            .count();
        assert!(errors > 0, "`print.memory` {why} is refused:\n{src}");
    }
}

#[test]
fn print_memory_takes_one_string() {
    for src in [
        "actor A {\n    pub fn f() {\n        print.memory(\"a\", \"b\")\n    }\n}\n",
        "actor A {\n    pub fn f() {\n        print.memory(3)\n    }\n}\n",
        "actor A {\n    pub fn f() {\n        print.memory(words: \"a\")\n    }\n}\n",
    ] {
        let codes: Vec<_> = diagnostics(src)
            .into_iter()
            .filter(|d| d.is_error())
            .map(|d| d.code)
            .collect();
        assert!(!codes.is_empty(), "refused:\n{src}");
    }
    let codes: Vec<_> =
        diagnostics("actor A {\n    pub fn f() {\n        print.memory(\"a\", \"b\")\n    }\n}\n")
            .into_iter()
            .map(|d| d.code)
            .collect();
    assert_eq!(codes, ["P0221"]);
}
