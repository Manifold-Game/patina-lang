//! The conformance ladder (docs/compiler-architecture.md, "Test strategy"): how far
//! the compiler gets through the example corpus, rung by rung. The pass counts are
//! the compiler's progress bar; a rung's count only goes up.
//!
//! 1. **parses**: a script has no syntax errors in the tree parser;
//! 2. **checks**: it has no errors in resolution and checking;
//! 3. **mistakes**: a deliberate mistake's first diagnostic is on the expected line
//!    and covers the expected token;
//! 4. **compiles**: a script that checks also links into a component (needs an
//!    engine linked at `engine/` for the host bundle).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use patina_sema::{Diagnostic, check_handler, file_items};
use patina_syntax::{LineIndex, ast, parse_file};

#[derive(Default)]
struct Rung {
    pass: Vec<String>,
    fail: Vec<(String, String)>,
}

/// Every diagnostic of a source, in the order a build reports them.
fn diagnostics(src: &str) -> Vec<Diagnostic> {
    let prelude = patina_manifold::bindings::prelude();
    let parse = parse_file(src);
    let mut out: Vec<Diagnostic> = parse
        .errors
        .iter()
        .map(|e| Diagnostic::error("P0101", e.range, e.message.clone()))
        .collect();
    let items = file_items("script.pta", &parse.tree, &prelude);
    out.extend(items.diagnostics.iter().cloned());
    if let Some(sf) = ast::SourceFile::cast(&parse.tree) {
        for comp in &items.components {
            let Some(syntax) = sf
                .components()
                .find(|c| c.name().is_some_and(|n| n.text == comp.name))
            else {
                continue;
            };
            let members: Vec<_> = syntax.members().collect();
            for h in &comp.handlers {
                if let Some(ast::Member::Handler(hs)) = members.get(h.member_index).copied() {
                    out.extend(check_handler(comp, h, hs, &prelude).diagnostics);
                }
            }
        }
    }
    out
}

fn first_error(src: &str) -> String {
    match diagnostics(src).into_iter().find(Diagnostic::is_error) {
        Some(d) => {
            let at = LineIndex::new(src).line_col(d.range.start);
            format!("{}:{} {}", at.line, at.col, d.message)
        }
        None => String::new(),
    }
}

fn json_field(json: &str, key: &str) -> Option<String> {
    let start = json.find(&format!("\"{key}\""))?;
    let rest = &json[start + key.len() + 2..];
    let rest = rest[rest.find(':')? + 1..].trim_start();
    if let Some(s) = rest.strip_prefix('"') {
        Some(s[..s.find('"')?].to_string())
    } else {
        Some(rest.split([',', '\n', '}']).next()?.trim().to_string())
    }
}

pub fn run(root: &Path, files: &[PathBuf]) -> String {
    let rel = |p: &Path| {
        p.strip_prefix(root)
            .unwrap_or(p)
            .to_string_lossy()
            .replace('\\', "/")
    };
    let mut parses = Rung::default();
    let mut checks = Rung::default();
    let mut mistakes = Rung::default();
    let mut compiles = Rung::default();
    let engine = root.join("engine");
    let backend = engine
        .join("crates/manifold-wasm-abi/wit/host.json")
        .exists()
        .then(|| patina_host::HostBundle::read_manifold_checkout(&engine).ok())
        .flatten()
        .and_then(|b| patina_manifold::Backend::new(b).ok())
        .map(Arc::new);
    let scripts: Vec<&PathBuf> = files
        .iter()
        .filter(|p| p.extension().is_some_and(|e| e == "pta"))
        .filter(|p| !rel(p).contains("/decisions/"))
        .collect();
    for path in scripts {
        let name = rel(path);
        let src = std::fs::read_to_string(path).unwrap_or_default();
        if name.contains("/mistakes/") {
            let expect =
                std::fs::read_to_string(path.with_extension("expect.json")).unwrap_or_default();
            let line: u32 = json_field(&expect, "line")
                .and_then(|l| l.parse().ok())
                .unwrap_or(0);
            let token = json_field(&expect, "token").unwrap_or_default();
            let first = diagnostics(&src).into_iter().find(Diagnostic::is_error);
            match first {
                Some(d) => {
                    let at = LineIndex::new(&src).line_col(d.range.start);
                    let covered =
                        &src[d.range.start as usize..d.range.end.min(src.len() as u32) as usize];
                    if at.line == line
                        && (covered.contains(&token)
                            || token.contains(covered) && !covered.is_empty())
                    {
                        mistakes.pass.push(name);
                    } else {
                        mistakes.fail.push((
                            name,
                            format!(
                                "wanted line {line} `{token}`; got {}:{} {}",
                                at.line, at.col, d.message
                            ),
                        ));
                    }
                }
                None => mistakes
                    .fail
                    .push((name, format!("wanted line {line} `{token}`; no error"))),
            }
            continue;
        }
        let parse = parse_file(&src);
        if let Some(e) = parse.errors.first() {
            let at = LineIndex::new(&src).line_col(e.range.start);
            parses.fail.push((
                name.clone(),
                format!("{}:{} {}", at.line, at.col, e.message),
            ));
            checks.fail.push((name, "does not parse yet".into()));
            continue;
        }
        parses.pass.push(name.clone());
        let first = first_error(&src);
        if !first.is_empty() {
            checks.fail.push((name, first));
            continue;
        }
        checks.pass.push(name.clone());
        if let Some(backend) = &backend {
            let mut db = patina_db::Db::new(Arc::clone(backend));
            db.set_file("scripts/script.pta", src.clone());
            let build = db.build("ladder", &Default::default());
            if build.linked.is_some() {
                compiles.pass.push(name);
            } else {
                compiles.fail.push((
                    name,
                    build
                        .diagnostics
                        .first()
                        .map(|d| d.message.clone())
                        .unwrap_or_default(),
                ));
            }
        }
    }
    let mut out = String::new();
    let _ = writeln!(out, "# Conformance ladder\n");
    let _ = writeln!(
        out,
        "Generated by `cargo run -p patina-corpus -- --ladder`; do not edit. How far the compiler \
         gets through `examples/scripts`, rung by rung (docs/compiler-architecture.md, \"Test \
         strategy\"). A rung's count only goes up.\n"
    );
    let _ = writeln!(out, "| Rung | Passing |\n|---|---|");
    let total = |r: &Rung| r.pass.len() + r.fail.len();
    let _ = writeln!(
        out,
        "| 1. parses (tree parser) | {} of {} |",
        parses.pass.len(),
        total(&parses)
    );
    let _ = writeln!(
        out,
        "| 2. checks with no errors | {} of {} |",
        checks.pass.len(),
        total(&checks)
    );
    let _ = writeln!(
        out,
        "| 3. mistakes: expected first error | {} of {} |",
        mistakes.pass.len(),
        total(&mistakes)
    );
    if backend.is_some() {
        let _ = writeln!(
            out,
            "| 4. compiles to a component | {} of {} |",
            compiles.pass.len(),
            total(&compiles)
        );
    } else {
        let _ = writeln!(out, "| 4. compiles to a component | (no engine linked) |");
    }
    for (title, rung) in [
        ("parses", &parses),
        ("checks", &checks),
        ("mistakes", &mistakes),
        ("compiles", &compiles),
    ] {
        if rung.pass.is_empty() && rung.fail.is_empty() {
            continue;
        }
        let _ = writeln!(out, "\n## {title}\n");
        for p in &rung.pass {
            let _ = writeln!(out, "- pass: `{p}`");
        }
        for (f, why) in &rung.fail {
            let _ = writeln!(out, "- `{f}`: {why}");
        }
    }
    out
}
