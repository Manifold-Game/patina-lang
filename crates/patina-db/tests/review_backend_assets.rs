//! The asset catalog reads Manifold's data files (review finding BK5) as RON, not
//! as text to search: a comment is not data, spacing does not matter, and the order
//! files are read in does not decide the build. No engine is needed.

use patina_manifold::assets::{add_data_file, finish};
use patina_sema::Assets;

const DESIGNATE: (&str, &str) = ("data/player/designate.ron", "(archetype: \"g:crew\")\n");
const CREW: (&str, &str) = (
    "data/archetypes/crew.ron",
    "Archetype(id: \"g:crew\", components: {\"game:purse\": (), \"game:purse--public\": ()})\n",
);

fn catalog(files: &[(&str, &str)]) -> Assets {
    let mut a = Assets::default();
    for (path, text) in files {
        add_data_file(&mut a, path, text);
    }
    finish(&mut a);
    a
}

/// BK5 (a): the same two files gave a different build by the order they were read
/// in, because the archetype's key and the player designation's shared one slot.
#[test]
fn bk5_the_order_files_are_read_in_does_not_matter() {
    let one = catalog(&[DESIGNATE, CREW]);
    let other = catalog(&[CREW, DESIGNATE]);
    assert!(one.players_carry("Purse"));
    assert!(other.players_carry("Purse"));
    let all = |a: &Assets| {
        a.iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect::<Vec<_>>()
    };
    assert_eq!(all(&one), all(&other));
    // The archetype is still a prefab a script can name.
    assert!(one.has("g:crew", "prefab"));
}

/// BK5 (b): an item and a sound may share a key; the catalog keeps both.
#[test]
fn bk5_one_key_may_be_two_kinds() {
    let a = catalog(&[
        (
            "data/items/coin.ron",
            "ItemKind(id: \"t:coin\", components: {})",
        ),
        (
            "data/sound_events/coin.ron",
            "SoundEvent(id: \"t:coin\", bus: \"t:bus\")",
        ),
    ]);
    assert!(a.has("t:coin", "item") && a.has("t:coin", "sound"));
}

/// BK5 (c): the catalog searched the text for `id:`, so an id in a comment was an
/// asset, one written `id :` was not, and a nested record's `id:` counted.
#[test]
fn bk5_data_is_read_as_ron_not_searched_as_text() {
    let a = catalog(&[(
        "data/items/coins.ron",
        "// A coin. Its old id: \"t:penny\" is gone.
/* and so is id: \"t:farthing\" */
[
    ItemKind(id : \"t:coin\", components: { \"t:worth\": (id: \"t:not_an_item\") }),
    ItemKind(
        id:
            \"t:crown\",
        note: \"an id: \\\"t:in_text\\\" in text\",
    ),
]
",
    )]);
    let items: Vec<&str> = a
        .iter()
        .filter(|(_, k)| *k == "item")
        .map(|(k, _)| k)
        .collect();
    assert_eq!(items, ["t:coin", "t:crown"]);
}

/// The other things the catalog reads, the same way.
#[test]
fn bk5_actions_tags_and_patches_are_read_as_ron() {
    let a = catalog(&[
        (
            "data/declarations/actions.ron",
            "// key: \"g:old\"
[ (key : \"g:cast\", scope: Simulation, kind: Button) ]",
        ),
        ("data/tags/doors.ron", "[ Tag(id: \"t:opens_doors\") ]"),
        DESIGNATE,
        (
            "data/archetypes/crew.update.ron",
            "(target: \"g:crew\", // \"g:ghost\": ()
  add: {\"game:purse\" : ()})",
        ),
    ]);
    assert!(a.has("g:cast", "action"));
    assert!(!a.has("g:old", "action"));
    assert!(a.has("t:tag/opens_doors", "tag"));
    assert!(a.players_carry("Purse"));
    assert!(!a.has("g:crew#g:ghost", "archetype_component"));
}
