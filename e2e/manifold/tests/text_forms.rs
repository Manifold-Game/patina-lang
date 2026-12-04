//! C11 and A8 end to end, in a headless Manifold server (the owner's decisions of
//! 2026-12-04): text told to a player with a quantity and a time of day in it. The
//! message travels as the mod's key with its arguments; formatted as each reader's
//! machine does (`manifold_l10n::Localizer`), a distance and a speed read as the
//! number in the reader's own way of writing numbers and the unit the mod wrote, never
//! converted, and the time of day reads `HH:MM`, 24-hour, the same for every reader.

mod support;

use manifold_mod_test::{ModTest, ServeOptions};
use support::{Session, player_pack, write};

const MOD: &str = "patina-told";
const PACK: &str = "patina-e2e-told";

const MANIFEST: &str = r#"[package]
id = "patina-told"
name = "patina-told"
display_name = "Patina told"
version = "0.1.0"
sdk = "0.2"
side = "both"
kind = "game-module"
wasm = "patina_told.component.wasm"
data_format = 1
default_locale = "en"

[runtime]
memory = "scratch"
"#;

const SCRIPT: &str = r#"// On every player's body: tells its player once how far, how fast and when.
component Teller {
    sync var told = 0

    on every 1s {
        if told > 0 { return }
        if world.players.count == 0 { return }
        let far = 12.5m
        let pace = 4m/s
        let at = world.clock.now
        for p in world.players {
            p.tell("{far} away at {pace}, the bell at {at}")
        }
        told += 1
    }
}
"#;

const PARTS: &[&str] = &["patina-told:teller", "patina-told:teller--public"];

/// A reader in `locale`, with the mod's catalog in English and the same words in
/// French (a translation that keeps the words, so only the numbers' form differs).
fn reader(dir: &std::path::Path, locale: &str) -> manifold_l10n::Localizer {
    let en = std::fs::read_to_string(dir.join("locales/en/patina-text.ftl"))
        .expect("the build writes the mod's catalog");
    let files: Vec<_> = ["en", "fr"]
        .into_iter()
        .map(|lang| manifold_l10n::CatalogFile {
            locale: lang.into(),
            name: "patina-text.ftl".into(),
            source: en.clone(),
        })
        .collect();
    let mut catalogs = manifold_l10n::Catalogs::with_engine();
    catalogs.add_mod(MOD, "en", files);
    manifold_l10n::Localizer::new(&catalogs, locale, true)
}

/// Text as read, without the marks that isolate an argument's direction.
fn plain(s: String) -> String {
    s.chars()
        .filter(|c| !matches!(c, '\u{2068}' | '\u{2069}'))
        .collect()
}

#[test]
fn a_quantity_and_a_time_of_day_read_for_each_reader() {
    support::home();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join(MOD);
    write(&dir, "mod.toml", MANIFEST);
    write(&dir, "scripts/teller.pta", SCRIPT);
    let mut session = Session::open(&dir, &[]);
    session
        .build()
        .unwrap_or_else(|e| panic!("the mod compiles: {e:#?}"));
    let pack = tmp.path().join(PACK);
    player_pack(&pack, PACK, PARTS, true);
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
    // The test world has no day of its own: give it one, and stand it at 0.75 of
    // the day, 18:00 (as lang_core_3's dawn test does).
    server
        .with_world(|world| {
            world.insert_resource(manifold_engine::world::PlanetParams {
                axial_tilt_deg: 0.0,
                year_length_days: 365,
                day_length_secs: 1200.0,
                latitude_deg: 0.0,
                gravitational_parameter: 3.986e14,
                planet_radius_km: 6371.0,
            });
            if !world.contains_resource::<manifold_engine::world::WorldSun>() {
                world.insert_resource(manifold_engine::world::WorldSun::default());
            }
            if world.contains_resource::<manifold_engine::world::WorldClock>() {
                let clock = world.resource_mut::<manifold_engine::world::WorldClock>();
                clock.days_since_epoch = clock.days_since_epoch.floor() + 0.75;
            }
            if world.contains_resource::<manifold_server_state::world_time::WorldTime>() {
                world
                    .resource_mut::<manifold_server_state::world_time::WorldTime>()
                    .time_of_day = 0.75;
            }
        })
        .unwrap();
    let mut ada = server.join("ada").expect("ada joins");
    server.step_with(&mut [&mut ada], 60 * 3).unwrap();
    let problems = support::problems(&mut server);
    assert!(problems.is_empty(), "{problems:#?}");
    let told = ada.told().to_vec();
    assert_eq!(told.len(), 1, "told once: {told:#?}");
    let key = support::text_key(
        &dir,
        MOD,
        "{ $far } m away at { $pace } m/s, the bell at { $at }",
    );
    assert_eq!(told[0].key, key, "the mod's message, its unit in its words");
    let (english, french) = (reader(&dir, "en"), reader(&dir, "fr"));
    let en = plain(english.format(&told[0]));
    let fr = plain(french.format(&told[0]));
    eprintln!("en: {en}\nfr: {fr}");
    // The number is the reader's; the unit is the mod's, never converted.
    assert!(en.starts_with("12.5 m away at 4 m/s, the bell at "), "{en}");
    assert!(fr.starts_with("12,5 m away at 4 m/s, the bell at "), "{fr}");
    // The time of day: `HH:MM` for every reader, 18:00 or a minute on as it moves.
    let (en_at, fr_at) = (
        en.rsplit(' ').next().unwrap(),
        fr.rsplit(' ').next().unwrap(),
    );
    assert_eq!(en_at, fr_at, "the same for every reader");
    assert!(en_at.starts_with("18:0") && en_at.len() == 5, "{en_at}");
    server.shutdown().unwrap();
}
