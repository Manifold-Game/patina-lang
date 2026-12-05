//! Rung 8, the freeze spell (`examples/scripts/09-freeze-spell`), against Manifold's
//! real host bundle: a trait in one mod, offered by components of a second, called
//! by a third that has never heard of the second.
//!
//! This file is the first that builds more than one mod. Each mod is a database of
//! its own; a mod sees of its dependencies only their `pub` surface
//! (`Db::interface`, `Db::set_interfaces`). The example's conveyor is a `block`
//! script, which this compiler does not read yet, so the second mod's part is
//! played by the same script as a component (`conveyor()`), line for line.
//! Without an engine it fails (`review_driver_support/engine.rs`).

use std::path::PathBuf;
use std::sync::Arc;

use patina_db::{Build, Db};
use patina_manifold::Backend;
use patina_sema::{Assets, Diagnostic, Interface};
use patina_syntax::LineIndex;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[path = "review_driver_support/engine.rs"]
mod engine;
use engine::backend;

fn read(rel: &str) -> String {
    std::fs::read_to_string(root().join(rel)).unwrap()
}

fn assets() -> Assets {
    let mut a = Assets::parse(&read("examples/assets.txt"));
    patina_manifold::assets::finish(&mut a);
    a
}

const FOLDER: &str = "examples/scripts/09-freeze-spell";

/// A mod of its own: its scripts, and the surfaces of what it depends on.
fn a_mod(backend: &Arc<Backend>, files: &[(&str, &str)], deps: &[Interface]) -> Db {
    let mut db = Db::new(Arc::clone(backend));
    db.set_verify(true);
    db.set_assets(assets());
    for (path, text) in files {
        db.set_file(path, text.to_string());
    }
    db.set_interfaces(deps.to_vec());
    db
}

/// The base library's part of the example: `Freezable`, as written.
fn freezable() -> String {
    read(&format!("{FOLDER}/base__freezable.pta"))
}

/// The surface of the mod `base` holding the example's trait.
fn base(backend: &Arc<Backend>) -> Interface {
    a_mod(backend, &[("scripts/freezable.pta", &freezable())], &[]).interface("base")
}

/// A `block` script of the example as the component it stands in as: the same
/// lines, with the block's `frozen` property as a synced var on the line the
/// example gives to a comment. Line numbers hold.
fn as_component(text: &str) -> String {
    let out = text
        .replace(
            "block Conveyor: Freezable {",
            "component Conveyor: Freezable {",
        )
        .replace(
            "    // conveyor.block.ron: whether it is frozen (no engine moves things on a belt yet)",
            "    sync var frozen = false",
        )
        .replace("block.frozen", "frozen");
    assert_eq!(out.lines().count(), text.lines().count());
    assert!(out.contains("sync var frozen") && !out.contains("block"));
    out
}

fn conveyor() -> String {
    as_component(&read(&format!("{FOLDER}/beltworks__conveyor.pta")))
}

/// A diagnostic as (line, token, message, help, fix).
fn seen(db: &Db, d: &Diagnostic) -> (u32, String, String, String, String) {
    let text = db.file(&d.file).unwrap_or("");
    let at = LineIndex::new(text).line_col(d.range.start);
    (
        at.line,
        text.get(d.range.start as usize..d.range.end as usize)
            .unwrap_or("")
            .to_string(),
        d.message.clone(),
        d.help.clone().unwrap_or_default(),
        d.fixes.first().map(|f| f.title.clone()).unwrap_or_default(),
    )
}

fn errors(b: &Build) -> Vec<&Diagnostic> {
    b.diagnostics.iter().filter(|d| d.is_error()).collect()
}

fn first_error(b: &Build) -> &Diagnostic {
    errors(b)
        .first()
        .copied()
        .unwrap_or_else(|| panic!("no error: {:?}", b.diagnostics))
}

/// The one error of a build, as (code, line, token, message).
fn only(db: &Db, b: &Build) -> (&'static str, u32, String, String) {
    let e = errors(b);
    assert_eq!(e.len(), 1, "one error wanted: {e:#?}");
    let (line, token, message, ..) = seen(db, e[0]);
    (e[0].code, line, token, message)
}

fn clean(b: &Build) {
    assert!(errors(b).is_empty(), "no error wanted: {:#?}", errors(b));
    assert!(b.linked.is_some(), "it links");
}

fn fixed(text: &str, d: &Diagnostic) -> String {
    let mut out = text.to_string();
    for e in d.fixes[0].edits.iter().rev() {
        out.replace_range(e.range.start as usize..e.range.end as usize, &e.insert);
    }
    out
}

/// The mistake's expected first error, from its `.expect.json`.
fn expected(name: &str) -> (u32, String, String, String, String) {
    let text = read(&format!("{FOLDER}/mistakes/{name}.expect.json"));
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    let s = |k: &str| v[k].as_str().unwrap_or_default().to_string();
    (
        v["line"].as_u64().unwrap() as u32,
        s("token"),
        s("message"),
        s("help"),
        s("fix"),
    )
}

// ---- a mod's `pub` surface ----------------------------------------------------------

/// The surface is the `pub` declarations and nothing else: no private type, no
/// component, no function's code but a trait's default.
#[test]
fn a_mods_surface_is_what_it_declares_pub() {
    let Some(backend) = backend() else { return };
    let src = "pub enum Reason { melted, broken }
enum Quiet { a, b }
pub struct Chill {
    depth: distance
    how: Reason = .melted
    fn deeper() -> distance => depth * 2
}
struct Hidden { x: int }
pub trait Freezable {
    fn freeze(duration: time) acts
    fn is_frozen() -> bool => false
    event thawed()
}
trait Private { fn go() }
component Keeper {
    var n = 0
    pub fn count() -> int { return n }
}
";
    let mut db = a_mod(&backend, &[("scripts/base.pta", src)], &[]);
    clean(&db.build("base", &Default::default()));
    let surface = db.interface("base");
    assert_eq!(surface.module, "base");
    assert_eq!(
        surface.text,
        "pub enum Reason { melted, broken }

pub struct Chill {
    depth: distance
    how: Reason = .melted
}

pub trait Freezable {
    fn freeze(duration: time) acts
    fn is_frozen() -> bool => false
    event thawed()
}

"
    );
    // An edit to a body, a private item or a comment gives the same surface.
    let edited = src
        .replace("return n", "return n + 1")
        .replace("enum Quiet { a, b }", "// quiet\nenum Quiet { a, b, c }");
    let mut again = a_mod(&backend, &[("scripts/base.pta", &edited)], &[]);
    assert_eq!(again.interface("base"), surface);
}

/// A component of another mod offers the base library's trait, by its bare name,
/// and builds against the surface alone.
#[test]
fn a_component_offers_a_dependencys_trait() {
    let Some(backend) = backend() else { return };
    let base = base(&backend);
    assert!(
        base.text.starts_with("pub trait Freezable {"),
        "{}",
        base.text
    );
    let mut belt = a_mod(&backend, &[("scripts/conveyor.pta", &conveyor())], &[base]);
    clean(&belt.build("beltworks", &Default::default()));
}

/// Without the dependency there is no such trait: a mod that is not listed is
/// unknown to the build.
#[test]
fn a_trait_of_a_mod_that_is_no_dependency_does_not_exist() {
    let Some(backend) = backend() else { return };
    let mut belt = a_mod(&backend, &[("scripts/conveyor.pta", &conveyor())], &[]);
    let b = belt.build("beltworks", &Default::default());
    let e = first_error(&b);
    assert_eq!(
        (
            e.code,
            seen(&belt, e).0,
            seen(&belt, e).1,
            e.message.as_str()
        ),
        (
            "P0421",
            4,
            "Freezable".to_string(),
            "there is no trait `Freezable`"
        )
    );
}

/// The surface is part of what a build is: the same scripts against another
/// surface are checked again, never reused (verify mode would say P0991).
#[test]
fn a_changed_surface_is_a_changed_build() {
    let Some(backend) = backend() else { return };
    let mut belt = a_mod(
        &backend,
        &[("scripts/conveyor.pta", &conveyor())],
        &[base(&backend)],
    );
    clean(&belt.build("beltworks", &Default::default()));
    // The trait now wants a distance too.
    let wider = freezable().replace(
        "fn freeze(duration: time) acts",
        "fn freeze(duration: time, reach: distance) acts",
    );
    let wider = a_mod(&backend, &[("scripts/freezable.pta", &wider)], &[]).interface("base");
    belt.set_interfaces(vec![wider]);
    let b = belt.build("beltworks", &Default::default());
    assert_eq!(
        only(&belt, &b),
        (
            "P0426",
            6,
            "freeze".to_string(),
            "`freeze` must be exactly as `Freezable` says: `fn freeze(duration: time, reach: distance) acts`"
                .to_string()
        )
    );
    // And back: it builds as it did.
    belt.set_interfaces(vec![base(&backend)]);
    clean(&belt.build("beltworks", &Default::default()));
}

// ---- offering a trait ---------------------------------------------------------------

/// r2, on the component the conveyor stands in as: the same line, token, message,
/// help and fix as the example's `.expect.json`.
#[test]
fn r2_a_result_that_is_not_the_traits() {
    let Some(backend) = backend() else { return };
    let text = as_component(&read(&format!("{FOLDER}/mistakes/r2.pta")));
    let mut belt = a_mod(
        &backend,
        &[("scripts/conveyor.pta", &text)],
        &[base(&backend)],
    );
    let b = belt.build("beltworks", &Default::default());
    let e = first_error(&b);
    assert_eq!(e.code, "P0428");
    assert_eq!(seen(&belt, e), expected("r2"));
    // The fix writes the trait's type; what the function gives is then the next
    // thing to put right (`=> 0` is no bool), at its own place.
    let after = fixed(&text, e);
    assert!(after.contains("fn is_frozen() -> bool => 0"), "{after}");
    let mut belt = a_mod(
        &backend,
        &[("scripts/conveyor.pta", &after)],
        &[base(&backend)],
    );
    let b = belt.build("beltworks", &Default::default());
    assert_eq!(seen(&belt, first_error(&b)).0, 11);
    assert_ne!(first_error(&b).code, "P0428");
}

/// A function the trait promises and the component lacks is asked for by its
/// signature; one the trait gives a default for may be left out, and is then the
/// component's own function with the trait's code.
#[test]
fn a_missing_function_is_asked_for_and_a_default_is_given() {
    let Some(backend) = backend() else { return };
    let base = base(&backend);
    let missing = "component Crate: Freezable {\n    var cold = false\n}\n";
    let mut db = a_mod(
        &backend,
        &[("scripts/crate.pta", missing)],
        std::slice::from_ref(&base),
    );
    let b = db.build("beltworks", &Default::default());
    let e = first_error(&b);
    assert_eq!(
        (e.code, seen(&db, e).0, seen(&db, e).1, e.message.as_str()),
        (
            "P0425",
            1,
            "Crate".to_string(),
            "`Crate` offers `Freezable`, so it needs `freeze`"
        )
    );
    assert_eq!(
        e.help.as_deref(),
        Some("add `fn freeze(duration: time) acts { … }` to `Crate`")
    );

    let with = "component Crate: Freezable {\n    var cold = false\n    fn freeze(duration: time) acts { cold = true }\n    fn thaw() acts { cold = false }\n}\n";
    let mut db = a_mod(&backend, &[("scripts/crate.pta", with)], &[base]);
    let b = db.build("beltworks", &Default::default());
    clean(&b);
    let linked = b.linked.as_ref().unwrap();
    let names: Vec<&str> = linked
        .pir
        .functions
        .iter()
        .map(|f| f.name.as_str())
        .collect();
    assert!(names.contains(&"Crate.freeze"), "{names:?}");
    // The default it left out, compiled into this mod as its own.
    assert!(names.contains(&"Crate.is_frozen"), "{names:?}");
    let pir = patina_ir::print::function(
        linked
            .pir
            .functions
            .iter()
            .find(|f| f.name == "Crate.is_frozen")
            .unwrap(),
    );
    assert!(pir.contains("return 0i32"), "{pir}");
}

/// A default may call the trait's other functions: in an offerer it calls that
/// offerer's own.
#[test]
fn a_default_calls_the_offerers_own_functions() {
    let Some(backend) = backend() else { return };
    let src = "pub trait Lamp {
    fn lit() -> bool
    fn dark() -> bool => !lit()
}
";
    let lamps = a_mod(&backend, &[("scripts/lamp.pta", src)], &[]).interface("base");
    let user = "component Torch: Lamp {
    var burning = true
    fn lit() -> bool => burning
}
";
    let mut db = a_mod(&backend, &[("scripts/torch.pta", user)], &[lamps]);
    // Linked as written, before the optimiser inlines `lit` (`patina_ir::opt`).
    let b = patina_ir::opt::without(|| db.build("camp", &Default::default()));
    clean(&b);
    let linked = b.linked.as_ref().unwrap();
    let dark = linked
        .pir
        .functions
        .iter()
        .find(|f| f.name == "Torch.dark")
        .expect("the default is the torch's own");
    assert!(
        patina_ir::print::function(dark).contains("Torch.lit"),
        "{}",
        patina_ir::print::function(dark)
    );
}

/// A default uses only what its trait itself promises: its parameters and the
/// trait's other functions [X3]. The error is in the trait's mod, at the name.
#[test]
fn a_default_uses_only_what_its_trait_promises() {
    let Some(backend) = backend() else { return };
    let src = "pub trait Freezable {
    fn freeze(duration: time) acts
    fn is_frozen() -> bool => frozen
    fn colder(than: time) -> bool => than > 1s && is_frozen()
    fn where_it_is() -> bool => entity.is_frozen()
}
";
    let mut db = a_mod(&backend, &[("scripts/freezable.pta", src)], &[]);
    let b = db.build("base", &Default::default());
    let got: Vec<_> = errors(&b)
        .iter()
        .map(|e| (e.code, seen(&db, e).0, seen(&db, e).1, e.message.clone()))
        .collect();
    assert_eq!(
        got,
        [
            (
                "P0435",
                3,
                "frozen".to_string(),
                "A default can use only what `Freezable` itself promises, and `frozen` isn't one of its functions."
                    .to_string()
            ),
            (
                "P0435",
                5,
                "entity".to_string(),
                "A default can use only what `Freezable` itself promises, and `entity` isn't one of its functions."
                    .to_string()
            ),
        ]
    );
}

/// A trait's function can't wait: the error is at the `wait`, and `start` is the
/// way (the conveyor's own `freeze` does exactly that).
#[test]
fn a_traits_function_cannot_wait() {
    let Some(backend) = backend() else { return };
    let base = base(&backend);
    let waits = conveyor().replace("        start thaw_in(duration)", "        wait duration");
    let mut db = a_mod(
        &backend,
        &[("scripts/conveyor.pta", &waits)],
        std::slice::from_ref(&base),
    );
    let b = db.build("beltworks", &Default::default());
    let e = first_error(&b);
    assert_eq!(
        (e.code, seen(&db, e).0, seen(&db, e).1, e.message.as_str()),
        (
            "P0818",
            8,
            "wait".to_string(),
            "`freeze` is one of `Freezable`'s functions, and a trait's function can't `wait`."
        )
    );
    assert_eq!(
        e.help.as_deref(),
        Some("Put the waiting part in its own function and `start` it.")
    );
    // Calling a function that waits is waiting too.
    let calls = conveyor().replace(
        "        start thaw_in(duration)",
        "        thaw_in(duration)",
    );
    let mut db = a_mod(&backend, &[("scripts/conveyor.pta", &calls)], &[base]);
    let b = db.build("beltworks", &Default::default());
    let e = first_error(&b);
    assert_eq!(
        (e.code, seen(&db, e).0, seen(&db, e).1),
        ("P0818", 6, "freeze".to_string())
    );
}

/// A trait's events are the offerer's own: it raises them, and a component of its
/// mod that needs it hears them.
#[test]
fn a_traits_event_is_the_offerers_to_raise() {
    let Some(backend) = backend() else { return };
    let log = "component BeltLog {
    needs belt: Conveyor
    var thaws = 0
    on belt.thawed { thaws += 1 }
}
";
    let mut db = a_mod(
        &backend,
        &[
            ("scripts/conveyor.pta", &conveyor()),
            ("scripts/log.pta", log),
        ],
        &[base(&backend)],
    );
    clean(&db.build("beltworks", &Default::default()));
    // Without the trait there is no such event to raise.
    let alone = conveyor()
        .replace("component Conveyor: Freezable {", "component Conveyor {")
        .replace(
            "fn freeze(duration: time) acts",
            "fn freeze(duration: time)",
        )
        .replace("fn thaw() acts", "fn thaw()");
    let mut db = a_mod(
        &backend,
        &[("scripts/conveyor.pta", &alone)],
        &[base(&backend)],
    );
    let b = db.build("beltworks", &Default::default());
    assert_eq!(first_error(&b).code, "P0504");
}

/// What this compiler does not build of offering, said at the trait's name.
#[test]
fn what_offering_does_not_build_yet() {
    let Some(backend) = backend() else { return };
    let src = "enum Oops { bad }
trait Risky { fn go(n: int) -> int fails Oops }
component Brave: Risky {
    var n = 0
    fn go(n2: int) -> int fails Oops { return n2 }
}
component Twice: Calm, Calm { var n = 0 }
trait Calm { }
";
    let mut db = a_mod(&backend, &[("scripts/p.pta", src)], &[]);
    let b = db.build("game", &Default::default());
    let got: Vec<_> = errors(&b)
        .iter()
        .map(|e| (e.code, seen(&db, e).0, seen(&db, e).1, e.message.clone()))
        .collect();
    // A component offers a trait's function that can fail (crossmod-1): only the
    // second offer of `Calm` is refused.
    assert_eq!(
        got,
        [(
            "P0402",
            7,
            "Calm".to_string(),
            "`Twice` already offers `Calm`".to_string()
        ),]
    );
}

// ---- names across mods --------------------------------------------------------------

/// A type named by a mod this one does not depend on: one error at the mod's name,
/// in r1's words. (r1 itself names it in a query: `the_freeze_spell`, below.)
#[test]
fn a_mod_that_is_no_dependency_is_unknown_wherever_a_type_is_written() {
    let Some(backend) = backend() else { return };
    let src = "component Nova {
    needs belt: beltworks.Conveyor
    fn f(x: beltworks.Speed) -> int { return 1 }
    on use() { let y: beltworks.Conveyor? = none }
}
";
    let mut db = a_mod(&backend, &[("scripts/nova.pta", src)], &[base(&backend)]);
    let b = db.build("frostcraft", &Default::default());
    let got: Vec<_> = errors(&b)
        .iter()
        .map(|e| (e.code, seen(&db, e).0, seen(&db, e).1, e.message.clone()))
        .collect();
    let want = |line| {
        (
            "P0608",
            line,
            "beltworks".to_string(),
            "frostcraft doesn't depend on beltworks.".to_string(),
        )
    };
    assert_eq!(got, [want(2), want(3), want(4)]);
    assert_eq!(
        errors(&b)[0].help.as_deref(),
        Some(
            "A mod you don't depend on is unknown here. Use a trait from a mod both depend on, or add `beltworks` under `[deps]` in mod.toml."
        )
    );
}

/// A dependency's type may be named by its mod; a type the mod does not have is
/// said so.
#[test]
fn a_dependencys_type_may_be_named_by_its_mod() {
    let Some(backend) = backend() else { return };
    let kinds = "pub enum Reason { melted, broken }\n";
    let base = a_mod(&backend, &[("scripts/k.pta", kinds)], &[]).interface("base");
    let src = "component C {
    fn why(r: base.Reason) -> bool { return r == .melted }
    fn how(r: base.Method) -> bool { return true }
}
";
    let mut db = a_mod(&backend, &[("scripts/c.pta", src)], &[base]);
    let b = db.build("frostcraft", &Default::default());
    assert_eq!(
        only(&db, &b),
        (
            "P0201",
            3,
            "Method".to_string(),
            "there is no type `Method`".to_string()
        )
    );
}

/// The mod's own names win over a dependency's, so adding a dependency never
/// changes existing code; a name two dependencies share is neither's, and using it
/// says so [X1].
#[test]
fn own_names_win_and_a_name_two_dependencies_share_is_an_error_where_used() {
    let Some(backend) = backend() else { return };
    let one = a_mod(
        &backend,
        &[(
            "scripts/a.pta",
            "pub enum Mood { calm, cross }\npub enum Tone { low, high }\n",
        )],
        &[],
    )
    .interface("one");
    let two = a_mod(
        &backend,
        &[("scripts/b.pta", "pub enum Mood { glad, sad, mad }\n")],
        &[],
    )
    .interface("two");
    // Its own `Tone` has a case the dependency's lacks: it is the one in scope.
    let own = "enum Tone { flat }
component C {
    fn f() -> Tone { return .flat }
}
";
    let mut db = a_mod(
        &backend,
        &[("scripts/c.pta", own)],
        &[one.clone(), two.clone()],
    );
    clean(&db.build("three", &Default::default()));

    let uses = "component C {\n    fn g(m: Mood) -> int { return 1 }\n}\n";
    let mut db = a_mod(&backend, &[("scripts/c.pta", uses)], &[one.clone(), two]);
    let b = db.build("three", &Default::default());
    assert_eq!(
        only(&db, &b),
        (
            "P0609",
            2,
            "Mood".to_string(),
            "`Mood` is a type of both `one` and `two`, so this can't say which.".to_string()
        )
    );
    // With one of them alone it is that one's.
    let mut db = a_mod(&backend, &[("scripts/c.pta", uses)], &[one]);
    clean(&db.build("three", &Default::default()));
}

/// What is `pub` is `pub` all the way down, and a `pub` trait's functions take and
/// give only what can be handed to another mod: since rung 13 a player (its lasting
/// id), an asset (its key) and a value that may be missing cross too, and since the
/// X4 batch a `text`; a task doesn't.
#[test]
fn a_pub_signature_is_pub_all_the_way_down_and_crosses() {
    let Some(backend) = backend() else { return };
    let src = "enum Reason { melted, broken }
pub struct Chill { why: Reason }
pub trait Freezable {
    fn freeze(why: Reason) acts
    fn say(words: text) acts
    fn who() -> Player
    fn maybe(n: int?)
    fn after(t: Task)
}
trait Inside {
    fn say(words: text, why: Reason) acts
}
";
    let mut db = a_mod(&backend, &[("scripts/p.pta", src)], &[]);
    let b = db.build("base", &Default::default());
    let got: Vec<_> = errors(&b)
        .iter()
        .map(|e| (e.code, seen(&db, e).0, seen(&db, e).1, e.message.clone()))
        .collect();
    assert_eq!(
        got,
        [
            (
                "P0417",
                2,
                "Reason".to_string(),
                "`Chill` is `pub`, and `Reason` isn't: another mod couldn't say what it holds".to_string()
            ),
            (
                "P0417",
                4,
                "Reason".to_string(),
                "`Freezable` is `pub`, and `Reason` isn't: another mod couldn't say what `freeze` takes and gives"
                    .to_string()
            ),
            (
                "P0443",
                8,
                "Task".to_string(),
                "`Task` can't cross between mods in this compiler yet.".to_string()
            ),
        ]
    );
}

// ---- things, queries and what a match is over ---------------------------------------

/// A build's errors as (code, line, token, message).
type Said = Vec<(&'static str, u32, String, String)>;

/// The errors of a mod `frostcraft` built from `src` against the base library's
/// surface.
fn frostcraft_says(src: &str) -> Option<Said> {
    let backend = backend()?;
    let mut db = a_mod(&backend, &[("scripts/nova.pta", src)], &[base(&backend)]);
    let b = db.build("frostcraft", &Default::default());
    Some(
        errors(&b)
            .iter()
            .map(|e| (e.code, seen(&db, e).0, seen(&db, e).1, e.message.clone()))
            .collect(),
    )
}

/// On a thing, only what its trait promises can be called, plus `.entity` and
/// `.position` [X3]; a struct is no thing.
#[test]
fn a_thing_has_what_its_trait_promises() {
    let Some(got) = frostcraft_says(
        "struct Chill { depth: int }
component Nova {
    fn f(thing: Freezable) -> Entity {
        thing.melt()
        let x = thing.frozen
        thing.freeze
        return thing.entity
    }
    fn g() {
        f(Chill(depth: 1))
    }
}
",
    ) else {
        return;
    };
    assert_eq!(
        got,
        [
            (
                "P0438",
                4,
                "melt".to_string(),
                "A `Freezable` has no `melt`.".to_string()
            ),
            (
                "P0438",
                5,
                "frozen".to_string(),
                "A `Freezable` has no `frozen`.".to_string()
            ),
            (
                "P0212",
                6,
                "freeze".to_string(),
                "`freeze` is a function: call it with `( )`".to_string()
            ),
            (
                "P0437",
                10,
                "Chill(depth: 1)".to_string(),
                "A struct can't be held as a `Freezable`: no struct offers it, so it holds only a thing found in the world."
                    .to_string()
            ),
        ]
    );
}

/// The help of a call the trait doesn't promise names what it does.
#[test]
fn a_things_help_names_what_can_be_called() {
    let Some(backend) = backend() else { return };
    let src = "component Nova {\n    fn f(thing: Freezable) { thing.melt() }\n}\n";
    let mut db = a_mod(&backend, &[("scripts/nova.pta", src)], &[base(&backend)]);
    let b = db.build("frostcraft", &Default::default());
    assert_eq!(
        first_error(&b).help.as_deref(),
        Some(
            "You can only call what `Freezable` promises: `freeze`, `thaw`, `is_frozen`. `.entity`, `.block` and `.position` work too."
        )
    );
}

/// What a query takes: a trait or a component, then `within:` and `of:` together.
/// A type of a mod that is no dependency is r1's error, at the mod's name.
#[test]
fn what_a_query_takes() {
    let Some(got) = frostcraft_says(
        "enum Phase { waiting, playing }
component Nova {
    let radius = 6m
    fn f(at: Vec3) {
        for a in world.all(beltworks.Conveyor, within: radius, of: at) { }
        for b in world.all(Phase) { }
        for c in world.all(Belt) { }
        for d in world.all(Freezable, within: radius) { }
        for e in world.all(Freezable, of: at) { }
        for g in world.all(Freezable, near: at) { }
        for i in world.all() { }
        for j in radius { }
    }
}
",
    ) else {
        return;
    };
    let want: Said = vec![
        (
            "P0608",
            5,
            "beltworks".to_string(),
            "frostcraft doesn't depend on beltworks.".to_string(),
        ),
        (
            "P0912",
            6,
            "Phase".to_string(),
            "`world.all` finds things by a component or a trait, and `Phase` is neither."
                .to_string(),
        ),
        (
            "P0912",
            7,
            "Belt".to_string(),
            "there is no component or trait `Belt`".to_string(),
        ),
        (
            "P0913",
            8,
            "all".to_string(),
            "`within:` needs `of:`, the place to measure from.".to_string(),
        ),
        (
            "P0913",
            9,
            "all".to_string(),
            "`of:` needs `within:`, how far to look.".to_string(),
        ),
        (
            "P0913",
            10,
            "near".to_string(),
            "`world.all` takes what to find, then `within:` and `of:`".to_string(),
        ),
        (
            "P0912",
            11,
            "all".to_string(),
            "`world.all` needs what to find: a component or a trait".to_string(),
        ),
        (
            "P0906",
            12,
            "radius".to_string(),
            "`for` loops over a list: one from a query, or one written out (`for n in [3, 2, 1]`)"
                .to_string(),
        ),
    ];
    assert_eq!(got, want);
}

/// A match on another mod's enum needs `else`: that mod may add a case [O1].
#[test]
fn a_match_on_another_mods_enum_needs_else() {
    let Some(backend) = backend() else { return };
    let kinds = "pub enum Reason { melted, broken }\npub enum Loss { none_left, some(n: int) }\n";
    let base = a_mod(&backend, &[("scripts/k.pta", kinds)], &[]).interface("base");
    let src = "component C {
    fn a(r: Reason) -> int {
        return match r {
            .melted => 1
            .broken => 2
        }
    }
    fn b(l: Loss) -> int {
        return match l {
            .none_left => 0
            .some(n) => n
        }
    }
    fn c(r: Reason) -> int {
        return match r {
            .melted => 1
            else => 2
        }
    }
}
";
    let mut db = a_mod(&backend, &[("scripts/c.pta", src)], &[base]);
    let b = db.build("frostcraft", &Default::default());
    let got: Vec<_> = errors(&b)
        .iter()
        .map(|e| (e.code, seen(&db, e).0, e.message.clone()))
        .collect();
    assert_eq!(
        got,
        [
            (
                "P0715",
                3,
                "`Reason` belongs to `base`, which may add a case later: this match needs `else`."
                    .to_string()
            ),
            (
                "P0715",
                9,
                "`Loss` belongs to `base`, which may add a case later: this match needs `else`."
                    .to_string()
            ),
        ]
    );
    // In its own mod the same matches are whole.
    let own = format!("{kinds}{src}");
    let mut db = a_mod(&backend, &[("scripts/c.pta", &own)], &[]);
    assert!(errors(&db.build("base", &Default::default())).is_empty());
}

/// What a predicted handler may do with what the world holds: nothing outside
/// `server { }`; inside, a call through a trait as a server handler makes one [P3;
/// the owner's decision, 2026-12-04].
#[test]
fn predicted_code_and_the_world() {
    let Some(got) = frostcraft_says(
        "component Nova {
    sync var casts = 0
    fn chill(thing: Freezable) { thing.freeze(1s) }
    fn count() -> int { return world.all(Freezable).count }
    predicted on press(@frostcraft:nova) {
        casts += 1
        let n = world.all(Freezable).count
        let m = count()
        server {
            for thing in world.all(Freezable) {
                thing.freeze(5s)
                chill(thing)
            }
        }
    }
}
",
    ) else {
        return;
    };
    let got: Vec<_> = got.into_iter().map(|(c, l, _, m)| (c, l, m)).collect();
    assert_eq!(
        got,
        [
            (
                "P0848",
                7,
                "`world.all` asks the server's world, so in predicted code it goes in `server { }`".to_string()
            ),
            (
                "P0841",
                8,
                "`count` can't run in predicted code: it asks `world.all` (scripts/nova.pta line 4)".to_string()
            ),
        ]
    );
}

/// A call through a trait inside `server { }` of a predicted handler is the server's,
/// as in a server handler: directly, and through a function that makes one. The mod
/// links [P3; the owner's decision, 2026-12-04].
#[test]
fn a_call_through_a_trait_inside_server_is_the_servers() {
    let Some(backend) = backend() else { return };
    let src = "component Nova {
    sync var casts = 0
    fn chill(thing: Freezable) { thing.freeze(1s) }
    predicted on press(@frostcraft:nova) {
        casts += 1
        server {
            for thing in world.all(Freezable) {
                thing.freeze(5s)
                chill(thing)
            }
        }
    }
}
";
    let mut db = a_mod(&backend, &[("scripts/nova.pta", src)], &[base(&backend)]);
    clean(&db.build("frostcraft", &Default::default()));
}

/// Outside `server { }` it is P0849, and the fix wraps it in a block; a function
/// that makes one is unsafe there as any server-only function is (P0841).
#[test]
fn a_call_through_a_trait_outside_server_is_p0849() {
    let Some(backend) = backend() else { return };
    let src = "component Nova {
    sync var casts = 0
    fn chill(thing: Freezable) { thing.freeze(1s) }
    predicted on press(@frostcraft:nova) {
        casts += 1
        if let thing = entity.Freezable? {
            thing.freeze(5s)
            chill(thing)
        }
    }
}
";
    let mut db = a_mod(&backend, &[("scripts/nova.pta", src)], &[base(&backend)]);
    let b = db.build("frostcraft", &Default::default());
    let got: Vec<_> = errors(&b)
        .iter()
        .map(|e| (e.code, seen(&db, e).0))
        .collect();
    assert_eq!(got, [("P0849", 7), ("P0841", 8)], "{:#?}", errors(&b));
    let d = errors(&b)[0];
    assert_eq!(
        d.message,
        "`Freezable.freeze` is called through a trait, and the thing may be another mod's, which only the server has: in predicted code it goes in `server { }`"
    );
    let fixed = fixed(db.file("scripts/nova.pta").unwrap(), d);
    assert!(fixed.contains("server {"), "{fixed}");
}

// ---- the example itself ---------------------------------------------------------------

/// Frostcraft, the example's mod: a nova script beside the compiler's cooldown fixture,
/// against the base library's surface.
fn frostcraft(backend: &Arc<Backend>, nova: &str) -> Db {
    a_mod(
        backend,
        &[
            ("scripts/frost_nova.pta", nova),
            (
                "scripts/cooldown.pta",
                &read("crates/patina-db/tests/fixtures/cooldown.pta"),
            ),
        ],
        &[base(backend)],
    )
}

/// The freeze spell, each mod built as its own: the base library's trait, the
/// nova as written, and the conveyor as the component it stands in as. Frostcraft
/// has never heard of Beltworks: neither build sees the other.
#[test]
fn the_freeze_spell_builds_mod_by_mod() {
    let Some(backend) = backend() else { return };
    let mut base_mod = a_mod(&backend, &[("scripts/freezable.pta", &freezable())], &[]);
    clean(&base_mod.build("base", &Default::default()));
    let surface = base_mod.interface("base");
    let mut nova = frostcraft(&backend, &read(&format!("{FOLDER}/frost_nova.pta")));
    clean(&nova.build("frostcraft", &Default::default()));
    let mut belt = a_mod(
        &backend,
        &[("scripts/conveyor.pta", &conveyor())],
        &[surface],
    );
    clean(&belt.build("beltworks", &Default::default()));
    // What Frostcraft shows of itself to others: nothing.
    assert_eq!(nova.interface("frostcraft").text, "");
}

/// r1: the nova asks for another mod's own type. The line, the token and the
/// message are the example's, word for word. The help and the fix are the
/// compiler's own: the example's name `Freezable`, which the compiler cannot know
/// is what the unknown mod's type offers (as q3's fix was the example's own).
#[test]
fn r1_a_type_of_a_mod_that_is_no_dependency() {
    let Some(backend) = backend() else { return };
    let text = read(&format!("{FOLDER}/mistakes/r1.pta"));
    let mut nova = frostcraft(&backend, &text);
    let b = nova.build("frostcraft", &Default::default());
    let e = first_error(&b);
    assert_eq!(e.code, "P0608");
    let (line, token, message, help, fix) = seen(&nova, e);
    let want = expected("r1");
    assert_eq!((line, token, message), (want.0, want.1, want.2));
    assert_eq!(
        help,
        "A mod you don't depend on is unknown here. Use a trait from a mod both depend on, or add `beltworks` under `[deps]` in mod.toml."
    );
    assert_ne!(help, want.3);
    assert_eq!(fix, "");
    assert_eq!(want.4, "Use Freezable");
    assert_eq!(errors(&b).len(), 1, "one mistake, one error");
    // What the example's fix says, done by hand, builds.
    let fixed = text.replace("beltworks.Conveyor", "Freezable");
    let mut nova = frostcraft(&backend, &fixed);
    clean(&nova.build("frostcraft", &Default::default()));
}

/// A press without `predicted` is plain server code: it may do what any handler
/// does, wait included, and a `held:` it cannot be given is said so.
#[test]
fn a_server_press_is_an_ordinary_handler() {
    let Some(backend) = backend() else { return };
    let src = "component Bell {
    var rings = 0
    on press(@frostcraft:nova) {
        rings += 1
        wait 1s
        rings += 1
    }
    on release(@frostcraft:nova) {
        rings = 0
    }
}
";
    let mut db = a_mod(&backend, &[("scripts/bell.pta", src)], &[]);
    clean(&db.build("frostcraft", &Default::default()));
    let held = src.replace(
        "on release(@frostcraft:nova)",
        "on release(@frostcraft:nova, held: time)",
    );
    // A server release is given how long the key was held, as a predicted one is
    // [items-screens-1]; a press is given nothing.
    let mut db = a_mod(&backend, &[("scripts/bell.pta", &held)], &[]);
    clean(&db.build("frostcraft", &Default::default()));
    let pressed = src.replace(
        "on press(@frostcraft:nova)",
        "on press(@frostcraft:nova, held: time)",
    );
    let mut db = a_mod(&backend, &[("scripts/bell.pta", &pressed)], &[]);
    let b = db.build("frostcraft", &Default::default());
    assert_eq!(
        only(&db, &b),
        (
            "P0502",
            3,
            "held: time".to_string(),
            "`press` gives 1 value(s); there is nothing for `held`".to_string()
        )
    );
}
