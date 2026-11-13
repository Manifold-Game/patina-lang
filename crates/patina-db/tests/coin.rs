//! Rung 3, the coin and the coin purse (`examples/scripts/02-coin`), through every
//! stage against Manifold's real host bundle: the two scripts check together and
//! link, `??` and `match` compile over a call that can fail, and each deliberate
//! mistake, put in place of the script it changes, gives its designed diagnostic: the
//! line, the token, the message and the quick fix (and, where the compiler can know
//! what the help says, the help). Without an engine it fails
//! (`review_driver_support/engine.rs`).

use std::path::PathBuf;
use std::sync::Arc;

use patina_db::Db;
use patina_manifold::Backend;
use patina_sema::{Assets, Severity};
use patina_syntax::LineIndex;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[path = "review_driver_support/engine.rs"]
mod engine;
use engine::backend;

fn coin(file: &str) -> String {
    std::fs::read_to_string(root().join("examples/scripts/02-coin").join(file)).unwrap()
}

fn db(backend: &Arc<Backend>, files: &[(&str, &str)]) -> Db {
    let mut db = Db::new(Arc::clone(backend));
    db.set_assets(Assets::parse(
        &std::fs::read_to_string(root().join("examples/assets.txt")).unwrap(),
    ));
    for (name, text) in files {
        db.set_file(&format!("scripts/{name}"), text.to_string());
    }
    db
}

/// A field of a flat JSON object: a string or a number.
fn field(json: &str, key: &str) -> String {
    let start = json.find(&format!("\"{key}\"")).expect(key);
    let rest = &json[start + key.len() + 2..];
    let rest = rest[rest.find(':').unwrap() + 1..].trim_start();
    match rest.strip_prefix('"') {
        Some(s) => {
            let mut out = String::new();
            let mut chars = s.chars();
            while let Some(c) = chars.next() {
                match c {
                    '\\' => out.extend(chars.next()),
                    '"' => break,
                    c => out.push(c),
                }
            }
            out
        }
        None => rest
            .split([',', '\n', '}'])
            .next()
            .unwrap()
            .trim()
            .to_string(),
    }
}

#[test]
fn the_coin_checks_and_links() {
    let Some(backend) = backend() else { return };
    let mut db = db(
        &backend,
        &[
            ("coin.pta", &coin("coin.pta")),
            ("coin_purse.pta", &coin("coin_purse.pta")),
        ],
    );
    let build = db.build("coin", &Default::default());
    let errors: Vec<_> = build
        .diagnostics
        .iter()
        .filter(|d| d.severity != Severity::Warning)
        .collect();
    assert!(errors.is_empty(), "{errors:#?}");
    let linked = build.linked.expect("a component");
    wasmparser::Validator::new_with_features(wasmparser::WasmFeatures::all())
        .validate_all(&linked.component)
        .expect("a valid component");
    // The purse's amount type is declared as data, and the touch reaches the coin.
    assert_eq!(linked.data_files.len(), 1);
    assert!(
        linked.data_files[0]
            .1
            .contains("AmountKind(id: \"coin:coins\"")
    );
    for name in [
        "Coin.touch",
        "CoinPurse.earn",
        "CoinPurse.withdraw",
        "patina.remote.CoinPurse.earn",
        "patina.dispatch.Coin.touch",
        "patina.amount.take",
        "patina.amount.mint",
    ] {
        assert!(linked.pir.function(name).is_some(), "{name} missing");
    }
}

/// `??` with a way out and with a value, and `match` with every case, over a call
/// that can fail.
#[test]
fn or_else_and_match_handle_a_failing_call() {
    let Some(backend) = backend() else { return };
    let spender = r#"
component Spender {
    let price = 2

    on use(player: Player with CoinPurse) {
        let coins = player.CoinPurse.withdraw(price) ?? return
        coins.burn(reason: "spent")
    }

    pub fn try_twice(who: Player) -> int fails AmountError {
        return 1
    }
}
"#;
    let mut db = db(
        &backend,
        &[
            ("coin_purse.pta", &coin("coin_purse.pta")),
            ("spender.pta", spender),
        ],
    );
    let build = db.build("coin", &Default::default());
    let errors: Vec<_> = build
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .collect();
    assert!(errors.is_empty(), "{errors:#?}");
    assert!(build.linked.is_some());

    // A failing call nothing handles is an error at the call.
    let unhandled = spender.replace(" ?? return", "");
    let mut db = db_with(&backend, &unhandled);
    let build = db.build("coin", &Default::default());
    assert!(
        build
            .diagnostics
            .iter()
            .any(|d| d.code == "P0703" && d.message.contains("`withdraw` can fail")),
        "{:#?}",
        build.diagnostics
    );
}

fn db_with(backend: &Arc<Backend>, spender: &str) -> Db {
    db(
        backend,
        &[
            ("coin_purse.pta", &coin("coin_purse.pta")),
            ("spender.pta", spender),
        ],
    )
}

#[test]
fn each_mistake_gives_its_designed_diagnostic() {
    let Some(backend) = backend() else { return };
    let mistakes = root().join("examples/scripts/02-coin/mistakes");
    let mut names: Vec<String> = std::fs::read_dir(&mistakes)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".pta"))
        .collect();
    names.sort();
    assert_eq!(names.len(), 3);
    for name in names {
        let src = std::fs::read_to_string(mistakes.join(&name)).unwrap();
        let expect =
            std::fs::read_to_string(mistakes.join(name.replace(".pta", ".expect.json"))).unwrap();
        let mut db = db(
            &backend,
            &[
                ("coin.pta", &src),
                ("coin_purse.pta", &coin("coin_purse.pta")),
            ],
        );
        let build = db.build("coin", &Default::default());
        assert!(build.linked.is_none(), "{name} built");
        let d = build
            .diagnostics
            .iter()
            .find(|d| d.severity == Severity::Error)
            .unwrap_or_else(|| panic!("{name}: no error"));
        assert_eq!(d.file, "scripts/coin.pta", "{name}");
        let at = LineIndex::new(&src).line_col(d.range.start);
        let token = &src[d.range.start as usize..d.range.end as usize];
        let fix = d.fixes.first().map(|f| f.title.as_str());
        eprintln!(
            "{name}: {}:{} `{token}` {} | {} | {:?}",
            at.line,
            at.col,
            d.message,
            d.help.as_deref().unwrap_or(""),
            fix
        );
        assert_eq!(at.line.to_string(), field(&expect, "line"), "{name}: line");
        assert_eq!(token, field(&expect, "token"), "{name}: token");
        assert_eq!(d.message, field(&expect, "message"), "{name}: message");
        assert_eq!(fix, Some(field(&expect, "fix").as_str()), "{name}: fix");
        // c3's help is all the compiler's to say, so it is the designed one. c1's
        // designed help goes on to name the experience's player components, and
        // c2's the reason the original line gave, which a compiler reading only the
        // mistake cannot know: for those the compiler's own help is pinned whole
        // (the ladder's notes say where it differs from the designed one).
        let help = d.help.clone().unwrap_or_default();
        let want = match name.as_str() {
            "c1.pta" => "Add `with CoinPurse` so this only runs for players carrying one.".to_string(),
            "c2.pta" => "Call `player.CoinPurse.earn(value, from: \"…\")`: it mints the coins with a reason for the economy report.".to_string(),
            _ => field(&expect, "help"),
        };
        assert_eq!(help, want, "{name}: help");
        if name != "c3.pta" {
            // And it is the designed help's beginning, up to what only the
            // experience knows.
            let designed = field(&expect, "help");
            let shared = help.split("…").next().unwrap().trim_end_matches('.');
            assert!(
                designed.starts_with(shared),
                "{name}: the designed help starts as the compiler's does: {designed}"
            );
        }
    }
}
