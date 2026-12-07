//! The core's codes are the codes its sources raise: `CORE_CODES` is exactly the
//! `"P0000"` literals in the `src/` of the core crates (outside a file's test module),
//! and the codes the core keeps for a host's command line to raise ([`FOR_DRIVERS`]).
//! A host's own codes, and the core's it borrows, are held to the same rule by the
//! host's tests, against this list.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn crates() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// Every code a core crate's source raises.
fn raised() -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut stack = vec![crates()];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                if p.file_name().is_some_and(|n| n != "tests" && n != "target") {
                    stack.push(p);
                }
                continue;
            }
            if p.extension().is_none_or(|x| x != "rs")
                || !p.components().any(|c| c.as_os_str() == "src")
            {
                continue;
            }
            let text = std::fs::read_to_string(&p).unwrap();
            let code = match text.find("#[cfg(test)]\nmod tests") {
                Some(at) => &text[..at],
                None => &text[..],
            };
            for (at, _) in code.match_indices("\"P0") {
                let lit = &code[at + 1..];
                if lit.len() >= 6
                    && lit[1..5].bytes().all(|b| b.is_ascii_digit())
                    && &lit[5..6] == "\""
                {
                    out.insert(lit[..5].to_string());
                }
            }
        }
    }
    out
}

/// The core's codes no core source raises: a host's command line reads its project
/// its own way, and says what it couldn't read with the core's code.
///
/// - P0100: a file the build can't read.
const FOR_DRIVERS: &[&str] = &["P0100"];

#[test]
fn the_core_codes_are_the_codes_its_sources_raise() {
    let mut raised = raised();
    for code in FOR_DRIVERS {
        assert!(
            raised.insert(code.to_string()),
            "{code} is raised in the core now: take it off FOR_DRIVERS"
        );
    }
    let raised: Vec<String> = raised.into_iter().collect();
    assert_eq!(
        raised,
        patina_sema::dialect::CORE_CODES,
        "CORE_CODES is the codes a core crate's source raises (`dialect/core_codes.in`)"
    );
}
