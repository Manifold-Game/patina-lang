//! crossmod-1 P (X6): a component built to ship carries its mod's `pub` surface
//! (`patina:interface`), and a dependent builds against a folder that holds only the
//! dependency's `mod.toml` and component, as it would against its scripts.

mod review_driver_support;

use std::path::{Path, PathBuf};
use std::rc::Rc;

use patina::disk::{Disk, MemDisk};
use patina::driver::{FixedHost, Session};
use review_driver_support::backend;

fn manifest(id: &str, deps: &str) -> String {
    format!(
        "[package]\nid = \"{id}\"\nname = \"{id}\"\ndisplay_name = \"{id}\"\nversion = \"0.1.0\"\n\
         sdk = \"0.2\"\nside = \"both\"\nkind = \"game-module\"\nwasm = \"{}.component.wasm\"\n\
         data_format = 1\n\n[deps]\n{deps}\n[runtime]\nmemory = \"scratch\"\n",
        id.replace('-', "_")
    )
}

const TALLY: &str = "pub enum Kind { small, large }

pub component Tally {
    var n = 0

    pub fn count() -> int {
        return n
    }

    pub fn add(k: Kind) {
        n += 1
    }
}
";

const CLERK: &str = "component Clerk {
    needs tally: Tally
    var seen = 0

    on use(by: Player) {
        tally.add(Kind.large)
        seen = tally.count()
    }
}
";

#[test]
fn p_a_dependency_with_no_scripts_is_read_from_its_component() {
    let Some(backend) = backend() else { return };
    let disk = Rc::new(MemDisk::new());
    let shared: Rc<dyn Disk> = Rc::clone(&disk) as Rc<dyn Disk>;
    let host = Rc::new(FixedHost::new(std::sync::Arc::clone(&backend)));
    disk.put("prov/mod.toml", manifest("prov", ""));
    disk.put("prov/scripts/tally.pta", TALLY);
    let mut prov = Session::open(
        Rc::clone(&shared),
        Rc::clone(&host) as _,
        Path::new("prov"),
        &[],
    )
    .expect("the provider opens");
    // Built to ship: what a package holds. A development build keeps its bytes.
    prov.ship = true;
    let built = prov.build(true, false).expect("it builds");
    assert!(built.built, "{:#?}", built.diagnostics);
    let component = disk
        .get("prov/prov.component.wasm")
        .expect("the component is written");
    let carried =
        patina_manifold::package::custom_section(&component, patina_sema::interface::SECTION)
            .expect("the component carries its surface");
    let surface = patina_sema::Interface::from_section("prov", &carried).unwrap();
    assert!(
        surface.text.contains("pub component Tally {"),
        "{}",
        surface.text
    );
    assert!(surface.text.contains("pub enum Kind"), "{}", surface.text);

    // The package alone: `mod.toml` and the component, no scripts.
    disk.put("pkg/mod.toml", manifest("prov", ""));
    disk.put("pkg/prov.component.wasm", component);
    disk.put("game/mod.toml", manifest("game", "prov = \"^0.1\"\n"));
    disk.put("game/scripts/clerk.pta", CLERK);
    for with in ["pkg", "prov"] {
        let mut game = Session::open(
            Rc::clone(&shared),
            Rc::clone(&host) as _,
            Path::new("game"),
            &[PathBuf::from(with)],
        )
        .expect("the dependent opens");
        let out = game.build(false, false).expect("it builds");
        assert!(out.built, "against {with}: {:#?}", out.diagnostics);
    }

    // A mod with nothing `pub` carries no surface: its bytes are as they were.
    disk.put("plain/mod.toml", manifest("plain", ""));
    disk.put(
        "plain/scripts/p.pta",
        "component Plain {\n    var n = 0\n}\n",
    );
    let mut plain = Session::open(shared, host as _, Path::new("plain"), &[]).unwrap();
    plain.ship = true;
    assert!(plain.build(true, false).unwrap().built);
    let bytes = disk.get("plain/plain.component.wasm").unwrap();
    assert_eq!(
        patina_manifold::package::custom_section(&bytes, patina_sema::interface::SECTION),
        None
    );
}

/// A zip of `files`, as the engine's packer writes a `.mod`.
fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
    use std::io::Write;
    let mut out = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut out);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in files {
            z.start_file(*name, opts).unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap();
    }
    out.into_inner()
}

/// The provider built to ship from `script`: its component.
fn shipped(disk: &Rc<MemDisk>, host: &Rc<FixedHost>, script: &str) -> Vec<u8> {
    disk.put("prov/mod.toml", manifest("prov", ""));
    disk.put("prov/scripts/tally.pta", script);
    let mut prov = Session::open(
        Rc::clone(disk) as Rc<dyn Disk>,
        Rc::clone(host) as _,
        Path::new("prov"),
        &[],
    )
    .expect("the provider opens");
    prov.ship = true;
    let built = prov.build(true, false).expect("it builds");
    assert!(built.built, "{:#?}", built.diagnostics);
    disk.get("prov/prov.component.wasm").expect("the component")
}

/// 1.0 checklist, "building against a published package": a dependency given as its
/// `.mod` (`--with deps/prov.mod`) is read as the folder it was packed from. Its
/// `mod.toml`, and its surface from the component the package names `mod.wasm`. A
/// package replaced is read again; one that is no package is refused when the
/// dependent opens.
#[test]
fn p_a_dependency_given_as_its_published_package_is_built_against() {
    let Some(backend) = backend() else { return };
    let disk = Rc::new(MemDisk::new());
    let host = Rc::new(FixedHost::new(std::sync::Arc::clone(&backend)));
    let component = shipped(&disk, &host, TALLY);
    // What the engine's packer writes: `mod.toml` verbatim, the component as
    // `mod.wasm`, the contract summary and the content.
    disk.put(
        "deps/prov.mod",
        zip_of(&[
            ("mod.toml", manifest("prov", "").as_bytes()),
            ("mod.wasm", &component),
            ("contract.toml", b"# summary\n"),
            ("data/declarations/actions.ron", b"[]\n"),
        ]),
    );
    disk.put("game/mod.toml", manifest("game", "prov = \"^0.1\"\n"));
    disk.put("game/scripts/clerk.pta", CLERK);
    let mut game = Session::open(
        Rc::clone(&disk) as Rc<dyn Disk>,
        Rc::clone(&host) as _,
        Path::new("game"),
        &[PathBuf::from("deps/prov.mod")],
    )
    .expect("the dependent opens");
    let out = game.build(false, false).expect("it builds");
    assert!(out.built, "{:#?}", out.diagnostics);

    // A new release of the package without `add`: the next build reads it, and the
    // dependent's call of it is an error.
    let without_add = shipped(
        &disk,
        &host,
        "pub enum Kind { small, large }\n\npub component Tally {\n    var n = 0\n\n    pub fn count() -> int {\n        return n\n    }\n}\n",
    );
    disk.put(
        "deps/prov.mod",
        zip_of(&[
            ("mod.toml", manifest("prov", "").as_bytes()),
            ("mod.wasm", &without_add),
        ]),
    );
    let out = game.build(false, false).expect("it builds");
    assert!(!out.built, "the package's new surface has no `add`");
    assert!(
        out.diagnostics.iter().any(|d| d.contains("add")),
        "{:#?}",
        out.diagnostics
    );

    // No package at all: refused when the dependent opens, with why.
    disk.put("deps/broken.mod", b"not a zip");
    let e = Session::open(
        Rc::clone(&disk) as Rc<dyn Disk>,
        Rc::clone(&host) as _,
        Path::new("game"),
        &[PathBuf::from("deps/broken.mod")],
    )
    .err()
    .expect("refused");
    assert!(
        e.contains("deps/broken.mod") && e.contains("not a package"),
        "{e}"
    );
}

/// 1.0 checklist, "building against a published package", a contract's: its `.mod`
/// holds its surface as `interface.pta` at the root (the engine's packer packs it,
/// EA1), and a dependent given the package builds against that surface as it would
/// against the contract's folder.
#[test]
fn p_a_contract_given_as_its_published_package_is_built_against() {
    let Some(backend) = backend() else { return };
    let disk = Rc::new(MemDisk::new());
    let host = Rc::new(FixedHost::new(std::sync::Arc::clone(&backend)));
    let contract_toml = "[package]\nid = \"vocab\"\nname = \"vocab\"\ndisplay_name = \"vocab\"\n\
         version = \"0.1.0\"\nsdk = \"0.2\"\nside = \"both\"\nkind = \"contract\"\ndata_format = 1\n";
    disk.put("vocab/mod.toml", contract_toml);
    disk.put(
        "vocab/scripts/vocab.pta",
        "pub trait Burnable {\n    fn ignite(heat: int) acts\n    fn is_lit() -> bool => false\n}\n",
    );
    let mut vocab = Session::open(
        Rc::clone(&disk) as Rc<dyn Disk>,
        Rc::clone(&host) as _,
        Path::new("vocab"),
        &[],
    )
    .expect("the contract opens");
    let built = vocab.build(true, false).expect("it builds");
    assert!(built.built, "{:#?}", built.diagnostics);
    let surface = disk.get("vocab/interface.pta").expect("its surface");
    // What the engine's packer writes for a contract: `mod.toml`, its surface at the
    // root, its content.
    disk.put(
        "deps/vocab.mod",
        zip_of(&[
            ("mod.toml", contract_toml.as_bytes()),
            ("interface.pta", &surface),
            ("data/declarations/actions.ron", b"[]\n"),
        ]),
    );
    disk.put("game/mod.toml", manifest("game", "vocab = \"^0.1\"\n"));
    let log = "component Log: Burnable {\n    var heat = 0\n\n    fn ignite(amount: int) acts {\n        heat = amount\n    }\n}\n";
    disk.put("game/scripts/log.pta", log);
    let mut game = Session::open(
        Rc::clone(&disk) as Rc<dyn Disk>,
        Rc::clone(&host) as _,
        Path::new("game"),
        &[PathBuf::from("deps/vocab.mod")],
    )
    .expect("the dependent opens");
    let out = game.build(false, false).expect("it builds");
    assert!(out.built, "{:#?}", out.diagnostics);

    // A package without its surface (a contract packed before EA1) gives the
    // dependent nothing to offer: `Burnable` is unknown.
    disk.put(
        "deps/vocab.mod",
        zip_of(&[("mod.toml", contract_toml.as_bytes())]),
    );
    let out = game.build(false, false).expect("it builds");
    assert!(!out.built, "no surface, no `Burnable`");
    assert!(
        out.diagnostics.iter().any(|d| d.contains("Burnable")),
        "{:#?}",
        out.diagnostics
    );
}

/// A published package is read as the folder it was packed from (2026-11-22): its
/// `data/` is the dependency's data, so an action it declares is a name the dependent
/// may use, and the same package without that file leaves the name unknown.
#[test]
fn p_a_packages_data_is_read_as_the_dependencys_data() {
    let Some(backend) = backend() else { return };
    let disk = Rc::new(MemDisk::new());
    let host = Rc::new(FixedHost::new(std::sync::Arc::clone(&backend)));
    let component = shipped(&disk, &host, TALLY);
    let actions = "[
    (
        key: \"prov:go\",
        kind: Button,
        scope: Simulation,
        contexts: [],
        defaults: [],
        category: Some(\"interaction\"),
        order: 10,
        sampling: State,
        accumulation: None,
        consume: true,
        a11y: (toggle: false, repeat_to_hold: None),
        remappable: true,
        shares_with: [],
        command: None,
        processors_ron: [],
    ),
]
";
    disk.put("game/mod.toml", manifest("game", "prov = \"^0.1\"\n"));
    disk.put(
        "game/scripts/clerk.pta",
        "component Clerk {\n    var goes = 0\n\n    on press(@prov:go) {\n        goes += 1\n    }\n}\n",
    );
    let build = |data: bool| {
        let mut files: Vec<(&str, &[u8])> = vec![
            ("mod.toml", manifest("prov", "").leak().as_bytes()),
            ("mod.wasm", &component),
        ];
        if data {
            files.push(("data/declarations/actions.ron", actions.as_bytes()));
        }
        disk.put("deps/prov.mod", zip_of(&files));
        let mut game = Session::open(
            Rc::clone(&disk) as Rc<dyn Disk>,
            Rc::clone(&host) as _,
            Path::new("game"),
            &[PathBuf::from("deps/prov.mod")],
        )
        .expect("the dependent opens");
        game.build(false, false).expect("it builds")
    };
    let out = build(true);
    assert!(out.built, "{:#?}", out.diagnostics);
    let out = build(false);
    assert!(!out.built, "no data, no action");
    assert!(
        out.diagnostics.iter().any(|d| d.contains("prov:go")),
        "{:#?}",
        out.diagnostics
    );
}
