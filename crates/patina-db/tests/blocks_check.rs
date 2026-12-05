//! Rung 11, stage 2: a block's names and types against Manifold's real host bundle
//! [B1, B2, B4 to B7]. A block is checked as a component is, typed from its
//! definition, and refused with words where it has what a block can't (a `var`, a
//! `needs`, an `upgrade`). Without an engine it fails
//! (`review_driver_support/engine.rs`).

use std::sync::Arc;

use patina_db::Db;
use patina_manifold::Backend;
use patina_sema::{Assets, Diagnostic, Severity};

#[path = "review_driver_support/engine.rs"]
mod engine;
use engine::backend;

const BLOOM_DEF: &str = r#"Block(
    name: "m:bloom",
    textures: All("m:bloom"),
    properties: [
        (name: "stage", kind: Int(min: 0, max: 4), default: 0),
        (name: "lit", kind: Bool, default: false),
        (name: "colour", kind: Enum(["red", "blue"]), default: "red")
    ],
    settings: { "grow_time": 480.0 },
    traits: { "manifold:usable": true },
)"#;

const BELT_DEF: &str = r#"Block(
    name: "m:belt",
    properties: [(name: "frozen", kind: Bool, default: false)],
)"#;

fn db(backend: &Arc<Backend>, scripts: &[(&str, &str)], defs: &[(&str, &str)]) -> Db {
    let mut db = Db::new(Arc::clone(backend));
    let mut assets = Assets::parse("item m:petal\nblock m:grass\nblock m:water\n");
    for (file, text) in defs {
        assets.add_block(patina_manifold::block_defs::read(file, text).expect("a definition"));
    }
    db.set_assets(assets);
    for (name, text) in scripts {
        db.set_file(&format!("scripts/{name}"), text.to_string());
    }
    db
}

fn diagnostics(scripts: &[(&str, &str)], defs: &[(&str, &str)]) -> Vec<Diagnostic> {
    let backend =
        backend().expect("an engine checkout: PATINA_MANIFOLD_ENGINE, or one linked at engine/");
    let mut db = db(&backend, scripts, defs);
    db.build("m", &Default::default()).diagnostics
}

fn bloom(body: &str) -> Vec<Diagnostic> {
    diagnostics(
        &[("bloom.pta", &format!("block Bloom {{\n{body}\n}}\n"))],
        &[("bloom.ron", BLOOM_DEF)],
    )
}

/// The errors, as `(code, message)`, in order.
fn errors(d: &[Diagnostic]) -> Vec<(&'static str, String)> {
    d.iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| (d.code, d.message.clone()))
        .collect()
}

/// The text a diagnostic points at in `src`.
fn at<'s>(src: &'s str, d: &Diagnostic) -> &'s str {
    &src[d.range.start as usize..d.range.end as usize]
}

/// What a mod with only clean blocks says: nothing that stops its build.
fn only_not_built(d: &[Diagnostic]) {
    let e = errors(d);
    assert!(e.is_empty(), "{e:#?}");
}

#[test]
fn a_block_checks_against_its_definition() {
    let d = bloom(
        "    let grow_time = 8min
    let petal = @m:petal

    on every ~grow_time {
        if block.stage == 4 { spread(); return }
        if !world.clock.is_night { return }
        if !block.near(@m:water, within: 4) { return }
        block.stage += 1
        block.lit = !block.lit
    }

    on catch_up(missed: int, away: time) {
        block.stage = min(block.stage + missed div 2, 4)
    }

    on use(player: Player) {
        if block.stage < 4 { return }
        let petals = ItemStack.mint(petal, count: random(in: 2..4), reason: \"bloom picked\")
        player.receive(petals)
        block.stage = 1
    }

    fn spread() {
        let spot = block.position + random_offset(within: 2)
        if !world.is_empty(spot) { return }
        if world.block_at(spot.below) != @m:grass { return }
        world.set_block(spot, to: @m:nightbloom_not_a_key) ?? return
    }",
    );
    // The only script error is the asset key made up on purpose: everything else
    // a block does here checks.
    let e = errors(&d);
    assert!(
        e.iter().all(|(_, m)| m.contains("nightbloom_not_a_key")),
        "{e:#?}"
    );
}

#[test]
fn a_clean_block_with_handlers_is_built() {
    let d = bloom(
        "    let grow_time = 8min\n\n    on use(player: Player) {\n        block.stage = 1\n    }",
    );
    only_not_built(&d);
}

#[test]
fn a_var_in_a_block_belongs_in_its_definition() {
    // b2's words, and a fix that adds the property and takes the var out.
    let src = "block Bloom {\n    var watered = false\n\n    on use(player: Player) {\n        return\n    }\n}\n";
    let d = diagnostics(&[("bloom.pta", src)], &[("bloom.ron", BLOOM_DEF)]);
    let b2 = d.iter().find(|d| d.code == "P0455").expect("P0455");
    assert_eq!(at(src, b2), "var");
    assert_eq!(
        b2.message,
        "Blocks keep their state in their definition, not in the script."
    );
    assert_eq!(
        b2.help.as_deref(),
        Some("Add `watered: bool` to the properties in bloom.ron, then use `block.watered`.")
    );
    let fix = &b2.fixes[0];
    assert_eq!(fix.title, "Add it to the definition");
    assert_eq!(fix.edits.len(), 2);
    // The definition gains the property after its last one, with the comma the
    // last one lacked.
    let add = &fix.edits[0];
    assert_eq!(add.file.as_deref(), Some("bloom.ron"));
    let mut def = BLOOM_DEF.to_string();
    def.insert_str(add.range.start as usize, &add.insert);
    assert!(
        def.contains("default: \"red\"),\n        (name: \"watered\", kind: Bool, default: false)"),
        "{def}"
    );
    // The definition with the fix applied still reads, with the new property.
    let read = patina_manifold::block_defs::read("bloom.ron", &def).unwrap();
    assert!(read.prop("watered").is_some());
    // The script loses the var's line.
    let take = &fix.edits[1];
    assert_eq!(take.file, None);
    let mut script = src.to_string();
    script.replace_range(
        take.range.start as usize..take.range.end as usize,
        &take.insert,
    );
    assert!(!script.contains("var watered"), "{script}");
    // A whole number becomes a range from 0.
    let d = bloom("    var visits = 3");
    let b2 = d.iter().find(|d| d.code == "P0455").unwrap();
    assert_eq!(
        b2.help.as_deref(),
        Some("Add `visits: 0..3` to the properties in bloom.ron, then use `block.visits`.")
    );
    // Text isn't a property.
    let d = bloom("    var said = \"hi\"");
    let b2 = d.iter().find(|d| d.code == "P0455").unwrap();
    assert!(
        b2.help
            .as_deref()
            .unwrap()
            .starts_with("a block's properties are whole numbers")
    );
    assert!(b2.fixes.is_empty());
}

#[test]
fn what_a_block_cant_have() {
    for (body, code, words) in [
        (
            "    needs mover: PathFollower",
            "P0456",
            "`PathFollower` is the engine's, kept on an entity: a block needs a component of its own mod, kept on its cell",
        ),
        (
            "    upgrade(old) {\n        return\n    }",
            "P0457",
            "a block keeps nothing of its own to upgrade: its state is its definition's properties",
        ),
        (
            "    on request pick(player: Player) {\n        return\n    }",
            "P0458",
            "a request to a block isn't built in this compiler yet",
        ),
        (
            "    on use(player: Player) {\n        entity.despawn()\n    }",
            "P0465",
            "a block is not an entity: `block` is the Bloom this code runs for",
        ),
        (
            "    on use(player: Player) {\n        block.stag = 1\n    }",
            "P0464",
            "`block` has no `stag`: its properties are those of bloom.ron (stage, lit, colour)",
        ),
        (
            "    on use(player: Player) {\n        if block.colour == 1 { return }\n    }",
            "P0463",
            "a property that names its values (`colour`: red, blue) isn't built in this compiler yet",
        ),
        (
            "    on use(player: Player) {\n        block.position = block.position\n    }",
            "P0466",
            "`block.position` can't change: it is where the block is, not its state",
        ),
        (
            "    on catch_up(missed: int) {\n        return\n    }",
            "P0459",
            "`Bloom` has no `on every`, so `missed` would always be 0",
        ),
        (
            "    on every ~1s {\n        return\n    }\n    on every 2s {\n        return\n    }\n    on catch_up(missed: int) {\n        return\n    }",
            "P0459",
            "`Bloom` has 2 timers, and `missed` counts one: which one isn't built in this compiler yet",
        ),
        (
            "    on use(player: Player) {\n        let n = random(2)\n    }",
            "P0468",
            "`random` takes a range: `random(in: 2..4)`",
        ),
        (
            "    on use(player: Player) {\n        let n = random(in: true..false)\n    }",
            "P0469",
            "`random(in:)` takes a range of ints, floats or quantities, and this is from a bool to a bool",
        ),
        (
            "    on every 20t, chance: 2.0 {\n        return\n    }",
            "P0470",
            "a chance is a number from 0 to 1: `chance: 0.05` is one roll in twenty",
        ),
        (
            "    fn f() -> time => 1s\n    on every ~f() {\n        return\n    }",
            "P0471",
            "a block's timer is set when the mod loads: how often it runs may use only the block's settings and numbers",
        ),
        (
            "    on use(player: Player) {\n        let p = block.position + block.position\n    }",
            "P0311",
            "`+` doesn't work on",
        ),
        (
            "    on use(player: Player) {\n        let s = ItemStack.mint(@m:petal, count: 1, reason: player.name)\n        player.receive(s)\n    }",
            "P0467",
            "a mint's reason is fixed text: a literal or a setting",
        ),
    ] {
        let d = bloom(body);
        let e = errors(&d);
        assert!(
            e.iter().any(|(c, m)| *c == code && m.starts_with(words)),
            "{body}\nwanted {code}: {words}\ngot {e:#?}"
        );
    }
}

#[test]
fn modifiers_and_definitions() {
    let src = "client block Bloom {\n}\n";
    let d = diagnostics(&[("bloom.pta", src)], &[("bloom.ron", BLOOM_DEF)]);
    let p = d.iter().find(|d| d.code == "P0452").unwrap();
    assert_eq!(at(src, p), "client");
    assert_eq!(p.fixes[0].title, "Remove `client`");
    // `pub block`: other mods can name it [X5].
    let src = "pub block Belt {\n}\n";
    let d = diagnostics(&[("belt.pta", src)], &[("belt.ron", BELT_DEF)]);
    assert!(errors(&d).is_empty(), "{d:#?}");
    // No definition, and two.
    let d = diagnostics(
        &[("x.pta", "block Rock {\n}\n")],
        &[("bloom.ron", BLOOM_DEF)],
    );
    assert!(errors(&d).contains(&(
        "P0453",
        "there is no block `rock` in this mod's definitions (data/declarations/blocks.ron)".into()
    )));
    let other = BLOOM_DEF.replace("m:bloom", "n:bloom");
    let d = diagnostics(
        &[("x.pta", "block Bloom {\n}\n")],
        &[("a.ron", BLOOM_DEF), ("b.ron", &other)],
    );
    assert!(errors(&d).iter().any(|(c, _)| *c == "P0454"), "{d:#?}");
}

/// A `pub block` is on its mod's surface with the traits it offers, and a block
/// that isn't `pub` is not [X5].
#[test]
fn a_pub_block_is_on_the_surface() {
    let backend =
        backend().expect("an engine checkout: PATINA_MANIFOLD_ENGINE, or one linked at engine/");
    let src = "pub trait Freezable {
    fn freeze() acts
}
pub block Belt: Freezable {
    fn freeze() acts {
        block.frozen = true
    }
}
block Bloom {
    let grow_time = 480.0
}
";
    let mut db = db(
        &backend,
        &[("belt.pta", src)],
        &[("belt.ron", BELT_DEF), ("bloom.ron", BLOOM_DEF)],
    );
    let d = db.build("m", &Default::default()).diagnostics;
    assert!(errors(&d).is_empty(), "{d:#?}");
    let text = db.interface("m").text;
    // With its type's key, which a dependent asks a found block by.
    assert!(
        text.contains("pub block Belt: Freezable {\n    // key m:belt\n}"),
        "{text}"
    );
    assert!(!text.contains("Bloom"), "{text}");
}

#[test]
fn a_definitions_settings_are_the_scripts() {
    let def = BLOOM_DEF.replace(
        "settings: { \"grow_time\": 480.0 }",
        "settings: { \"grow_tim\": 480.0, \"petals\": \"three\" }",
    );
    let d = diagnostics(
        &[("bloom.pta", "block Bloom {\n    let petals = 3\n}\n")],
        &[("bloom.ron", &def)],
    );
    let unknown = d.iter().find(|d| d.code == "P0461").unwrap();
    assert_eq!(unknown.message, "`grow_tim` is not a setting of `Bloom`");
    assert_eq!(unknown.file, "bloom.ron");
    assert_eq!(at(&def, unknown), "grow_tim");
    let wrong = d.iter().find(|d| d.code == "P0462").unwrap();
    assert_eq!(
        wrong.message,
        "`petals` is an int in `Bloom`'s script, and `\"three\"` is not one"
    );
    assert_eq!(at(&def, wrong), "\"three\"");
}

#[test]
fn use_needs_the_usable_trait() {
    let def = BLOOM_DEF.replace("traits: { \"manifold:usable\": true },", "");
    let d = diagnostics(
        &[(
            "bloom.pta",
            "block Bloom {\n    on use(player: Player) {\n        return\n    }\n}\n",
        )],
        &[("bloom.ron", &def)],
    );
    let w = d.iter().find(|d| d.code == "P0460").unwrap();
    assert_eq!(w.severity, Severity::Warning);
    assert_eq!(
        w.message,
        "`on use` runs only for a block whose definition gives it `manifold:usable` in `traits`"
    );
}

#[test]
fn block_is_only_a_blocks() {
    let d = diagnostics(
        &[(
            "c.pta",
            "component C {\n    on use(player: Player) {\n        if block.stage == 1 { return }\n    }\n}\n",
        )],
        &[],
    );
    assert!(errors(&d).iter().any(|(c, _)| *c == "P0203"), "{d:#?}");
    // A component's timer runs exactly; and an entity's events aren't a block's.
    let d = bloom("    on touch(other: Entity) {\n        return\n    }");
    assert!(
        errors(&d)
            .iter()
            .any(|(c, m)| *c == "P0501" && m == "there is no event `touch`"),
        "{d:#?}"
    );
}

#[test]
fn a_block_offers_a_trait_with_exactly_its_types() {
    let trait_src = "pub trait Freezable {\n    fn freeze(duration: time) acts\n    fn is_frozen() -> bool => false\n    event thawed()\n}\n";
    let belt = "block Belt: Freezable {\n    fn freeze(duration: time) acts {\n        block.frozen = true\n    }\n\n    fn is_frozen() -> int => 0\n}\n";
    let d = diagnostics(
        &[("freezable.pta", trait_src), ("belt.pta", belt)],
        &[("belt.ron", BELT_DEF)],
    );
    // r2's words, help and fix, for a block as for a component.
    let r2 = d.iter().find(|d| d.code == "P0428").expect("P0428");
    assert_eq!(at(belt, r2), "int");
    assert_eq!(
        r2.message,
        "`is_frozen` must return `bool`, as `Freezable` says."
    );
    assert_eq!(
        r2.help.as_deref(),
        Some(
            "A trait's functions are a promise: every type that says it is Freezable has them, with exactly these types."
        )
    );
    assert_eq!(r2.fixes[0].title, "Return bool");
    // Written right, and leaving `is_frozen` to the default, it checks.
    let belt = "block Belt: Freezable {\n    fn freeze(duration: time) acts {\n        block.frozen = true\n    }\n}\n";
    let d = diagnostics(
        &[("freezable.pta", trait_src), ("belt.pta", belt)],
        &[("belt.ron", BELT_DEF)],
    );
    only_not_built(&d);
}

/// The body of a timer, with a guard at its top.
fn timer(body: &str) -> Vec<Diagnostic> {
    bloom(&format!(
        "    let grow_time = 8min\n\n    on every ~grow_time {{\n{body}\n    }}\n\n    fn step() {{\n        return\n    }}"
    ))
}

#[test]
fn a_property_is_kept_in_its_range() {
    // Guarded, clamped, counted from the engine's count, a constant: all in range.
    for body in [
        "        if block.stage == 4 { return }\n        block.stage += 1",
        "        if block.stage >= 4 { return }\n        block.stage += 1",
        "        if block.stage < 4 {\n            block.stage += 1\n        }",
        "        block.stage = min(block.stage + 1, 4)",
        "        block.stage = max(block.stage - 1, 0)",
        "        block.stage = 4 - block.stage",
        "        block.stage = random(in: 0..4)",
        "        let n = 2\n        block.stage = n + 1",
        "        if block.stage != 0 { block.stage -= 1 }",
    ] {
        let d = timer(body);
        assert!(errors(&d).is_empty(), "{body}\n{:#?}", errors(&d));
    }
    let d = bloom(
        "    let grow_time = 8min\n\n    on every ~grow_time {\n        return\n    }\n\n    on catch_up(missed: int, away: time) {\n        block.stage = min(block.stage + missed div 2, 4)\n    }",
    );
    assert!(errors(&d).is_empty(), "{d:#?}");
}

#[test]
fn a_write_that_could_leave_the_range_is_said_there() {
    let src_body = "        block.stage += 1";
    let d = timer(src_body);
    let e = d.iter().find(|d| d.code == "P0474").expect("P0474");
    assert_eq!(
        e.message,
        "`block.stage += 1` could go past 4: `block.stage` is `0..4` (bloom.ron)."
    );
    assert_eq!(
        e.help.as_deref(),
        Some(
            "Check it first (`if block.stage == 4 { return }`), or keep it in range with `min(…, 4)`."
        )
    );
    let d = timer("        block.stage -= 1");
    let e = d.iter().find(|d| d.code == "P0474").unwrap();
    assert_eq!(
        e.message,
        "`block.stage -= 1` could go below 0: `block.stage` is `0..4` (bloom.ron)."
    );
    // A call of the block's own functions may change its block: what was known
    // before it is not after.
    let d =
        timer("        if block.stage == 4 { return }\n        step()\n        block.stage += 1");
    assert!(d.iter().any(|d| d.code == "P0474"), "{d:#?}");
    // A number from nowhere it knows is unbounded.
    let d = bloom("    fn set(n: int) {\n        block.stage = n\n    }");
    let e = d.iter().find(|d| d.code == "P0474").unwrap();
    assert!(
        e.message.starts_with("`block.stage = n` could go"),
        "{}",
        e.message
    );
}

#[test]
fn a_comparison_that_can_never_hold_is_said_at_its_number() {
    // b1's shape: the guard that never holds, and the write it let through.
    let d = timer("        if block.stage == 5 { return }\n        block.stage += 1");
    let e = errors(&d);
    let b1 = d.iter().find(|d| d.code == "P0473").expect("P0473");
    assert_eq!(
        b1.message,
        "`block.stage` is `0..4` (bloom.ron), so it can never be 5, and `block.stage += 1` below could go past 4."
    );
    assert_eq!(b1.help.as_deref(), Some("The last stage is 4."));
    assert_eq!(b1.fixes[0].title, "Change to 4");
    assert_eq!(b1.fixes[0].edits[0].insert, "4");
    // One error a cause: the write is not said again.
    assert!(!e.iter().any(|(c, _)| *c == "P0474"), "{e:#?}");
    // With nothing below it, the comparison alone; a number below the range.
    let d = timer("        if -1 == block.stage { return }");
    let e = d.iter().find(|d| d.code == "P0473").unwrap();
    assert_eq!(
        e.message,
        "`block.stage` is `0..4` (bloom.ron), so it can never be -1."
    );
    assert_eq!(e.help.as_deref(), Some("The first stage is 0."));
    assert_eq!(e.fixes[0].title, "Change to 0");
}

#[test]
fn an_item_never_given_vanishes_where_nothing_can_give_it() {
    // b3's shape: said at the first line after the last one that names it.
    let src = "block Bloom {\n    let grow_time = 8min\n\n    on use(player: Player) {\n        let petals = ItemStack.mint(@m:petal, count: 2, reason: \"picked\")\n        player.tell(\"Picked!\")\n        block.stage = 1\n    }\n}\n";
    let d = diagnostics(&[("bloom.pta", src)], &[("bloom.ron", BLOOM_DEF)]);
    let b3 = d.iter().find(|d| d.code == "P0706").expect("P0706");
    assert_eq!(at(src, b3), "tell");
    assert_eq!(
        b3.message,
        "`petals` would vanish here: it's never given to anyone."
    );
    assert_eq!(
        b3.help.as_deref(),
        Some("Give it with `player.receive(petals)`, or `burn(\"…\")` it on purpose.")
    );
    let fix = &b3.fixes[0];
    assert_eq!(fix.title, "Give the petals");
    let mut fixed = src.to_string();
    let e = &fix.edits[0];
    fixed.replace_range(e.range.start as usize..e.range.end as usize, &e.insert);
    assert!(
        fixed.contains("        player.receive(petals)\n        player.tell(\"Picked!\")"),
        "{fixed}"
    );
    // The fix applied, it checks.
    let d = diagnostics(&[("bloom.pta", &fixed)], &[("bloom.ron", BLOOM_DEF)]);
    only_not_built(&d);
    // Burned on purpose, it checks too.
    let burned = src.replace("player.tell(\"Picked!\")", "petals.burn(\"wilted\")");
    let d = diagnostics(&[("bloom.pta", &burned)], &[("bloom.ron", BLOOM_DEF)]);
    only_not_built(&d);
}

/// A bloom that asks whether water is near, `within` as written.
fn near(within: &str) -> Vec<Diagnostic> {
    bloom(&format!(
        "    let grow_time = 8min\n    let reach = 4\n\n    on every ~grow_time {{\n        let n = 3\n        if block.near(@m:water, within: {within}) {{ return }}\n        if n == 2 {{ return }}\n    }}"
    ))
}

#[test]
fn near_looks_a_fixed_distance_from_1_to_16() {
    // A number, or one of the block's settings.
    only_not_built(&near("4"));
    only_not_built(&near("reach"));
    for (within, said) in [
        (
            "20",
            "`near` looks from 1 to 16 blocks away, and this is 20",
        ),
        ("0", "`near` looks from 1 to 16 blocks away, and this is 0"),
        (
            "n",
            "`near` looks a fixed distance: a number from 1 to 16, or one of the block's settings",
        ),
    ] {
        let d = near(within);
        let e: Vec<_> = d.iter().filter(|d| d.code == "P0476").collect();
        assert_eq!(e.len(), 1, "{d:#?}");
        assert_eq!(e[0].message, said);
    }
}

/// D56: a property named as the engine names a block's own state (`up`, `facing`)
/// built, and the engine refused the whole block type at boot.
#[test]
fn a_property_cant_take_a_name_the_engine_keeps() {
    let def = BLOOM_DEF.replace("\"lit\"", "\"up\"");
    let d = diagnostics(
        &[("bloom.pta", "block Bloom {\n}\n")],
        &[("bloom.ron", &def)],
    );
    let p = d
        .iter()
        .find(|d| d.code == "P0477")
        .unwrap_or_else(|| panic!("P0477: {d:#?}"));
    assert_eq!(
        p.message,
        "`up` is a name the engine keeps for a block's orientation or connections, so a property can't take it"
    );
    assert!(p.file.ends_with("bloom.ron"), "{p:#?}");
    assert!(
        def[p.range.start as usize..p.range.end as usize].contains("\"up\""),
        "{p:#?}"
    );
    // A `var` moved into the definition by its fix keeps a name of its own.
    let d = bloom("    var facing = 2");
    let v = d.iter().find(|d| d.code == "P0455").expect("P0455");
    assert!(v.fixes.is_empty(), "{v:#?}");
}

/// D56: a block hearing another holder's event built, and the backend refused it
/// with a message no creator sees as a diagnostic.
#[test]
fn a_block_hears_only_its_own_events() {
    let d = diagnostics(
        &[
            (
                "bloom.pta",
                "block Bloom {\n    on realm.bloomed {\n        return\n    }\n}\n",
            ),
            ("garden.pta", "component Garden {\n    event bloomed\n}\n"),
        ],
        &[("bloom.ron", BLOOM_DEF)],
    );
    let e = errors(&d);
    assert!(
        e.iter().any(|(c, m)| *c == "P0478"
            && m.starts_with("a block hears only the events it raises on its own cells, not `")),
        "{e:#?}"
    );
}

/// blocks-1: `world.break_block` may change the run's own block, as
/// `world.set_block` may: what was known of its properties before it is not after
/// [B6; dec:991-997]. `world.can_edit` changes nothing.
#[test]
fn a_break_forgets_what_was_known_and_asking_does_not() {
    let d = timer(
        "        if block.stage == 4 { return }\n        world.break_block(block.position.above) ?? return\n        block.stage += 1",
    );
    assert!(d.iter().any(|d| d.code == "P0474"), "{d:#?}");
    let d = timer(
        "        if block.stage == 4 { return }\n        if world.can_edit(block.position.above) { block.stage += 1 }",
    );
    assert!(errors(&d).is_empty(), "{d:#?}");
}

const POT_DEF: &str = r#"Block(
    name: "m:pot",
    properties: [(name: "soil", kind: Int(min: 1, max: 3), default: 1)],
)"#;

/// blocks-1: another block's properties, read as its type with
/// `world.block_at(p, as: @kind)`, typed from that type's definition: the mod's own
/// or a dependency's [B6; dec:989-991].
#[test]
fn a_block_read_as_a_type_is_typed_from_its_definition() {
    let body = "    let grow_time = 8min\n\n    on every ~grow_time {\n        let pot = world.block_at(block.position.below, as: @m:pot) ?? return\n        if pot.soil > 2 { block.lit = true }\n        if let b = world.block_at(block.position.above, as: @m:bloom) {\n            if b.stage == 4 { block.stage = 1 }\n        }\n    }";
    let src = format!("block Bloom {{\n{body}\n}}\n");
    let d = diagnostics(
        &[("bloom.pta", &src)],
        &[("bloom.ron", BLOOM_DEF), ("pot.ron", POT_DEF)],
    );
    assert!(errors(&d).is_empty(), "{d:#?}");
    // A dependency's definition types it too.
    let backend =
        backend().expect("an engine checkout: PATINA_MANIFOLD_ENGINE, or one linked at engine/");
    let mut db = db(
        &backend,
        &[("bloom.pta", &src)],
        &[("bloom.ron", BLOOM_DEF)],
    );
    let mut assets = Assets::parse("item m:petal\nblock m:grass\nblock m:water\n");
    assets.add_block(patina_manifold::block_defs::read("bloom.ron", BLOOM_DEF).unwrap());
    assets.add_other_block(patina_manifold::block_defs::read("pot.ron", POT_DEF).unwrap());
    db.set_assets(assets);
    let d = db.build("m", &Default::default()).diagnostics;
    assert!(errors(&d).is_empty(), "{d:#?}");
}

#[test]
fn what_a_block_read_as_a_type_refuses() {
    for (line, code, words) in [
        (
            "let p = world.block_at(block.position.below, as: @m:pot) ?? return\n        if p.dirt > 1 { return }",
            "P0464",
            "`m:pot` has no `dirt`: its properties are those of pot.ron (soil)",
        ),
        (
            "let b = world.block_at(block.position.below, as: @m:bloom) ?? return\n        if b.colour == 1 { return }",
            "P0463",
            "a property that names its values (`colour`: red, blue) isn't built in this compiler yet",
        ),
        (
            "let g = world.block_at(block.position.below, as: @m:grass) ?? return",
            "P0499",
            "no definition of `m:grass` is known, so its properties can't be read",
        ),
        (
            "let k = @m:pot\n        let p = world.block_at(block.position.below, as: k) ?? return",
            "P0450",
            "the type a block is read as is written out here",
        ),
    ] {
        let src = format!(
            "block Bloom {{\n    let grow_time = 8min\n\n    on every ~grow_time {{\n        {line}\n    }}\n}}\n"
        );
        let d = diagnostics(
            &[("bloom.pta", &src)],
            &[("bloom.ron", BLOOM_DEF), ("pot.ron", POT_DEF)],
        );
        let e = errors(&d);
        assert!(
            e.iter().any(|(c, m)| *c == code && m.starts_with(words)),
            "{line}\nwanted {code}: {words}\ngot {e:#?}"
        );
    }
}

/// blocks-1: a block hears its placement, its break and a neighbour's change
/// [B1, B3]. In `on broken` its properties read as they were and can't be written
/// (P0498): its cell holds what replaced it.
#[test]
fn a_block_hears_its_placement_break_and_neighbours() {
    let d = bloom(
        "    let grow_time = 8min\n\n    on placed(by: Player?) {\n        block.stage = 1\n    }\n\n    on broken {\n        if block.stage == 4 { world.set_block(block.position, to: @m:bloom) ?? return }\n    }\n\n    on neighbour_changed(at: BlockPos, was: Block, now: Block, by: Player?) {\n        if now == @m:water { block.lit = true }\n    }",
    );
    assert!(errors(&d).is_empty(), "{d:#?}");
    let src = "block Bloom {\n    let grow_time = 8min\n\n    on broken(by: Player?) {\n        block.stage = 0\n    }\n}\n";
    let d = diagnostics(&[("bloom.pta", src)], &[("bloom.ron", BLOOM_DEF)]);
    let e = d.iter().find(|d| d.code == "P0498").expect("P0498");
    assert_eq!(at(src, e), "stage");
    assert!(
        e.message.starts_with("the block is broken"),
        "{}",
        e.message
    );
    let d = bloom("    let grow_time = 8min\n\n    on neighbor_changed {\n        return\n    }");
    let e = d.iter().find(|d| d.code == "P0501").expect("P0501");
    assert_eq!(e.help.as_deref(), Some("did you mean `neighbour_changed`?"));
}

/// catchup-countdown: a component's `on catch_up` [B5] is checked as a block's: its
/// `missed` counts the component's one timer (P0459 with none or two), and it can't
/// wait (P0885), directly or through a function that waits. With one timer it builds.
#[test]
fn a_components_catch_up_counts_one_timer_and_doesnt_wait() {
    let hive = |body: &str| {
        let src = format!("component Hive {{\n    var honey = 0\n{body}\n}}\n");
        let d = diagnostics(&[("hive.pta", &src)], &[]);
        errors(&d)
    };
    let timer = "    on every 1s {\n        honey += 1\n    }\n";
    let catch_up = "    on catch_up(missed: int, away: time) {\n        honey += missed\n    }\n";
    assert_eq!(hive(&format!("{timer}{catch_up}")), Vec::new());
    let e = hive(catch_up);
    assert_eq!(
        e,
        [(
            "P0459",
            "`Hive` has no `on every`, so `missed` would always be 0".to_string()
        )]
    );
    let e = hive(&format!(
        "{timer}    on every 2s {{\n        honey += 2\n    }}\n{catch_up}"
    ));
    assert_eq!(e.len(), 1, "{e:#?}");
    assert!(e[0].1.starts_with("`Hive` has 2 timers"), "{e:#?}");
    for waits in [
        "    on catch_up(missed: int, away: time) {\n        wait 1s\n        honey += missed\n    }\n",
        "    fn later() {\n        wait 1s\n    }\n    on catch_up(missed: int, away: time) {\n        later()\n    }\n",
    ] {
        let e = hive(&format!("{timer}{waits}"));
        assert!(
            e.iter()
                .any(|(c, m)| *c == "P0885" && m.contains("`on catch_up` can't wait")),
            "{waits}\n{e:#?}"
        );
    }
    // A function it starts may wait: it runs on its own, after the catch-up.
    let starts = "    var running: Task? = none\n    fn later() {\n        wait 1s\n    }\n    on catch_up(missed: int, away: time) {\n        running = start later()\n    }\n";
    assert_eq!(hive(&format!("{timer}{starts}")), Vec::new());
}

/// `src` with each edit of a fix made, from the last to the first.
fn fixed(src: &str, fix: &patina_sema::Fix) -> String {
    let mut out = src.to_string();
    let mut edits: Vec<_> = fix.edits.iter().collect();
    edits.sort_by_key(|e| std::cmp::Reverse(e.range.start));
    for e in edits {
        assert_eq!(e.file, None, "{fix:#?}");
        out.replace_range(e.range.start as usize..e.range.end as usize, &e.insert);
    }
    out
}

#[test]
fn a_chance_written_as_an_if_is_moved_into_the_timers_header() {
    // B4: a chance written as an `if` inside the handler runs every roll, so the
    // build offers to move it into the header (dec: "Block timers are `on every`").
    for (body, said_at, header, after) in [
        // The whole body under a draw: the header takes its chance, the body its
        // lines.
        (
            "    on every 2s {\n        if random(in: 0..99) < 5 {\n            block.stage = 1\n            block.lit = true\n        }\n    }",
            "random(in: 0..99) < 5",
            "on every 2s, chance: 0.05",
            "    on every 2s, chance: 0.05 {\n        block.stage = 1\n        block.lit = true\n    }",
        ),
        // A timer with a chance already: the two multiply.
        (
            "    on every 20t, chance: 0.5 {\n        if random(in: 0 until 4) < 1 { block.stage = 1 }\n    }",
            "random(in: 0 until 4) < 1",
            "on every 20t, chance: 0.125",
            "    on every 20t, chance: 0.125 {\n        block.stage = 1\n    }",
        ),
        // Its opening line leaving most runs: the rest runs on the other rolls, and
        // a `~` timer's average grows by the chance.
        (
            "    on every ~grow_time {\n        if random(in: 0.0..1.0) >= 0.25 { return }\n        block.stage = 1\n    }",
            "random(in: 0.0..1.0) >= 0.25",
            "on every ~grow_time / 0.25",
            "    on every ~grow_time / 0.25 {\n        block.stage = 1\n    }",
        ),
        // The draw on the right.
        (
            "    on every 2s {\n        if 0.1 > random(in: 0.0..1.0) {\n            block.stage = 1\n        }\n    }",
            "0.1 > random(in: 0.0..1.0)",
            "on every 2s, chance: 0.1",
            "    on every 2s, chance: 0.1 {\n        block.stage = 1\n    }",
        ),
        // A setting under a draw from 0 to 1 is the chance itself.
        (
            "    let rarity = 0.05\n\n    on every 2s {\n        if random(in: 0.0..1.0) < rarity {\n            block.stage = 1\n        }\n    }",
            "random(in: 0.0..1.0) < rarity",
            "on every 2s, chance: rarity",
            "    let rarity = 0.05\n\n    on every 2s, chance: rarity {\n        block.stage = 1\n    }",
        ),
    ] {
        // The definition's setting, declared.
        let body = &format!("    let grow_time = 8min\n\n{body}");
        let after = &format!("    let grow_time = 8min\n\n{after}");
        let src = format!("block Bloom {{\n{body}\n}}\n");
        let d = bloom(body);
        only_not_built(&d);
        let hint = d
            .iter()
            .find(|d| d.code == "P0518")
            .unwrap_or_else(|| panic!("P0518 for\n{body}\n{d:#?}"));
        assert_eq!(hint.severity, Severity::Warning);
        assert_eq!(at(&src, hint), said_at, "{body}");
        assert_eq!(
            hint.message,
            "this chance is rolled in the handler, every time the timer runs: in the timer's header, it is drawn for the block's type at once and nothing runs between"
        );
        assert_eq!(
            hint.help.as_deref(),
            Some(format!("move it into the header: `{header}`").as_str())
        );
        let fix = &hint.fixes[0];
        assert_eq!(fix.title, "Move the chance into the timer's header");
        let after_src = format!("block Bloom {{\n{after}\n}}\n");
        assert_eq!(fixed(&src, fix), after_src, "{body}");
        // What the fix leaves builds, and is not said again.
        let d = bloom(after);
        only_not_built(&d);
        assert!(!d.iter().any(|d| d.code == "P0518"), "{d:#?}");
    }
    // Not a chance the header can take: an `else`, other lines after the `if`, a
    // chance from a local, a draw that is always or never under it, a range timer,
    // and a component's timer, which runs exactly (P0451).
    for body in [
        "    on every 2s {\n        if random(in: 0..99) < 5 {\n            block.stage = 1\n        } else {\n            block.stage = 2\n        }\n    }",
        "    on every 2s {\n        if random(in: 0..99) < 5 {\n            block.stage = 1\n        }\n        block.lit = true\n    }",
        "    on every 2s {\n        let n = 5\n        if random(in: 0..99) < n {\n            block.stage = 1\n        }\n    }",
        "    on every 2s {\n        if random(in: 0..99) < 100 {\n            block.stage = 1\n        }\n    }",
        "    on every 6min..10min {\n        if random(in: 0..99) < 5 {\n            block.stage = 1\n        }\n    }",
        "    on every 2s {\n        if block.stage < 3 {\n            block.stage = 1\n        }\n    }",
    ] {
        let d = bloom(&format!("    let grow_time = 8min\n\n{body}"));
        assert!(!d.iter().any(|d| d.code == "P0518"), "{body}\n{d:#?}");
    }
    let d = diagnostics(
        &[(
            "hive.pta",
            "component Hive {\n    var honey = 0\n\n    on every 2s {\n        if random(in: 0..99) < 5 {\n            honey += 1\n        }\n    }\n}\n",
        )],
        &[],
    );
    assert!(!d.iter().any(|d| d.code == "P0518"), "{d:#?}");
}
