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
