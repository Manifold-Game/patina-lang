//! Every decision's proof: each entry of `docs/decisions.md` names what shows it is
//! built, in a comment the rendered page doesn't show:
//!
//! ```text
//! - Files end in `.pta` [D8]. <!-- proof: test crates/patina-syntax/tests/files.rs::a_pta_file -->
//! ```
//!
//! A proof is one or more items, separated by `;`:
//!
//! - `test <path>::<name>`: a test, `fn <name>(` in a file of the repository that has
//!   tests (`#[test]`);
//! - `error <P0000>`: the error the rule refuses with, which a test or an expected mistake
//!   (`mistakes/*.expect.json`) names;
//! - `ladder <path>`: a script or folder that passes the conformance ladder
//!   (`docs/ladder.md`), every entry of it, such as `conformance/A1`;
//! - `not-built <what>`: what of the entry isn't built; the entry must say so ("not built");
//! - `no-code <why>`: a rule with nothing in the compiler to test (a process, a policy);
//! - `untested <what>`: a part of the entry no test, error or ladder entry was found for.
//!
//! [`run`] reads them all, checks each against the repository, and [`Checked::report`]
//! is `docs/decision-proofs.md`, the counts a test holds current.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

/// One item of a proof.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Proof {
    Test { path: String, name: String },
    Error(String),
    Ladder(String),
    NotBuilt(String),
    NoCode(String),
    Untested(String),
}

/// One entry of `docs/decisions.md`: a top-level `- ` item and the lines under it.
#[derive(Clone, Debug)]
pub struct Entry {
    pub section: String,
    /// Its first line, counted from 1.
    pub line: usize,
    pub text: String,
    pub proofs: Vec<Proof>,
}

/// What an entry comes to, for the counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Standing {
    /// A test, an error or the ladder shows it, and nothing of it is left unbuilt.
    Proved,
    /// Some or all of it isn't built (whatever else proves the rest).
    NotBuilt,
    /// Nothing in the compiler to test.
    NoCode,
    /// A part of it has no proof yet (`untested`).
    Missing,
    /// No proof comment at all: a problem.
    Unmarked,
}

impl Entry {
    pub fn standing(&self) -> Standing {
        if self.proofs.is_empty() {
            Standing::Unmarked
        } else if self.proofs.iter().any(|p| matches!(p, Proof::Untested(_))) {
            Standing::Missing
        } else if self.proofs.iter().any(|p| matches!(p, Proof::NotBuilt(_))) {
            Standing::NotBuilt
        } else if self
            .proofs
            .iter()
            .any(|p| matches!(p, Proof::Test { .. } | Proof::Error(_) | Proof::Ladder(_)))
        {
            Standing::Proved
        } else {
            Standing::NoCode
        }
    }

    /// The entry's first words, for the report: no proof comments, one line.
    pub fn label(&self) -> String {
        let text = strip_comments(&self.text);
        let text = text.trim_start_matches("- ");
        let words: Vec<&str> = text.split_whitespace().collect();
        let mut out = String::new();
        for w in words {
            if out.chars().count() + w.chars().count() > 90 {
                out.push('…');
                return out;
            }
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(w);
        }
        out
    }

    fn reasons(&self, st: Standing) -> Vec<&str> {
        self.proofs
            .iter()
            .filter_map(|p| match (p, st) {
                (Proof::NotBuilt(r), Standing::NotBuilt)
                | (Proof::NoCode(r), Standing::NoCode)
                | (Proof::Untested(r), Standing::Missing) => Some(r.as_str()),
                _ => None,
            })
            .collect()
    }
}

const OPEN: &str = "<!-- proof:";
const CLOSE: &str = "-->";

fn strip_comments(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find(OPEN) {
        out.push_str(&rest[..i]);
        match rest[i..].find(CLOSE) {
            Some(j) => rest = &rest[i + j + CLOSE.len()..],
            None => {
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// Read one proof comment's items; an item it can't read is an `Err`.
pub fn parse_proof(body: &str) -> Vec<Result<Proof, String>> {
    body.split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|item| {
            let (kind, rest) = item.split_once(char::is_whitespace).unwrap_or((item, ""));
            let rest = rest.trim();
            match kind {
                "test" => match rest.rsplit_once("::") {
                    Some((path, name)) if !path.is_empty() && !name.is_empty() => Ok(Proof::Test {
                        path: path.to_string(),
                        name: name.to_string(),
                    }),
                    _ => Err(format!("`test {rest}`: want `test <path>::<name>`")),
                },
                "error" => {
                    let ok = rest.len() == 5
                        && rest.starts_with('P')
                        && rest[1..].bytes().all(|b| b.is_ascii_digit());
                    if ok {
                        Ok(Proof::Error(rest.to_string()))
                    } else {
                        Err(format!("`error {rest}`: want `error P0000`"))
                    }
                }
                "ladder" if !rest.is_empty() => {
                    Ok(Proof::Ladder(rest.trim_end_matches('/').into()))
                }
                "not-built" if !rest.is_empty() => Ok(Proof::NotBuilt(rest.to_string())),
                "no-code" if !rest.is_empty() => Ok(Proof::NoCode(rest.to_string())),
                "untested" if !rest.is_empty() => Ok(Proof::Untested(rest.to_string())),
                _ => Err(format!(
                    "`{item}`: want `test <path>::<name>`, `error P0000`, `ladder <path>`, \
                     `not-built <what>`, `no-code <why>` or `untested <what>`"
                )),
            }
        })
        .collect()
}

/// The entries of `docs/decisions.md`, with their proofs, and any proof item that
/// can't be read.
pub fn parse(text: &str) -> (Vec<Entry>, Vec<String>) {
    let mut entries: Vec<Entry> = Vec::new();
    let mut problems = Vec::new();
    let mut section = String::new();
    let mut open = false;
    for (i, line) in text.lines().enumerate() {
        if let Some(h) = line.strip_prefix("## ") {
            section = h.trim().to_string();
            open = false;
        } else if line.starts_with("- ") {
            entries.push(Entry {
                section: section.clone(),
                line: i + 1,
                text: line.to_string(),
                proofs: Vec::new(),
            });
            open = true;
        } else if open && line.starts_with(char::is_whitespace) && !line.trim().is_empty() {
            let e = entries.last_mut().expect("an open entry");
            e.text.push('\n');
            e.text.push_str(line);
        } else {
            open = false;
        }
    }
    for e in &mut entries {
        let mut rest = e.text.as_str();
        while let Some(i) = rest.find(OPEN) {
            let after = &rest[i + OPEN.len()..];
            let Some(j) = after.find(CLOSE) else {
                problems.push(format!(
                    "decisions.md:{}: a proof comment with no `-->`",
                    e.line
                ));
                break;
            };
            for item in parse_proof(&after[..j]) {
                match item {
                    Ok(p) => e.proofs.push(p),
                    Err(why) => problems.push(format!("decisions.md:{}: {why}", e.line)),
                }
            }
            rest = &after[j + CLOSE.len()..];
        }
    }
    (entries, problems)
}

/// What the proofs are checked against: the repository's test files and expected
/// mistakes, and the ladder's report.
struct Repo<'a> {
    root: &'a Path,
    /// Every test file's and expected mistake's text, for `error`.
    tested: Vec<String>,
    ladder_pass: BTreeSet<String>,
    ladder_fail: BTreeSet<String>,
}

fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        // The engine's and base's checkouts linked in, builds and git are not ours.
        if p.is_dir() {
            if !matches!(
                name.as_str(),
                "target" | ".git" | "engine" | "base" | "node_modules" | ".worktrees"
            ) {
                walk(&p, out);
            }
        } else {
            out.push(p);
        }
    }
}

impl<'a> Repo<'a> {
    fn read(root: &'a Path) -> Self {
        let mut files = Vec::new();
        for top in ["crates", "e2e", "tests", "examples", "conformance", "tools"] {
            walk(&root.join(top), &mut files);
        }
        let tested = files
            .iter()
            .filter(|p| {
                let s = p.to_string_lossy().replace('\\', "/");
                let is_test_rs =
                    s.ends_with(".rs") && (s.contains("/tests/") || s.contains("/e2e/"));
                let is_expect = s.contains("/mistakes/") && s.ends_with(".expect.json");
                is_test_rs || is_expect
            })
            .filter_map(|p| std::fs::read_to_string(p).ok())
            .collect();
        let ladder = std::fs::read_to_string(root.join("docs/ladder.md")).unwrap_or_default();
        let mut ladder_pass = BTreeSet::new();
        let mut ladder_fail = BTreeSet::new();
        // Only the rungs' lists: the report's other sections (its mods) list folders too.
        let mut in_rung = false;
        for line in ladder.lines() {
            if let Some(h) = line.strip_prefix("## ") {
                in_rung = matches!(h.trim(), "parses" | "checks" | "mistakes" | "compiles");
                continue;
            }
            if !in_rung {
                continue;
            }
            if let Some(rest) = line.strip_prefix("- pass: `") {
                if let Some((path, _)) = rest.split_once('`') {
                    ladder_pass.insert(path.to_string());
                }
            } else if let Some(rest) = line.strip_prefix("- `")
                && let Some((path, why)) = rest.split_once('`')
                && why.starts_with(':')
            {
                ladder_fail.insert(path.to_string());
            }
        }
        Repo {
            root,
            tested,
            ladder_pass,
            ladder_fail,
        }
    }

    /// Why `proof` doesn't hold, or `None` when it does.
    fn fails(&self, proof: &Proof) -> Option<String> {
        match proof {
            Proof::Test { path, name } => {
                let Ok(text) = std::fs::read_to_string(self.root.join(path)) else {
                    return Some(format!("`{path}` is not a file"));
                };
                if !text.contains("#[test]") && !text.contains("#[tokio::test]") {
                    return Some(format!("`{path}` has no tests"));
                }
                if !text.contains(&format!("fn {name}(")) {
                    return Some(format!("`{path}` has no `fn {name}(`"));
                }
                None
            }
            Proof::Error(code) => (!self.tested.iter().any(|t| t.contains(code.as_str())))
                .then(|| format!("no test or expected mistake names {code}")),
            Proof::Ladder(path) => {
                let under = |set: &BTreeSet<String>| {
                    set.iter()
                        .any(|p| p == path || p.starts_with(&format!("{path}/")))
                };
                if !under(&self.ladder_pass) {
                    Some(format!(
                        "nothing of `{path}` passes the ladder (docs/ladder.md)"
                    ))
                } else if under(&self.ladder_fail) {
                    Some(format!(
                        "some of `{path}` fails the ladder (docs/ladder.md)"
                    ))
                } else {
                    None
                }
            }
            Proof::NotBuilt(_) | Proof::NoCode(_) | Proof::Untested(_) => None,
        }
    }
}

/// The entries and every way their proofs don't hold.
pub struct Checked {
    pub entries: Vec<Entry>,
    pub problems: Vec<String>,
}

/// Read `docs/decisions.md` under `root` and check every proof.
pub fn run(root: &Path) -> Checked {
    let text = std::fs::read_to_string(root.join("docs/decisions.md"))
        .unwrap_or_default()
        .replace("\r\n", "\n");
    let (entries, mut problems) = parse(&text);
    let repo = Repo::read(root);
    for e in &entries {
        let at = format!("decisions.md:{} ({})", e.line, e.label());
        if e.proofs.is_empty() {
            problems.push(format!(
                "{at}: no proof; add `<!-- proof: … -->` (test, error, ladder, not-built, \
                 no-code or untested)"
            ));
            continue;
        }
        // Words wrapped across lines are one phrase: "not" at a line's end and "built"
        // on the next are "not built".
        let says_not_built = strip_comments(&e.text)
            .to_lowercase()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .contains("not built");
        let marked_not_built = e.proofs.iter().any(|p| matches!(p, Proof::NotBuilt(_)));
        if says_not_built && !marked_not_built {
            problems.push(format!(
                "{at}: the entry says something is not built; its proof needs `not-built <what>`"
            ));
        }
        if marked_not_built && !says_not_built {
            problems.push(format!(
                "{at}: `not-built`, but the entry doesn't say what is not built"
            ));
        }
        for p in &e.proofs {
            if let Some(why) = repo.fails(p) {
                problems.push(format!("{at}: {why}"));
            }
        }
    }
    Checked { entries, problems }
}

impl Checked {
    fn count(&self, s: Standing) -> usize {
        self.entries.iter().filter(|e| e.standing() == s).count()
    }

    /// `646 entries: 400 proved, 29 not built, 12 no code, 205 untested`.
    pub fn counts(&self) -> String {
        format!(
            "{} entries: {} proved, {} not built, {} no code, {} untested",
            self.entries.len(),
            self.count(Standing::Proved),
            self.count(Standing::NotBuilt),
            self.count(Standing::NoCode),
            self.count(Standing::Missing),
        )
    }

    /// The report as `docs/decision-proofs.md` holds it.
    pub fn report(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "# Decision proofs\n");
        let _ = writeln!(
            out,
            "Generated by `cargo run -p patina-corpus -- --proofs`; do not edit. Each entry of \
             [decisions.md](decisions.md) names what shows it is built, in a `<!-- proof: … -->` \
             comment: a test, the error it refuses with (which a test names), or a conformance \
             ladder entry ([ladder.md](ladder.md)); else what of it is not built, why it has no \
             code to test, or what of it is `untested`. The test `decision_proofs` (patina-corpus) fails when a \
             proof doesn't hold, an entry has none, or this file isn't what the command writes. \
             The proof kinds are in `crates/patina-corpus/src/proofs.rs`.\n"
        );
        let total = self.entries.len();
        let pct = |n: usize| (n * 100 + total / 2).checked_div(total).unwrap_or(0);
        let _ = writeln!(out, "| | Entries | |\n|---|---|---|");
        for (title, s) in [
            ("Proved (a test, an error or the ladder)", Standing::Proved),
            ("Not built, all or part", Standing::NotBuilt),
            ("No code to test", Standing::NoCode),
            (
                "Untested: a part with no proof found yet",
                Standing::Missing,
            ),
        ] {
            let n = self.count(s);
            let _ = writeln!(out, "| {title} | {n} | {}% |", pct(n));
        }
        let _ = writeln!(out, "| **All** | **{total}** | |\n");

        let _ = writeln!(out, "## By section\n");
        let _ = writeln!(
            out,
            "| Section | Entries | Proved | Not built | No code | Untested |\n|---|---|---|---|---|---|"
        );
        let mut sections: Vec<&str> = Vec::new();
        for e in &self.entries {
            if !sections.contains(&e.section.as_str()) {
                sections.push(&e.section);
            }
        }
        for s in &sections {
            let of: Vec<&Entry> = self.entries.iter().filter(|e| e.section == *s).collect();
            let n = |st: Standing| of.iter().filter(|e| e.standing() == st).count();
            let _ = writeln!(
                out,
                "| {s} | {} | {} | {} | {} | {} |",
                of.len(),
                n(Standing::Proved),
                n(Standing::NotBuilt),
                n(Standing::NoCode),
                n(Standing::Missing),
            );
        }

        let mut list = |title: &str, lead: &str, st: Standing| {
            let of: Vec<&Entry> = self.entries.iter().filter(|e| e.standing() == st).collect();
            let _ = writeln!(out, "\n## {title}\n");
            if of.is_empty() {
                let _ = writeln!(out, "None.");
                return;
            }
            let _ = writeln!(out, "{lead}\n");
            let mut by: BTreeMap<usize, Vec<&Entry>> = BTreeMap::new();
            for e in &of {
                let i = sections.iter().position(|s| *s == e.section).unwrap_or(0);
                by.entry(i).or_default().push(e);
            }
            for (i, es) in by {
                let _ = writeln!(out, "**{}**\n", sections[i]);
                for e in es {
                    let _ = writeln!(out, "- {}: {}", e.label(), e.reasons(st).join("; "));
                }
                let _ = writeln!(out);
            }
        };
        list(
            "Not built",
            "Each with what of it isn't built.",
            Standing::NotBuilt,
        );
        list("No code to test", "Each with why.", Standing::NoCode);
        list(
            "Untested",
            "Decided entries with a part no test, error or ladder entry was found for, each              with that part: it needs a test written, or it is not built.",
            Standing::Missing,
        );
        while out.ends_with("\n\n") {
            out.pop();
        }
        out
    }
}
