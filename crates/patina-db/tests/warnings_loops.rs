//! Two warnings about loops and ranges, beside the errors (round 5):
//!
//! - P0922: `0..xs.count` counts the count too, one past a list's last item. `..`
//!   keeps its end in, where Rust's `0..n` leaves it out; the fix writes `until`
//!   [T4; dec "The hover always says whether the end is included"].
//! - P0890: a `while` none of whose turns waits, beside P0821 (one that can't end)
//!   [M8; dec "The studio warns about a `while` that never waits"]. It is said only
//!   where a wait could stand.

mod review_sema_support;
use review_sema_support::{Out, Seen, probe};

/// The warnings a build gives, in order.
fn warned(o: &Out) -> Vec<Seen> {
    let text = |f: &str| o.db.file(f).unwrap_or("").to_string();
    o.build
        .diagnostics
        .iter()
        .filter(|d| !d.is_error())
        .map(|d| {
            let t = text(&d.file);
            Seen {
                file: d.file.clone(),
                line: patina_syntax::LineIndex::new(&t)
                    .line_col(d.range.start)
                    .line,
                token: t
                    .get(d.range.start as usize..d.range.end as usize)
                    .unwrap_or("")
                    .to_string(),
                code: d.code,
                message: d.message.clone(),
                help: d.help.clone().unwrap_or_default(),
                fix: d.fixes.first().map(|f| f.title.clone()).unwrap_or_default(),
            }
        })
        .collect()
}

fn codes_at(o: &Out, code: &str) -> Vec<(u32, String)> {
    warned(o)
        .into_iter()
        .filter(|w| w.code == code)
        .map(|w| (w.line, w.token))
        .collect()
}

/// The fix of the first warning with `code`, applied to its file.
fn fixed(o: &Out, code: &str) -> String {
    let d = o
        .build
        .diagnostics
        .iter()
        .find(|d| d.code == code)
        .expect("the warning");
    let mut out = o.db.file(&d.file).unwrap().to_string();
    for e in d.fixes[0].edits.iter().rev() {
        out.replace_range(e.range.start as usize..e.range.end as usize, &e.insert);
    }
    out
}

/// `0..xs.count` is warned about wherever a range is written: after `for`, in `in`,
/// in a local, in `random(in:)`. The fix writes `until`, and what it writes builds
/// with no warning.
#[test]
fn zero_to_a_lists_count_is_warned_about_with_until_as_its_fix() {
    let src = "component Rows {
    var names: [string] = []
    var n = 0
    on use(other) {
        for i in 0..names.count { n += i }
        if n in 0..names.count { n += 1 }
        let r = 0..names.count step 2
        for i in r { n += i }
        n += random(in: 0..names.count)
    }
}
";
    let Some(o) = probe(src) else { return };
    o.clean();
    assert_eq!(
        codes_at(&o, "P0922"),
        [
            (5, "0..names.count".to_string()),
            (6, "0..names.count".to_string()),
            (7, "0..names.count".to_string()),
            (9, "0..names.count".to_string()),
        ]
    );
    let w = warned(&o).into_iter().find(|w| w.code == "P0922").unwrap();
    assert_eq!(
        w.message,
        "`0..names.count` counts `names.count` too, one past the last item"
    );
    assert_eq!(
        w.help,
        "`..` keeps its end in. A list's places go from 0 up to one less than its count: `0 until names.count`"
    );
    assert_eq!(w.fix, "Write 0 until names.count");
    let once = fixed(&o, "P0922");
    assert!(
        once.contains("for i in 0 until names.count { n += i }"),
        "{once}"
    );
    let all = src.replace("0..names.count", "0 until names.count");
    let Some(o) = probe(&all) else { return };
    o.clean();
    assert_eq!(codes_at(&o, "P0922"), []);
}

/// What is not that mistake is left alone: `1..xs.count` (counting from one), an
/// end one less than the count, a count of things in the world, a number written
/// out, and `until`.
#[test]
fn other_ranges_to_a_count_are_left_alone() {
    let Some(o) = probe(
        "component Rows {
    var names: [string] = []
    var n = 0
    on use(other) {
        for i in 1..names.count { n += i }
        for i in 0..names.count - 1 { n += i }
        for i in 0..world.count(Lib) { n += i }
        for i in 0..3 { n += i }
        for i in 0 until names.count { n += i }
    }
}
",
    ) else {
        return;
    };
    o.clean();
    assert_eq!(codes_at(&o, "P0922"), []);
}

/// A `while` none of whose turns waits is warned about at its `while`, in a
/// component's function, handler and timer alike; one that waits, or calls a
/// function that waits, is not. One that can't end is P0821 alone.
#[test]
fn a_while_that_never_waits_is_warned_about() {
    let Some(o) = probe(
        "component Waves {
    needs lib: Lib
    var lives = 3
    var n = 0
    fn counts() {
        var i = 0
        while i < 10 { i += 1 }
        while lives > 0 { lives -= 1 }
    }
    on use(other) {
        while n < 5 { n += 1 }
    }
    fn pauses() {
        while lives > 0 { wait 1s }
        while lives > 0 { lib.slow() }
        while lives > 0 {
            if n > 2 { n = lib.slow_n(n) }
            lives -= 1
        }
    }
}
",
    ) else {
        return;
    };
    o.clean();
    assert_eq!(
        codes_at(&o, "P0890"),
        [
            (7, "while".to_string()),
            (8, "while".to_string()),
            (11, "while".to_string()),
        ]
    );
    let w = warned(&o).into_iter().find(|w| w.code == "P0890").unwrap();
    assert_eq!(
        w.message,
        "this loop never waits, so all its turns run in one tick"
    );
    assert_eq!(
        w.help,
        "to wait for something to happen, use `wait until`, or `wait` inside the loop; to count, use `for i in a..b`"
    );
    let Some(o) = probe(
        "component Waves {
    var n = 0
    fn a() {
        while true { n += 1 }
    }
}
",
    ) else {
        return;
    };
    assert_eq!(o.codes(), ["P0821"]);
    assert_eq!(codes_at(&o, "P0890"), []);
}

/// Where no wait could stand, a loop that doesn't wait is no mistake: a struct's
/// function, one at the top of a file, a function that can fail and a `defer`.
#[test]
fn a_while_where_nothing_could_wait_is_left_alone() {
    let Some(o) = probe(
        "struct Stack {
    n: int
    fn depth() -> int {
        var i = 0
        while i < n { i += 1 }
        return i
    }
}

fn halve(x: int) -> int {
    var y = x
    while y > 1 { y = y div 2 }
    return y
}

component Waves {
    var n = 0
    fn checked(x: int) -> int fails Oops {
        var y = x
        while y > 1 { y = y div 2 }
        if y < 0 { fail .bad }
        return y
    }
    on use(other) {
        defer {
            var i = 0
            while i < 3 { i += 1 }
        }
        n += 1
    }
}
",
    ) else {
        return;
    };
    o.clean();
    assert_eq!(codes_at(&o, "P0890"), []);
}
