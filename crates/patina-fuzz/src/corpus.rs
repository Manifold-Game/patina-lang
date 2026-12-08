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
        Corpus::of(entries, least, root)
    }

    /// A corpus of `entries`, at least `least` of them (a corpus that is missing is no
    /// corpus; `root` names where they were looked for), and the words they are
    /// written with.
    pub fn of(entries: Vec<Entry>, least: usize, root: &Path) -> Corpus {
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
    CORE.get_or_init(|| {
        let root = crate::root();
        let mut entries = Corpus::read(&root, &["conformance/core", "hosts/toy"], &[], 30).entries;
        entries.extend(seeds());
        Corpus::of(entries, 30, &root)
    })
}

/// Shapes the real corpus doesn't have that a failure was found in, kept so the
/// mutations start from them too: each a minimised case, or the code it was found in.
const SEEDS: &[(&str, &str)] = &[
    // A member of an asset, which the formatter once glued into a longer asset.
    (
        "asset-member",
        "component A {
    fn y() -> Asset {
        return @test:horde_walker .name
    }
}
",
    ),
    ("asset-member-minimised", "t a{fn y()->d{e{@e:b .t}}on r{}}"),
];

/// The [`SEEDS`], as corpus entries.
pub fn seeds() -> impl Iterator<Item = Entry> {
    SEEDS.iter().map(|(name, text)| Entry {
        name: format!("seed:{name}"),
        text: text.to_string(),
    })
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

/// The second test host's corpus, read once: its prelude (`hosts/net`) and every
/// example of the error catalogue and the reference that builds on it (a block whose
/// fence names `host=net`).
pub fn net() -> &'static Corpus {
    static NET: OnceLock<Corpus> = OnceLock::new();
    NET.get_or_init(|| {
        let root = crate::root();
        let mut entries = Vec::new();
        let prelude = std::fs::read_to_string(root.join("hosts/net/net.pta"))
            .expect("the net host's prelude");
        entries.push(Entry {
            name: "hosts/net/net.pta".into(),
            text: prelude,
        });
        let mut mds = Vec::new();
        walk(&root.join("docs"), "md", &mut mds);
        for p in mds {
            let Ok(md) = std::fs::read_to_string(&p) else {
                continue;
            };
            let on_net = |fence: &str| fence.starts_with("```patina") && fence.contains("host=net");
            for (i, text) in blocks(&md, on_net).into_iter().enumerate() {
                entries.push(Entry {
                    name: format!("{}#net{i}", p.display()),
                    text,
                });
            }
        }
        entries.extend(seeds());
        Corpus::of(entries, 30, &root)
    })
}

/// The ```` ```patina ```` blocks of a Markdown page.
pub fn code_blocks(md: &str) -> Vec<String> {
    blocks(md, |fence| fence.starts_with("```patina"))
}

/// The blocks of a Markdown page whose fence line starts with `fence`
/// (```` ```text ````).
pub fn fenced(md: &str, fence: &str) -> Vec<String> {
    blocks(md, |f| f.starts_with(fence))
}

/// The blocks of a Markdown page whose fence line (```` ```patina host=net ````)
/// `keep` keeps.
pub fn blocks(md: &str, keep: impl Fn(&str) -> bool) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur: Option<String> = None;
    for line in md.lines() {
        let t = line.trim_start();
        match &mut cur {
            None if t.starts_with("```") && keep(t) => cur = Some(String::new()),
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
