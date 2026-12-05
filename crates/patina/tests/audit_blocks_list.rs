//! A mod's block declarations that name nothing are said, never ignored: a
//! `data/declarations/blocks.ron` that lists no path, and a listed definition with no
//! `name:` at its top, are each a warning (independent audit, 2026-12-05, finding 18).
//! Without an engine each test passes without building.

mod review_driver_support;

use std::rc::Rc;

use patina::disk::MemDisk;
use review_driver_support::{backend, session};

const MOD_TOML: &str = "[package]
id = \"lamps\"
name = \"lamps\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"game-module\"
wasm = \"lamps.component.wasm\"
";

fn notes_for(list: &str, def: &str) -> Option<Vec<String>> {
    let backend = backend()?;
    let disk = Rc::new(MemDisk::new());
    disk.put("mod/mod.toml", MOD_TOML);
    disk.put("mod/data/declarations/blocks.ron", list);
    disk.put("mod/assets/blocks/lantern.block.ron", def);
    disk.put(
        "mod/scripts/counter.pta",
        "component Counter {\n    var clicks = 0\n    on use(other) {\n        clicks += 1\n    }\n}\n",
    );
    let mut s = session(&disk, &backend, &[]);
    let out = s.build(true, false).unwrap();
    Some(out.notes)
}

const LANTERN: &str = "Block(\n    name: \"lamps:lantern\",\n    properties: [\n        (name: \"lit\", kind: Bool, default: false),\n    ],\n)\n";

#[test]
fn a_list_that_names_no_path_is_a_warning() {
    let Some(notes) = notes_for("[blocks/lantern.block.ron]\n", LANTERN) else {
        return;
    };
    assert!(
        notes
            .iter()
            .any(|n| n.contains("blocks.ron names no file") && n.contains("warning")),
        "{notes:#?}"
    );
}

#[test]
fn a_definition_with_no_name_is_a_warning() {
    let Some(notes) = notes_for(
        "[\"blocks/lantern.block.ron\"]\n",
        "Block(\n    properties: [],\n)\n",
    ) else {
        return;
    };
    assert!(
        notes
            .iter()
            .any(|n| n.contains("lantern.block.ron has no `name:` at its top")),
        "{notes:#?}"
    );
}

#[test]
fn a_right_list_and_definition_say_nothing() {
    for list in ["[\"blocks/lantern.block.ron\"]\n", "[]\n", ""] {
        let Some(notes) = notes_for(list, LANTERN) else {
            return;
        };
        assert!(
            !notes
                .iter()
                .any(|n| n.contains("blocks.ron") || n.contains("lantern")),
            "{list}: {notes:#?}"
        );
    }
}
