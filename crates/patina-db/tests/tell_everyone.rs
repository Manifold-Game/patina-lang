//! Messages use one verb, `tell`, on whoever should hear it [M7; decisions 542, 583]:
//! a player, a team, the world or a zone (base-logic's `Zone.tell`). `as:` picks the
//! style and `for:` how long it shows. Each is the engine's `messages.tell` to its
//! recipient: a player, a team by its lasting id, or the run's world.

mod review_sema_support;
use review_sema_support::{alone, build_on};

const ROUND: &str = "component Round {
    on use(player: Player) {
        player.tell(\"It's locked.\")
        player.tell(\"Hurry!\", as: .hint, for: 2s)
        if let team = player.team(Party) {
            team.tell(\"Hold the hill!\")
            team.tell(\"Go!\", as: .title, for: 1s)
        }
        world.tell(\"Round starting!\", as: .title)
        world.tell(\"3\", as: .title, for: 1s)
    }
}

component Party {}
";

/// A team, the world and a player each are told through their own recipient.
#[test]
fn a_team_the_world_and_a_player_are_told() {
    let Some(o) = alone(ROUND) else { return };
    let e = o.errors();
    // `Party` is no team kind here: only the reads that need one are refused.
    assert!(e.iter().all(|e| e.token == "Party"), "{e:#?}");
}

/// On base's team kinds: each `tell` is the glue for its recipient.
#[test]
fn each_tell_is_its_recipients() {
    let src = ROUND.replace("component Party {}\n", "");
    let Some(o) = build_on(&[("scripts/round.pta", &src)], &["base-teams"]) else {
        return;
    };
    o.clean();
    let pir = o.pir("Round.use");
    for glue in [
        "patina.host.player.tell",
        "patina.host.team.tell",
        "patina.host.world.tell",
    ] {
        assert!(pir.contains(glue), "{glue}: {pir}");
    }
}

/// `as:` takes a style and `for:` a time; neither takes anything else.
#[test]
fn as_takes_a_style_and_for_a_time() {
    let Some(o) = alone(
        "component Round {
    on use(player: Player) {
        world.tell(\"3\", as: .loud)
        player.tell(\"3\", for: 3)
    }
}
",
    ) else {
        return;
    };
    let tokens: Vec<_> = o.errors().into_iter().map(|e| e.token).collect();
    assert_eq!(tokens.len(), 2, "{tokens:?}");
}

/// A zone tells the players standing in it, in a style: base-logic's `Zone.tell`.
#[test]
fn a_zone_tells_the_players_in_it_in_a_style() {
    let Some(o) = build_on(
        &[(
            "scripts/hill.pta",
            "component Hill {
    let hill: Zone

    on use(player: Player) {
        hill.tell(\"You're on the hill.\", as: .hint)
        hill.tell(\"Hold it.\", as: .title, for: 1s)
        hill.tell(\"Welcome.\")
    }
}
",
        )],
        &["base-logic", "base-teams"],
    ) else {
        return;
    };
    o.clean();
}
