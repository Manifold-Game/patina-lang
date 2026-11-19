//! `patina fmt`: Patina's formatter over files, for people, CI and editors.
//!
//! ```text
//! patina fmt [paths]           rewrite each file that is not formatted
//! patina fmt --check [paths]   write nothing; list each file that would change, and how
//! patina fmt -                 format standard input to standard output
//! ```
//!
//! A path is a file (formatted whatever its name) or a folder (every `.pta` below it,
//! outside `target/` and hidden folders); no path is the current folder. A file that
//! does not parse is left as it is, with its syntax error.
//!
//! Exit codes: 0 when every file is formatted (or was rewritten); 1 when `--check` found
//! a file that would change; 2 when a file could not be read, parsed or written (it is
//! left as it is), or the command line is wrong.
//!
//! The formatting itself is `patina_syntax::format::format`, which the language server calls too.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// What one run did, for the summary and the exit code.
#[derive(Default)]
struct Tally {
    files: usize,
    changed: usize,
    failed: usize,
}

/// Run `patina fmt` with the arguments after `fmt`; the exit code.
pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let mut check = false;
    let mut stdin = false;
    let mut paths = Vec::new();
    for a in args {
        match a.as_str() {
            "--check" => check = true,
            "-" => stdin = true,
            "-h" | "--help" => {
                let _ = writeln!(out, "{}", USAGE);
                return 0;
            }
            flag if flag.starts_with('-') => {
                let _ = writeln!(err, "patina fmt: unknown option `{flag}`\n{USAGE}");
                return 2;
            }
            path => paths.push(PathBuf::from(path)),
        }
    }
    if stdin {
        if !paths.is_empty() {
            let _ = writeln!(
                err,
                "patina fmt: `-` reads standard input and takes no paths\n{USAGE}"
            );
            return 2;
        }
        return from_stdin(check, out, err);
    }
    if paths.is_empty() {
        paths.push(PathBuf::from("."));
    }
    let mut tally = Tally::default();
    for path in &paths {
        if path.is_dir() {
            for file in scripts(path) {
                one_file(&file, check, &mut tally, out, err);
            }
        } else {
            one_file(path, check, &mut tally, out, err);
        }
    }
    let Tally {
        files,
        changed,
        failed,
    } = tally;
    let summary = match (check, changed) {
        (true, 0) => format!("{files} formatted"),
        (true, n) => format!("{n} of {files} would change"),
        (false, n) => format!("{n} of {files} reformatted"),
    };
    let not = if failed > 0 {
        format!(", {failed} not formatted (see above)")
    } else {
        String::new()
    };
    let _ = writeln!(err, "patina fmt: {summary}{not}");
    if failed > 0 {
        2
    } else if check && changed > 0 {
        1
    } else {
        0
    }
}

const USAGE: &str =
    "usage: patina fmt [--check] [paths]   (or `patina fmt [--check] -` for standard input)";

fn from_stdin(check: bool, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let mut src = String::new();
    if let Err(e) = std::io::stdin().read_to_string(&mut src) {
        let _ = writeln!(err, "patina fmt: can't read standard input: {e}");
        return 2;
    }
    match patina_syntax::format::format(&src) {
        Ok(formatted) if check => {
            if formatted == src {
                0
            } else {
                let _ = write!(out, "{}", changes("<stdin>", &src, &formatted));
                1
            }
        }
        Ok(formatted) => {
            let _ = out.write_all(formatted.as_bytes());
            0
        }
        Err(e) => {
            let _ = writeln!(err, "<stdin>:{e}");
            2
        }
    }
}

fn one_file(path: &Path, check: bool, tally: &mut Tally, out: &mut dyn Write, err: &mut dyn Write) {
    tally.files += 1;
    let shown = path.display().to_string();
    let src = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            tally.failed += 1;
            let _ = writeln!(err, "{shown}: can't read it: {e}");
            return;
        }
    };
    let formatted = match patina_syntax::format::format(&src) {
        Ok(f) => f,
        Err(e) => {
            tally.failed += 1;
            let _ = writeln!(err, "{shown}:{e}");
            return;
        }
    };
    if formatted == src {
        return;
    }
    tally.changed += 1;
    if check {
        let _ = write!(out, "{}", changes(&shown, &src, &formatted));
        return;
    }
    if let Err(e) = replace(path, &formatted) {
        tally.failed += 1;
        let _ = writeln!(err, "{shown}: can't write it: {e}");
    }
}

/// Write `text` over `path` through a file beside it, so a failed write never leaves
/// half a script.
fn replace(path: &Path, text: &str) -> std::io::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".patina-fmt");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, text)?;
    if let Ok(meta) = std::fs::metadata(path) {
        let _ = std::fs::set_permissions(&tmp, meta.permissions());
    }
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// Every `.pta` below `dir`, outside `target/` and hidden folders, sorted.
fn scripts(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            let path = e.path();
            let name = e.file_name();
            let name = name.to_string_lossy();
            match e.file_type() {
                Ok(t) if t.is_dir() => {
                    if name != "target" && !name.starts_with('.') {
                        stack.push(path);
                    }
                }
                Ok(t) if t.is_file() && name.ends_with(".pta") => found.push(path),
                _ => {}
            }
        }
    }
    found.sort();
    found
}

/// What formatting would change, as `path:line:` headings over removed and added
/// lines.
pub fn changes(path: &str, before: &str, after: &str) -> String {
    let a: Vec<&str> = before.lines().collect();
    let b: Vec<&str> = after.lines().collect();
    let mut text = String::new();
    for hunk in hunks(&a, &b) {
        let line = hunk.at + 1;
        text.push_str(&format!("{path}:{line}: not formatted\n"));
        for l in &a[hunk.at..hunk.at + hunk.removed] {
            text.push_str(&format!("  -{l}\n"));
        }
        for l in &b[hunk.to..hunk.to + hunk.added] {
            text.push_str(&format!("  +{l}\n"));
        }
    }
    if text.is_empty() {
        // The same lines: only the line ends or the last one differ.
        text.push_str(&format!("{path}: not formatted (line ends)\n"));
    }
    text
}

/// A run of lines that differ: `removed` lines from `at` in the old text became `added`
/// lines from `to` in the new.
struct Hunk {
    at: usize,
    removed: usize,
    to: usize,
    added: usize,
}

/// The runs of lines that differ, by a longest common subsequence over the part between
/// the common start and end (or, when that part is too large to compare line by line,
/// the whole of it as one run).
fn hunks(a: &[&str], b: &[&str]) -> Vec<Hunk> {
    let start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let end = a[start..]
        .iter()
        .rev()
        .zip(b[start..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (a_mid, b_mid) = (&a[start..a.len() - end], &b[start..b.len() - end]);
    if a_mid.is_empty() && b_mid.is_empty() {
        return Vec::new();
    }
    let (n, m) = (a_mid.len(), b_mid.len());
    if n.saturating_mul(m) > 4_000_000 {
        return vec![Hunk {
            at: start,
            removed: n,
            to: start,
            added: m,
        }];
    }
    // lcs[i][j]: the longest common subsequence of a_mid[i..] and b_mid[j..].
    let mut lcs = vec![0u32; (n + 1) * (m + 1)];
    let ix = |i: usize, j: usize| i * (m + 1) + j;
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            lcs[ix(i, j)] = if a_mid[i] == b_mid[j] {
                lcs[ix(i + 1, j + 1)] + 1
            } else {
                lcs[ix(i + 1, j)].max(lcs[ix(i, j + 1)])
            };
        }
    }
    let mut out: Vec<Hunk> = Vec::new();
    let (mut i, mut j) = (0, 0);
    let mut open: Option<Hunk> = None;
    while i < n || j < m {
        if i < n && j < m && a_mid[i] == b_mid[j] {
            out.extend(open.take());
            i += 1;
            j += 1;
            continue;
        }
        let h = open.get_or_insert(Hunk {
            at: start + i,
            removed: 0,
            to: start + j,
            added: 0,
        });
        if j < m && (i == n || lcs[ix(i, j + 1)] >= lcs[ix(i + 1, j)]) {
            h.added += 1;
            j += 1;
        } else {
            h.removed += 1;
            i += 1;
        }
    }
    out.extend(open);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_name_the_lines() {
        let text = changes("a.pta", "x\ny\nz\n", "x\ny1\ny2\nz\n");
        assert_eq!(text, "a.pta:2: not formatted\n  -y\n  +y1\n  +y2\n");
    }

    #[test]
    fn only_line_ends() {
        assert_eq!(
            changes("a.pta", "x\r\n", "x\n"),
            "a.pta: not formatted (line ends)\n"
        );
    }
}
