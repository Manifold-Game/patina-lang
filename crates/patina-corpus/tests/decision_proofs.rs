//! Every decision names its proof, every proof holds, and `docs/decision-proofs.md` is
//! what `cargo run -p patina-corpus -- --proofs` writes (verification item 1: a decided
//! rule is built when something in the repository shows it, not when a document says so).

use std::path::PathBuf;

use patina_corpus::proofs::{self, Proof, Standing};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn every_decision_names_a_proof_that_holds_and_the_report_is_current() {
    let checked = proofs::run(&root());
    assert!(
        checked.problems.is_empty(),
        "{} problems:\n{}",
        checked.problems.len(),
        checked.problems.join("\n")
    );
    let committed = std::fs::read_to_string(root().join("docs/decision-proofs.md"))
        .unwrap_or_default()
        .replace("\r\n", "\n");
    assert!(
        committed == checked.report(),
        "docs/decision-proofs.md is not current ({}): run `cargo run -p patina-corpus -- --proofs`",
        checked.counts()
    );
}

#[test]
fn a_proof_comment_reads_its_items() {
    let text = "## Names\n\n- One rule. <!-- proof: test crates/a/tests/b.rs::c; error P0225 -->\n\
                - Two rules,\n  over two lines (not built yet: the second).\n  \
                <!-- proof: not-built the second; ladder conformance/A1 -->\n\n\
                Prose.\n\n- Three. <!-- proof: error P0101; untested the rest -->\n- Four.\n";
    let (entries, problems) = proofs::parse(text);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(entries.len(), 4);
    assert_eq!(entries[0].section, "Names");
    assert_eq!(
        entries[0].proofs,
        [
            Proof::Test {
                path: "crates/a/tests/b.rs".into(),
                name: "c".into()
            },
            Proof::Error("P0225".into())
        ]
    );
    assert_eq!(entries[1].standing(), Standing::NotBuilt);
    assert_eq!(
        entries[1].label(),
        "Two rules, over two lines (not built yet: the second)."
    );
    assert_eq!(entries[2].standing(), Standing::Missing);
    assert_eq!(entries[3].standing(), Standing::Unmarked);
}

#[test]
fn an_item_it_cannot_read_is_a_problem() {
    let (_, problems) = proofs::parse("- A. <!-- proof: test nowhere; error 225; untested -->\n");
    assert_eq!(problems.len(), 3, "{problems:?}");
}
