//! A mod with brushes extends the editor's `enki:brush` (rung 16): the driver keeps
//! the `[[extends]]` in a block of `mod.toml` it writes, as `--with` mods and the
//! engine read the manifest. A mod without brushes has no such block, and its
//! `mod.toml` is never written.

mod review_driver_support;

use std::rc::Rc;

use patina::disk::MemDisk;
use patina::driver::{EXTENDS_BEGIN, EXTENDS_END, with_extends};
use review_driver_support::{backend, root, session, withs};

const MOD_TOML: &str = "[package]
id = \"brushes\"
name = \"brushes\"
display_name = \"Brushes\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"game-module\"
wasm = \"brushes.component.wasm\"
";

fn brush() -> Vec<patina_manifold::brushes::Extends> {
    vec![patina_manifold::brushes::Extends {
        point: "enki:brush".into(),
        version: "^1.1".into(),
        fuel: Some(patina_manifold::brushes::FUEL),
    }]
}

#[test]
fn the_block_is_written_once_and_kept_as_the_code_says() {
    // The hint: a call's measured base and a tenth, and per target the share of the
    // most a call is granted (stage 6).
    let block = format!(
        "{EXTENDS_BEGIN}\n[[extends]]\npoint = \"enki:brush\"\nversion = \"^1.1\"\nfuel = {{ base = 8032, per_row = 1951 }}\n{EXTENDS_END}\n"
    );
    let with = with_extends(MOD_TOML, &brush());
    assert_eq!(with, format!("{MOD_TOML}\n{block}"));
    // Again: the same text.
    assert_eq!(with_extends(&with, &brush()), with);
    // No brushes: the block goes, the author's text stays.
    assert_eq!(with_extends(&with, &[]), format!("{MOD_TOML}\n"));
    assert_eq!(with_extends(MOD_TOML, &[]), MOD_TOML);
    // A point the author's own `[[extends]]` names is theirs: no block for it.
    let authored = format!(
        "{MOD_TOML}\n[[extends]]\npoint = \"enki:brush\"   # mine\nversion = \"^1\"\nfuel = {{ base = 1, per_row = 2 }}\n"
    );
    assert_eq!(with_extends(&authored, &brush()), authored);
}

#[test]
fn a_build_of_a_mod_with_brushes_writes_its_extends() {
    let Some(backend) = backend() else { return };
    let disk = Rc::new(MemDisk::new());
    disk.put("mod/mod.toml", MOD_TOML);
    disk.put(
        "mod/assets.txt",
        // No line for `@manifold:air`: the engine's blocks come from its content list.
        "block base:stone\nblock base:sandstone\nblock base:red_sandstone\n",
    );
    let strata =
        std::fs::read(root().join("examples/scripts/10-scatter-brush/strata.pta")).unwrap();
    disk.put("mod/scripts/strata.pta", strata);
    let mut s = session(&disk, &backend, &[]);
    let out = s.build(true, false).unwrap();
    assert!(out.built, "{:#?}", out.diagnostics);
    // The manifest goes before the component, so the engine's watch reads a
    // component whose manifest is there. The shape ledger is a publish's (D09).
    assert_eq!(
        disk.take_written(),
        [
            "mod/contract.toml",
            "mod/mod.toml",
            "mod/brushes.component.wasm"
        ]
    );
    let manifest = disk.text("mod/mod.toml").unwrap();
    assert_eq!(manifest, with_extends(MOD_TOML, &brush()));
    // A build that changes nothing writes nothing, the manifest with it.
    let out = s.build(true, false).unwrap();
    assert!(out.built);
    assert_eq!(disk.take_written(), Vec::<String>::new());
    // Its brush gone, its block goes.
    disk.remove("mod/scripts/strata.pta");
    disk.put(
        "mod/scripts/counter.pta",
        "component Counter {\n    var clicks = 0\n    on use(other) {\n        clicks += 1\n    }\n}\n",
    );
    let out = s.build(true, false).unwrap();
    assert!(out.built, "{:#?}", out.diagnostics);
    assert_eq!(disk.text("mod/mod.toml").unwrap(), format!("{MOD_TOML}\n"));
}

/// A dependency's blocks (its `data/declarations/blocks.ron`) and block traits (its
/// `data/block_traits/`) are what a brush names, as any asset its data declares:
/// strata, and a brush asking a block whether it is a liquid, build with no
/// `assets.txt` [rung 16].
#[test]
fn a_dependencys_blocks_and_traits_are_named_with_no_assets_txt() {
    let Some(backend) = backend() else { return };
    let disk = Rc::new(MemDisk::new());
    disk.put(
        "mod/mod.toml",
        format!("{MOD_TOML}\n[deps]\nbase-strata = \"^0.1\"\n"),
    );
    let pack = "with/base-strata";
    disk.put(
        format!("{pack}/mod.toml"),
        "[package]\nid = \"base-strata\"\nname = \"base-strata\"\nversion = \"0.1.0\"\nsdk = \"0.2\"\nside = \"both\"\nkind = \"data-pack\"\ndata_format = 1\nnamespace = \"base\"\n\n[assets]\ndir = \"assets\"\n",
    );
    let mut list = Vec::new();
    for name in ["stone", "sandstone", "red_sandstone", "water"] {
        disk.put(
            format!("{pack}/assets/blocks/{name}.ron"),
            format!(
                "Block(name: \"base:{name}\", is_solid: true, textures: All(\"base:block/{name}\"))\n"
            ),
        );
        list.push(format!("\"blocks/{name}.ron\""));
    }
    disk.put(
        format!("{pack}/data/declarations/blocks.ron"),
        format!("[{}]\n", list.join(", ")),
    );
    disk.put(
        format!("{pack}/data/block_traits/liquid.ron"),
        "Trait(id: \"base:liquid\", kind: Membership)\n",
    );
    let strata =
        std::fs::read(root().join("examples/scripts/10-scatter-brush/strata.pta")).unwrap();
    disk.put("mod/scripts/strata.pta", strata);
    disk.put(
        "mod/scripts/wet.pta",
        "brush Wet {\n    fn cell(at: BlockPos, now: Block) -> Block? {\n        if now.has_trait(@base:liquid) { return @base:stone }\n        return none\n    }\n}\n",
    );
    let mut s = session(&disk, &backend, &withs(&["base-strata"]));
    let out = s.build(true, false).unwrap();
    assert!(out.built, "{:#?}", out.diagnostics);
}
