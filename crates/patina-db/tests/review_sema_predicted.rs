//! Review findings about predicted code (predicted.md's F4, F5, F7, F8, F11, F13; P4,
//! P5, P7, P8, P12b, P12c in the triage). Each case is a reviewer's probe, with the
//! example catalog's action in place of the grapple mod's.

mod review_sema_support;
use review_sema_support::{Out, probe};

fn seen(o: &Out) -> Vec<(&'static str, u32, String)> {
    o.errors()
        .into_iter()
        .map(|e| (e.code, e.line, e.token))
        .collect()
}

#[test]
fn p7_a_synced_write_through_a_helper_inside_server_is_an_error() {
    // Written in the block itself it was P0834; through a function it built, and
    // the server would journal a write the player's machine never made.
    let Some(o) = probe(
        "component F05 {
    sync var casts = 0
    fn bump() { casts += 1 }
    fn bump_twice() {
        bump()
        bump()
    }
    predicted on press(@game:grapple) {
        server { bump() }
        server { bump_twice() }
    }
}
",
    ) else {
        return;
    };
    assert_eq!(
        seen(&o),
        [
            ("P0834", 9, "bump()".to_string()),
            ("P0834", 10, "bump_twice()".to_string())
        ]
    );
    let e = o.errors();
    assert_eq!(
        e[0].message,
        "`bump` changes `casts`, which is synced, and the player's machine skips `server { }`, so the two machines would disagree about it (scripts/p.pta line 3)"
    );
    assert_eq!(
        e[1].message,
        "`bump_twice` calls `bump`, which changes `casts`, which is synced, and the player's machine skips `server { }`, so the two machines would disagree about it (scripts/p.pta line 3)"
    );
}

#[test]
fn p7_a_needed_component_s_synced_write_inside_server_is_an_error_too() {
    let Some(o) = probe(
        "component Ammo {
    sync var rounds = 6
    pub fn take() { rounds -= 1 }
}
component F05b {
    needs ammo: Ammo
    sync var shots = 0
    predicted on press(@game:grapple) {
        shots += 1
        server { ammo.take() }
    }
}
",
    ) else {
        return;
    };
    assert_eq!(seen(&o), [("P0834", 10, "ammo.take()".to_string())]);
}

#[test]
fn p7_a_helper_that_changes_only_plain_vars_is_fine_inside_server() {
    let Some(o) = probe(
        "component F05c {
    sync var casts = 0
    var total = 0
    fn count() { total += 1 }
    predicted on press(@game:grapple) {
        casts += 1
        server { count() }
    }
}
",
    ) else {
        return;
    };
    assert!(o.errors().is_empty(), "{:#?}", o.errors());
}

#[test]
fn p4_predicted_code_may_change_a_needed_component_s_synced_var_through_its_function() {
    // The owner's decision: its own component's synced vars, and those of the
    // components it needs on the same body, through their functions.
    let Some(o) = probe(
        "component Ammo {
    sync var rounds = 6
    pub fn take() -> bool {
        if rounds == 0 { return false }
        rounds -= 1
        return true
    }
}
component Belt {
    needs ammo: Ammo
    sync var worn = 0
    pub fn draw() -> bool {
        worn += 1
        return ammo.take()
    }
}
component F04 {
    needs belt: Belt
    sync var shots = 0
    fn count() { shots += 1 }
    predicted on press(@game:grapple) {
        if !belt.draw() { return }
        count()
    }
}
",
    ) else {
        return;
    };
    assert!(o.errors().is_empty(), "{:#?}", o.errors());
}

#[test]
fn p4_a_component_on_another_entity_is_the_server_s_to_change() {
    // Refused at the line, in the handler and through a function it calls.
    let Some(o) = probe(
        "component Ammo {
    sync var rounds = 6
    pub fn take() { rounds -= 1 }
}
component F04b {
    sync var shots = 0
    fn steal(from: Entity with Ammo) { from.Ammo.take() }
    predicted on press(@game:grapple) {
        shots += 1
        let hit = entity.aim.trace(within: 20m, hits: .entities) ?? return
        server {
            if let other: Entity with Ammo = hit.entity {
                other.Ammo.take()
                steal(other)
            }
        }
        steal(entity)
        if let other = hit.entity {
            other.Ammo.take()
        }
    }
}
",
    ) else {
        return;
    };
    let e = o.errors();
    let got: Vec<_> = e
        .iter()
        .map(|e| (e.code, e.line, e.token.as_str()))
        .collect();
    // (`other` on line 18 also has no `with Ammo`: P0212, the designed message.)
    assert_eq!(
        got,
        [
            ("P0841", 17, "steal(entity)"),
            ("P0212", 18, "other"),
            ("P0836", 19, "other.Ammo.take()")
        ],
        "{e:#?}"
    );
    assert_eq!(
        e[0].message,
        "`steal` can't run in predicted code: it calls `Ammo.take` on another entity (scripts/p.pta line 7)"
    );
}

#[test]
fn p8_two_components_with_one_engine_key_do_not_build() {
    let Some(o) = probe(
        "component Coin_purse {
    sync var a = 0
    predicted on press(@game:grapple) { a += 1 }
}
component CoinPurse {
    sync var b = 0
    predicted on press(@game:cast) { b += 1 }
}
",
    ) else {
        return;
    };
    let e = o.only();
    assert_eq!(
        (e.code, e.line, e.token.as_str()),
        ("P0415", 5, "CoinPurse")
    );
}

#[test]
fn p8_two_motion_structs_with_one_engine_key_do_not_build() {
    let Some(o) = probe(
        "pub struct PullFast: Motion {
    speed: speed
    fn step(body: Body, input: StepInput) -> Step { return .keep(body.velocity) }
}
pub struct Pull_fast: Motion {
    height: distance
    fn step(body: Body, input: StepInput) -> Step { return .end(.arrived) }
}
component F08 {
    sync var casts = 0
    predicted on press(@game:grapple) {
        casts += 1
        entity.motion.start(PullFast(speed: 3m/s))
    }
    predicted on release(@game:grapple) {
        entity.motion.start(Pull_fast(height: 3m))
    }
}
",
    ) else {
        return;
    };
    let e = o.only();
    assert_eq!(
        (e.code, e.line, e.token.as_str()),
        ("P0415", 5, "Pull_fast")
    );
}

#[test]
fn p5_a_motion_with_a_field_its_parameters_cannot_carry_does_not_build() {
    // It built, and the fields were never written: the step read the ones after
    // them from the wrong bytes.
    let Some(o) = probe(
        "pub struct Odd: Motion {
    label: text
    who: Entity
    speed: speed
    fn step(body: Body, input: StepInput) -> Step {
        return .keep(body.velocity.normal * speed)
    }
}
component F07b {
    sync var casts = 0
    predicted on press(@game:grapple) {
        casts += 1
        entity.motion.start(Odd(label: \"x\", who: entity, speed: 3m/s))
    }
}
",
    ) else {
        return;
    };
    assert_eq!(
        seen(&o),
        [
            ("P0427", 2, "text".to_string()),
            ("P0427", 3, "Entity".to_string())
        ]
    );
}

#[test]
fn p5_a_motion_whose_fields_are_plain_values_builds() {
    let Some(o) = probe(
        "pub struct Glide: Motion {
    target: Vec3? = none
    speed: speed
    fn step(body: Body, input: StepInput) -> Step {
        if let t = target { return .keep((t - body.position).normal * speed) }
        return .end(.arrived)
    }
}
component F07 {
    sync var casts = 0
    predicted on press(@game:grapple) {
        let hit = entity.aim.trace(within: 20m, hits: .blocks) ?? return
        casts += 1
        entity.motion.start(Glide(target: hit.point, speed: 3m/s))
    }
}
",
    ) else {
        return;
    };
    assert!(o.errors().is_empty(), "{:#?}", o.errors());
}

#[test]
fn p12b_a_reaction_on_another_entity_is_the_server_s() {
    // A cooldown or a motion on the entity the press hit built, and the engine
    // refused the run on both machines.
    let Some(o) = probe(
        "component F11 {
    sync var casts = 0
    predicted on press(@game:grapple) {
        let hit = entity.aim.trace(within: 20m, hits: .entities) ?? return
        casts += 1
        entity.start_cooldown(\"recharge\", for: 1s)
        if let t = hit.entity {
            t.start_cooldown(\"stun\", for: 2s)
            t.motion.stop()
        }
        server {
            if let t = hit.entity {
                t.start_cooldown(\"stun\", for: 2s)
            }
        }
    }
}
",
    ) else {
        return;
    };
    assert_eq!(
        seen(&o),
        [
            (
                "P0845",
                8,
                "t.start_cooldown(\"stun\", for: 2s)".to_string()
            ),
            ("P0845", 9, "t.motion.stop()".to_string())
        ]
    );
    let e = o.errors();
    assert_eq!(
        e[0].message,
        "`start_cooldown` is predicted only on the player's own body (`entity`), so on another entity it goes in `server { }`"
    );
    assert_eq!(e[0].fix, "Wrap in server { }");
}

#[test]
fn p12b_what_another_entity_has_is_asked_on_the_server() {
    let Some(o) = probe(
        "component Marked {
    sync var times = 0
    pub fn mark() { times += 1 }
}
component F11b {
    sync var casts = 0
    fn check(hit: Hit) {
        if let t: Entity with Marked = hit.entity { casts += 1 }
    }
    predicted on press(@game:grapple) {
        let hit = entity.aim.trace(within: 20m, hits: .entities) ?? return
        if let t: Entity with Marked = hit.entity {
            casts += 1
        }
        check(hit)
        server {
            if let t: Entity with Marked = hit.entity { t.Marked.mark() }
        }
    }
}
",
    ) else {
        return;
    };
    let e = o.errors();
    let got: Vec<_> = e
        .iter()
        .map(|e| (e.code, e.line, e.token.as_str()))
        .collect();
    assert_eq!(
        got,
        [("P0845", 12, "hit.entity"), ("P0841", 15, "check(hit)")],
        "{e:#?}"
    );
    assert_eq!(
        e[0].message,
        "whether another entity has Marked is known only on the server, so in predicted code this `if let` goes in `server { }`"
    );
}

#[test]
fn p12c_a_predicted_handler_needs_something_the_player_s_machine_has() {
    // It was reported as a compiler bug, at line 1 of no file.
    let Some(o) = probe(
        "component F13 {
    var plain = 0
    predicted on press(@game:grapple) {
        server { plain += 1 }
    }
    predicted on release(@game:grapple) {
        server { plain += 1 }
    }
}
",
    ) else {
        return;
    };
    let e = o.only();
    assert_eq!(
        (e.code, e.line, e.token.as_str()),
        ("P0844", 3, "predicted")
    );
    assert_eq!(
        e.message,
        "`F13` has a predicted handler, but nothing the player's machine has: it would never run there"
    );
}

#[test]
fn p12c_a_setting_or_a_synced_var_is_enough() {
    for member in [
        "let reach = 20m",
        "sync var casts = 0",
        "sync(owner) var mine = 0",
    ] {
        let Some(o) = probe(&format!(
            "component F13b {{
    var plain = 0
    {member}
    predicted on press(@game:grapple) {{
        server {{ plain += 1 }}
    }}
}}
"
        )) else {
            return;
        };
        assert!(o.errors().is_empty(), "{member}: {:#?}", o.errors());
    }
}

/// D52: the press's aim, read by a function a handler that isn't predicted calls,
/// built and always answered none; the checker refused only a read in the
/// handler's own body.
#[test]
fn d52_a_function_that_reads_aim_is_refused_where_no_press_is() {
    let Some(o) = probe(
        "component Scope {
    sync var looks = 0
    fn look() -> Hit? {
        return entity.aim.trace(within: 20m, hits: .entities)
    }
    fn peer() -> Hit? { return look() }
    on use(other) {
        looks += 1
        let a = look()
        let b = peer()
    }
    predicted on press(@game:grapple) {
        looks += 1
        let c = peer()
    }
}
",
    ) else {
        return;
    };
    let e = o.errors();
    let got: Vec<_> = e
        .iter()
        .map(|e| (e.code, e.line, e.token.as_str()))
        .collect();
    assert_eq!(
        got,
        [("P0842", 9, "look()"), ("P0842", 10, "peer()")],
        "{e:#?}"
    );
    assert!(
        e[1].message.contains("calls `look`, which reads `aim`"),
        "{}",
        e[1].message
    );
}

/// D52: `x.aim` on anything but the press's own body traced from the presser's
/// eye all the same.
#[test]
fn d52_aim_is_read_only_on_the_presser() {
    let Some(o) = probe(
        "component Pointer {
    sync var shots = 0
    fn look(x: Entity) -> Hit? {
        return x.aim.trace(within: 20m, hits: .entities)
    }
    predicted on press(@game:grapple) {
        shots += 1
        let hit = entity.aim.trace(within: 20m, hits: .entities) ?? return
        server {
            if let other = hit.entity {
                let again = other.aim.trace(within: 5m, hits: .blocks)
            }
        }
    }
}
",
    ) else {
        return;
    };
    let e = o.errors();
    let got: Vec<_> = e
        .iter()
        .map(|e| (e.code, e.line, e.token.as_str()))
        .collect();
    assert_eq!(
        got,
        [("P0842", 4, "x.aim"), ("P0842", 11, "other.aim")],
        "{e:#?}"
    );
}
