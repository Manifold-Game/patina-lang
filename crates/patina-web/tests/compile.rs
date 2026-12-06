//! The compiler's wasm build, run natively: a request (a mod folder and a host
//! bundle, as files) builds exactly what `patina build` builds from the same folder,
//! and the module is linked with the compiler's stack. `in_wasm.rs` runs the same
//! request in a wasm runtime.

mod support;

use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use patina::disk::{Disk, MemDisk};
use patina::driver::{FixedHost, Session};
use patina_host::HostBundle;
use patina_manifold::Backend;
use patina_web::{Request, Response, compile, compile_json, host_from_files};

#[test]
fn the_module_is_linked_with_the_compilers_stack() {
    assert_eq!(patina_web::LINKED_STACK, patina_syntax::COMPILER_STACK);
    assert_eq!(patina_web::LINKED_STACK, 16 * 1024 * 1024);
}

#[test]
fn the_host_bundle_read_from_a_requests_files_is_the_checkouts() {
    let Some(engine) = support::engine() else {
        return;
    };
    let files = patina_web::sdk_files(&engine, "sdk").unwrap();
    let from_files = host_from_files(&files, "sdk").unwrap();
    let native = HostBundle::read_manifold_checkout(&engine).unwrap();
    assert_eq!(from_files.digest, native.digest);
    assert_eq!(from_files.wit, native.wit);
    assert_eq!(from_files.engine_content, native.engine_content);
    assert_eq!(from_files.signatures, native.signatures);
}

#[test]
fn a_request_builds_what_patina_build_builds_from_the_same_folder() {
    let Some(engine) = support::engine() else {
        return;
    };
    let request = support::request(&engine);
    let response = compile(&request);
    assert!(response.built, "{response:#?}");
    assert_eq!(response.errors, 0);
    assert!(
        response.summary.starts_with("patina: built web-probe in "),
        "{}",
        response.summary
    );
    let component = response.component.clone().expect("a component");

    // The command line's own build of the same folder.
    let disk = Rc::new(MemDisk::new());
    disk.put("mod/mod.toml", support::MOD_TOML);
    disk.put("mod/scripts/main.pta", support::MAIN);
    let bundle = HostBundle::read_manifold_checkout(&engine).unwrap();
    let host = Rc::new(FixedHost::new(Arc::new(Backend::new(bundle).unwrap())));
    let mut session =
        Session::open(disk as Rc<dyn Disk>, host as _, Path::new("mod"), &[]).unwrap();
    let native = session.build(true, false).unwrap();
    assert!(native.built, "{:#?}", native.diagnostics);
    assert_eq!(native.component.as_deref(), Some(component.as_slice()));

    // And through JSON, as a host sends it.
    let back = Response::from_json(&compile_json(&request.to_json())).unwrap();
    assert_eq!(back.component.as_deref(), Some(component.as_slice()));
    assert!(back.built);
}

#[test]
fn a_mod_with_an_error_gives_its_diagnostic_and_no_component() {
    let Some(engine) = support::engine() else {
        return;
    };
    let mut request = support::request(&engine);
    request.files.insert(
        "mod/scripts/main.pta".into(),
        support::MAIN.replace("clicks += step", "clicks += \"two\""),
    );
    let response = compile(&request);
    assert!(!response.built);
    assert!(response.errors >= 1, "{response:#?}");
    assert!(response.component.is_none());
    assert!(
        response
            .diagnostics
            .iter()
            .any(|d| d.contains("scripts/main.pta")),
        "{:#?}",
        response.diagnostics
    );
}

#[test]
fn a_request_without_a_host_bundle_or_a_mod_says_so() {
    let response = compile(&Request::default());
    assert!(!response.built);
    assert!(
        response.summary.contains("no such file in the request"),
        "{}",
        response.summary
    );
    let bad = Response::from_json(&compile_json("{ not json")).unwrap();
    assert!(!bad.built);
    assert!(bad.summary.contains("the request"), "{}", bad.summary);
}

#[test]
fn base64_goes_there_and_back() {
    for n in 0..9u8 {
        let bytes: Vec<u8> = (0..n).map(|i| i.wrapping_mul(97).wrapping_add(n)).collect();
        assert_eq!(
            patina_web::unbase64(&patina_web::base64(&bytes)).unwrap(),
            bytes
        );
    }
    assert_eq!(patina_web::base64(b"Man"), "TWFu");
    assert_eq!(patina_web::base64(b"Ma"), "TWE=");
}
