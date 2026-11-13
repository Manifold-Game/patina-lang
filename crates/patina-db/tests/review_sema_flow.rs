//! Review findings about values that flow: a `Player` used as an `Entity` (S1), one-line
//! `=>` functions (S5), the arms of a `match` (S3), `T` against `T?` (S8) and a struct
//! literal's order (IR-F12). Each case is a reviewer's probe.

mod review_sema_support;
use review_sema_support::{Out, probe};

/// A handler `on use(user: Player)` has the component's three values, then the
/// player's five: its peer, its lasting id (two) and its body (`%6`, `%7`). Code that
/// means the player's body copies those two, never the first two.
fn takes_the_body(o: &Out, function: &str) {
    let pir = o.clean().pir(function);
    assert!(
        pir.contains(" = %6\n") && pir.contains(" = %7\n"),
        "the body's handle and id are used:\n{pir}"
    );
    assert!(
        !pir.contains(" = %3\n") && !pir.contains(" = %4\n"),
        "the peer and the id's first half are not taken for an entity:\n{pir}"
    );
}

#[test]
fn s1_a_player_kept_as_an_entity_is_its_body() {
    let Some(o) = probe(
        "component K1 {
    on use(user: Player) {
        let e: Entity = user
        e.despawn()
    }
}
",
    ) else {
        return;
    };
    takes_the_body(&o, "K1.use");
}

#[test]
fn s1_a_player_assigned_to_an_entity_is_its_body() {
    let Some(o) = probe(
        "component K2 {
    on use(user: Player) {
        var e: Entity = entity
        e = user
        e.despawn()
    }
}
",
    ) else {
        return;
    };
    let pir = o.clean().pir("K2.use");
    assert!(pir.contains(" = %6\n") && pir.contains(" = %7\n"), "{pir}");
    assert!(
        !pir.contains(" = %3\n") && !pir.contains(" = %4\n"),
        "{pir}"
    );
}

#[test]
fn s1_a_player_in_an_if_value_is_its_body() {
    let Some(o) = probe(
        "component K3 {
    var n = 0
    on use(user: Player) {
        let e = if n > 0 { user } else { entity }
        e.despawn()
    }
}
",
    ) else {
        return;
    };
    takes_the_body(&o, "K3.use");
    // The other way round too: the entity first.
    let Some(o) = probe(
        "component K3 {
    var n = 0
    on use(user: Player) {
        let e = if n > 0 { entity } else { user }
        e.despawn()
    }
}
",
    ) else {
        return;
    };
    takes_the_body(&o, "K3.use");
}

#[test]
fn s1_a_player_after_or_else_is_its_body() {
    let Some(o) = probe(
        "component K4 {
    on use(user: Player) {
        let t = user.entity_within(5m) ?? user
        t.despawn()
    }
}
",
    ) else {
        return;
    };
    takes_the_body(&o, "K4.use");
}

#[test]
fn s1_a_player_given_back_as_an_entity_is_its_body() {
    let Some(o) = probe(
        "component K5 {
    fn body(p: Player) -> Entity {
        return p
    }
    on use(user: Player) {
        body(user).despawn()
    }
}
",
    ) else {
        return;
    };
    // `body` takes the component's three values and the player's five, and gives the
    // body's two.
    takes_the_body(&o, "K5.body");
    assert!(
        o.pir("K5.body").contains("-> [I64, I64]"),
        "an entity's two"
    );
}

#[test]
fn s1_a_player_in_a_match_arm_is_its_body() {
    let Some(o) = probe(
        "component K7 {
    needs lib: Lib
    on use(user: Player) {
        let e = match lib.risky(1) {
            v: int => entity
            .bad => user
            .worse => entity
        }
        e.despawn()
    }
}
",
    ) else {
        return;
    };
    takes_the_body(&o, "K7.use");
}

#[test]
fn s1_a_player_where_an_entity_may_be_missing_is_its_body() {
    let Some(o) = probe(
        "component K8 {
    on use(user: Player) {
        let e: Entity? = user
        if let found = e { found.despawn() }
    }
}
",
    ) else {
        return;
    };
    takes_the_body(&o, "K8.use");
}
