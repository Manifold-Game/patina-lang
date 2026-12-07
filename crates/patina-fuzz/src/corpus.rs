//! The real Patina text mutations start from. A host's corpus is read from its
//! repository with [`Corpus::read`]: its scripts, and the ```` ```patina ```` blocks of
//! its Markdown pages. The core's ([`core`]) is the toy host's: the conformance cases
//! (`conformance/core/`), its prelude and its example (`hosts/toy/`).

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::OnceLock;

/// One file of the corpus: where it came from, and its text.
#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub text: String,
}

/// The files mutations start from, and the words token soup is made of.
#[derive(Clone, Debug, Default)]
pub struct Corpus {
    pub entries: Vec<Entry>,
    /// Every distinct token the entries are written with (as the lossless lexer
    /// splits it), whitespace aside.
    pub words: Vec<String>,
}

impl Corpus {
    /// Every `.pta` file under `scripts` and every ```` ```patina ```` block of the
    /// `.md` pages under `pages`, each folder relative to `root`. Fails when fewer
    /// than `least` entries are found: a corpus that is missing is no corpus.
    pub fn read(root: &Path, scripts: &[&str], pages: &[&str], least: usize) -> Corpus {
        let mut files = Vec::new();
        for dir in scripts {
            walk(&root.join(dir), "pta", &mut files);
        }
        let name_of = |p: &Path| {
            p.strip_prefix(root)
                .unwrap_or(p)
                .to_string_lossy()
                .replace('\\', "/")
        };
        let mut entries: Vec<Entry> = files
            .iter()
            .filter_map(|p| {
                let text = std::fs::read_to_string(p).ok()?;
                Some(Entry {
                    name: name_of(p),
                    text,
                })
            })
            .collect();
        let mut mds = Vec::new();
        for dir in pages {
            walk(&root.join(dir), "md", &mut mds);
        }
        for p in mds {
            let Ok(md) = std::fs::read_to_string(&p) else {
                continue;
            };
            let name = name_of(&p);
            for (i, text) in code_blocks(&md).into_iter().enumerate() {
                entries.push(Entry {
                    name: format!("{name}#{i}"),
                    text,
                });
            }
        }
        assert!(
            entries.len() >= least,
            "the corpus is missing: {} files found under {}",
            entries.len(),
            root.display()
        );
        let mut words = BTreeSet::new();
        for e in &entries {
            for t in patina_syntax::lex::lex(&e.text) {
                if !t.text.trim().is_empty() && t.text.len() < 40 {
                    words.insert(t.text);
                }
            }
        }
        Corpus {
            entries,
            words: words.into_iter().collect(),
        }
    }
}

/// The core's corpus, read once: the toy host's conformance cases, prelude and
/// example.
pub fn core() -> &'static Corpus {
    static CORE: OnceLock<Corpus> = OnceLock::new();
    CORE.get_or_init(|| Corpus::read(&crate::root(), &["conformance/core", "hosts/toy"], &[], 30))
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
