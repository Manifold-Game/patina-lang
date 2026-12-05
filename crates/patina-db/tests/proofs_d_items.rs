//! Items (proofs-d): an item's `sync(owner)` var, a client component's map by item
//! ids, and `Item.name` as the engine's text for each reader. Fails without an
//! engine.

mod review_backend_support;

use patina_interp::Val;
use patina_interp::scripted::Scripted;
use review_backend_support::*;

/// `sync(owner) var` works on items: the item's components gain an Owner audience,
/// the holder only [items-1 Q3].
#[test]
fn an_items_sync_owner_var_is_the_holders() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[(
            "wand.pta",
            "item Wand {\n    sync(owner) var charges = 3\n    var uses = 0\n}\n",
        )],
    ));
    let components = linked
        .data_files
        .iter()
        .find(|(p, _)| p == "data/item_components/wand.ron")
        .map(|(_, t)| t.clone())
        .unwrap_or_else(|| panic!("the item's components: {:?}", linked.data_files));
    for want in [
        "audience: Owner",
        "(name: \"charges\", type: I64, default: 3)",
        "audience: ServerOnly",
        "(name: \"uses\", type: I64, default: 0)",
    ] {
        assert!(components.contains(want), "{want}\n{components}");
    }
}

/// An item's id lasts the session, so a server component's var keeps no map by
/// them; a `client component`'s var, which doesn't save, may [O6].
#[test]
fn a_client_components_var_keeps_a_map_by_item_ids() {
    let Some(backend) = backend() else { return };
    let client = "client component Seen {\n    var uses: [ItemId: int] = [:]\n}\n";
    linked(build(&backend, &[("seen.pta", client)]));
    let b = build(
        &backend,
        &[("seen.pta", &client.replace("client component", "component"))],
    );
    let (code, msg) = first_error(&b);
    assert_eq!(code, "P0407", "{msg}");
    assert!(msg.contains("a map by item ids"), "{msg}");
}

/// `Item.name` is `text` (C11): the engine's `plain` with the item's kind as an `Item`
/// argument, which each reader's machine shows in its own language; the script
/// holds no words of its own.
#[test]
fn an_items_name_is_the_engines_text_of_its_kind() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(
        &backend,
        &[(
            "sign.pta",
            "component Sign {\n    on use(by: Player) {\n        let k: Item = @base:brass_key\n        let n: text = k.name\n    }\n}\n",
        )],
    ));
    let name = patina_manifold::items::ITEM_NAME;
    assert!(
        linked.pir.functions.iter().any(|f| f.name == name),
        "the name is made by {name}"
    );
    let mut run = Run::new(&linked, Scripted::new());
    let key = b"base:brass_key";
    let at = 3u32 << 20;
    run.m.mem.ensure(at + key.len() as u32 + 8);
    run.m.mem.write(at, key).unwrap();
    let out = run
        .call(name, &[Val::I32(at as i32), Val::I32(key.len() as i32)])
        .unwrap();
    let (p, len) = (out[0].i32() as u32, out[1].i32() as u32);
    let text = run.m.mem.read(p, len).unwrap().to_vec();
    // The text's head (its `plain` case and an `Item` argument), then the kind's key.
    let mut tail = vec![key.len() as u8];
    tail.extend_from_slice(key);
    assert!(text.ends_with(&tail), "{text:?}");
    assert!(text.len() > tail.len(), "a head before the key: {text:?}");
}
