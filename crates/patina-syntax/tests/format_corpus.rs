//! The formatter over every `.pta` in the repository: the owner's examples are already
//! formatted (but for those the spec lists), and formatting any file twice is
//! formatting it once.

use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every `.pta` under `dir`, sorted.
fn scripts(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            let name = e.file_name();
            if p.is_dir() {
                if name != "target" && !name.to_string_lossy().starts_with('.') {
                    stack.push(p);
                }
            } else if p.extension().is_some_and(|x| x == "pta") {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

fn rel(p: &Path) -> String {
    p.strip_prefix(root().canonicalize().unwrap())
        .or_else(|_| p.strip_prefix(root()))
        .unwrap_or(p)
        .display()
        .to_string()
        .replace('\\', "/")
}

/// The first line that differs, for a readable failure.
fn first_change(a: &str, b: &str) -> String {
    let (la, lb): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
    let i = (0..la.len().max(lb.len()))
        .find(|&i| la.get(i) != lb.get(i))
        .unwrap_or(0);
    format!(
        "line {}:\n  - {:?}\n  + {:?}",
        i + 1,
        la.get(i).unwrap_or(&""),
        lb.get(i).unwrap_or(&"")
    )
}

/// The example scripts that break a decided rule, or that this branch's parser can't
/// read yet (spec "Examples that break a decided rule"). Each changes, or is refused,
/// for the reason given.
const LISTED: &[(&str, &str)] = &[
    ("examples/scripts/08-grapple/grapple.pta", "R1"),
    ("examples/scripts/08-grapple/grapple_rope.pta", "R1"),
    ("examples/scripts/11-questbook/tasks.pta", "R2"),
    (
        "examples/scripts/10-scatter-brush/hinge_gizmo.pta",
        "parser",
    ),
    (
        "examples/scripts/10-scatter-brush/scatter_trees.pta",
        "parser",
    ),
    ("examples/scripts/10-scatter-brush/strata.pta", "parser"),
];

#[test]
fn the_owner_s_examples_are_formatted_already() {
    let root = root().canonicalize().unwrap();
    let mut problems = Vec::new();
    let mut n = 0;
    for p in scripts(&root.join("examples/scripts")) {
        if p.components().any(|c| c.as_os_str() == "mistakes") {
            continue;
        }
        n += 1;
        let name = rel(&p);
        let src = std::fs::read_to_string(&p).unwrap();
        let listed = LISTED.iter().find(|(f, _)| *f == name).map(|(_, why)| *why);
        match (patina_syntax::format::format(&src), listed) {
            (Ok(out), None) if out == src => {}
            (Ok(out), None) => problems.push(format!(
                "{name} would change at {}",
                first_change(&src, &out)
            )),
            (Err(e), None) => problems.push(format!("{name}: {e}")),
            (Ok(out), Some("R1" | "R2")) if out != src => {}
            (Err(patina_syntax::format::FormatError::Syntax { .. }), Some("parser")) => {}
            (r, Some(why)) => {
                problems.push(format!("{name} is listed ({why}) but formats as {r:?}"))
            }
        }
    }
    assert!(n >= 28, "found only {n} example scripts");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn formatting_twice_is_formatting_once_over_the_corpus() {
    let root = root().canonicalize().unwrap();
    let mut problems = Vec::new();
    let (mut formatted, mut unreadable) = (0, 0);
    for p in scripts(&root) {
        let name = rel(&p);
        if name.starts_with("engine/") || name.starts_with("e2e/manifold/target") {
            continue;
        }
        let src = std::fs::read_to_string(&p).unwrap();
        match patina_syntax::format::format(&src) {
            Ok(once) => {
                formatted += 1;
                match patina_syntax::format::format(&once) {
                    Ok(twice) if twice == once => {}
                    Ok(twice) => problems.push(format!(
                        "{name}: a second pass changes {}",
                        first_change(&once, &twice)
                    )),
                    Err(e) => problems.push(format!("{name}: the formatted file fails: {e}")),
                }
            }
            Err(patina_syntax::format::FormatError::Syntax { .. }) => unreadable += 1,
            Err(e) => problems.push(format!("{name}: {e}")),
        }
    }
    assert!(
        formatted >= 100,
        "formatted only {formatted} files ({unreadable} unreadable)"
    );
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The code of a line, without the comment that ends it (if any).
fn code_of(line: &str) -> &str {
    let mut quoted = false;
    let b = line.as_bytes();
    for i in 0..b.len() {
        match b[i] {
            b'"' => quoted = !quoted,
            b'\\' if quoted => {}
            b'/' if !quoted && b.get(i + 1) == Some(&b'/') => return line[..i].trim_end(),
            _ => {}
        }
    }
    line
}

/// Rebuild `src` from its tokens, with each run of spaces changed by `space`.
fn respace(src: &str, space: impl Fn(&str) -> String) -> String {
    use patina_syntax::SyntaxKind as K;
    patina_syntax::lex::lex(src)
        .into_iter()
        .map(|t| {
            if t.kind == K::Whitespace && !t.text.starts_with('\u{feff}') {
                space(&t.text)
            } else {
                t.text
            }
        })
        .collect()
}

/// What the formatter must see through: each script that parses, with its indentation
/// taken away, with every run of spaces doubled or made one, and with a blank line
/// after every line, formats without a refusal, to text that formats to itself and
/// means what the script meant. Taking away indentation or doubling spaces changes no
/// line's code once formatted (only end-of-line comments may sit elsewhere).
#[test]
fn whitespace_the_formatter_sees_through() {
    let root = root().canonicalize().unwrap();
    let mut problems = Vec::new();
    let mut n = 0;
    for p in scripts(&root) {
        let name = rel(&p);
        if name.starts_with("engine/") {
            continue;
        }
        let src = std::fs::read_to_string(&p).unwrap();
        let Ok(formatted) = patina_syntax::format::format(&src) else {
            continue;
        };
        n += 1;
        let variants = [
            (
                "unindented",
                src.lines()
                    .map(str::trim_start)
                    .collect::<Vec<_>>()
                    .join("\n"),
                true,
            ),
            ("spaces doubled", respace(&src, |s| format!("{s}{s}")), true),
            ("spaces made one", respace(&src, |_| " ".to_string()), false),
            (
                "blank lines added",
                src.lines()
                    .map(|l| format!("{l}\n"))
                    .collect::<Vec<_>>()
                    .join("\n"),
                false,
            ),
        ];
        for (how, text, same_code) in variants {
            match patina_syntax::format::format(&text) {
                Ok(out) => {
                    if !patina_syntax::format::same_meaning(&src, &out) {
                        problems.push(format!("{name} ({how}): the meaning changed"));
                    }
                    match patina_syntax::format::format(&out) {
                        Ok(again) if again == out => {}
                        _ => problems.push(format!("{name} ({how}): a second pass changes it")),
                    }
                    if same_code {
                        let a: Vec<&str> = formatted.lines().map(code_of).collect();
                        let b: Vec<&str> = out.lines().map(code_of).collect();
                        if a != b {
                            let i = (0..a.len().max(b.len()))
                                .find(|&i| a.get(i) != b.get(i))
                                .unwrap_or(0);
                            problems.push(format!(
                                "{name} ({how}): line {} differs:\n  {:?}\n  {:?}",
                                i + 1,
                                a.get(i),
                                b.get(i)
                            ));
                        }
                    }
                }
                Err(e) => problems.push(format!("{name} ({how}): {e}")),
            }
        }
    }
    assert!(n >= 100, "only {n} scripts");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Nothing in the formatter calls itself per level: code nested as deep as the parser
/// allows formats on a small stack (the parser's own share measured alone first).
#[test]
fn deep_code_formats_on_a_small_stack() {
    let depth = 250;
    let src = format!(
        "component C {{\n    on use() {{\n        let x = {}1{}\n        if a {{\n{}{}\n    }}\n}}\n",
        "(".repeat(depth),
        ")".repeat(depth),
        (0..60).map(|_| "if a { ").collect::<String>(),
        (0..61).map(|_| "}").collect::<Vec<_>>().join(" "),
    );
    let stack = 4 << 20;
    let parsed = std::thread::Builder::new()
        .stack_size(stack)
        .spawn({
            let src = src.clone();
            move || patina_syntax::parse_file(&src).errors.is_empty()
        })
        .unwrap()
        .join()
        .unwrap();
    assert!(parsed, "the test's code should parse");
    let out = std::thread::Builder::new()
        .stack_size(stack)
        .spawn(move || patina_syntax::format::format(&src))
        .unwrap()
        .join()
        .unwrap()
        .unwrap();
    assert!(out.contains(&format!("let x = {}1", "(".repeat(depth))));
}

/// What formatting costs, for the spec: run alone, at release, pinned
/// (`taskset -c 0-3 cargo test --release -p patina-syntax --test format_corpus -- --ignored --nocapture`).
/// Each file of the corpus that parses, then all of them as one file (to show the cost
/// grows with the lines and no faster).
#[test]
#[ignore = "a measurement, not a check: run it alone"]
fn format_costs() {
    let root = root().canonicalize().unwrap();
    let files: Vec<String> = scripts(&root)
        .into_iter()
        .filter(|p| !rel(p).starts_with("engine/"))
        .map(|p| std::fs::read_to_string(p).unwrap())
        .filter(|s| patina_syntax::format::format(s).is_ok())
        .collect();
    let lines: usize = files.iter().map(|s| s.lines().count()).sum();
    let measure = |what: &str, texts: &[String], rounds: usize| {
        let mut best = f64::MAX;
        for _ in 0..5 {
            let t = std::time::Instant::now();
            for _ in 0..rounds {
                for s in texts {
                    std::hint::black_box(
                        patina_syntax::format::format(std::hint::black_box(s)).unwrap(),
                    );
                }
            }
            best = best.min(t.elapsed().as_secs_f64() / rounds as f64);
        }
        let n: usize = texts.iter().map(|s| s.lines().count()).sum();
        let parse = {
            let t = std::time::Instant::now();
            for _ in 0..rounds {
                for s in texts {
                    std::hint::black_box(patina_syntax::parse_file(std::hint::black_box(s)));
                }
            }
            t.elapsed().as_secs_f64() / rounds as f64
        };
        println!(
            "{what}: {n} lines in {:.2} ms: {:.3} ms per 1,000 lines (parsing alone {:.3} ms per 1,000)",
            best * 1e3,
            best * 1e3 * 1000.0 / n as f64,
            parse * 1e3 * 1000.0 / n as f64
        );
    };
    println!("{} files, {lines} lines", files.len());
    measure("each file", &files, 20);
    let one = files.join("\n");
    measure("one file", std::slice::from_ref(&one), 20);
}
