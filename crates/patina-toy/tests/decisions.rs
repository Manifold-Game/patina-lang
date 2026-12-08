//! The language's decisions (`docs/decisions.md`), each held to what proves it is built.
//!
//! Every entry names its proof in a comment the rendered page doesn't show:
//!
//! ```text
//! - Files end in `.pta` [D8]. <!-- proof: conformance conformance/core/hello.pta -->
//! ```
//!
//! A proof is one or more items, separated by `;`:
//!
//! - `test <path>::<name>`: a test of this repository, `fn <name>(` in a file under
//!   `<path>` that has tests (`#[test]`);
//! - `error <P0000>`: the error the rule refuses with, which a test, a conformance
//!   mistake (`conformance/**/*.err`) or an example of the reference (a fence's
//!   `fails=` or `warns=`) gives;
//! - `conformance <path>`: a conformance program or mistake (`conformance/**/*.pta`)
//!   with what it must give beside it (`.out` or `.err`), which `tests/conformance.rs`
//!   runs;
//! - `not-built <what>`: what of the entry isn't built; the entry must say so ("not
//!   built");
//! - `no-code <why>`: a rule with nothing in the compiler to test (a way of writing code,
//!   a word left out of the language);
//! - `untested <what>`: a part of the entry no test, error or program was found for.
//!
//! The test fails when a proof doesn't hold, an entry has none, or
//! `docs/decision-proofs.md` isn't the report the entries give:
//! `PATINA_REGEN_DECISIONS=1 cargo test -p patina-toy --test decisions` writes it.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// One item of a proof.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Proof {
    Test { path: String, name: String },
    Error(String),
    Conformance(String),
    NotBuilt(String),
    NoCode(String),
    Untested(String),
}

/// One entry of `docs/decisions.md`: a top-level `- ` item and the lines under it.
#[derive(Clone, Debug)]
struct Entry {
    section: String,
    /// Its first line, counted from 1.
    line: usize,
    text: String,
    proofs: Vec<Proof>,
}

/// What an entry comes to, for the counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Standing {
    /// A test, an error or a conformance program shows it, and nothing of it is unbuilt.
    Proved,
    /// Some or all of it isn't built.
    NotBuilt,
    /// Nothing in the compiler to test.
    NoCode,
    /// A part of it has no proof yet (`untested`).
    Missing,
    /// No proof comment at all: a problem.
    Unmarked,
}

const OPEN: &str = "<!-- proof:";
const CLOSE: &str = "-->";

impl Entry {
    fn standing(&self) -> Standing {
        let any = |f: fn(&Proof) -> bool| self.proofs.iter().any(f);
        if self.proofs.is_empty() {
            Standing::Unmarked
        } else if any(|p| matches!(p, Proof::Untested(_))) {
            Standing::Missing
        } else if any(|p| matches!(p, Proof::NotBuilt(_))) {
            Standing::NotBuilt
        } else if any(|p| {
            matches!(
                p,
                Proof::Test { .. } | Proof::Error(_) | Proof::Conformance(_)
            )
        }) {
            Standing::Proved
        } else {
            Standing::NoCode
        }
    }

    /// The entry's first words, for the report: no proof comments, one line.
    fn label(&self) -> String {
        let text = strip_comments(&self.text);
        let mut out = String::new();
        for w in text.trim_start_matches("- ").split_whitespace() {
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

fn strip_comments(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find(OPEN) {
        out.push_str(&rest[..i]);
        rest = rest[i..]
            .find(CLOSE)
            .map_or("", |j| &rest[i + j + CLOSE.len()..]);
    }
    out.push_str(rest);
    out
}

/// One proof comment's items; an item it can't read is an `Err`.
fn parse_proof(body: &str) -> Vec<Result<Proof, String>> {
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
                "error"
                    if rest.len() == 5
                        && rest.starts_with('P')
                        && rest[1..].bytes().all(|b| b.is_ascii_digit()) =>
                {
                    Ok(Proof::Error(rest.to_string()))
                }
                "error" => Err(format!("`error {rest}`: want `error P0000`")),
                "conformance" if !rest.is_empty() => Ok(Proof::Conformance(rest.to_string())),
                "not-built" if !rest.is_empty() => Ok(Proof::NotBuilt(rest.to_string())),
                "no-code" if !rest.is_empty() => Ok(Proof::NoCode(rest.to_string())),
                "untested" if !rest.is_empty() => Ok(Proof::Untested(rest.to_string())),
                _ => Err(format!(
                    "`{item}`: want `test <path>::<name>`, `error P0000`, `conformance <path>`, \
                     `not-built <what>`, `no-code <why>` or `untested <what>`"
                )),
            }
        })
        .collect()
}

/// The entries of a decisions page, with their proofs, and any proof item that can't be
/// read.
fn parse(text: &str) -> (Vec<Entry>, Vec<String>) {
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

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if p.file_name().is_some_and(|n| n != "target" && n != ".git") {
                walk(&p, out);
            }
        } else {
            out.push(p);
        }
    }
}

/// What the proofs are checked against: the text of every test, conformance mistake and
/// reference example that can name an error.
struct Repo {
    root: PathBuf,
    named: Vec<String>,
}

impl Repo {
    fn read(root: &Path) -> Self {
        let mut files = Vec::new();
        for top in ["crates", "conformance", "docs/reference"] {
            walk(&root.join(top), &mut files);
        }
        let mut named = Vec::new();
        for p in files {
            let s = p.to_string_lossy().replace('\\', "/");
            let Ok(text) = std::fs::read_to_string(&p) else {
                continue;
            };
            if (s.ends_with(".rs") && s.contains("/tests/")) || s.ends_with(".err") {
                named.push(text);
            } else if s.ends_with(".md") {
                // Only what an example gives: its fence's `fails=` and `warns=`.
                for line in text.lines() {
                    let line = line.trim_start();
                    if line.starts_with("```patina") {
                        named.extend(
                            line.split_whitespace()
                                .filter_map(|w| {
                                    w.strip_prefix("fails=")
                                        .or_else(|| w.strip_prefix("warns="))
                                })
                                .map(str::to_string),
                        );
                    }
                }
            }
        }
        Repo {
            root: root.to_path_buf(),
            named,
        }
    }

    /// Why `proof` doesn't hold, or `None` when it does.
    fn fails(&self, proof: &Proof) -> Option<String> {
        match proof {
            Proof::Test { path, name } => {
                let Ok(text) = std::fs::read_to_string(self.root.join(path)) else {
                    return Some(format!("`{path}` is not a file here"));
                };
                if !text.contains("#[test]") {
                    return Some(format!("`{path}` has no tests"));
                }
                (!text.contains(&format!("fn {name}(")))
                    .then(|| format!("`{path}` has no `fn {name}(`"))
            }
            Proof::Error(code) => (!self.named.iter().any(|t| t.contains(code.as_str())))
                .then(|| format!("no test, mistake or reference example gives {code}")),
            Proof::Conformance(path) => {
                let p = self.root.join(path);
                let given = p.with_extension("out").is_file() || p.with_extension("err").is_file();
                let ok = path.starts_with("conformance/")
                    && path.ends_with(".pta")
                    && p.is_file()
                    && given;
                (!ok).then(|| {
                    format!("`{path}` is no conformance program with its `.out` or `.err`")
                })
            }
            Proof::NotBuilt(_) | Proof::NoCode(_) | Proof::Untested(_) => None,
        }
    }
}

/// The entries and every way their proofs don't hold.
struct Checked {
    entries: Vec<Entry>,
    problems: Vec<String>,
}

fn run(root: &Path) -> Checked {
    let text = std::fs::read_to_string(root.join("docs/decisions.md"))
        .unwrap_or_default()
        .replace("\r\n", "\n");
    let (entries, mut problems) = parse(&text);
    let repo = Repo::read(root);
    for e in &entries {
        let at = format!("decisions.md:{} ({})", e.line, e.label());
        if e.proofs.is_empty() {
            problems.push(format!(
                "{at}: no proof; add `<!-- proof: … -->` (test, error, conformance, \
                 not-built, no-code or untested)"
            ));
            continue;
        }
        // Words wrapped across lines are one phrase.
        let says_not_built = strip_comments(&e.text)
            .to_lowercase()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .contains("not built");
        let marked_not_built = e.proofs.iter().any(|p| matches!(p, Proof::NotBuilt(_)));
        if says_not_built != marked_not_built {
            problems.push(format!(
                "{at}: an entry that says something is not built marks it `not-built <what>`, \
                 and only such an entry does"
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

    fn counts(&self) -> String {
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
    fn report(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "# Decision proofs\n");
        let _ = writeln!(
            out,
            "Generated by `PATINA_REGEN_DECISIONS=1 cargo test -p patina-toy --test decisions`; \
             do not edit. Each entry of [decisions.md](decisions.md) names what shows it is \
             built, in a `<!-- proof: … -->` comment: a test, the error it refuses with (which a \
             test, a conformance mistake or a reference example gives), or a conformance \
             program; else what of it is not built, why it has no code to test, or what of it \
             is `untested`. The test fails when a proof doesn't hold, an entry has none, or \
             this file isn't what it writes. The proof kinds are in \
             `crates/patina-toy/tests/decisions.rs`.\n"
        );
        let total = self.entries.len();
        let pct = |n: usize| (n * 100 + total / 2).checked_div(total).unwrap_or(0);
        let _ = writeln!(out, "| | Entries | |\n|---|---|---|");
        for (title, s) in [
            (
                "Proved (a test, an error or a conformance program)",
                Standing::Proved,
            ),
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
            "| Section | Entries | Proved | Not built | No code | Untested |\n\
             |---|---|---|---|---|---|"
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
        for (title, lead, st) in [
            (
                "Not built",
                "Each with what of it isn't built.",
                Standing::NotBuilt,
            ),
            ("No code to test", "Each with why.", Standing::NoCode),
            (
                "Untested",
                "Entries with a part no test, error or conformance program was found for, \
                 each with that part.",
                Standing::Missing,
            ),
        ] {
            let _ = writeln!(out, "\n## {title}\n");
            let of: Vec<&Entry> = self.entries.iter().filter(|e| e.standing() == st).collect();
            if of.is_empty() {
                let _ = writeln!(out, "None.");
                continue;
            }
            let _ = writeln!(out, "{lead}\n");
            for s in &sections {
                let here: Vec<&&Entry> = of.iter().filter(|e| e.section == *s).collect();
                if here.is_empty() {
                    continue;
                }
                let _ = writeln!(out, "**{s}**\n");
                for e in here {
                    let _ = writeln!(out, "- {}: {}", e.label(), e.reasons(st).join("; "));
                }
                let _ = writeln!(out);
            }
        }
        while out.ends_with("\n\n") {
            out.pop();
        }
        out
    }
}

#[test]
fn every_decision_names_a_proof_that_holds_and_the_report_is_current() {
    let checked = run(&root());
    assert!(
        checked.problems.is_empty(),
        "{} problems:\n{}",
        checked.problems.len(),
        checked.problems.join("\n")
    );
    let path = root().join("docs/decision-proofs.md");
    let report = checked.report();
    if std::env::var_os("PATINA_REGEN_DECISIONS").is_some() {
        std::fs::write(&path, &report).unwrap();
    }
    let committed = std::fs::read_to_string(&path)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    assert!(
        committed == report,
        "docs/decision-proofs.md is not current ({}): run with PATINA_REGEN_DECISIONS=1",
        checked.counts()
    );
}

#[test]
fn a_proof_comment_reads_its_items() {
    let text = "## Names\n\n- One rule. <!-- proof: test crates/a/tests/b.rs::c; error P0225 -->\n\
                - Two rules,\n  over two lines (not built yet: the second).\n  \
                <!-- proof: not-built the second; conformance conformance/core/hello.pta -->\n\n\
                Prose.\n\n- Three. <!-- proof: error P0101; untested the rest -->\n- Four.\n";
    let (entries, problems) = parse(text);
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
    let (_, problems) = parse("- A. <!-- proof: test nowhere; error 225; ladder x; untested -->\n");
    assert_eq!(problems.len(), 4, "{problems:?}");
}
