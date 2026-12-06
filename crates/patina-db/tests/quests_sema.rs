//! Rung 13: what the checker says about the questbook's new forms, against
//! Manifold's real host bundle. Stage 1: `where` on a match arm.

mod review_sema_support;
use review_sema_support::probe;

const SEEN: &str = "enum Seen { picked(kind: int, amount: int), killed(victim: int), other }
";

#[test]
fn a_guarded_arm_does_not_cover_its_case() {
    let Some(o) = probe(&format!(
        "{SEEN}component G1 {{
    var got = 0
    fn f(s: Seen) {{
        match s {{
            .picked(k, a) where k == 3 => {{ got = a }}
            .killed(_) => {{ got = 1 }}
            .other => {{ got = 2 }}
        }}
    }}
}}
"
    )) else {
        return;
    };
    let e = o.only();
    assert_eq!((e.code, e.line), ("P0712", 5));
    assert_eq!(e.message, "this match doesn't cover `.picked`");
    assert_eq!(
        e.help,
        "`.picked`'s arm has a `where`, so it may not be taken: add an arm for the rest of `.picked`, or `else`"
    );
}

#[test]
fn a_guarded_arm_then_a_plain_one_covers_it() {
    let Some(o) = probe(&format!(
        "{SEEN}component G2 {{
    var got = 0
    fn f(s: Seen) {{
        match s {{
            .picked(k, a) where k == 3 => {{ got = a }}
            .picked(_, _) => {{ got = 0 }}
            .killed(_) => {{ got = 1 }}
            .other => {{ got = 2 }}
        }}
    }}
}}
"
    )) else {
        return;
    };
    assert!(o.errors().is_empty(), "{:?}", o.errors());
}

/// `where` goes on any arm but `else`, which takes what the arms above leave
/// (C18: any arm since lang-core-1; before, only an arm naming a case).
#[test]
fn a_where_never_goes_on_else() {
    let Some(o) = probe(&format!(
        "{SEEN}component G3 {{
    var got = 0
    fn f(s: Seen) {{
        match s {{
            .picked(_, a) => {{ got = a }}
            else where got > 1 => {{ got = 0 }}
        }}
    }}
}}
"
    )) else {
        return;
    };
    let e = o.only();
    assert_eq!((e.code, e.line, e.token.as_str()), ("P0717", 7, "where"));
    assert_eq!(
        e.message,
        "`else` takes whatever the arms above leave, so it has no `where`"
    );
}

#[test]
fn a_where_is_a_condition() {
    let Some(o) = probe(&format!(
        "{SEEN}component G4 {{
    var got = 0
    fn f(s: Seen) {{
        match s {{
            .picked(k, _) where k => {{ got = 1 }}
            else => {{ got = 0 }}
        }}
    }}
}}
"
    )) else {
        return;
    };
    let e = o.only();
    assert_eq!((e.line, e.token.as_str()), (6, "k"));
}

// ---- stage 2: a struct's functions under H3's one rule, and `acts` -----------------

const REWARD: &str = "pub trait Prize {
    /// Prizes are given by the questbook. It hands one over when a quest is claimed.
    fn worth() -> int
    fn give(to: Player) acts
}
";

#[test]
fn a_struct_function_reads_anything_and_changes_nothing() {
    // Reading the world is fine since rung 13 (question 1).
    let Some(o) = probe(&format!(
        "{REWARD}struct Bread: Prize {{
    count: int = 1
    fn worth() -> int => count * 2
    fn give(to: Player) acts {{
        to.receive(ItemStack.mint(@base:bread, count: count, reason: \"prize\"))
    }}
}}
struct Peek {{
    who: Player
    fn holds() -> bool => who.inventory.has(@base:bread)
}}
component A1 {{
    var n = 0
    on use(user: Player) {{
        Bread(count: 2).give(to: user)
        if Peek(who: user).holds() {{ n += 1 }}
    }}
}}
"
    )) else {
        return;
    };
    assert!(o.errors().is_empty(), "{:#?}", o.errors());
}

#[test]
fn an_unmarked_struct_function_that_changes_something() {
    let Some(o) = probe(&format!(
        "{REWARD}struct Bread: Prize {{
    count: int = 1
    fn worth() -> int {{
        world.tell(\"worth asked\")
        return count
    }}
    fn give(to: Player) acts {{ }}
}}
component A2 {{ var n = 0 }}
"
    )) else {
        return;
    };
    let e = o.only();
    assert_eq!((e.code, e.line, e.token.as_str()), ("P0491", 9, "tell"));
    assert_eq!(
        e.message,
        "`worth` only works things out: prizes are given by the questbook."
    );
    assert_eq!(e.help, "It hands one over when a quest is claimed.");
}

#[test]
fn calling_one_that_acts_from_code_that_computes_only_is_a_change() {
    let Some(o) = probe(&format!(
        "{REWARD}struct Bread: Prize {{
    count: int = 1
    fn worth() -> int => count
    fn give(to: Player) acts {{
        to.receive(ItemStack.mint(@base:bread, count: count, reason: \"prize\"))
    }}
}}
struct Basket {{
    who: Player
    fn total() -> int {{
        Bread(count: 1).give(to: who)
        return 1
    }}
}}
component A3 {{ var n = 0 }}
"
    )) else {
        return;
    };
    let e = o.only();
    assert_eq!((e.code, e.line), ("P0491", 16));
    assert_eq!(
        e.message,
        "`total` only works things out: a struct's function changes nothing."
    );
    assert!(e.help.starts_with("`give` calls `receive`"), "{}", e.help);
}

#[test]
fn acts_is_as_the_trait_says() {
    let Some(o) = probe(&format!(
        "{REWARD}struct Bread: Prize {{
    count: int = 1
    fn worth() -> int => count
    fn give(to: Player) {{ }}
}}
component A4 {{ var n = 0 }}
"
    )) else {
        return;
    };
    let e = o.only();
    assert_eq!((e.code, e.token.as_str()), ("P0426", "give"));
    assert_eq!(
        e.message,
        "`give` must be exactly as `Prize` says: `fn give(to: Player) acts`"
    );
}

#[test]
fn acts_only_where_a_trait_acts() {
    let Some(o) = probe(&format!(
        "{REWARD}struct Bread: Prize {{
    count: int = 1
    fn worth() -> int => count
    fn give(to: Player) acts {{ }}
    fn more() acts {{ }}
}}
component A5 {{
    var n = 0
    fn bump() acts {{ n += 1 }}
}}
"
    )) else {
        return;
    };
    let got: Vec<(&str, String)> = o.errors().into_iter().map(|e| (e.code, e.token)).collect();
    assert_eq!(
        got,
        [("P0444", "more".to_string()), ("P0444", "bump".to_string())]
    );
}

#[test]
fn u1_a_task_kind_that_keeps_its_own_count() {
    let Some(o) = probe(
        "pub enum Happened2 { picked_up(kind: int, amount: int), other }
pub trait Kind {
    fn goal() -> int => 1
    /// The questbook keeps the progress. It's asked for every open quest each time something happens, so it must not change anything itself.
    fn counts(what: Happened2) -> int
}
struct Collect: Kind {
    item: int
    fn counts(what: Happened2) -> int => match what {
        .picked_up(kind, amount) where kind == item => { seen += amount; amount }
        else => 0
    }
}
component A6 { var n = 0 }
",
    ) else {
        return;
    };
    let e = o.only();
    assert_eq!((e.code, e.line, e.token.as_str()), ("P0491", 10, "seen"));
    assert_eq!(
        e.message,
        "`counts` only works things out: the questbook keeps the progress."
    );
    assert_eq!(
        e.help,
        "It's asked for every open quest each time something happens, so it must not change anything itself."
    );
}

// ---- stage 2: `Inventory.count` --------------------------------------------------

#[test]
fn an_inventory_counts_a_kind_of_item() {
    let Some(o) = probe(
        "pub trait Credit {
    fn on_open(player: Player) -> int => 0
}
struct Collect: Credit {
    item: Item
    fn on_open(player: Player) -> int => player.inventory.count(item)
}
component C1 {
    var n = 0
    on use(user: Player) {
        n = Collect(item: @base:bread).on_open(player: user) + user.inventory.count(@base:diamond)
    }
}
",
    ) else {
        return;
    };
    o.clean();
    let linked = o.build.linked.as_ref().unwrap();
    let pir: String = linked
        .pir
        .functions
        .iter()
        .map(patina_ir::print::function)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        pir.contains("patina.host.inventory.count"),
        "the count's glue is called"
    );
    assert!(
        !pir.contains("patina.host.inventory.has"),
        "and not the has's"
    );
}

// ---- stage 2: team kinds, `Party`, a setting that may be `none`, `player.team` -----

#[test]
fn a_setting_that_may_be_none_and_a_players_party() {
    let Some(o) = probe(
        "component Party {
    var founded = 0
}
component Q1 {
    let shared_by: TeamKind? = Party
    let plain: TeamKind? = none
    var n = 0
    on use(user: Player) {
        if let kind = shared_by {
            if let team = user.team(kind) { n += 1 }
        }
        if let k = plain { n += 2 }
    }
}
",
    ) else {
        return;
    };
    o.clean();
}

#[test]
fn a_component_is_a_teams_kind_only_where_the_data_declares_it() {
    let Some(o) = probe(
        "component Guild {
    var n = 0
}
component Q5 {
    let shared_by: TeamKind? = Guild
    var n = 0
    on use(user: Player) {
        if let team = user.team(Guild) { n += 1 }
    }
}
",
    ) else {
        return;
    };
    let got: Vec<(u32, String, &str, String)> = o
        .errors()
        .into_iter()
        .map(|e| (e.line, e.token, e.code, e.message))
        .collect();
    let said = "`Guild` is a team's kind only where the data declares the team kind `game:guild`";
    assert_eq!(
        got,
        [
            (5, "Guild".to_string(), "P0219", said.to_string()),
            (8, "Guild".to_string(), "P0219", said.to_string()),
        ]
    );
}

#[test]
fn a_kind_the_mod_cannot_name() {
    let Some(o) = probe(
        "component Q2 {
    var n = 0
    on use(user: Player) {
        if let team = user.team(@game:nope) { n += 1 }
    }
}
",
    ) else {
        return;
    };
    let e = o.only();
    assert_eq!(e.code, "P0601");
}

#[test]
fn a_placed_setting_still_has_a_value() {
    // A host's placed thing, and a placed thing carrying a component (base-logic's
    // `Zone` is one since ladder-on-base 2).
    for setting in ["let hill: Marker?", "let hill: Spot?"] {
        let Some(o) = probe(&format!(
            "component Q3 {{
    {setting}
    var n = 0
}}
component Spot {{
    var n = 0
}}
"
        )) else {
            return;
        };
        assert_eq!(o.codes(), ["P0414"], "{setting}");
    }
}

// ---- stage 2: `Holder`, a player or a team --------------------------------------

#[test]
fn a_holder_is_a_players_body_or_a_teams_entity() {
    let Some(o) = probe(
        "component Party {
    var founded = 0
}
component Book {
    var count = 0
    pub fn bump() { count += 1 }
}
component Q4 {
    let shared_by: TeamKind? = Party
    var n = 0
    fn holder_for(player: Player) -> Holder {
        if let kind = shared_by {
            if let team = player.team(kind) { return team }
        }
        return player
    }
    on use(user: Player) {
        let book = holder_for(user).Book
        book.bump()
    }
}
",
    ) else {
        return;
    };
    o.clean();
    let pir = o.pir("Q4.holder_for");
    assert!(
        pir.contains("patina.var.entity.found"),
        "a team is found by its lasting id\n{pir}"
    );
    assert!(pir.contains("patina.host.team.of"), "{pir}");
}

#[test]
fn a_team_joined_compares_teams_and_reads_its_players() {
    let Some(o) = probe(
        "component Party {
    var founded = 0
}
component Q4 {
    let shared_by: TeamKind? = Party
    var n = 0
    on team_joined(team: Team, player: Player) {
        if let kind = shared_by {
            if let party = player.team(kind) {
                if let founder = team.players.first {
                    if party == team && founder.id == player.id { n += 1 }
                }
            }
        }
    }
}
",
    ) else {
        return;
    };
    o.clean();
    // Two teams are one by their lasting ids: one comparison of two longs.
    let pir = o.pir("Q4.team_joined");
    assert!(pir.contains("Eq.I64"), "{pir}");
    // What an entity has, a team has: its players, read from the team's entity.
    assert!(pir.contains("patina.entity.players"), "{pir}");
}

// ---- stage 2: the realm's events and the player's realm -------------------------

#[test]
fn a_realm_component_hears_the_realms_events() {
    let Some(o) = probe(
        "component Happenings {
    pub event happened(player: Player, amount: int)
    pub fn report(player: Player, amount: int) { emit happened(player, amount: amount) }
}
component Book {
    var total = 0
    on realm.happened(player: Player, amount: int) { total += amount }
}
component Gatherer {
    var n = 0
    on use(user: Player) {
        user.realm.Happenings.report(user, amount: 2)
    }
}
",
    ) else {
        return;
    };
    o.clean();
    let pir = o.pir("Gatherer.use");
    assert!(pir.contains("patina.host.player.realm"), "{pir}");
}

#[test]
fn a_realm_event_no_component_declares() {
    let Some(o) = probe(
        "component Book {
    var total = 0
    on realm.happend(player: Player) { total += 1 }
}
",
    ) else {
        return;
    };
    let e = o.only();
    assert_eq!(
        (e.code, e.message.as_str()),
        ("P0501", "there is no event `realm.happend`")
    );
}

// ---- stage 5: kills (E3) ---------------------------------------------------------

#[test]
fn a_kill_names_the_victims_kind_if_it_has_one() {
    // The event gives an `Archetype?`: the handler writes it so, or leaves it to
    // the event.
    for handler in ["on killed(kind: Archetype?) { }", "on killed(kind) { }"] {
        let Some(o) = probe(&format!("component Hunter {{\n    {handler}\n}}\n")) else {
            return;
        };
        assert!(o.errors().is_empty(), "{handler}: {:?}", o.errors());
    }
    let Some(o) = probe("component Hunter {\n    on killed(kind: Archetype) { }\n}\n") else {
        return;
    };
    let e = o.only();
    assert_eq!(
        (e.code, e.message.as_str()),
        (
            "P0503",
            "`killed`'s kind is an Archetype?, so it can't be an Archetype"
        )
    );
}

#[test]
fn a_key_is_the_kind_it_is_compared_with() {
    // `Prefab` and `Archetype` name the same kind of asset: a key compared with
    // either is that one, and a key with no type wanted is a `Prefab`.
    let Some(o) = probe(
        "component Hunter {
    var goblins = 0
    on killed(kind: Archetype?) {
        if let victim = kind {
            if victim == @game:goblin { goblins += 1 }
            if @game:goblin == victim { goblins += 1 }
            if @game:goblin != victim { goblins -= 1 }
        }
        let spawned: Prefab = @game:goblin
        let named: Archetype = @game:goblin
        let plain = @game:goblin
        if plain == spawned && named == named { goblins += 1 }
    }
}
",
    ) else {
        return;
    };
    assert!(o.errors().is_empty(), "{:?}", o.errors());
    let Some(o) = probe(
        "component Hunter {
    on killed(kind: Archetype?) {
        let spawned: Prefab = @game:goblin
        if let victim = kind { if victim == spawned { } }
    }
}
",
    ) else {
        return;
    };
    assert_eq!(o.only().code, "P0312", "two types, kept apart");
}

// ---- stage 5: a raise that sums (E4) ---------------------------------------------

#[test]
fn a_cases_value_may_sum() {
    let Some(o) = probe(
        "pub enum Got { picked(kind: Item, sum amount: int), lost, told(sum: int) }
component Stream {
    pub event got(who: Player, what: Got)
    fn tell(who: Player, sum: int) { emit got(who, what: .told(sum)) }
}
",
    ) else {
        return;
    };
    assert!(o.errors().is_empty(), "{:?}", o.errors());
}

#[test]
fn what_a_sum_may_be() {
    for (src, code, words) in [
        (
            "enum Got { picked(sum kind: Item) }\n",
            "P0494",
            "`kind` is summed, so it is an int: equal raises in a tick add it up",
        ),
        (
            "enum Got { picked(sum a: int, sum b: int) }\n",
            "P0495",
            "`picked` sums `a` already: a case sums one value, which equal raises in a tick add up",
        ),
        (
            "component Stream {\n    fn tell(sum n: int) { }\n}\n",
            "P0496",
            "`sum` goes on a value of an enum's case, which equal raises in a tick add up",
        ),
        (
            "enum Got { picked(sum n: int) }\ncomponent Stream {\n    pub event got(a: Got, b: Got)\n}\n",
            "P0497",
            "`got` carries `a` already, whose cases sum a value: a raise sums one",
        ),
    ] {
        let Some(o) = probe(src) else { return };
        let e = o.only();
        assert_eq!((e.code, e.message.as_str()), (code, words), "{src}");
    }
}

// ---- stage 2: what a run reads of data: lists, and calls through a trait ----------

const DATA_TYPES: &str = "pub enum Seen { picked(kind: Item, amount: int), other }
pub trait Kind {
    fn goal() -> int => 1
    fn counts(what: Seen) -> int
}
pub struct Collect: Kind {
    item: Item
    count: int = 1
    fn goal() -> int => count
    fn counts(what: Seen) -> int => match what {
        .picked(kind, amount) where kind == item => amount
        else => 0
    }
}
pub struct Entry {
    id: string
    kind: Kind
}
pub struct Quest {
    id: string
    steps: [Entry]
}
";

#[test]
fn a_run_reads_a_data_records_lists_and_calls_through_its_traits() {
    let Some(o) = probe(&format!(
        "{DATA_TYPES}component Book {{
    var n = 0
    fn total(quest: Quest, what: Seen) -> int {{
        var sum = 0
        for step in quest.steps {{
            sum += step.kind.counts(what)
            if step.kind.goal() > 3 {{ sum += 1 }}
        }}
        return sum + quest.steps.count
    }}
}}
"
    )) else {
        return;
    };
    let got: Vec<(u32, String, &str, String)> = o
        .errors()
        .into_iter()
        .map(|e| (e.line, e.token, e.code, e.message))
        .collect();
    assert!(got.is_empty(), "{got:#?}");
}

#[test]
fn add_goes_on_a_list_the_run_keeps_in_a_var() {
    let Some(o) = probe(
        "struct Pair {
    a: int
}
component Book {
    var n = 0
    fn build() -> int {
        let kept: [Pair] = []
        kept.add(Pair(a: 1))
        var out: [Pair] = []
        out.add(1)
        return out.count
    }
}
",
    ) else {
        return;
    };
    let got: Vec<(u32, String, &str, String)> = o
        .errors()
        .into_iter()
        .map(|e| (e.line, e.token, e.code, e.message))
        .collect();
    assert_eq!(
        got,
        [
            (
                8,
                "kept.add(Pair(a: 1))".to_string(),
                "P0206",
                "`add` puts one item at the end of a list the run keeps in a `var`".to_string()
            ),
            (
                10,
                "1".to_string(),
                "P0301",
                "the item must be a Pair, but this is an int".to_string()
            ),
        ]
    );
}

#[test]
fn a_map_is_keyed_by_ints_strings_or_players() {
    let Some(o) = probe(
        "pub amount Coins
component Book {
    var done: [string: Moment] = [:]
    var seen: [Player: int] = [:]
    var bad: [float: int] = [:]
    var held: [string: Coins] = [:]
    on use(user: Player) {
        seen[user] = (seen[user] ?? 0) + 1
        done[\"first/{user.id}\"] = now()
    }
}
",
    ) else {
        return;
    };
    let got: Vec<(u32, String, &str, String)> = o
        .errors()
        .into_iter()
        .map(|e| (e.line, e.token, e.code, e.message))
        .collect();
    assert_eq!(
        got,
        [
            (
                5,
                "float".to_string(),
                "P0920",
                "a map's keys are ints, strings, players, entities, enum cases, teams or item ids in this compiler, and this is a float"
                    .to_string()
            ),
            (
                6,
                "string".to_string(),
                "P0920",
                "a map that holds items or coins has int keys in this compiler".to_string()
            ),
        ]
    );
}

// ---- stage 4: a component added to an entity ----------------------------------------

#[test]
fn a_mod_adds_its_own_component_without_settings() {
    let Some(o) = probe(
        "component Progress {
    sync(owner) var n = 0
}
component Placed {
    let size = 3
    var n = 0
}
component Q6 {
    var n = 0
    on use(user: Player) {
        user.add(Progress)
        user.add(Placed)
        user.add(Nothing)
        user.add(@base:bread)
    }
}
",
    ) else {
        return;
    };
    let got: Vec<(u32, String, &str, String)> = o
        .errors()
        .into_iter()
        .map(|e| (e.line, e.token, e.code, e.message))
        .collect();
    assert_eq!(
        got,
        [
            (
                12,
                "Placed".to_string(),
                "P0220",
                "`Placed` has settings, which are set where it is placed: `add` takes a component without settings in this compiler".to_string()
            ),
            (
                13,
                "Nothing".to_string(),
                "P0220",
                "there is no component `Nothing` in this mod".to_string()
            ),
            (
                14,
                "user.add(@base:bread)".to_string(),
                "P0220",
                "`add` takes one of this mod's components, by its name".to_string()
            ),
        ]
    );
}

#[test]
fn only_a_components_own_mod_adds_it() {
    use std::sync::Arc;
    let Some(backend) = review_sema_support::backend() else {
        return;
    };
    let mut base = patina_db::Db::new(Arc::clone(&backend));
    base.set_assets(review_sema_support::assets());
    base.set_file(
        "scripts/party.pta",
        "pub component Party {\n    var founded = 0\n    pub fn found() { founded = 1 }\n}\n"
            .to_string(),
    );
    let surface = base.interface("base");
    let mut db = patina_db::Db::new(Arc::clone(&backend));
    db.set_assets(review_sema_support::assets());
    db.set_interfaces(vec![surface]);
    db.set_file(
        "scripts/q.pta",
        "component Q7 {\n    var n = 0\n    on use(user: Player) { user.add(Party) }\n}\n"
            .to_string(),
    );
    let b = db.build("game", &Default::default());
    let errors: Vec<(&str, String)> = b
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| (d.code, d.message.clone()))
        .collect();
    assert_eq!(
        errors,
        [(
            "P0220",
            "only `Party`'s own mod adds it, and `Party` is base's".to_string()
        )]
    );
}

// ---- stage 6: `print` (debugging decisions, 2026-11-09) ------------------------------

#[test]
fn print_takes_one_text() {
    let Some(o) = probe(
        "component Q8 {
    var n = 0
    on use(user: Player) {
        print(\"used {n}\")
        print.warn(\"twice\", 2)
        print()
    }
}
",
    ) else {
        return;
    };
    let got: Vec<(u32, &str, String)> = o
        .errors()
        .into_iter()
        .map(|e| (e.line, e.code, e.message))
        .collect();
    assert_eq!(
        got,
        [
            (
                5,
                "P0221",
                "`warn` takes one text to write: `print(\"{count} left\")`".to_string()
            ),
            (
                6,
                "P0221",
                "`print` takes one text to write: `print(\"{count} left\")`".to_string()
            ),
        ]
    );
}

// ---- after stage 6: a trait value's struct name, strings in map values ----------------

#[test]
fn a_trait_value_in_a_string_is_its_structs_name_and_not_in_text() {
    let Some(o) = probe(&format!(
        "{DATA_TYPES}pub struct Tally {{
    count: int
    kind: string
}}
component Book {{
    var counts: [string: Tally] = [:]
    var names: [string: string] = [:]
    fn note(quest: Quest, by: Player) {{
        for step in quest.steps {{
            let kind: string = \"{{step.kind}}\"
            counts[\"{{quest.id}}/{{step.id}}\"] = Tally(count: 1, kind: kind)
            names[step.id] = kind
            by.tell(\"counted for {{step.kind}}\")
        }}
    }}
}}
"
    )) else {
        return;
    };
    let got: Vec<(&str, String)> = o
        .errors()
        .into_iter()
        .map(|e| (e.code, e.message))
        .collect();
    assert_eq!(
        got,
        [(
            "P0328",
            "a struct's name is no words for players: it goes in a `string`, not in text"
                .to_string()
        )]
    );
}

#[test]
fn a_strings_prefix_functions_take_the_prefix() {
    let Some(o) = probe(
        "component Q9 {
    var n = 0
    on use(user: Player) {
        let key: string = \"a/{n}\"
        if key.starts_with(\"a/\") { n += 1 }
        if let rest = key.after(\"a/\") { n += 2 }
        if key.starts_with() { n += 3 }
        if let rest = key.after(3) { n += 4 }
    }
}
",
    ) else {
        return;
    };
    let got: Vec<(u32, &str)> = o.errors().into_iter().map(|e| (e.line, e.code)).collect();
    assert_eq!(got, [(7, "P0222"), (8, "P0301")]);
}
