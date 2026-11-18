//! What tools/cargo-mod's build script gives the `sdk` module this crate compiles:
//! the engine commit (`CARGO_MOD_ENGINE_REV`), read from the linked engine checkout.

fn main() {
    let engine = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../engine");
    let rev = std::process::Command::new("git")
        .arg("-C")
        .arg(&engine)
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    println!("cargo:rustc-env=CARGO_MOD_ENGINE_REV={rev}");
}
