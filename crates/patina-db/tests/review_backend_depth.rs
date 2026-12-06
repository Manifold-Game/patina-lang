//! Call K for the backend: code nested as deep as the parser allows links on a
//! stage's share of the compiler's stack (`STAGE_STACK`, 4 MiB; 1 MiB until 2026-11-21)
//! in a debug build.
//!
//! Generated code nests up to three instructions a source level (a waiting loop is
//! an `If` in a `Block` in a `Loop`), about 770 deep at 256 levels, and the
//! backend's own passes recurse over it: the host rewrite, the walks that look for
//! calls, the wasm encoder and its line table. The front end and lowering run on a
//! large stack here (they have their own tests); what runs on [`STACK`] bytes is
//! `Backend::link`, whole: glue, declarations, assembling the module and making
//! the component. A regression is a stack overflow, which ends the test process, so
//! this file is its own test binary.
//!
//! `PATINA_DEPTH_STACK_KB=<n>` runs it on another stack, to measure; the numbers
//! are in the report of the 2026-11-11 review (`specs/pt-backend.report.md`).
//! Fails without an engine.

mod review_backend_support;

use std::sync::Arc;

use patina_interp::front::{ASSETS, Compiled};
use patina_manifold::{Backend, BodyRef, LinkInput};
use patina_sema::Assets;
use patina_syntax::MAX_NESTING;
use review_backend_support::backend;

/// The stack linking must fit in: a quarter of the stack every host gives the compiler
/// (`patina_syntax::STAGE_STACK`, 4 MiB; 1 MiB until
/// 2026-11-21, `specs/compiler-depth.md`).
const STACK: usize = patina_syntax::STAGE_STACK;

/// How these tests assemble: as Manifold's backend does, with the producer `test`.
const TEST_ASSEMBLY: patina_wasm::AssembleOptions<'static> = patina_wasm::AssembleOptions {
    producer: "test",
    debug_section: patina_manifold::DEBUG_SECTION,
};

/// How deep the shapes nest: just under [`MAX_NESTING`], leaving the levels a body
/// and a statement already use.
const DEEP: usize = MAX_NESTING - 8;

fn component(body: &str, waits: bool) -> String {
    let (go, start) = if waits {
        (
            format!("    fn go() {{\n        {body}\n    }}\n"),
            "running = start go()".to_string(),
        )
    } else {
        (String::new(), body.to_string())
    };
    format!(
        "enum Phase {{ a, b }}
component Deep {{
    sync var n = 0
    var phase = Phase.a
    var running: Task? = none
{go}    on use(other) {{
        {start}
    }}
}}
"
    )
}

fn stack() -> usize {
    std::env::var("PATINA_DEPTH_STACK_KB")
        .ok()
        .and_then(|kb| kb.parse::<usize>().ok())
        .map_or(STACK, |kb| kb * 1024)
}

/// Which body of its component `qualified` is.
fn body_ref(c: &Compiled, component: usize, qualified: &str) -> BodyRef {
    let sig = &c.components[component];
    if let Some(i) = sig.handlers.iter().position(|h| h.qualified == qualified) {
        return BodyRef::Handler(i);
    }
    let i = sig
        .fns
        .iter()
        .position(|f| f.qualified == qualified)
        .unwrap_or_else(|| panic!("no body `{qualified}`"));
    BodyRef::Fn(i)
}

fn linked_pir(backend: &Backend, c: &Compiled) -> patina_ir::Module {
    let persist = |_: &str| 1u16;
    let input = LinkInput {
        predictable: &Default::default(),
        mod_id: "game",
        key_ns: "game",
        files: c.module.files.clone(),
        components: &c.components,
        bodies: c
            .bodies
            .iter()
            .map(|b| {
                (
                    b.component,
                    body_ref(c, b.component, &b.qualified),
                    &b.lowered,
                )
            })
            .collect(),
        persist: &persist,
        drafts: &[],
        ledger: &Default::default(),
        uses: &[],
        manifest: None,
        amounts: &[],
        amount_owners: &[],
        foreign: &[],
        prelude: &c.prelude,
        effects: Vec::new(),
        access: Default::default(),
        wide_things: false,
        settings_read: Default::default(),
        realm_listed: Default::default(),
        memory_types: Default::default(),
        data_texts: &[],
        data: &Default::default(),
    };
    backend.link(&input).unwrap_or_else(|e| panic!("{e}")).pir
}

fn link(backend: &Backend, c: &Compiled) {
    let persist = |_: &str| 1u16;
    let input = LinkInput {
        predictable: &Default::default(),
        mod_id: "game",
        key_ns: "game",
        files: c.module.files.clone(),
        components: &c.components,
        bodies: c
            .bodies
            .iter()
            .map(|b| {
                (
                    b.component,
                    body_ref(c, b.component, &b.qualified),
                    &b.lowered,
                )
            })
            .collect(),
        persist: &persist,
        drafts: &[],
        ledger: &Default::default(),
        uses: &[],
        manifest: None,
        amounts: &[],
        amount_owners: &[],
        foreign: &[],
        prelude: &c.prelude,
        effects: Vec::new(),
        access: Default::default(),
        wide_things: false,
        settings_read: Default::default(),
        realm_listed: Default::default(),
        memory_types: Default::default(),
        data_texts: &[],
        data: &Default::default(),
    };
    let linked = backend.link(&input).unwrap_or_else(|e| panic!("{e}"));
    assert!(!linked.component.is_empty());
    // Measuring the link: dropping what it made is not it.
    std::mem::forget(linked);
}

/// Check and lower `src` on a large stack, then link it on the small one.
fn links(name: &str, src: String) {
    let Some(backend) = backend() else { return };
    let front = std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(move || {
            let c = manifold_front().check_with(&src, &Assets::parse(ASSETS));
            c.compiled
                .unwrap_or_else(|| panic!("{:?}", c.diagnostics.first()))
        })
        .expect("a thread")
        .join()
        .unwrap_or_else(|_| panic!("{name}: the front end"));
    let backend: Arc<Backend> = backend;
    let name = name.to_string();
    // `PATINA_DEPTH_ONLY=assemble` measures the wasm encoder alone: the module is
    // linked on a large stack first.
    if std::env::var("PATINA_DEPTH_ONLY").as_deref() == Ok("assemble") {
        let pir = std::thread::Builder::new()
            .stack_size(64 * 1024 * 1024)
            .spawn(move || {
                let pir = linked_pir(&backend, &front);
                std::mem::forget(front);
                pir
            })
            .expect("a thread")
            .join()
            .expect("the link");
        std::thread::Builder::new()
            .stack_size(stack())
            .spawn(move || {
                let core = patina_wasm::assemble(&pir, &TEST_ASSEMBLY).expect("it assembles");
                assert!(!core.bytes.is_empty());
                std::mem::forget(pir);
            })
            .expect("a thread")
            .join()
            .unwrap_or_else(|_| panic!("{name}: assembling fits its stack"));
        return;
    }
    std::thread::Builder::new()
        .stack_size(stack())
        .spawn(move || {
            link(&backend, &front);
            // The lowered bodies are the front end's to drop, on its own stack.
            std::mem::forget(front);
        })
        .expect("a thread")
        .join()
        .unwrap_or_else(|_| panic!("{name}: linking fits its stack"));
}

/// `levels` blocks, each opened by `open` on a line of its own, around `inner`.
fn nested(open: &str, levels: usize, inner: &str) -> String {
    format!(
        "{}{inner}
{}",
        format!(
            "{open}
"
        )
        .repeat(levels),
        "}
"
        .repeat(levels)
    )
}

#[test]
fn nested_ifs() {
    links(
        "if",
        component(&nested("if n >= 0 {", DEEP, "n += 1"), false),
    );
}

#[test]
fn nested_loops() {
    links(
        "while",
        component(
            &nested(
                "while n < 3 {
n += 1",
                DEEP,
                "n += 1",
            ),
            false,
        ),
    );
}

#[test]
fn nested_matches() {
    links(
        "match",
        component(
            &format!(
                "{}n += 1
{}",
                "match phase {
.a => { n += 1 }
.b => {
"
                .repeat(DEEP / 2),
                "}
}
"
                .repeat(DEEP / 2)
            ),
            false,
        ),
    );
}

#[test]
fn nested_ifs_in_a_function_that_waits() {
    links(
        "if, waiting",
        component(
            &nested(
                "if n >= 0 {
wait 1s",
                DEEP,
                "n += 1",
            ),
            true,
        ),
    );
}

#[test]
fn nested_loops_in_a_function_that_waits() {
    links(
        "while, waiting",
        component(
            &nested(
                "while n < 3 {
wait 1s",
                DEEP,
                "n += 1",
            ),
            true,
        ),
    );
}

#[test]
fn a_sum_of_many_terms() {
    links(
        "sum",
        component(&format!("n = {}", vec!["n"; DEEP].join(" + ")), false),
    );
}

/// The interpreter's front end over Manifold's prelude with no host's fail codes
/// (`Fail`'s one case `other`).
fn manifold_front() -> patina_interp::front::Front {
    patina_interp::front::Front::new(
        patina_manifold::bindings::prelude_text(&["other".into()]),
        patina_manifold::bindings::surface(),
        std::sync::Arc::new(patina_manifold::dialect::ManifoldDialect),
    )
}
