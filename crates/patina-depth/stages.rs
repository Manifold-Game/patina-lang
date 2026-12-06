//! The stages of the compiler measured on one deep shape, shared by `depth-probe`
//! (`examples/depth-probe.rs`) and the test that holds every stage to its budget
//! (`tests/every_stage.rs`).
//!
//! Stages, each measured alone from what the one before made:
//! - `parse`: the parser, and dropping its tree;
//! - `check`: the parser, the items, the checker and the predicted pass (`typed`);
//! - `lower`: lowering every body, the optimiser, and the module it makes;
//! - `link`: the Manifold backend's link, whole (glue, the host rewrite, the wasm
//!   encoder, the component), when an engine is at hand;
//! - `drop`: dropping the typed and lowered bodies.

use std::sync::Arc;

use patina_depth::{Shape, on_measuring_stack, stack_used};
use patina_interp::front::{ASSETS, Compiled, Front};
use patina_manifold::{Backend, BodyRef, LinkInput};
use patina_sema::Assets;

/// The stages' names, in the order [`measure`] gives them.
pub const STAGES: [&str; 5] = ["parse", "check", "lower", "link", "drop"];

pub fn backend() -> Option<Arc<Backend>> {
    let engine = std::env::var_os("PATINA_MANIFOLD_ENGINE")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../engine")
        });
    if !engine.join("crates/manifold-wit/wit/host.json").exists() {
        return None;
    }
    let bundle = patina_host::HostBundle::read_manifold_checkout(&engine).ok()?;
    Some(Arc::new(Backend::new(bundle).ok()?))
}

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

fn link(backend: &Backend, c: &Compiled) -> usize {
    let persist = |_: &str| 1u16;
    let input = LinkInput {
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
        predictable: &Default::default(),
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
    let (linked, used) = stack_used(|| backend.link(&input).unwrap_or_else(|e| panic!("{e}")));
    assert!(!linked.component.is_empty());
    std::mem::forget(linked);
    used
}

/// One shape's stages: (levels, [parse, check, lower, link, drop]) in bytes, `link`
/// none with no backend.
pub fn measure(shape: Shape, backend: Option<Arc<Backend>>) -> (usize, [Option<usize>; 5]) {
    on_measuring_stack(move || {
        let (k, src) = shape.deepest();
        let assets = Assets::parse(ASSETS);
        let (tree, parse) = stack_used(|| patina_syntax::parse_file(&src));
        assert!(
            tree.errors.is_empty(),
            "{}: {:?}",
            shape.name,
            tree.errors.first()
        );
        let ((), parse_drop) = stack_used(|| drop(tree));
        let manifold = Front::new(
            patina_manifold::bindings::prelude_text(&["other".into()]),
            patina_manifold::bindings::surface(),
            std::sync::Arc::new(patina_manifold::dialect::ManifoldDialect),
        );
        let (front, check) = stack_used(|| manifold.typed(&src, &assets));
        assert!(
            front.diagnostics.iter().all(|d| !d.is_error()),
            "{}: {:?}",
            shape.name,
            front.diagnostics.first()
        );
        let (checked, lower) = stack_used(|| front.lower());
        let compiled = checked.compiled.expect("it compiles");
        let linked = backend.as_deref().map(|b| link(b, &compiled));
        let ((), dropped) = stack_used(|| drop(compiled));
        (
            k,
            [
                Some(parse.max(parse_drop)),
                Some(check),
                Some(lower),
                linked,
                Some(dropped),
            ],
        )
    })
}
