//! The deepest code the language allows, and how much stack each stage of the compiler
//! spends on it (`specs/compiler-depth.md`).
//!
//! Code may nest [`MAX_NESTING`] levels (decided 2026-11-11), so every stage that
//! walks a tree by recursion goes at most that deep, and the stack it needs is the
//! levels times what a level costs it. [`stack_used`] measures that: it paints the
//! stack below its own frame, runs the stage, and finds the deepest byte the stage
//! changed. A stage that goes deeper than it should is a number in a failing test, not
//! a crashed process. [`SHAPES`] are the deep shapes the stages' depth tests share,
//! each at the deepest the parser takes ([`Shape::deepest`]).
//!
//! On a native target the measuring runs on a thread of its own with [`MEASURE_STACK`]
//! bytes; on wasm32 on the program's own stack, which the link sizes
//! (`-C link-arg=-zstack-size=…`); `depth-probe` does both.

pub use patina_syntax::{COMPILER_STACK, MAX_NESTING, STAGE_STACK};

/// How far below its own frame [`stack_used`] paints: what it can measure at most,
/// twice the stack every host gives the compiler.
pub const MEASURE_ROOM: usize = 2 * patina_syntax::COMPILER_STACK;

/// The stack the measuring thread has: room for [`MEASURE_ROOM`] and the frames above.
/// A wasm build that measures is linked with it (`-zstack-size=50331648`).
pub const MEASURE_STACK: usize = MEASURE_ROOM + patina_syntax::COMPILER_STACK;

/// What the stack below the measuring frame is painted with.
const PAINT: u64 = 0xA5A5_5A5A_C3C3_3C3C;

/// What [`stack_used`] leaves alone just below its own frame: its painting and
/// scanning run there.
const SPARE: usize = 16 * 1024;

/// Paints `[lo, hi)` from the top down, the order a growing stack touches it. Windows
/// commits a thread's stack a page at a time, as the guard page just below the part in
/// use is touched: a first write at the bottom of the measured room lands on a page
/// reserved but not committed, and is an access violation (`every_stage` on Windows,
/// 2026-11-21). Linux maps the whole stack, so either order works there.
#[inline(never)]
fn paint(lo: usize, hi: usize) {
    let bottom = lo & !7;
    let mut a = (hi - 8) & !7;
    loop {
        // SAFETY: `[lo, hi)` is stack below every live frame (see `stack_used`).
        unsafe { (a as *mut u64).write_volatile(PAINT) };
        if a < bottom + 8 {
            break;
        }
        a -= 8;
    }
}

#[inline(never)]
fn lowest_changed(lo: usize, hi: usize) -> usize {
    let mut a = lo & !7;
    while a + 8 <= hi {
        // SAFETY: as in `paint`.
        if unsafe { (a as *const u64).read_volatile() } != PAINT {
            return a;
        }
        a += 8;
    }
    hi
}

/// Run `f`, and the most stack it used, in bytes below this call: everything `f`
/// called, at its deepest. Must run where [`MEASURE_ROOM`] bytes of stack are below
/// it: on [`on_measuring_stack`].
#[inline(never)]
pub fn stack_used<R>(f: impl FnOnce() -> R) -> (R, usize) {
    let marker = 0u8;
    let top = std::hint::black_box(&marker) as *const u8 as usize;
    let (lo, hi) = (top - MEASURE_ROOM, top - SPARE);
    paint(lo, hi);
    let r = f();
    let low = lowest_changed(lo, hi);
    assert!(low > lo, "the stage used all {MEASURE_ROOM} bytes measured");
    (r, top - low)
}

/// Run `f` where [`stack_used`] can measure: natively a thread of [`MEASURE_STACK`]
/// bytes; on wasm32 the program's own stack, which must be linked with at least that
/// much below the data (the layout rustc gives wasm, its stack first).
pub fn on_measuring_stack<R: Send + 'static>(f: impl FnOnce() -> R + Send + 'static) -> R {
    #[cfg(target_family = "wasm")]
    {
        static DATA: u8 = 0;
        let marker = 0u8;
        let here = std::hint::black_box(&marker) as *const u8 as usize;
        let data = std::hint::black_box(&DATA) as *const u8 as usize;
        assert!(
            data > here && here > MEASURE_ROOM + SPARE + 64 * 1024,
            "link with the stack first and at least {} bytes: -C link-arg=-zstack-size=…",
            MEASURE_STACK
        );
        f()
    }
    #[cfg(not(target_family = "wasm"))]
    {
        std::thread::Builder::new()
            .name("depth".into())
            .stack_size(MEASURE_STACK)
            .spawn(f)
            .expect("a thread to measure on")
            .join()
            .expect("the measured stage")
    }
}

/// One deep shape: a body that nests `k` times.
#[derive(Clone, Copy)]
pub struct Shape {
    pub name: &'static str,
    /// Whether the body is a function that waits (its frames are kept across the
    /// wait, and lowering makes it a state machine).
    pub waits: bool,
    pub body: fn(usize) -> String,
}

/// What a host's script wraps a shape's code in: the declaration kind whose unit holds
/// the code (`actor` on the toy host) and the handler that starts it (`on start`).
/// Shapes are written in the core's words; only their wrapping is the host's.
#[derive(Clone, Copy, Debug)]
pub struct Around {
    /// The declaration word of a unit with vars and functions.
    pub kind: &'static str,
    /// A handler of that kind, header and all, that runs with no values to read.
    pub handler: &'static str,
}

/// The toy host's wrapping (`hosts/toy`): an `actor` and its `on start`.
pub const TOY: Around = Around {
    kind: "actor",
    handler: "on start",
};

/// A unit of `host`'s kind around `body`: what the shapes read and call.
pub fn unit(body: &str, waits: bool, host: Around) -> String {
    let (go, start) = if waits {
        (
            format!(
                "    fn go() {{
        {body}
    }}
"
            ),
            "running = start go()".to_string(),
        )
    } else {
        (String::new(), body.to_string())
    };
    let Around { kind, handler } = host;
    format!(
        "enum Phase {{ a, b }}
struct P {{
    a: int
    fn plus(x: int) -> int {{ return a + x }}
}}
{kind} Deep {{
    var n = 0
    var phase = Phase.a
    var flag = false
    var running: Task? = none
    fn id(x: int) -> int {{ return x }}
{go}    {handler} {{
        {start}
    }}
}}
"
    )
}

impl Shape {
    /// The unit with this shape nested `k` times, wrapped as `host` wraps code.
    pub fn source(&self, k: usize, host: Around) -> String {
        unit(&(self.body)(k), self.waits, host)
    }

    /// The most times the parser takes the shape, and the unit: as deep as the
    /// language allows this shape to go.
    pub fn deepest(&self, host: Around) -> (usize, String) {
        let fits = |k: usize| {
            patina_syntax::parse_file(&self.source(k, host))
                .errors
                .is_empty()
        };
        let (mut lo, mut hi) = (1, MAX_NESTING);
        assert!(fits(lo), "{}", self.name);
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            if fits(mid) {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        (lo, self.source(lo, host))
    }
}

fn sum(k: usize) -> String {
    format!("n = {}", vec!["n"; k].join(" + "))
}

/// The deep shapes: every kind of nesting the stages recurse on, with and without a
/// wait at the bottom.
pub const SHAPES: &[Shape] = &[
    Shape {
        name: "a sum",
        waits: false,
        body: sum,
    },
    Shape {
        name: "`&&` clauses",
        waits: false,
        body: |k| format!("if {} {{ n = 1 }}", vec!["n > 0"; k].join(" && ")),
    },
    Shape {
        name: "parentheses",
        waits: false,
        body: |k| format!("n = {}n{}", "(".repeat(k), ")".repeat(k)),
    },
    Shape {
        name: "a sum nested to the right",
        waits: false,
        body: |k| format!("n = {}n{}", "n + (".repeat(k), ")".repeat(k)),
    },
    Shape {
        name: "nested calls",
        waits: false,
        body: |k| format!("n = {}n{}", "id(".repeat(k), ")".repeat(k)),
    },
    Shape {
        name: "`!` repeated",
        waits: false,
        body: |k| format!("flag = {}flag", "!".repeat(k)),
    },
    Shape {
        name: "an `else if` chain",
        waits: false,
        body: |k| {
            let mut s = String::from("if n == 0 { n = 1 }");
            for i in 1..k {
                s.push_str(&format!(" else if n == {i} {{ n = 1 }}"));
            }
            s
        },
    },
    Shape {
        name: "nested `if`",
        waits: false,
        body: |k| format!("{}n = 1{}", "if n > 0 { ".repeat(k), " }".repeat(k)),
    },
    Shape {
        name: "nested `if` values",
        waits: false,
        body: |k| {
            format!(
                "n = {}1{}",
                "(if n > 0 { ".repeat(k),
                " } else { 0 })".repeat(k)
            )
        },
    },
    Shape {
        name: "nested `match` values",
        waits: false,
        body: |k| {
            format!(
                "n = {}1{}",
                "match phase { .a => ".repeat(k),
                "\n else => 0 }".repeat(k)
            )
        },
    },
    Shape {
        name: "nested `match` blocks",
        waits: false,
        body: |k| {
            format!(
                "{}n = 1{}",
                "match phase { .a => { ".repeat(k),
                " }\n else => {} }".repeat(k)
            )
        },
    },
    Shape {
        name: "nested struct literals",
        waits: false,
        body: |k| format!("n = {}n{}", "id(P(a: ".repeat(k), ").a)".repeat(k)),
    },
    Shape {
        name: "nested calls on a struct",
        waits: false,
        body: |k| format!("n = {}n{}", "P(a: 1).plus(".repeat(k), ")".repeat(k)),
    },
    Shape {
        name: "nested `if let`",
        waits: false,
        body: |k| {
            format!(
                "let m: int? = 1\n        {}n = x{}",
                "if let x = m { ".repeat(k),
                " }".repeat(k)
            )
        },
    },
    Shape {
        name: "nested `while`",
        waits: false,
        body: |k| format!("{}n = 1{}", "while n > 0 { ".repeat(k), " }".repeat(k)),
    },
    Shape {
        name: "nested `defer`",
        waits: false,
        body: |k| format!("{}n = 1{}", "defer { ".repeat(k), " }".repeat(k)),
    },
    Shape {
        name: "text in text",
        waits: false,
        body: |k| {
            format!(
                "let t = {}n{}\n        n = 0",
                "\"{".repeat(k),
                "}\"".repeat(k)
            )
        },
    },
    Shape {
        name: "a sum, waiting",
        waits: true,
        body: |k| format!("{}\n        wait 1s", sum(k)),
    },
    Shape {
        name: "nested `if`, waiting",
        waits: true,
        body: |k| format!("{}wait 1s{}", "if n > 0 { ".repeat(k), " }".repeat(k)),
    },
    Shape {
        name: "nested `while`, waiting",
        waits: true,
        body: |k| format!("{}wait 1s{}", "while n > 0 { ".repeat(k), " }".repeat(k)),
    },
    Shape {
        name: "nested `for`, waiting",
        waits: true,
        body: |k| {
            format!(
                "{}wait 1s{}",
                "for i in [n, 2] { ".repeat(k),
                " }".repeat(k)
            )
        },
    },
    Shape {
        name: "nested `match` blocks, waiting",
        waits: true,
        body: |k| {
            format!(
                "{}wait 1s{}",
                "match phase { .a => { ".repeat(k),
                " }\n else => {} }".repeat(k)
            )
        },
    },
    Shape {
        name: "nested races",
        waits: true,
        body: |k| {
            format!(
                "{}wait 1s{}",
                "wait first { 1s => { ".repeat(k),
                " }\n 2s => {} }".repeat(k)
            )
        },
    },
    Shape {
        name: "nested `if let`, waiting",
        waits: true,
        body: |k| {
            format!(
                "let m: int? = 1\n        {}wait 1s{}",
                "if let x = m { ".repeat(k),
                " }".repeat(k)
            )
        },
    },
];
