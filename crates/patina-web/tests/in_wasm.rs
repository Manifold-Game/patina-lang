//! The compiler's wasm build in a wasm runtime (docs/decisions.md, "Every host runs
//! the compiler on 16 MiB of stack"): built for `wasm32-unknown-unknown` as a host
//! gets it, linked with the compiler's stack, and run in node (V8, the runtime a
//! browser has) by `tools/web/compile.mjs`, which builds a mod with it. The component
//! it gives is byte for byte the native build's.
//!
//! The test builds the module itself (`cargo build -p patina-web --target
//! wasm32-unknown-unknown`, in `target/wasm-web`) and needs node: without
//! node it fails; `PATINA_SKIP_NODE_TESTS=1` skips it, saying so.

mod support;

use std::path::{Path, PathBuf};
use std::process::Command;

use patina_web::{Response, compile};

/// The module, built for wasm32 in `wasm-web` beside the target folder's own builds:
/// a folder of its own, as `tools/web/build.sh` builds it, so the build never waits
/// on the lock of the build that runs this test.
fn build_module() -> PathBuf {
    let target = support::target_dir().join("wasm-web");
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let built = Command::new(env!("CARGO"))
        .current_dir(&root)
        .args([
            "build",
            "-p",
            "patina-web",
            "--lib",
            "--target",
            "wasm32-unknown-unknown",
        ])
        .env("CARGO_TARGET_DIR", &target)
        .output()
        .expect("cargo runs");
    assert!(
        built.status.success(),
        "the wasm build failed:\n{}",
        String::from_utf8_lossy(&built.stderr)
    );
    target.join("wasm32-unknown-unknown/debug/patina_web.wasm")
}

/// The initial value of the module's stack pointer (`__stack_pointer`, its first
/// global, mutable): with the stack laid out first, as Rust's wasm32 targets link,
/// the stack's size.
fn stack_pointer(wasm: &[u8]) -> (Option<String>, i64) {
    let mut first = None;
    let mut name = None;
    for payload in wasmparser::Parser::new(0).parse_all(wasm) {
        match payload.expect("a module") {
            wasmparser::Payload::GlobalSection(globals) => {
                for g in globals {
                    let g = g.unwrap();
                    if first.is_none()
                        && g.ty.mutable
                        && g.ty.content_type == wasmparser::ValType::I32
                    {
                        let mut ops = g.init_expr.get_operators_reader();
                        if let Ok(wasmparser::Operator::I32Const { value }) = ops.read() {
                            first = Some(i64::from(value));
                        }
                    }
                }
            }
            wasmparser::Payload::CustomSection(c) => {
                if let wasmparser::KnownCustom::Name(names) = c.as_known() {
                    for n in names {
                        if let Ok(wasmparser::Name::Global(map)) = n {
                            for naming in map {
                                let naming = naming.unwrap();
                                if naming.index == 0 {
                                    name = Some(naming.name.to_string());
                                }
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    (
        name,
        first.expect("a mutable i32 global: the stack pointer"),
    )
}

fn node(script: &Path, args: &[&Path]) -> Option<std::process::Output> {
    match Command::new("node").arg(script).args(args).output() {
        Ok(out) => Some(out),
        Err(e) if std::env::var_os("PATINA_SKIP_NODE_TESTS").is_some_and(|v| v == "1") => {
            eprintln!("PATINA_SKIP_NODE_TESTS=1: skipped, nothing checked (node: {e})");
            None
        }
        Err(e) => panic!(
            "node didn't run ({e}): this test runs the compiler's wasm build in it; install \
             Node, or set PATINA_SKIP_NODE_TESTS=1 to skip it"
        ),
    }
}

#[test]
fn the_compilers_wasm_build_has_its_stack_and_builds_a_mod_in_a_wasm_runtime() {
    let Some(engine) = support::engine() else {
        return;
    };
    let module = build_module();
    let wasm = std::fs::read(&module).unwrap();

    // Linked with the compiler's stack, laid out first: the stack pointer starts at
    // its top, 16 MiB up.
    let (name, sp) = stack_pointer(&wasm);
    assert_eq!(name.as_deref(), Some("__stack_pointer"));
    assert_eq!(sp, patina_syntax::COMPILER_STACK as i64, "the linked stack");

    // A host's request, built in node.
    let request = support::request(&engine);
    let tmp = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("patina-web");
    std::fs::create_dir_all(&tmp).unwrap();
    let (req, resp) = (tmp.join("request.json"), tmp.join("response.json"));
    std::fs::write(&req, request.to_json()).unwrap();
    let _ = std::fs::remove_file(&resp);
    let script = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/web/compile.mjs");
    let Some(out) = node(
        &script,
        &[
            &module,
            Path::new("--request"),
            &req,
            Path::new("--response"),
            &resp,
        ],
    ) else {
        return;
    };
    assert!(
        out.status.success(),
        "node: {}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let in_wasm = Response::from_json(&std::fs::read_to_string(&resp).unwrap()).unwrap();
    assert!(in_wasm.built, "{in_wasm:#?}");
    assert!(
        in_wasm
            .summary
            .starts_with("patina: built web-probe in 0 ms"),
        "no clock in the wasm build: {}",
        in_wasm.summary
    );

    // The same component the compiler gives natively.
    let native = compile(&request);
    assert!(native.built);
    let component = in_wasm.component.expect("a component");
    assert_eq!(Some(&component), native.component.as_ref());
    assert!(
        component.starts_with(b"\0asm\x0d\x00\x01\x00"),
        "a component"
    );
}
