//! `patina lsp` over stdio: rename (C5, dec:523-528). A component's var renamed
//! follows into every script use that goes to it (text's `{…}` too, not another
//! component's var of the same name), into the screens that bind it, and gets
//! `was <old>` so a game's saved values load into it (dec:3188); a component renamed
//! follows into the screens' keys and the archetypes' keys, its parts' too, and says
//! its saved values don't follow and a saved creature keeps the old key [the owner's
//! decision, 2026-12-05]. A function renamed follows into the brain files that name
//! it (H2). Anything else is refused with why.

mod lsp_support;
use lsp_support::*;

use serde_json::{Value, json};

const COUNTER: &str = "// A click counter: every use counts, and every tenth one says so.
component Counter {
    sync var clicks = 0

    on use(by: Player) {
        clicks += 1
        let lap = clicks % 10 == 0
        if lap {
            by.tell(\"Ten more! {clicks} in all\")
        }
    }
}

component Echo {
    var clicks = 0

    fn bump() {
        clicks += 1
    }
}
";

fn prepare(c: &mut Client, u: &str, pos: Value) -> Value {
    c.request(
        "textDocument/prepareRename",
        json!({ "textDocument": { "uri": u }, "position": pos }),
    )
}

/// Rename at `pos` to `new`, and apply its edits to the open documents: the
/// response.
fn rename(c: &mut Client, u: &str, pos: Value, new: &str) -> Value {
    let r = c.request(
        "textDocument/rename",
        json!({ "textDocument": { "uri": u }, "position": pos, "newName": new }),
    );
    if let Some(changes) = r["result"]["changes"].as_object() {
        for (file, edits) in changes.clone() {
            c.apply(&file, edits.as_array().unwrap());
        }
    }
    r
}

fn no_errors(c: &mut Client, u: &str) {
    let d = c.diagnostics_until(u, |d| errors(d).is_empty());
    assert!(errors(&d).is_empty(), "{d:#?}");
}

#[test]
fn a_var_and_a_component_renamed_follow_into_scripts_and_screens() {
    let Some(engine) = engine() else { return };
    let dir = folder("rename");
    let m = dir.join("patina-counter");
    copy_test_mod("patina-counter", &m);
    write(&m, "scripts/counter.pta", COUNTER);
    let mut c = Client::start(Some(&engine), json!({}));
    let script = c.open(&m.join("scripts/counter.pta"));
    let screen = c.open(&m.join("assets/ui/hud/counter.ui.ron"));
    let post = c.open(&m.join("data/archetypes/post.ron"));
    no_errors(&mut c, &script);

    // What can be renamed: the var under the cursor, by its name.
    let at = c.pos(&script, "clicks += 1", 0, 2);
    let p = prepare(&mut c, &script, at);
    assert_eq!(p["result"]["placeholder"], "clicks", "{p:#}");
    assert_eq!(covered(c.text(&script), &p["result"]["range"]), "clicks");
    // The host's, and a local, can't be, and say why.
    let at = c.pos(&script, "tell", 0, 1);
    let p = prepare(&mut c, &script, at);
    assert!(
        p["error"]["message"]
            .as_str()
            .unwrap()
            .contains("the host's"),
        "{p:#}"
    );
    let at = c.pos(&script, "if lap", 0, 4);
    let p = prepare(&mut c, &script, at);
    assert!(
        p["error"]["message"]
            .as_str()
            .unwrap()
            .contains("can't be renamed yet"),
        "{p:#}"
    );

    // `Counter.clicks` to `taps`: its uses, the text's, the screen's binding, and
    // `was clicks`; `Echo.clicks` stays.
    let at = c.pos(&script, "clicks += 1", 0, 2);
    let r = rename(&mut c, &script, at, "taps");
    assert!(r["error"].is_null(), "{r:#}");
    let s = c.text(&script).to_string();
    assert!(s.contains("    sync var taps = 0 was clicks\n"), "{s}");
    assert!(
        s.contains("        taps += 1\n        let lap = taps % 10 == 0"),
        "{s}"
    );
    assert!(s.contains("Ten more! {taps} in all"), "{s}");
    assert!(
        s.contains("    var clicks = 0\n\n    fn bump() {\n        clicks += 1"),
        "{s}"
    );
    assert!(
        c.text(&screen)
            .contains("Bind(\"e/patina-counter:counter.taps\")"),
        "{}",
        c.text(&screen)
    );
    no_errors(&mut c, &script);
    no_errors(&mut c, &screen);

    // Back to `clicks`, from the screen: the `was` list loses the name it takes back.
    let at = c.pos(&screen, "counter.taps", 0, 9);
    let r = rename(&mut c, &screen, at, "clicks");
    assert!(r["error"].is_null(), "{r:#}");
    let s = c.text(&script).to_string();
    assert!(s.contains("    sync var clicks = 0 was taps\n"), "{s}");
    assert!(
        s.contains("        clicks += 1\n        let lap = clicks % 10"),
        "{s}"
    );
    assert!(c.text(&screen).contains("counter.clicks\")"));

    // A name a member has, or of the wrong case, is refused.
    let at = c.pos(&script, "clicks += 1", 1, 2);
    let r = rename(&mut c, &script, at, "bump");
    assert!(
        r["error"]["message"]
            .as_str()
            .unwrap()
            .contains("`Echo` already has a member `bump`"),
        "{r:#}"
    );
    let at = c.pos(&script, "clicks += 1", 1, 2);
    let r = rename(&mut c, &script, at, "Bumps");
    assert!(
        r["error"]["message"]
            .as_str()
            .unwrap()
            .contains("small letter"),
        "{r:#}"
    );

    // The component, from its binding in the screen: its declaration, both of the
    // screen's keys and the archetype's keys of its parts, and a word that its saved
    // values don't follow and that a saved post keeps the old keys [the owner's
    // decision, 2026-12-05]. The archetype's own id and the action's key stay.
    let at = c.pos(&screen, "patina-counter:counter,", 0, 16);
    let r = rename(&mut c, &screen, at, "Tally");
    assert!(r["error"].is_null(), "{r:#}");
    assert!(c.text(&script).contains("component Tally {"));
    let ui = c.text(&screen).to_string();
    assert!(
        ui.contains("\"all(patina-counter:tally, first: 4)\""),
        "{ui}"
    );
    assert!(ui.contains("\"e/patina-counter:tally.clicks\""), "{ui}");
    let said = c.shown_with("saved values");
    assert!(said.starts_with("`Counter` is now `Tally`"), "{said}");
    let data = c.text(&post).to_string();
    assert!(
        data.contains(
            "        \"patina-counter:tally\": (),\n        \"patina-counter:tally--public\": (),\n"
        ),
        "{data}"
    );
    assert!(
        data.contains("Archetype(id: \"patina-counter:post\""),
        "{data}"
    );
    assert!(data.contains("(action: \"patina-counter:use\""), "{data}");
    let said = c.shown_with("keep the old key");
    assert!(
        said.contains("`patina-counter:counter`, `patina-counter:counter--public`"),
        "{said}"
    );
    no_errors(&mut c, &script);
    no_errors(&mut c, &screen);
    no_errors(&mut c, &post);

    // From the archetype's key of a part: the component, back to `Counter`.
    let at = c.pos(&post, "patina-counter:tally--public", 0, 16);
    let p = prepare(&mut c, &post, at.clone());
    assert_eq!(p["result"]["placeholder"], "Tally", "{p:#}");
    assert_eq!(covered(c.text(&post), &p["result"]["range"]), "tally");
    let r = rename(&mut c, &post, at, "Counter");
    assert!(r["error"].is_null(), "{r:#}");
    assert!(c.text(&script).contains("component Counter {"));
    assert!(
        c.text(&post)
            .contains("\"patina-counter:counter--public\": ()")
    );
    assert!(
        c.text(&screen)
            .contains("\"e/patina-counter:counter.clicks\"")
    );
    no_errors(&mut c, &post);
    assert_eq!(c.stop(), 0);
}

/// A function renamed follows into the brain files that name it, bare or with its
/// component (H2, dec:2186); one renamed from its brain file follows into its
/// script; a bare name the new name would make two components' gets its component;
/// a component renamed follows into the names that write it.
#[test]
fn a_function_renamed_follows_into_the_brain_files_that_name_it() {
    let Some(engine) = engine() else { return };
    let dir = folder("rename-brains");
    let m = dir.join("patina-magpie");
    copy_test_mod("patina-magpie", &m);
    let mut c = Client::start(Some(&engine), magpie_options());
    let script = c.open(&m.join("scripts/magpie.pta"));
    let brain = c.open(&m.join("data/brains/magpie.ron"));
    let tree = c.open(&m.join("data/state_trees/magpie.ron"));
    let log = c.open(&m.join("scripts/magpie_log.pta"));
    let archetype = c.open(&m.join("data/archetypes/magpie.ron"));
    no_errors(&mut c, &script);

    // `hide_treasure`, a task the state tree names, from its declaration.
    let at = c.pos(&script, "fn hide_treasure", 0, 4);
    let p = prepare(&mut c, &script, at.clone());
    assert_eq!(p["result"]["placeholder"], "hide_treasure", "{p:#}");
    let r = rename(&mut c, &script, at, "stash");
    assert!(r["error"].is_null(), "{r:#}");
    assert!(c.text(&script).contains("    fn stash() -> Outcome {"));
    assert!(
        c.text(&tree).contains("tasks: [Script(\"stash\")]"),
        "{}",
        c.text(&tree)
    );
    no_errors(&mut c, &script);
    no_errors(&mut c, &tree);

    // `shininess`, from the brain file's name: the script's declaration follows.
    let at = c.pos(&brain, "Script(\"shininess\")", 0, 9);
    let p = prepare(&mut c, &brain, at.clone());
    assert_eq!(p["result"]["placeholder"], "shininess", "{p:#}");
    assert_eq!(covered(c.text(&brain), &p["result"]["range"]), "shininess");
    let r = rename(&mut c, &brain, at, "glint");
    assert!(r["error"].is_null(), "{r:#}");
    assert!(
        c.text(&script)
            .contains("    fn glint(drop: ItemDrop) -> float {")
    );
    assert!(
        c.text(&brain)
            .contains("(input: Script(\"glint\"), max: 1.0")
    );
    no_errors(&mut c, &brain);

    // To a name `MagpieLog` has (its var `nuggets`): the bare name would be both
    // components', so the brain file writes it with its component.
    let at = c.pos(&script, "fn glint", 0, 4);
    let r = rename(&mut c, &script, at, "nuggets");
    assert!(r["error"].is_null(), "{r:#}");
    assert!(
        c.text(&brain)
            .contains("(input: Script(\"Magpie.nuggets\"), max: 1.0"),
        "{}",
        c.text(&brain)
    );
    no_errors(&mut c, &brain);

    // The component, from the brain file's `Magpie.`: its name in the brain file
    // follows, the script's declaration and `needs`, and the archetype's keys of it
    // and its settings, so the creature that runs the brain still carries it [the
    // owner's decision, 2026-12-05].
    let at = c.pos(&brain, "Magpie.nuggets", 0, 2);
    let r = rename(&mut c, &brain, at, "Pie");
    assert!(r["error"].is_null(), "{r:#}");
    assert!(c.text(&script).contains("component Pie {"));
    assert!(c.text(&brain).contains("Script(\"Pie.nuggets\")"));
    assert!(c.text(&log).contains(
        "    needs magpie: Pie
"
    ));
    let data = c.text(&archetype).to_string();
    assert!(
        data.contains(
            "        \"patina-magpie:pie\": (),\n        \"patina-magpie:pie--settings\": (),\n        \"patina-magpie:magpie_log\": (),\n"
        ),
        "{data}"
    );
    assert!(
        data.contains("Archetype(id: \"patina-magpie:magpie\""),
        "{data}"
    );
    assert!(data.contains("(def: \"patina-magpie:magpie\")"), "{data}");
    let said = c.shown_with("keep the old key");
    assert!(
        said.contains("`patina-magpie:magpie`, `patina-magpie:magpie--settings`"),
        "{said}"
    );
    no_errors(&mut c, &script);
    no_errors(&mut c, &archetype);
    no_errors(&mut c, &brain);

    // A name of the wrong case, or one the component has, is refused.
    let at = c.pos(&script, "fn stash", 0, 4);
    let r = rename(&mut c, &script, at.clone(), "Stash");
    assert!(
        r["error"]["message"]
            .as_str()
            .unwrap()
            .contains("a function's name starts with a small letter"),
        "{r:#}"
    );
    let r = rename(&mut c, &script, at, "nuggets");
    assert!(
        r["error"]["message"]
            .as_str()
            .unwrap()
            .contains("`Pie` already has a member `nuggets`"),
        "{r:#}"
    );
    assert_eq!(c.stop(), 0);
}

/// A var renamed follows into the archetype values that set it, the part that holds
/// it and no other: a components map's field and a patch's path step after the part;
/// another component's var of the same name stays. A rename can start from such a
/// field. A saved creature's value follows by the var's `was`, so no warning [the
/// owner's decision, 2026-12-05].
#[test]
fn a_var_renamed_follows_into_the_archetype_values_that_set_it() {
    let Some(engine) = engine() else { return };
    let dir = folder("rename-fields");
    let m = dir.join("patina-counter");
    copy_test_mod("patina-counter", &m);
    write(&m, "scripts/counter.pta", COUNTER);
    write(
        &m,
        "data/archetypes/post.ron",
        "Archetype(id: \"patina-counter:post\", persistence: Saved,
    components: {
        \"manifold-sim:position\": (),
        \"patina-counter:counter\": (),
        \"patina-counter:counter--public\": (clicks: 5),
        \"patina-counter:echo\": (clicks: 2),
    })
",
    );
    write(
        &m,
        "data/archetypes/post.update.ron",
        "[Patch(target: \"patina-counter:post\", ops: [
    Set(path: [\"components\", \"patina-counter:counter--public\", \"clicks\"], value: 7),
    Set(path: [\"components\", \"patina-counter:echo\"], value: (clicks: 3)),
])]
",
    );
    let mut c = Client::start(Some(&engine), json!({}));
    let script = c.open(&m.join("scripts/counter.pta"));
    let post = c.open(&m.join("data/archetypes/post.ron"));
    let patch = c.open(&m.join("data/archetypes/post.update.ron"));
    // The screen binds `Counter.clicks` too.
    c.open(&m.join("assets/ui/hud/counter.ui.ron"));
    no_errors(&mut c, &script);

    // `Counter.clicks` to `taps`, from the script: the part's field in the map and
    // the patch's path; `Echo.clicks` stays in both.
    let at = c.pos(&script, "clicks += 1", 0, 2);
    let r = rename(&mut c, &script, at, "taps");
    assert!(r["error"].is_null(), "{r:#}");
    assert!(
        c.text(&script)
            .contains("    sync var taps = 0 was clicks\n")
    );
    let data = c.text(&post).to_string();
    assert!(
        data.contains("\"patina-counter:counter--public\": (taps: 5),"),
        "{data}"
    );
    assert!(
        data.contains("\"patina-counter:echo\": (clicks: 2),"),
        "{data}"
    );
    let data = c.text(&patch).to_string();
    assert!(
        data.contains("[\"components\", \"patina-counter:counter--public\", \"taps\"]"),
        "{data}"
    );
    assert!(data.contains("value: (clicks: 3)"), "{data}");
    no_errors(&mut c, &script);
    no_errors(&mut c, &post);

    // Back to `clicks`, from the archetype's field: the script, the patch.
    let at = c.pos(&post, "taps: 5", 0, 1);
    let p = prepare(&mut c, &post, at.clone());
    assert_eq!(p["result"]["placeholder"], "taps", "{p:#}");
    assert_eq!(covered(c.text(&post), &p["result"]["range"]), "taps");
    let r = rename(&mut c, &post, at, "clicks");
    assert!(r["error"].is_null(), "{r:#}");
    assert!(
        c.text(&script)
            .contains("    sync var clicks = 0 was taps\n")
    );
    assert!(c.text(&post).contains("counter--public\": (clicks: 5),"));
    assert!(
        c.text(&patch)
            .contains("\"patina-counter:counter--public\", \"clicks\"]")
    );
    // From `Echo`'s field: `Echo.clicks`, and `Counter`'s stay.
    let at = c.pos(&post, "clicks: 2", 0, 1);
    let r = rename(&mut c, &post, at, "beats");
    assert!(r["error"].is_null(), "{r:#}");
    assert!(c.text(&script).contains("    var beats = 0 was clicks\n"));
    assert!(c.text(&post).contains("echo\": (beats: 2),"));
    assert!(c.text(&post).contains("counter--public\": (clicks: 5),"));
    assert!(c.text(&patch).contains("value: (beats: 3)"));
    no_errors(&mut c, &script);
    assert_eq!(c.stop(), 0);
}

/// A setting renamed as a var is [A1; the owner's decision, 2026-12-05]: its uses,
/// `was <old>` so a placed thing's saved value carries over, and the archetypes'
/// fields of the settings part (a map's value, a patch's path); another component's
/// setting of the same name stays; a rename can start from the archetype's field,
/// and a rename back takes the new name out of `was`.
#[test]
fn a_setting_renamed_gets_was_and_follows_into_the_archetype_values_that_set_it() {
    let Some(engine) = engine() else { return };
    let dir = folder("rename-settings");
    let m = dir.join("patina-counter");
    copy_test_mod("patina-counter", &m);
    write(
        &m,
        "scripts/counter.pta",
        "component Counter {
    let step = 2 // How much a use counts.
    sync var clicks = 0

    on use(by: Player) {
        clicks += step
        by.tell(\"{clicks} in all, {step} a use\")
    }
}

component Echo {
    let step = 1
}
",
    );
    write(
        &m,
        "data/archetypes/post.ron",
        "Archetype(id: \"patina-counter:post\", persistence: Saved,
    components: {
        \"manifold-sim:position\": (),
        \"patina-counter:counter\": (),
        \"patina-counter:counter--public\": (),
        \"patina-counter:counter--settings\": (step: 5),
        \"patina-counter:echo--settings\": (step: 3),
    })
",
    );
    write(
        &m,
        "data/archetypes/post.update.ron",
        "[Patch(target: \"patina-counter:post\", ops: [
    Set(path: [\"components\", \"patina-counter:counter--settings\", \"step\"], value: 7),
])]
",
    );
    let mut c = Client::start(Some(&engine), json!({}));
    let script = c.open(&m.join("scripts/counter.pta"));
    let post = c.open(&m.join("data/archetypes/post.ron"));
    let patch = c.open(&m.join("data/archetypes/post.update.ron"));
    c.open(&m.join("assets/ui/hud/counter.ui.ron"));
    no_errors(&mut c, &script);

    // From a use in the script: what can be renamed is the setting, by its name.
    let at = c.pos(&script, "clicks += step", 0, 10);
    let p = prepare(&mut c, &script, at.clone());
    assert_eq!(p["result"]["placeholder"], "step", "{p:#}");
    let r = rename(&mut c, &script, at, "stride");
    assert!(r["error"].is_null(), "{r:#}");
    let s = c.text(&script).to_string();
    assert!(
        s.contains(
            "    let stride = 2 was step // How much a use counts.
"
        ),
        "{s}"
    );
    assert!(
        s.contains(
            "clicks += stride
"
        ),
        "{s}"
    );
    assert!(s.contains("{clicks} in all, {stride} a use"), "{s}");
    assert!(
        s.contains(
            "    let step = 1
"
        ),
        "{s}"
    );
    let data = c.text(&post).to_string();
    assert!(
        data.contains("\"patina-counter:counter--settings\": (stride: 5),"),
        "{data}"
    );
    assert!(
        data.contains("\"patina-counter:echo--settings\": (step: 3),"),
        "{data}"
    );
    assert!(
        c.text(&patch)
            .contains("[\"components\", \"patina-counter:counter--settings\", \"stride\"]")
    );
    no_errors(&mut c, &script);
    no_errors(&mut c, &post);

    // A setting's new name is a small-letter name no member has.
    let at = c.pos(&script, "let stride", 0, 4);
    let r = rename(&mut c, &script, at.clone(), "Stride");
    assert!(
        r["error"]["message"]
            .as_str()
            .unwrap()
            .contains("a setting's name starts with a small letter"),
        "{r:#}"
    );
    let r = rename(&mut c, &script, at, "clicks");
    assert!(
        r["error"]["message"]
            .as_str()
            .unwrap()
            .contains("already has a member `clicks`"),
        "{r:#}"
    );

    // Back to `step`, from the archetype's field: `step` leaves `was`, and `stride`
    // heads it, as a var's rename back does.
    let at = c.pos(&post, "stride: 5", 0, 1);
    let p = prepare(&mut c, &post, at.clone());
    assert_eq!(p["result"]["placeholder"], "stride", "{p:#}");
    assert_eq!(covered(c.text(&post), &p["result"]["range"]), "stride");
    let r = rename(&mut c, &post, at, "step");
    assert!(r["error"].is_null(), "{r:#}");
    let s = c.text(&script).to_string();
    assert!(
        s.contains(
            "    let step = 2 was stride // How much a use counts.
"
        ),
        "{s}"
    );
    assert!(c.text(&post).contains("counter--settings\": (step: 5),"));
    assert!(
        c.text(&patch)
            .contains("\"patina-counter:counter--settings\", \"step\"]")
    );
    // `Echo.step`, from its field: `Counter`'s stays.
    let at = c.pos(&post, "step: 3", 0, 1);
    let r = rename(&mut c, &post, at, "beat");
    assert!(r["error"].is_null(), "{r:#}");
    assert!(c.text(&script).contains(
        "    let beat = 1 was step
"
    ));
    assert!(c.text(&post).contains("echo--settings\": (beat: 3),"));
    assert!(c.text(&post).contains("counter--settings\": (step: 5),"));
    no_errors(&mut c, &script);
    assert_eq!(c.stop(), 0);
}

/// The quest's types, and the world component whose function its `Check` names
/// [Q1].
const QUESTS: &str = "pub data Chapter in \"quests/\"

pub struct Chapter {
    id: string
    title: text
    quests: [Quest]
}

pub struct Quest {
    id: string
    title: text
    tasks: [TaskEntry] = []
}

pub struct TaskEntry {
    id: string
    kind: QuestTask
}

pub trait QuestTask {
    fn goal() -> int => 1
}

// A one-off condition: a world component's function.
pub struct Check: QuestTask {
    condition: Script
}

component Homes {
    var visits = 0

    fn has_bed(player: Player) -> bool => visits > 0
}
";

/// A function a quest's `Check(Script(\"world.Homes.has_bed\"))` names follows a
/// rename, and so does its component, as a brain file's names do; a rename can start
/// from the data file's name [Q1; the owner's decision, 2026-12-05].
#[test]
fn a_function_renamed_follows_into_the_data_files_scripts() {
    let Some(engine) = engine() else { return };
    let dir = folder("rename-scripts");
    let m = dir.join("patina-counter");
    copy_test_mod("patina-counter", &m);
    write(&m, "scripts/counter.pta", COUNTER);
    write(&m, "scripts/quests.pta", QUESTS);
    write(
        &m,
        "data/quests/harvest.ron",
        "Chapter(
    id: \"patina-counter:harvest\",
    title: \"The First Harvest\",
    quests: [
        (id: \"home\", title: \"A Place to Sleep\",
         tasks: [(id: \"bed\", kind: Check(Script(\"world.Homes.has_bed\")))]),
    ],
)
",
    );
    let mut c = Client::start(Some(&engine), json!({}));
    let script = c.open(&m.join("scripts/quests.pta"));
    let quest = c.open(&m.join("data/quests/harvest.ron"));
    no_errors(&mut c, &script);
    no_errors(&mut c, &quest);

    // `has_bed` to `can_sleep`, from its declaration.
    let at = c.pos(&script, "fn has_bed", 0, 4);
    let r = rename(&mut c, &script, at, "can_sleep");
    assert!(r["error"].is_null(), "{r:#}");
    assert!(
        c.text(&script)
            .contains("    fn can_sleep(player: Player) -> bool")
    );
    let data = c.text(&quest).to_string();
    assert!(
        data.contains("Check(Script(\"world.Homes.can_sleep\"))"),
        "{data}"
    );
    no_errors(&mut c, &script);
    no_errors(&mut c, &quest);

    // The component, from the data file's `Homes`: the script's declaration.
    let at = c.pos(&quest, "Homes.can_sleep", 0, 2);
    let p = prepare(&mut c, &quest, at.clone());
    assert_eq!(p["result"]["placeholder"], "Homes", "{p:#}");
    assert_eq!(covered(c.text(&quest), &p["result"]["range"]), "Homes");
    let r = rename(&mut c, &quest, at, "Houses");
    assert!(r["error"].is_null(), "{r:#}");
    assert!(c.text(&script).contains("component Houses {"));
    assert!(
        c.text(&quest)
            .contains("Check(Script(\"world.Houses.can_sleep\"))")
    );
    no_errors(&mut c, &script);
    no_errors(&mut c, &quest);

    // The function, from the data file's name, back to `has_bed`.
    let at = c.pos(&quest, "can_sleep", 0, 3);
    let p = prepare(&mut c, &quest, at.clone());
    assert_eq!(p["result"]["placeholder"], "can_sleep", "{p:#}");
    let r = rename(&mut c, &quest, at, "has_bed");
    assert!(r["error"].is_null(), "{r:#}");
    assert!(
        c.text(&script)
            .contains("    fn has_bed(player: Player) -> bool")
    );
    assert!(
        c.text(&quest)
            .contains("Check(Script(\"world.Houses.has_bed\"))")
    );
    no_errors(&mut c, &script);
    no_errors(&mut c, &quest);
    assert_eq!(c.stop(), 0);
}
