//! A decided rule of "Networking and UI" (docs/decisions.md), built by the driver as
//! `patina build --with` builds a mod on base packs:
//!
//! - an input context is checked at the build against the `id`s of the mod's and its
//!   dependencies' `data/declarations/contexts.ron` (P0601): a dependency's context
//!   is known, one nothing declares is not.

mod review_driver_support;

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use patina::disk::MemDisk;
use patina::driver::{FixedHost, Session};
use review_driver_support::{backend, base_with, copy_mod};

const MANIFEST: &str = "[package]
id = \"game\"
name = \"game\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"game-module\"
wasm = \"game.component.wasm\"
data_format = 1

[deps]
base-guns = \"^0.1\"

[runtime]
memory = \"scratch\"
";

const AIM: &str = "client component Aim {
    on frame {
        if !me.input.in(@base:weapon) {
            me.input.enter(@base:weapon)
        }
    }
}
";

/// `@base:weapon` is declared by base-guns' `contexts.ron`, so a mod that depends on
/// base-guns names it; a context no `contexts.ron` declares is P0601 [tier 1].
#[test]
fn a_context_a_dependency_declares_is_known() {
    let Some(backend) = backend() else { return };
    let build = |aim: &str| {
        let disk = Rc::new(MemDisk::new());
        disk.put("game/mod.toml", MANIFEST);
        disk.put("game/scripts/aim.pta", aim);
        let mut with = Vec::new();
        for pack in base_with(&["base-guns"]) {
            copy_mod(&disk, &pack, &format!("with/{pack}"));
            with.push(PathBuf::from(format!("with/{pack}")));
        }
        let host = Rc::new(FixedHost::new(Arc::clone(&backend)));
        let mut s =
            Session::open(disk as _, host as _, Path::new("game"), &with).expect("the mod opens");
        s.build(false, false).expect("it runs")
    };
    let out = build(AIM);
    assert!(out.built, "{:#?}", out.diagnostics);
    let out = build(&AIM.replace("@base:weapon", "@base:no_such_context"));
    assert!(!out.built);
    let codes: Vec<&str> = out
        .raw
        .iter()
        .filter(|d| d.is_error())
        .map(|d| d.code)
        .collect();
    assert!(
        codes.iter().all(|c| *c == "P0601") && !codes.is_empty(),
        "{codes:?}"
    );
}
