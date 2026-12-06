//! An item stack in a call between mods [X4; ladder-on-base C1]: unique values pass
//! across such calls freely. A dependency's `pub fn` takes an `ItemStack` and keeps it
//! (as base-items' `Mail.send_item` does); another mod hands one over, and the stack
//! is the callee's from then on. Fails without an engine.

mod review_backend_support;

use std::sync::Arc;

use patina_db::Db;
use patina_manifold::Backend;
use review_backend_support::*;

/// The post's mod: a component that keeps the stacks it is sent.
const POST: &str = "struct Parcel {
    to: Player
    item: ItemStack
}

pub component Post {
    var parcels: [int: Parcel] = [:]
    var next = 1

    pub fn send(item: ItemStack, to: Player) {
        parcels[next] = Parcel(to, item)
        next += 1
    }
}
";

fn post(backend: &Arc<Backend>) -> patina_sema::Interface {
    let mut db = Db::new(Arc::clone(backend));
    db.set_assets(assets());
    db.set_file("scripts/post.pta", POST.to_string());
    let b = db.build("post", &Default::default());
    let errors: Vec<_> = b.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errors.is_empty(), "the post builds: {errors:#?}");
    db.interface("post")
}

fn sender(backend: &Arc<Backend>, text: &str) -> patina_db::Build {
    let surface = post(backend);
    let mut db = Db::new(Arc::clone(backend));
    db.set_assets(assets());
    db.set_uses(vec!["container.access".to_string()]);
    db.set_file("scripts/sender.pta", text.to_string());
    db.set_interfaces(vec![surface]);
    db.build(MOD, &Default::default())
}

fn errors(b: &patina_db::Build) -> Vec<(&'static str, String)> {
    b.diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| {
            eprintln!("{}: {}", d.code, d.message);
            (d.code, d.message.clone())
        })
        .collect()
}

#[test]
fn a_dependencys_function_takes_an_item_stack() {
    let Some(backend) = backend() else { return };
    let b = sender(
        &backend,
        "component Sender {
    needs mail: Post
    on use(user: Player) {
        let item = user.inventory.take(0) ?? return
        mail.send(item, to: user)
    }
}
",
    );
    assert_eq!(errors(&b), []);
    assert!(b.linked.is_some(), "it links");
}

#[test]
fn a_stack_handed_over_is_gone() {
    let Some(backend) = backend() else { return };
    let b = sender(
        &backend,
        "component Sender {
    needs mail: Post
    on use(user: Player) {
        let item = user.inventory.take(0) ?? return
        mail.send(item, to: user)
        mail.send(item, to: user)
    }
}
",
    );
    let found = errors(&b);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].1.contains("item"), "{found:?}");
}
