//! A synced map sends only the entries that changed (A5; round 5, text-screens). The
//! engine sends a replicated record with a top-level list field as element changes,
//! one a field and one a list item, when its revisions can travel to every viewer
//! alike: no entity references, not opaque, not settings (lists-seams S8,
//! `manifold_engine::component_meta`). A synced map is such a part: its rows are a
//! top-level list of `{ key, value }` records, and a change to one entry leaves every
//! other row's bytes as they were, so the engine's diff is that one entry. End to
//! end: `e2e/manifold/tests/text_screens.rs`. Against Manifold's real host bundle;
//! without an engine it fails.

mod review_backend_support;

use patina_host::Value;
use patina_interp::scripted::Scripted;
use review_backend_support::*;

const BOARD: &str = "component Board {
    sync var scores: [int: int] = [:]
    var uses = 0

    on use(other) {
        uses += 1
        if uses <= 3 {
            scores[uses] = uses * 10
        } else {
            scores[2, or: 0] += 1
        }
    }
}
";

/// The public part of `Board`, as declared.
fn public_part(decls: &Value) -> &Value {
    items(at(decls, "server"))
        .iter()
        .flat_map(|m| items(at(m, "components")))
        .find(|c| text(at(c, "local_id")) == "board--public")
        .expect("the public part")
}

/// The rows of a map of ints: the count, then each row's key and value.
fn rows(bytes: &[u8]) -> Vec<Vec<u8>> {
    fn varint(b: &[u8], at: &mut usize) {
        while b[*at] & 0x80 != 0 {
            *at += 1;
        }
        *at += 1;
    }
    let mut at = 0;
    varint(bytes, &mut at);
    let mut out = Vec::new();
    while at < bytes.len() {
        let start = at;
        varint(bytes, &mut at);
        varint(bytes, &mut at);
        out.push(bytes[start..at].to_vec());
    }
    out
}

#[test]
fn a_synced_maps_part_is_one_the_engine_sends_entry_by_entry() {
    let backend = backend().expect("an engine");
    let l = linked(build(&backend, &[("board.pta", BOARD)]));
    let decls = declared(&backend, &l);
    // The part the engine sends element by element: its map a top-level list of
    // `{ key, value }` records, neither opaque nor settings.
    let decl = public_part(&decls);
    let schema = schema_of(&decls, "board--public");
    assert_eq!(schema.len(), 1, "{schema:?}");
    assert_eq!(schema[0].0, "scores");
    assert!(
        matches!(&schema[0].1, Value::Variant(n, _) if n == "List"),
        "{:?}",
        schema[0].1
    );
    assert_eq!(at(decl, "opaque"), &Value::Bool(false));
    assert!(
        matches!(decl.field("settings"), Some(Value::Option(None))),
        "{decl:?}"
    );
    // A change to one entry leaves every other row as it was.
    let mut h = Scripted::new();
    h.parts
        .insert((4, part("board")), default_of(&decls, "board"));
    h.parts.insert(
        (4, part("board--public")),
        default_of(&decls, "board--public"),
    );
    let mut run = Run::new(&l, h);
    for _ in 0..3 {
        run.dispatch("Board", "use", (4, 40), (5, 50)).unwrap();
    }
    let before = rows(&run.host().parts[&(4, part("board--public"))]);
    run.dispatch("Board", "use", (4, 40), (5, 50)).unwrap();
    let after = rows(&run.host().parts[&(4, part("board--public"))]);
    assert_eq!(before.len(), 3);
    assert_eq!(after.len(), 3);
    let changed: Vec<usize> = (0..3).filter(|i| before[*i] != after[*i]).collect();
    assert_eq!(changed, [1], "only the second entry's row changed");
}

/// The mod of `e2e/manifold/tests/text_screens.rs` builds, as its test writes it.
#[test]
fn the_e2e_board_builds() {
    let text = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../e2e/manifold/tests/text_screens.rs"),
    )
    .expect("the e2e test");
    let src = text
        .split("const SCRIPT: &str = \"")
        .nth(1)
        .and_then(|s| s.split("\";\n").next())
        .expect("its SCRIPT")
        .replace("\\\"", "\"");
    let backend = backend().expect("an engine");
    let mut db = patina_db::Db::new(std::sync::Arc::clone(&backend));
    db.set_file("scripts/main.pta", src);
    let b = db.build("patina-e2e-texts", &Default::default());
    let l = linked(b);
    // It prints a text through the engine's `log-text`.
    let decls = declared(&backend, &l);
    assert_eq!(
        schema_of(&decls, "board--public")[0].0,
        "scores",
        "the map is the public part's"
    );
    let imports: Vec<String> = l.pir.imports.iter().map(|i| i.name.clone()).collect();
    assert!(imports.iter().any(|n| n == "log-text"), "{imports:?}");
}
