//! Which files of a folder are its sources: every file but those its `.gitignore`s
//! name.
//!
//! The tests read the test mods from `tests/mods`, and a checkout may hold what an
//! earlier `patina build` left in them: the component, `contract.toml`, the data the
//! scripts declare. Each mod's own `.gitignore` says which files those are, and git
//! holds it to that (a build output it does not name shows as an untracked file).
//! So a test reads a mod through [`sources`], and sees what a fresh clone holds
//! whatever the checkout holds.
//!
//! Only the patterns the repository uses are understood: a name, `*` within a name,
//! a path from the `.gitignore`'s folder, a leading `/`, a trailing `/`, a leading
//! `**/`. Any other is a panic that names it, never a guess.
//!
//! One file for two crates: `crates/patina/tests/review_driver_support` has it by
//! path.

use std::path::{Path, PathBuf};

/// One line of a `.gitignore`.
struct Rule {
    /// The pattern, split at `/`.
    segments: Vec<String>,
    /// Whether it is a path from the `.gitignore`'s folder, not a name at any depth.
    anchored: bool,
    /// Whether it names folders only (it ended in `/`).
    dir_only: bool,
}

/// The rules of one `.gitignore`, and the folder it is in.
struct Rules {
    base: PathBuf,
    rules: Vec<Rule>,
}

/// Whether `name` is the pattern `pat`, in which `*` is any run of characters.
fn glob(pat: &str, name: &str) -> bool {
    let parts: Vec<&str> = pat.split('*').collect();
    if parts.len() == 1 {
        return pat == name;
    }
    let (first, last) = (parts[0], parts[parts.len() - 1]);
    if name.len() < first.len() + last.len() || !name.starts_with(first) || !name.ends_with(last) {
        return false;
    }
    let mut rest = &name[first.len()..name.len() - last.len()];
    for mid in &parts[1..parts.len() - 1] {
        match rest.find(mid) {
            Some(i) => rest = &rest[i + mid.len()..],
            None => return false,
        }
    }
    true
}

fn parse(text: &str, file: &Path) -> Vec<Rule> {
    let mut rules = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim_end();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let not_understood = || -> ! {
            panic!(
                "{}:{}: the pattern `{line}` is not one the tests' reading of `.gitignore` \
                 understands (see {})",
                file.display(),
                n + 1,
                file!()
            )
        };
        if line.starts_with('!') || line.contains(['[', ']', '?', '\\']) {
            not_understood();
        }
        let mut pat = line;
        let dir_only = pat.ends_with('/');
        pat = pat.trim_end_matches('/');
        // `**/x` is `x` at any depth, which a name without a `/` already is.
        let any_depth = pat.starts_with("**/");
        pat = pat.strip_prefix("**/").unwrap_or(pat);
        let from_here = pat.starts_with('/');
        pat = pat.strip_prefix('/').unwrap_or(pat);
        if pat.is_empty() || pat.contains("**") || pat.contains("//") {
            not_understood();
        }
        let anchored = from_here || pat.contains('/');
        if any_depth && anchored {
            not_understood();
        }
        rules.push(Rule {
            segments: pat.split('/').map(str::to_string).collect(),
            anchored,
            dir_only,
        });
    }
    rules
}

impl Rules {
    /// The rules of `dir/.gitignore`, if there is one.
    fn of(dir: &Path) -> Option<Rules> {
        let file = dir.join(".gitignore");
        let text = std::fs::read_to_string(&file).ok()?;
        Some(Rules {
            base: dir.to_path_buf(),
            rules: parse(&text, &file),
        })
    }

    /// Whether a rule names `path`, a folder if `is_dir`. A file in a folder that is
    /// named is never asked about: the walk does not go into such a folder.
    fn names(&self, path: &Path, is_dir: bool) -> bool {
        let Ok(rel) = path.strip_prefix(&self.base) else {
            return false;
        };
        let rel: Vec<String> = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        let Some(name) = rel.last() else {
            return false;
        };
        self.rules.iter().any(|r| {
            if r.dir_only && !is_dir {
                return false;
            }
            if r.anchored {
                r.segments.len() == rel.len()
                    && r.segments.iter().zip(&rel).all(|(pat, seg)| glob(pat, seg))
            } else {
                glob(&r.segments[0], name)
            }
        })
    }
}

fn walk(dir: &Path, rules: &mut Vec<Rules>, out: &mut Vec<PathBuf>) {
    let own = Rules::of(dir);
    let has_own = own.is_some();
    rules.extend(own);
    let entries = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    for e in entries.flatten() {
        let p = e.path();
        let is_dir = p.is_dir();
        if rules.iter().any(|r| r.names(&p, is_dir)) {
            continue;
        }
        if is_dir {
            walk(&p, rules, out);
        } else {
            out.push(p);
        }
    }
    if has_own {
        rules.pop();
    }
}

/// Every file under `dir` that no `.gitignore` names, sorted. The `.gitignore`s that
/// count are those of `top` (a folder `dir` is in, or `dir` itself) and of every
/// folder from there down to the file's own.
pub fn sources(top: &Path, dir: &Path) -> Vec<PathBuf> {
    let below = dir
        .strip_prefix(top)
        .unwrap_or_else(|_| panic!("{} is not under {}", dir.display(), top.display()));
    let mut rules = Vec::new();
    let mut at = top.to_path_buf();
    for part in below.components() {
        rules.extend(Rules::of(&at));
        at.push(part);
    }
    let mut out = Vec::new();
    walk(&at, &mut rules, &mut out);
    out.sort();
    out
}

/// A file of `dir` by its path in it, with `/` between the parts.
pub fn rel(dir: &Path, p: &Path) -> String {
    p.strip_prefix(dir)
        .unwrap_or(p)
        .to_string_lossy()
        .replace('\\', "/")
}
