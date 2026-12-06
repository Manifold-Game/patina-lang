use std::sync::LazyLock;

use super::{Grade, Graded, data_keys_block, understated};
use crate::surface::{SurfaceProfile, Words};

/// Manifold's surface profile: the words these sources are written in.
static SURFACE: LazyLock<SurfaceProfile> = LazyLock::new(|| {
    SurfaceProfile::parse(include_str!(
        "../../../patina-manifold/prelude/surface.json"
    ))
    .expect("Manifold's surface profile reads")
});

/// [`super::grade`] in Manifold's words.
fn grade(old: &str, new: &str) -> Graded {
    super::grade(old, new, Words(&SURFACE))
}

const V1: &str = "pub enum Short { empty, few(left: int) }

pub struct Line {
    name: string
    count: int = 1
}

pub trait Watched {
    fn poke() acts
    fn seen() -> int => 0
    event changed()
}

pub component Ledger: Watched {
    pub var stock = 3
    pub fn take(n: int) -> int fails Short
    pub fn slow() // waits
}
";

#[test]
fn the_same_surface_is_internal() {
    assert_eq!(grade(V1, V1).grade, Grade::Internal);
}

#[test]
fn additions_are_compatible() {
    for (from, to) in [
        ("empty, few(left: int) }", "empty, few(left: int), lost }"),
        (
            "    count: int = 1\n",
            "    count: int = 1\n    note: string = \"\"\n",
        ),
        (
            "    event changed()\n",
            "    event changed()\n    event moved()\n",
        ),
        (
            "    fn seen() -> int => 0\n",
            "    fn seen() -> int => 0\n    fn rank() -> int => 1\n",
        ),
        (
            "    pub fn slow() // waits\n",
            "    pub fn slow() // waits\n    pub fn tally() -> int\n",
        ),
    ] {
        let v2 = V1.replace(from, to);
        assert_ne!(v2, V1);
        assert_eq!(grade(V1, &v2).grade, Grade::Compatible, "{to}");
    }
    let v2 = format!("{V1}\npub enum Extra {{ a }}\n");
    assert_eq!(grade(V1, &v2).grade, Grade::Compatible);
}

#[test]
fn a_function_gaining_a_mark_is_what_dependents_used() {
    for (from, to) in [
        (
            "pub fn slow() // waits",
            "pub fn slow() // waits // computes only",
        ),
        (
            "pub fn take(n: int) -> int fails Short",
            "pub fn take(n: int) -> int fails Short // predicted on its first",
        ),
        (
            "pub fn take(n: int) -> int fails Short",
            "pub fn take(n: int) -> int fails Short // computes only // predicted",
        ),
    ] {
        let v2 = V1.replace(from, to);
        assert_ne!(v2, V1, "{from}");
        assert_eq!(grade(V1, &v2).grade, Grade::Internal, "{from} -> {to}");
    }
    // Losing one, or one becoming the other, is a change.
    for (from, to) in [
        (
            "pub fn take(n: int) -> int fails Short // predicted",
            "pub fn take(n: int) -> int fails Short",
        ),
        (
            "pub fn take(n: int) -> int fails Short // predicted",
            "pub fn take(n: int) -> int fails Short // predicted on its first",
        ),
    ] {
        let v1 = V1.replace("pub fn take(n: int) -> int fails Short", from);
        let v2 = V1.replace("pub fn take(n: int) -> int fails Short", to);
        assert_eq!(grade(&v1, &v2).grade, Grade::Breaking, "{from} -> {to}");
    }
}

#[test]
fn what_a_dependent_used_changing_breaks() {
    for (from, to) in [
        ("empty, few(left: int) }", "empty }"),
        ("    count: int = 1\n", ""),
        (
            "    count: int = 1\n",
            "    count: int = 1\n    note: string\n",
        ),
        (
            "    fn poke() acts\n",
            "    fn poke() acts\n    fn rank() -> int\n",
        ),
        (
            "pub fn take(n: int) -> int fails Short",
            "pub fn take(n: int) -> int",
        ),
        ("pub fn slow() // waits", "pub fn slow()"),
        ("pub var stock = 3", "pub var stock = 3.0"),
        ("pub component Ledger: Watched", "pub component Ledger"),
    ] {
        let v2 = V1.replace(from, to);
        assert_ne!(v2, V1, "{from}");
        let g = grade(V1, &v2);
        assert_eq!(g.grade, Grade::Breaking, "{from} -> {to}: {g:?}");
        assert!(g.why.is_some());
    }
}

/// `internal fn`: the surface names it in a comment, never as a declaration, so
/// a released `pub fn` made internal is gone (breaking), and an internal one
/// added changes nothing a dependent sees.
#[test]
fn a_pub_fn_made_internal_is_gone_and_an_internal_one_added_is_nothing() {
    let made = V1.replace(
        "    pub fn take(n: int) -> int fails Short\n",
        "    // internal fn take\n",
    );
    assert_ne!(made, V1);
    let g = grade(V1, &made);
    assert_eq!(g.grade, Grade::Breaking, "{g:?}");
    assert!(g.why.is_some());
    let added = V1.replace(
        "    pub fn slow() // waits\n",
        "    pub fn slow() // waits\n    // internal fn tell\n",
    );
    assert_ne!(added, V1);
    assert_eq!(grade(V1, &added).grade, Grade::Internal);
    // Made `pub` again, it is one more function: compatible.
    assert_eq!(grade(&made, V1).grade, Grade::Compatible);
}

/// A `pub component`'s settings on its surface [ladder-on-base C2]: a dependent's
/// gizmo ties handles to them and its data sets them, so one gone or retyped
/// breaks it. One added changes nothing a dependent named.
#[test]
fn a_setting_gone_or_retyped_breaks_and_one_added_is_internal() {
    let with = V1.replace(
        "    pub var stock = 3\n",
        "    let limit: int = 5 in 1...9\n    pub var stock = 3\n",
    );
    assert_eq!(grade(&with, &with).grade, Grade::Internal);
    for to in [
        V1.to_string(),
        with.replace("let limit: int = 5 in 1...9", "let limit: float = 5.0"),
        with.replace("let limit: int = 5 in 1...9", "let cap: int = 5 in 1...9"),
    ] {
        let g = grade(&with, &to);
        assert_eq!(g.grade, Grade::Breaking, "{to}: {g:?}");
        assert!(g.why.is_some());
    }
    assert_eq!(grade(V1, &with).grade, Grade::Internal);
}

#[test]
fn deprecating_is_compatible_and_keeps_what_it_marks() {
    let marked = V1.replace(
        "pub enum Short",
        "deprecated(\"use `Lack`\") pub enum Short",
    );
    let g = grade(V1, &marked);
    assert_eq!(g.grade, Grade::Compatible, "{g:?}");
    assert!(
        g.why
            .as_deref()
            .is_some_and(|w| w.contains("`Short` is deprecated")),
        "{g:?}"
    );
    assert_eq!(grade(&marked, &marked).grade, Grade::Internal);
    // Taking it away is still breaking.
    let gone = marked.replace(
        "deprecated(\"use `Lack`\") pub enum Short { empty, few(left: int) }",
        "",
    );
    assert_eq!(grade(&marked, &gone).grade, Grade::Breaking);
}

#[test]
fn a_version_that_understates_its_grade_is_refused() {
    let breaking = grade(V1, &V1.replace("empty, few(left: int) }", "empty }"));
    let compatible = grade(
        V1,
        &V1.replace(
            "    event changed()\n",
            "    event changed()\n    event moved()\n",
        ),
    );
    let internal = grade(V1, V1);
    assert!(understated("1.2.0", "1.3.0", &breaking).is_some());
    assert!(understated("1.2.0", "2.0.0", &breaking).is_none());
    assert!(understated("0.2.0", "0.3.0", &breaking).is_none());
    assert!(understated("0.2.0", "0.2.1", &breaking).is_some());
    assert!(understated("1.2.0", "1.2.1", &compatible).is_some());
    assert!(understated("1.2.0", "1.3.0", &compatible).is_none());
    assert!(understated("1.2.0", "1.2.1", &internal).is_none());
    assert!(understated("1.2.0", "1.2.0", &internal).is_none());
    assert!(understated("1.2.0", "1.2.0", &compatible).is_some());
    assert!(understated("1.2.0", "1.1.9", &internal).is_some());
    assert!(understated("1.2.0", "one", &internal).is_some());
}

/// Q44: below 1.0 an addition is a patch bump and a removal or a change a minor one,
/// and a release that says less is told the least version that says it.
#[test]
fn below_one_an_addition_is_a_patch_and_a_break_a_minor_and_the_refusal_names_the_version() {
    let breaking = grade(V1, &V1.replace("empty, few(left: int) }", "empty }"));
    let compatible = grade(
        V1,
        &V1.replace(
            "    event changed()
",
            "    event changed()
    event moved()
",
        ),
    );
    // Below 1.0: a patch says an addition, a minor a break.
    assert!(understated("0.4.1", "0.4.2", &compatible).is_none());
    assert!(understated("0.4.1", "0.5.0", &compatible).is_none());
    assert!(understated("0.4.1", "0.5.0", &breaking).is_none());
    let short = understated("0.4.1", "0.4.1", &compatible).expect("an addition needs a patch");
    assert!(
        short.ends_with("which needs a new patch version: 0.4.2 at least"),
        "{short}"
    );
    let short = understated("0.4.1", "0.4.2", &breaking).expect("a break needs a minor");
    assert!(
        short.ends_with("which needs a new minor version: 0.5.0 at least"),
        "{short}"
    );
    // From 1.0: a minor says an addition, a major a break.
    let short = understated("1.4.1", "1.4.2", &compatible).expect("an addition needs a minor");
    assert!(
        short.ends_with("which needs a new minor version: 1.5.0 at least"),
        "{short}"
    );
    let short = understated("1.4.1", "1.5.0", &breaking).expect("a break needs a major");
    assert!(
        short.ends_with("which needs a new major version: 2.0.0 at least"),
        "{short}"
    );
}

/// Q40: the line a published interface says what each `pub fn` reads and changes on
/// is a comment, so a function that comes to read or change something else grades
/// internal, and one gone with its line still breaks.
#[test]
fn what_a_function_reads_and_changes_grades_internal() {
    let said = |line: &str| {
        V1.replace(
            "    pub fn take(n: int) -> int fails Short
",
            &format!(
                "    {line}
    pub fn take(n: int) -> int fails Short
"
            ),
        )
    };
    let old = said("// reads stock; changes stock");
    let new = said("// reads stock, Entity.position; changes stock, event changed");
    assert_eq!(grade(&old, &new).grade, Grade::Internal);
    assert_eq!(grade(V1, &new).grade, Grade::Internal);
    let gone = new.replace(
        "    pub fn take(n: int) -> int fails Short
",
        "",
    );
    assert_eq!(grade(&new, &gone).grade, Grade::Breaking);
}

/// X6's "public data keys": a release's record lists them, and a key gone is
/// breaking unless its entry keeps it as an alias; one added is compatible.
#[test]
fn a_public_data_key_gone_breaks_and_one_kept_as_an_alias_does_not() {
    let none: &[String] = &[];
    let with =
        |keys: &[(&str, &str, &[String])]| format!("{V1}{}", data_keys_block(keys.iter().copied()));
    let v1 = with(&[("item", "pumps:pump", none), ("block", "pumps:pipe", none)]);
    // Written sorted, one line a key, and read back as the same release.
    assert!(
        v1.ends_with("// data keys\n// data key block pumps:pipe\n// data key item pumps:pump\n"),
        "{v1}"
    );
    assert_eq!(grade(&v1, &v1).grade, Grade::Internal);
    // A record from before keys were listed compares none, either way.
    assert_eq!(grade(V1, &v1).grade, Grade::Internal);
    assert_eq!(grade(&v1, V1).grade, Grade::Internal);
    // A release with no keys lists that it has none, and one added to it is new.
    let empty = with(&[]);
    assert!(empty.ends_with("// data keys\n"), "{empty}");
    assert_eq!(grade(&empty, &v1).grade, Grade::Compatible);

    let added = with(&[
        ("item", "pumps:pump", none),
        ("block", "pumps:pipe", none),
        ("item", "pumps:valve", none),
    ]);
    let g = grade(&v1, &added);
    assert_eq!(g.grade, Grade::Compatible);
    assert!(g.why.unwrap().contains("`pumps:valve` (item) is new"));

    let gone = with(&[("item", "pumps:pump", none)]);
    let g = grade(&v1, &gone);
    assert_eq!(g.grade, Grade::Breaking);
    assert!(
        g.why
            .as_deref()
            .unwrap()
            .contains("`pumps:pipe` (block) is gone")
    );
    assert!(understated("1.2.0", "1.3.0", &g).is_some());

    // The same key as another kind is another key.
    let rekinded = with(&[("item", "pumps:pump", none), ("item", "pumps:pipe", none)]);
    assert_eq!(grade(&v1, &rekinded).grade, Grade::Breaking);

    let was = vec!["pumps:pipe".to_string()];
    let renamed = with(&[
        ("item", "pumps:pump", none),
        ("block", "pumps:tube", was.as_slice()),
    ]);
    assert!(renamed.contains("// data key block pumps:tube was pumps:pipe\n"));
    let g = grade(&v1, &renamed);
    assert_eq!(g.grade, Grade::Compatible, "{:?}", g.why);
    assert!(g.why.unwrap().contains("renamed `pumps:tube`"));
    // An alias dropped breaks a dependent that still names it.
    let dropped = with(&[("item", "pumps:pump", none), ("block", "pumps:tube", none)]);
    let g = grade(&renamed, &dropped);
    assert_eq!(g.grade, Grade::Breaking);
    assert!(
        g.why
            .unwrap()
            .contains("no longer keeps its old key `pumps:pipe`")
    );
    // An alias held by an entry of another kind keeps nothing.
    let elsewhere = with(&[
        ("item", "pumps:pump", none),
        ("item", "pumps:tube", was.as_slice()),
    ]);
    assert_eq!(grade(&v1, &elsewhere).grade, Grade::Breaking);
}

#[test]
fn deprecating_a_field_or_a_trait_function_is_compatible() {
    // X6: a struct's field and a trait's function, marked on their line or the line
    // before, grade as any other mark does.
    for (from, to, name) in [
        (
            "    count: int = 1\n",
            "    deprecated(\"use `name`\") count: int = 1\n",
            "Line.count",
        ),
        (
            "    count: int = 1\n",
            "    deprecated(\"use `name`\")\n    count: int = 1\n",
            "Line.count",
        ),
        (
            "    fn poke() acts\n",
            "    deprecated(\"use `seen`\") fn poke() acts\n",
            "Watched.poke",
        ),
    ] {
        let marked = V1.replace(from, to);
        let g = grade(V1, &marked);
        assert_eq!(g.grade, Grade::Compatible, "{to}: {g:?}");
        assert!(
            g.why
                .as_deref()
                .is_some_and(|w| w.contains(&format!("`{name}` is deprecated"))),
            "{to}: {g:?}"
        );
        assert_eq!(grade(&marked, &marked).grade, Grade::Internal, "{to}");
    }
}

/// A surface with `pub type` aliases [F12, F16].
const TYPES: &str = "pub type Critter = Entity with Stats, Mood
pub type Stony = Critter with Stone

pub component Stats {
    pub var health = 100
}
";

#[test]
fn a_pub_type_added_is_compatible_and_one_gone_breaks() {
    let added = format!("{TYPES}pub type Maybe = Critter?\n");
    assert_eq!(grade(TYPES, &added).grade, Grade::Compatible);
    // Gone, or made private: a dependent named it.
    let gone = TYPES.replace("pub type Stony = Critter with Stone\n", "");
    let g = grade(TYPES, &gone);
    assert_eq!(g.grade, Grade::Breaking);
    assert_eq!(g.why.as_deref(), Some("the type alias `Stony` is gone"));
}

#[test]
fn a_pub_type_naming_another_type_breaks_and_one_written_another_way_does_not() {
    for to in [
        "pub type Critter = Entity with Stats",
        "pub type Critter = Player with Stats, Mood",
        "pub type Critter = Entity with Stats, Mood, Brain",
        "pub type Critter = Entity? with Stats, Mood",
        "pub type Critter = [Entity]",
    ] {
        let v2 = TYPES.replace("pub type Critter = Entity with Stats, Mood", to);
        let g = grade(TYPES, &v2);
        assert_eq!(g.grade, Grade::Breaking, "{to}");
        assert_eq!(
            g.why.as_deref(),
            Some("the type alias `Critter` changed"),
            "{to}"
        );
    }
    // Spelled out the same: its components a set, an alias it names spelled out.
    for (from, to) in [
        (
            "pub type Critter = Entity with Stats, Mood",
            "pub type Critter = Entity with Mood, Stats",
        ),
        (
            "pub type Stony = Critter with Stone",
            "pub type Stony = Entity with Stone, Mood, Stats",
        ),
        (
            "pub type Stony = Critter with Stone",
            "pub type Stony = Critter with Stone, Stats",
        ),
    ] {
        let v2 = TYPES.replace(from, to);
        let g = grade(TYPES, &v2);
        assert_eq!(g.grade, Grade::Compatible, "{to}");
        assert!(
            g.why
                .as_deref()
                .is_some_and(|w| w.ends_with("is written another way")),
            "{to}: {g:?}"
        );
    }
}

/// A mod a type is qualified by is graded by its id: `base_logic.Zone` and
/// `base-logic.Zone` are one type of `base-logic` [X1; the owner's decision,
/// 2026-12-04].
#[test]
fn a_qualifier_is_graded_by_the_mods_id() {
    let old = "pub struct Hold {
    zone: base-logic.Zone
}

pub type Hill = base-logic.Zone

pub component Keeper {
    pub fn at(z: base-logic.Zone) -> int
}
";
    let new = old.replace("base-logic.", "base_logic.");
    assert_eq!(grade(old, &new).grade, Grade::Internal);
    // Another mod's type is still another type.
    let other = old.replace("base-logic.", "base_items.");
    assert_eq!(grade(old, &other).grade, Grade::Breaking);
}

/// A `pub block`'s type key is what a dependent asks a found block by
/// (`thing.block?.Conveyor`): another key is breaking; one first named, by a
/// surface written before keys were, is compatible [X5].
#[test]
fn a_blocks_key_is_graded() {
    let keyed = |k: &str| format!("pub block Conveyor: Freezable {{\n    // key {k}\n}}\n");
    let unkeyed = "pub block Conveyor: Freezable {\n}\n";
    let (a, b) = (keyed("belts:conveyor"), keyed("belts:belt"));
    assert_eq!(grade(&a, &a).grade, Grade::Internal);
    let changed = grade(&a, &b);
    assert_eq!(changed.grade, Grade::Breaking);
    assert_eq!(
        changed.why.as_deref(),
        Some("`Conveyor`'s `key` changed"),
        "{changed:?}"
    );
    assert_eq!(grade(unkeyed, &a).grade, Grade::Compatible);
    assert_eq!(grade(&a, unkeyed).grade, Grade::Breaking);
}

/// Q39: a list of refs marked `any` is a way out of a circle, so a dependent's data
/// that built still builds: the mark gained is compatible, and lost is breaking.
#[test]
fn a_field_gaining_any_is_compatible_and_losing_it_breaks() {
    let unmarked = "pub struct Quest {\n    id: string\n    after: [ref Quest] = []\n}\n";
    // A comment written with the mark changes nothing a dependent built against.
    let marked =
        "pub struct Quest {\n    id: string\n    any after: [ref Quest] = []  // one done\n}\n";
    let gained = grade(unmarked, marked);
    assert_eq!(gained.grade, Grade::Compatible, "{gained:?}");
    assert_eq!(
        gained.why.as_deref(),
        Some("`Quest`'s `after` gained `any`")
    );
    assert_eq!(understated("0.4.3", "0.4.4", &gained), None);
    let lost = grade(marked, unmarked);
    assert_eq!(lost.grade, Grade::Breaking, "{lost:?}");
    assert_eq!(lost.why.as_deref(), Some("`Quest`'s `after` changed"));
}
