//! The real Patina text mutations start from: every script of `examples/` (the
//! corpus, its mistakes and the decision examples), every script of `conformance/`,
//! and every `patina` code block of the language reference (`docs/reference/`, its
//! error catalogue included).

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::OnceLock;

/// One file of the corpus: where it came from, and its text.
#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub text: String,
}

fn walk(dir: &Path, ext: &str, out: &mut Vec<std::path::PathBuf>) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = read.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            walk(&p, ext, out);
        } else if p.extension().is_some_and(|x| x == ext) {
            out.push(p);
        }
    }
}

/// The ```` ```patina ```` blocks of a Markdown page.
pub fn code_blocks(md: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur: Option<String> = None;
    for line in md.lines() {
        let t = line.trim_start();
        match &mut cur {
            None if t.starts_with("```patina") => cur = Some(String::new()),
            Some(block) if t.starts_with("```") => {
                out.push(std::mem::take(block));
                cur = None;
            }
            Some(block) => {
                block.push_str(line);
                block.push('\n');
            }
            None => {}
        }
    }
    out
}

fn load() -> Vec<Entry> {
    let root = crate::root();
    let mut files = Vec::new();
    walk(&root.join("examples"), "pta", &mut files);
    walk(&root.join("conformance"), "pta", &mut files);
    let mut out: Vec<Entry> = files
        .iter()
        .filter_map(|p| {
            let text = std::fs::read_to_string(p).ok()?;
            let name = p
                .strip_prefix(&root)
                .unwrap_or(p)
                .to_string_lossy()
                .replace('\\', "/");
            Some(Entry { name, text })
        })
        .collect();
    let mut pages = Vec::new();
    walk(&root.join("docs/reference"), "md", &mut pages);
    for p in pages {
        let Ok(md) = std::fs::read_to_string(&p) else {
            continue;
        };
        let name = p
            .strip_prefix(&root)
            .unwrap_or(&p)
            .to_string_lossy()
            .replace('\\', "/");
        for (i, text) in code_blocks(&md).into_iter().enumerate() {
            out.push(Entry {
                name: format!("{name}#{i}"),
                text,
            });
        }
    }
    assert!(
        out.len() > 100,
        "the corpus is missing: {} files found under {}",
        out.len(),
        root.display()
    );
    out
}

/// The corpus, read once.
pub fn all() -> &'static [Entry] {
    static ALL: OnceLock<Vec<Entry>> = OnceLock::new();
    ALL.get_or_init(load)
}

/// Every distinct token the corpus is written with (as the lossless lexer splits
/// it), whitespace aside: the words token soup is made of.
pub fn vocabulary() -> &'static [String] {
    static WORDS: OnceLock<Vec<String>> = OnceLock::new();
    WORDS.get_or_init(|| {
        let mut set = BTreeSet::new();
        for e in all() {
            for t in patina_syntax::lex::lex(&e.text) {
                if !t.text.trim().is_empty() && t.text.len() < 40 {
                    set.insert(t.text);
                }
            }
        }
        set.into_iter().collect()
    })
}
