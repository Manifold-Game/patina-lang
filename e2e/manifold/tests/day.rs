//! TIER-2 A5 end to end, in a headless Manifold server: the world's day. One mod,
//! written here, with a sky of a ten-minute day: the realm's carrier reads which day it
//! is and how long one lasts, and sets the time of day (`world.clock.set(.dusk)`, then
//! `set(23:30)`), and the clock, the sun and the day count follow.

mod support;

use manifold_mod_test::{ModTest, ServeOptions, Server};
use support::{Session, player_pack, write};

const MOD: &str = "patina-day";
const PACK: &str = "patina-e2e-day";

const MANIFEST: &str = r#"[package]
id = "patina-day"
name = "patina-day"
display_name = "Patina day"
version = "0.1.0"
sdk = "0.2"
side = "both"
kind = "game-module"
wasm = "patina_day.component.wasm"
data_format = 1

[runtime]
memory = "scratch"

[permissions]
uses = ["world.set-time"]
"#;

const SKY: &str = r#"// The engine's neutral test sky (test-world's `test:sky`), with a ten-minute day.
Sky(
    id: "patina-day:sky",
    planet: (
        axial_tilt_deg: 0.0,
        year_length_days: 360,
        day_length_secs: 600.0,
        latitude_deg: 0.0,
        gravitational_parameter: 1.0e17,
        planet_radius_km: 6000.0,
    ),
    // Nine keyframes through the day: a fixed-size list, written as a tuple.
    palette: (keyframes: (
            (time_of_day: 0.0, zenith: (0.1, 0.1, 0.1), horizon: (0.1, 0.1, 0.1)),
            (time_of_day: 0.2, zenith: (0.2, 0.2, 0.2), horizon: (0.2, 0.2, 0.2)),
            (time_of_day: 0.25, zenith: (0.35, 0.35, 0.35), horizon: (0.35, 0.35, 0.35)),
            (time_of_day: 0.3, zenith: (0.5, 0.5, 0.5), horizon: (0.55, 0.55, 0.55)),
            (time_of_day: 0.5, zenith: (0.55, 0.55, 0.55), horizon: (0.6, 0.6, 0.6)),
            (time_of_day: 0.7, zenith: (0.5, 0.5, 0.5), horizon: (0.55, 0.55, 0.55)),
            (time_of_day: 0.75, zenith: (0.35, 0.35, 0.35), horizon: (0.35, 0.35, 0.35)),
            (time_of_day: 0.8, zenith: (0.2, 0.2, 0.2), horizon: (0.2, 0.2, 0.2)),
            (time_of_day: 1.0, zenith: (0.1, 0.1, 0.1), horizon: (0.1, 0.1, 0.1)),
    )),
    grading: (
        noon_white: (1.0, 1.0, 1.0),
        horizon_warm: (1.0, 1.0, 1.0),
        ambient_mix: 0.3,
        night_floor_scale: 0.3,
        sun_ramp_altitude_cutoff: 0.33,
        fog_max_density_boost: 1.0,
        fog_peak_altitude_rad: 0.0,
        fog_falloff_width_rad: 0.3,
        night_open_sky_floor: (0.06, 0.06, 0.06),
        enclosed_floor: (0.06, 0.06, 0.06),
        sun_disc_gain: 1.0,
        sunset_tint_mix: 0.0,
        sunset_tint_gain: 1.0,
    ),
    atmosphere: (
        civil_twilight_deg: -6.0,
        astronomical_twilight_deg: -18.0,
        moon_daylight_dim: 0.3,
        horizon_extinction_k: 0.1,
        chromatic_dispersion: 0.0,
        moonlight_star_dim: 0.35,
        moonlight_milky_way_dim: 0.75,
        night_sky_rotation_rate: 0.2,
    ),
    light: (
        sun_disc_radius: 0.007,
        sunset_terrain_tint_strength: 0.0,
        shadow_horizon_dip_strength: 0.6,
        sky_bloom_zenith: 0.0,
        sky_bloom_horizon: 0.0,
        sky_bloom_sun: 1.0,
        moonlit_sky: (0.5, 0.5, 0.5),
        moonlit_sky_level: 0.01,
        eclipse_corona: (1.0, 1.0, 1.0),
    ),
    fog: (
        color: (0.6, 0.6, 0.6),
        density: 0.0005,
        height_base: 0.0,
        height_falloff: 0.0,
        height_strength: 0.0,
        start_distance: 32.0,
        sun_tint_strength: 0.0,
        sun_tint_exponent: 12.0,
        sky_fog_strength: 0.0,
    ),
    bodies: [],
    stars: None,
    galaxy: None,
    meteors: None,
)
"#;

const SCRIPT: &str = r#"// On the realm's carrier: the day, each second; the time set twice.
component Days {
    sync var runs = 0
    sync var day = -1
    sync var long_day = 0
    sync var dusk = 0
    sync var night = 0

    on every 1s {
        runs += 1
        day = world.clock.day
        long_day = 0
        if world.clock.day_length == 600s { long_day = 1 }
        dusk = 0
        if world.clock.now >= 18:00 && world.clock.now < 19:00 { dusk = 1 }
        night = 0
        if world.clock.is_night { night = 1 }
        if runs == 2 { world.clock.set(.dusk) }
        if runs == 4 { world.clock.set(23:30) }
    }
}
"#;

const REALM_COMPONENTS: &str = r#"ScopeComponents(
    id: "patina-day:realm",
    scope: Realm("manifold:default"),
    components: ["patina-day:days"],
)
"#;

/// The carrier's runs, day, long_day, dusk and night.
fn days(server: &mut Server) -> Vec<i64> {
    let carrier = support::realm_carrier(server);
    support::ints(&support::part(server, carrier, "patina-day:days--public"))
}

/// Step a second at a time until the carrier has run `n` times.
fn until_run(server: &mut Server, ada: &mut manifold_mod_test::Client, n: i64) -> Vec<i64> {
    for _ in 0..600 {
        let d = days(server);
        if d[0] >= n {
            return d;
        }
        server.step_with(&mut [&mut *ada], 10).unwrap();
    }
    panic!("the carrier never ran {n} times: {:?}", days(server));
}

#[test]
fn the_day_is_read_and_the_time_of_day_set() {
    support::home();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    write(&dir, "mod.toml", MANIFEST);
    write(&dir, "scripts/days.pta", SCRIPT);
    write(&dir, "data/sky/sky.ron", SKY);
    write(&dir, "data/scope_components/realm.ron", REALM_COMPONENTS);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    let pack = tmp.path().join(PACK);
    player_pack(&pack, PACK, &[], true);
    let booted = ModTest::at(&dir)
        .with_dev_mod(&pack)
        .boot()
        .expect("the mods boot");
    let mut server = booted
        .serve_with(
            ServeOptions::default()
                .development()
                .saves_in(tmp.path().join("saves"))
                .fill_block(format!("{PACK}:floor")),
        )
        .expect("a development session");
    let mut ada = server.join("ada").expect("ada joins");
    server.step_with(&mut [&mut ada], 60).unwrap();
    let first = until_run(&mut server, &mut ada, 1);
    eprintln!("A5: first {first:?}");
    assert_eq!(first[1], 0, "the world's first day is day 0: {first:?}");
    assert_eq!(first[2], 1, "a ten-minute day: {first:?}");
    // Set to dusk in the second run; the third reads it.
    let third = until_run(&mut server, &mut ada, 3);
    eprintln!("A5: after .dusk {third:?}");
    assert_eq!(third[3], 1, "the clock is at dusk: {third:?}");
    // Set to 23:30 in the fourth; the fifth reads night, and the day is still 0.
    let fifth = until_run(&mut server, &mut ada, 5);
    eprintln!("A5: after 23:30 {fifth:?}");
    assert_eq!((fifth[1], fifth[3], fifth[4]), (0, 0, 1), "{fifth:?}");
    // Half an hour of play is 12.5 seconds of a ten-minute day: past midnight,
    // day 1.
    let later = until_run(&mut server, &mut ada, 25);
    eprintln!("A5: later {later:?}");
    assert_eq!(later[1], 1, "midnight passed: {later:?}");
    let problems = support::problems(&mut server);
    assert!(problems.is_empty(), "{problems:#?}");
    server.shutdown().unwrap();
}
