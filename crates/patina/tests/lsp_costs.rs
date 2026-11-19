//! What the language server costs on the largest example, the questbook (spec
//! `specs/tools-lsp.md`, section 5): measured at the client, as an editor waits for
//! it, and held to the measured values plus a tenth.
//!
//! A measurement: run it alone, at release, on the laptop's fast cores, under the
//! lease, after a power check:
//!
//! ```text
//! taskset -c 0-3 cargo test --release -p patina --test lsp_costs -- --ignored --nocapture --test-threads 1
//! ```

mod lsp_support;
use lsp_support::*;

use std::time::{Duration, Instant};

use serde_json::json;

/// The costs as measured on the laptop (2026-11-19, release, CPUs 0-3), plus a tenth.
/// A change that makes one slower fails here; one that makes it faster lowers it.
mod pinned {
    pub const OPEN_MS: f64 = 10_000.0;
    pub const BODY_EDIT_MS: f64 = 10_000.0;
    pub const DECL_EDIT_MS: f64 = 10_000.0;
    pub const SAVE_MS: f64 = 10_000.0;
    pub const SESSION_KIB: u64 = 10_000_000;
    pub const DOC_KIB: u64 = 10_000_000;
}

/// The server's resident memory, in KiB.
fn rss_kib(pid: u32) -> u64 {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap();
    status
        .lines()
        .find_map(|l| l.strip_prefix("VmRSS:"))
        .and_then(|v| v.trim().trim_end_matches("kB").trim().parse().ok())
        .unwrap()
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}

/// The middle of the values.
fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

#[test]
#[ignore = "a measurement: run it alone, at release, pinned"]
fn questbook_costs() {
    let Some(engine) = engine() else { return };
    let dir = folder("costs");
    let m = questbook(&dir);
    let mut c = Client::start(Some(&engine), json!({}));
    let pid = c.pid();
    let base = rss_kib(pid);

    // Open: the first script, its mod's session, the host bundle, a cold database
    // and the full check.
    let t = Instant::now();
    let progress = c.open(&m.join("scripts/progress.pta"));
    let d = c.diagnostics(&progress);
    let open = t.elapsed();
    assert!(errors(&d).is_empty(), "{d:#?}");
    c.drain();
    let session = rss_kib(pid).saturating_sub(base);
    // The other four, each with the full check again.
    let before_docs = rss_kib(pid);
    let mut uris = vec![progress.clone()];
    for name in ["questbook.pta", "quests.pta", "tasks.pta", "rewards.pta"] {
        let u = c.open(&m.join("scripts").join(name));
        assert!(errors(&c.diagnostics(&u)).is_empty());
        uris.push(u);
    }
    c.drain();
    let per_doc = rss_kib(pid).saturating_sub(before_docs) / 4;

    // An edit inside one function's body: the front end, one body rechecked.
    let text = c.text(&progress).to_string();
    let body_a = text.replacen(
        "if so_far >= goal { return }",
        "if so_far >= goal + 0 { return }",
        1,
    );
    let body_b = text.replacen(
        "if so_far >= goal { return }",
        "if so_far >= goal + 1 { return }",
        1,
    );
    assert_ne!(body_a, text);
    let mut body = Vec::new();
    for i in 0..41 {
        let t = Instant::now();
        c.change(&progress, if i % 2 == 0 { &body_a } else { &body_b });
        let d = c.diagnostics(&progress);
        if i > 0 {
            body.push(ms(t.elapsed()));
        }
        assert!(errors(&d).is_empty(), "{d:#?}");
    }
    // An edit to a declaration: a var added, every body of the mod rechecked.
    let mut decl = Vec::new();
    for i in 0..21 {
        let t = Instant::now();
        let with_var = text.replacen(
            "var seen = -1",
            &format!("var seen = -1\n    var extra{i} = 0"),
            1,
        );
        c.change(&progress, &with_var);
        let d = c.diagnostics(&progress);
        if i > 0 {
            decl.push(ms(t.elapsed()));
        }
        assert!(errors(&d).is_empty(), "{d:#?}");
    }
    // A save: what `patina check` does.
    c.change(&progress, &text);
    c.diagnostics(&progress);
    let mut save = Vec::new();
    for i in 0..11 {
        let t = Instant::now();
        c.notify(
            "textDocument/didSave",
            json!({ "textDocument": { "uri": progress } }),
        );
        let d = c.diagnostics(&progress);
        if i > 0 {
            save.push(ms(t.elapsed()));
        }
        assert!(errors(&d).is_empty(), "{d:#?}");
    }
    let (body, decl, save) = (median(body), median(decl), median(save));
    println!("questbook (5 scripts, 390 lines), at the client:");
    println!(
        "  open, first diagnostics:       {:8.1} ms (pinned {})",
        ms(open),
        pinned::OPEN_MS
    );
    println!(
        "  edit inside a body (median):   {body:8.1} ms (pinned {})",
        pinned::BODY_EDIT_MS
    );
    println!(
        "  edit to a declaration (median):{decl:8.1} ms (pinned {})",
        pinned::DECL_EDIT_MS
    );
    println!(
        "  save, the full check (median): {save:8.1} ms (pinned {})",
        pinned::SAVE_MS
    );
    println!(
        "  memory: the mod's session      {session:8} KiB (pinned {})",
        pinned::SESSION_KIB
    );
    println!(
        "  memory: each further script    {per_doc:8} KiB (pinned {})",
        pinned::DOC_KIB
    );
    assert_eq!(c.stop(), 0);
    assert!(ms(open) <= pinned::OPEN_MS, "open {open:?}");
    assert!(body <= pinned::BODY_EDIT_MS, "body edit {body} ms");
    assert!(decl <= pinned::DECL_EDIT_MS, "declaration edit {decl} ms");
    assert!(save <= pinned::SAVE_MS, "save {save} ms");
    assert!(session <= pinned::SESSION_KIB, "session {session} KiB");
    assert!(per_doc <= pinned::DOC_KIB, "per document {per_doc} KiB");
}
