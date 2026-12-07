//! The differential guard of the word-agnostic parser: every source of the core's
//! corpus (the toy host's `conformance/core/` and `hosts/toy/`; a host runs the same
//! guard over its own) but the rejected fragments, parsed
//! into the generic tree, gives back its text byte for byte; and every script that
//! is no mistake and no fragment parses with no error, each declaration of the
//! host's with its word.

use std::path::{Path, PathBuf};

use patina_syntax::{SyntaxKind, ast, parse_file};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// Every `.pta` under `dir`, sorted.
fn scripts(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            scripts(&p, out);
        } else if p.extension().is_some_and(|x| x == "pta") {
            out.push(p);
        }
    }
}

fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .unwrap_or(p)
        .display()
        .to_string()
        .replace('\\', "/")
}

/// A design fragment a decision rejected: it needn't be Patina at all.
fn rejected(rel: &str) -> bool {
    rel.contains(".rejected.")
}

/// A file that may not parse: a deliberate mistake, or a design fragment shown
/// without what surrounds it.
fn may_fail(rel: &str) -> bool {
    rel.contains("/mistakes/") || rel.starts_with("examples/decisions/")
}

#[test]
fn every_corpus_source_round_trips_through_the_generic_tree() {
    let root = root();
    let mut files = Vec::new();
    for dir in ["conformance/core", "hosts/toy"] {
        scripts(&root.join(dir), &mut files);
    }
    files.sort();
    let mut problems = Vec::new();
    let (mut read, mut clean) = (0, 0);
    for p in &files {
        let name = rel(&root, p);
        if rejected(&name) {
            continue;
        }
        let Ok(src) = std::fs::read_to_string(p) else {
            continue;
        };
        read += 1;
        let parse = parse_file(&src);
        if parse.tree.text() != src {
            problems.push(format!("{name}: the tree's text is not the file's"));
            continue;
        }
        if may_fail(&name) {
            continue;
        }
        if let Some(e) = parse.errors.first() {
            problems.push(format!("{name}: {:?}: {}", e.range, e.message));
            continue;
        }
        let sf = ast::SourceFile::cast(&parse.tree).unwrap();
        for k in sf.kind_items() {
            if k.word().is_none() {
                problems.push(format!(
                    "{name}: a declaration at {:?} has no word",
                    k.range()
                ));
            }
        }
        // Every node the host's words make holds its word.
        for n in parse.tree.descendants() {
            let worded = matches!(
                n.kind,
                SyntaxKind::Modifier
                    | SyntaxKind::ContextBlock
                    | SyntaxKind::TriggerFamily
                    | SyntaxKind::TriggerOption
                    | SyntaxKind::VarClause
            );
            if worded && n.token_kind(SyntaxKind::Ident).is_none() {
                problems.push(format!("{name}: a {:?} with no word", n.kind));
            }
        }
        clean += 1;
    }
    assert!(read >= 30, "found only {read} corpus sources");
    assert!(clean >= 20, "only {clean} sources parsed clean");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
