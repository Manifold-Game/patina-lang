//! The compiler's wasm build is linked with the stack every host gives the compiler
//! (`patina_syntax::COMPILER_STACK`, 16 MiB; docs/decisions.md, "Every host runs the
//! compiler on 16 MiB of stack"): wasm32's default is 1 MiB, and the stages are
//! measured against 16 (`crates/patina-depth`). The size is passed to the crate as
//! `PATINA_WEB_STACK`, which a test holds equal to `COMPILER_STACK`.

const STACK: u64 = 16 * 1024 * 1024;

fn main() {
    println!("cargo:rustc-env=PATINA_WEB_STACK={STACK}");
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32") {
        // Last on the line, so it outranks the target's own `-z stack-size`.
        println!("cargo:rustc-link-arg-cdylib=-zstack-size={STACK}");
    }
    println!("cargo:rerun-if-changed=build.rs");
}
