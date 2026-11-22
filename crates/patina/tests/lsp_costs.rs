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

/// The costs as measured on the laptop (2026-11-19, release, CPUs 0-3, alone under
/// the lease, after a power check): the worst of three runs, plus a tenth. A change
/// that makes one slower fails here; one that makes it faster lowers it.
///
/// Measured (three runs): open 22.0-22.6 ms; an edit inside a body 1.4-1.6 ms and
/// its full check 10.7-11.1 ms; an edit to a declaration 1.7-1.9 ms; a save 9.1-9.6
/// ms; the mod's session 16,984-17,068 KiB; each further script 0-1 KiB (resident
/// memory moves by 4 KiB pages, so four scripts show 0 or 1 KiB each: the pin is
/// two pages over four).
mod pinned {
    pub const OPEN_MS: f64 = 24.9;
    pub const BODY_EDIT_MS: f64 = 1.8;
    pub const TRAILING_MS: f64 = 12.3;
    pub const DECL_EDIT_MS: f64 = 2.1;
    pub const SAVE_MS: f64 = 10.6;
    pub const SESSION_KIB: u64 = 18_775;
    pub const DOC_KIB: u64 = 2;
    // Milestone 2 (2026-11-19, the same way): completion after `by.` 4.2 ms in each
    // run; signature help 3.2-3.4 ms; 2,000 edits to a struct's declaration, one
    // collection each run, 4,004-4,240 KiB more.
    pub const COMPLETE_MS: f64 = 4.7;
    pub const SIGNATURE_MS: f64 = 3.8;
    pub const STRUCT_EDITS_KIB: u64 = 4_664;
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
    let mut c = Client::start(Some(&engine), questbook_options());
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
    // The other four, as the disk has them: the mod's check stands for them.
    let before_docs = rss_kib(pid);
    let mut uris = vec![progress.clone()];
    for name in ["questbook.pta", "quests.pta", "tasks.pta", "rewards.pta"] {
        let u = c.open(&m.join("scripts").join(name));
        assert!(errors(&c.diagnostics(&u)).is_empty());
        uris.push(u);
    }
    c.drain();
    let per_doc = rss_kib(pid).saturating_sub(before_docs) / 4;

    // An edit inside one function's body: the front end, one body rechecked. Each
    // text is new, as typing gives (the database keeps what it checked, so a text
    // seen before would be answered from its cache).
    let text = c.text(&progress).to_string();
    assert!(text.contains("if so_far >= goal { return }"));
    let mut body = Vec::new();
    let mut trailing = Vec::new();
    for i in 0..41 {
        let edited = text.replacen(
            "if so_far >= goal { return }",
            &format!("if so_far >= goal + {i} {{ return }}"),
            1,
        );
        let t = Instant::now();
        c.change(&progress, &edited);
        let d = c.diagnostics(&progress);
        let front = t.elapsed();
        assert!(errors(&d).is_empty(), "{d:#?}");
        // The full check follows when the editor is idle (reload warnings, O5).
        c.diagnostics(&progress);
        if i > 0 {
            body.push(ms(front));
            trailing.push(ms(t.elapsed()));
        }
    }
    // An edit to a declaration: a var added, every body of the mod rechecked.
    let mut decl = Vec::new();
    for i in 0..21 {
        let with_var = text.replacen(
            "var seen = -1",
            &format!("var seen = -1\n    var extra{i} = 0"),
            1,
        );
        let t = Instant::now();
        c.change(&progress, &with_var);
        let d = c.diagnostics(&progress);
        if i > 0 {
            decl.push(ms(t.elapsed()));
        }
        assert!(errors(&d).is_empty(), "{d:#?}");
        c.diagnostics(&progress);
    }
    // A save after typing: what `patina check` does, its front end already checked
    // (the link and the encoders run on every build).
    c.change(&progress, &text);
    c.diagnostics(&progress);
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
    // Completion right after `by.` is typed: the edit and the request sent together,
    // as an editor sends them (the edit's check, then the receiver's).
    c.change(&progress, &text);
    c.diagnostics(&progress);
    c.diagnostics(&progress);
    let mut complete = Vec::new();
    let mut signature = Vec::new();
    for i in 0..21 {
        let typed = text.replacen(
            "        follow_edits()\n        let key",
            &format!(
                "        let n{i} = {i}\n        by.\n        follow_edits()\n        let key"
            ),
            1,
        );
        c.change(&progress, &typed);
        let at = c.pos(&progress, "        by.", 0, 11);
        let t = Instant::now();
        let items = c.completion(&progress, at);
        if i > 0 {
            complete.push(ms(t.elapsed()));
        }
        assert!(labels(&items).contains(&"tell".to_string()), "{items:#?}");
        // A call's signature, typed the same way.
        let typed = typed.replacen("        by.\n", "        by.tell(\n", 1);
        c.change(&progress, &typed);
        let at = c.pos(&progress, "by.tell(", 0, 8);
        let t = Instant::now();
        let sig = c.signature(&progress, at);
        if i > 0 {
            signature.push(ms(t.elapsed()));
        }
        assert!(
            sig["signatures"][0]["label"]
                .as_str()
                .unwrap()
                .contains("tell("),
            "{sig:#}"
        );
    }
    c.change(&progress, &text);
    c.diagnostics(&progress);
    c.diagnostics(&progress);

    // A long session's edits to a struct's declaration: each interns the struct's
    // shape anew (and those of the structs holding it); collections keep them
    // bounded.
    let quests = uris[2].clone();
    let decls = c.text(&quests).to_string();
    let before_structs = rss_kib(pid);
    let mut collections = 0;
    for i in 0..2000 {
        let edited = decls.replacen(
            "    y: int\n}",
            &format!("    y: int\n    z{i}: int = 0\n}}"),
            1,
        );
        c.change(&quests, &edited);
        assert!(errors(&c.diagnostics(&quests)).is_empty());
        if c.pending_log("collected the compiler's types") {
            collections += 1;
        }
    }
    c.change(&quests, &decls);
    c.diagnostics(&quests);
    let struct_edits = rss_kib(pid).saturating_sub(before_structs);

    let (body, trailing, decl, save) = (median(body), median(trailing), median(decl), median(save));
    let (complete, signature) = (median(complete), median(signature));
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
        "  ... its full check (median):    {trailing:8.1} ms (pinned {})",
        pinned::TRAILING_MS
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
    println!(
        "  completion after `by.` (median):{complete:7.1} ms (pinned {})",
        pinned::COMPLETE_MS
    );
    println!(
        "  signature help (median):       {signature:8.1} ms (pinned {})",
        pinned::SIGNATURE_MS
    );
    println!(
        "  2,000 struct edits: {collections} collections, memory {struct_edits} KiB more (pinned {})",
        pinned::STRUCT_EDITS_KIB
    );
    assert_eq!(c.stop(), 0);
    assert!(ms(open) <= pinned::OPEN_MS, "open {open:?}");
    assert!(body <= pinned::BODY_EDIT_MS, "body edit {body} ms");
    assert!(
        trailing <= pinned::TRAILING_MS,
        "full check after an edit {trailing} ms"
    );
    assert!(decl <= pinned::DECL_EDIT_MS, "declaration edit {decl} ms");
    assert!(save <= pinned::SAVE_MS, "save {save} ms");
    assert!(session <= pinned::SESSION_KIB, "session {session} KiB");
    assert!(per_doc <= pinned::DOC_KIB, "per document {per_doc} KiB");
    assert!(complete <= pinned::COMPLETE_MS, "completion {complete} ms");
    assert!(
        signature <= pinned::SIGNATURE_MS,
        "signature help {signature} ms"
    );
    assert!(collections >= 1, "2,000 struct edits, no collection");
    assert!(
        struct_edits <= pinned::STRUCT_EDITS_KIB,
        "2,000 struct edits: {struct_edits} KiB"
    );
}
