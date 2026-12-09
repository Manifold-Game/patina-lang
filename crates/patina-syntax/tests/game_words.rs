//! The core names no host's game: a guard that Manifold's words stay out of the core
//! crates' code (the agnostic-core proposal, stage 4).
//!
//! Patina's core (`patina-syntax`, `-host`, `-sema`, `-ir`, `-wasm`, `-interp`,
//! `-backend`, `-link`, `-db`, `-lsp`, `-cli` and `-toy`) knows a host only through its profile and its
//! plug-ins. Every place its code still names one of Manifold's words is counted,
//! by crate and word, against an exact allowlist (`game_words.allow`, beside this
//! file) that may only shrink: a new place fails, and so does a place removed
//! without lowering the list. `PATINA_REGEN_GAME_WORDS=1` writes the counts found,
//! and refuses to raise one.
//!
//! # What counts
//!
//! Only code in `src/` counts: comments and doc comments are prose, and may say
//! what Manifold does. In code, a word counts where it is
//!
//! - **a string literal that is the word** (`"block"`, `"items"`), or **one of
//!   Manifold's host targets** (`"guest:spawn"`, any literal starting `guest:`,
//!   counted under `guest:`);
//! - **a segment of an identifier** (`is_block`, `block_property`, `BlockSig`,
//!   `ThisBlock`, `BLOCK_STATES`, each split at `_` and at case changes, lowercased;
//!   a plural counts as its word), **unless the whole identifier is one of the core's
//!   own senses of the word** ([`CORE_SENSES`]) **or a segment of a path into Rust's
//!   own libraries** (`std::sync`, after `std::`, `core::` or `alloc::`).
//!
//! A message that uses a word in its prose (`"a block's events stay on the
//! server"`) is no literal that *is* the word, and doesn't count: a message's
//! words are its rule's, and move with it.
//!
//! # Prose
//!
//! A message of a rule the core keeps is said on every host, so its prose names
//! none of Manifold's game: a P0212 that told a generic host's writer their value
//! "might be a dropped item or an arrow" was such a leak (stage 38). The nouns of
//! Manifold's world that no core message needs ([`PROSE`]: players, arrows, coins
//! and the rest) count wherever a string literal says them, in any case, a plural
//! as its word, under `prose:<word>`; a format string's `{placeholder}` is code,
//! not prose. A message says the host's things through its profile instead
//! (`Words::noun`, `Words::phrase`), and its examples in the host's own types.
//!
//! The prose entries the list holds were found when the rule came (stage 38), and
//! each waits for a role or a move of its own:
//!
//! - `patina-sema.prose:player` and `:screen`: a replicated var's and event's
//!   audiences (`sync(viewers)`, `sync(Party)`, "the players with a screen open on
//!   it"), and P0716's arms of an entity match (`Player`, `Entity`), which want the
//!   profile's audience words and its narrowed handle's name; `:team`, `add`'s
//!   example (`team.add(QuestProgress)`), a group kind's.
//! - `patina-lsp`: hovers and completions that explain Manifold's own rules
//!   (P0727's coins and stacks, editor code "never in a player's game", a renamed
//!   unit's saved creatures).
//! - `patina-interp.prose:brain`: the message of a creature's wait that a swap
//!   ends, a brain's.
//! - `patina-db.prose:screen`: the `screen_subject` data kind's key, Manifold's.
//!
//! # The core's own senses
//!
//! Four of Manifold's words are also the core's, in senses of its own: `block` (a
//! block of code), `item` (a declaration, an element of a list, Rust's
//! `Iterator::Item`), `component` (a wasm component) and `server` and `request`
//! (the language server's). [`CORE_SENSES`] lists each identifier the core uses in
//! such a sense, by crate, with the reason. An identifier is listed only where every
//! use of it in that crate is the core's sense (checked by reading them, stage 4c);
//! where a crate uses one identifier in both senses (`block` in the checker is a
//! code block and a block's data), it is not listed and every use counts. New code of
//! the core's own spells its sense distinctly (`body`, `decl`, `element`) rather than
//! grow the list.
//!
//! # Old names
//!
//! `component` was also the core's unit under its old name: `UnitSig` was
//! `ComponentSig`, and `CheckCx::components`, `TypedBody::component` and their kin
//! said so until stage 16 named them `units`, `unit`, `Ty::Needed` and the rest. A
//! name is no game rule, so every identifier holding `component` (and not a wasm
//! component's) counts apart, under `old:component` ([`OLD_NAMES`]): none is left,
//! and one written again fails as a game word does.
//!
//! # The words
//!
//! Manifold's profile words (its surface profile, `prelude/surface.json` in the Manifold
//! host's repository), frozen here as the guard's data: its kinds,
//! modifiers, sides, receivers and host forms ([`WORDS`]), and since stage 25 its
//! creatures' brains (`brain`, a brain file's `senses` and `memories`, and
//! `recall`, `remember` and `forget`). Left out, each for a reason:
//!
//! - `entity` and `holder`: the core's own neutral nouns for a carrier and a unit
//!   (`patina_sema::surface::NOUNS`), and `Holder` is the core's;
//! - `data`, `unique`, `sum`, `any`: plain words the core uses for its own things
//!   (data files, linear values, `any` of a list);
//! - `player`: a handle type, the host's since stage 5a (the profile's
//!   `narrowed` handle, a `Ty::Host`); the core's own sense of it is the
//!   narrowed carrier;
//! - `editor`: core vocabulary since stage 15, not renamed. It is the core's side
//!   role for code that runs in a host's editor (`SideRole::Editor`, the profile's
//!   role `"editor"`, `UnitSig::on_editor`), which any host with an editor declares
//!   under a word of its own; Manifold's word for its side happens to be the same.
//!
//! # Why `patina-sema`'s entry remains
//!
//! Stage 5c moved the checker's game rules that had a hook to hold them (world
//! edits, realm calls, the editor's cell rules, surface marks); stages 13 and 15
//! moved the rest. A block's definitions, rules and timers are Manifold's
//! (`block_rules`): the core keeps a mod's definitions as asset data
//! (`Assets::data`, `asset_ext::AssetData`), a block's as kind data (`UnitExt`) and
//! its timer as handler data (`HandlerSig::ext`, `KindData::load_form`), and asks the
//! dialect what a per-handle unit needs (`Dialect::handle_need`) and what type key a
//! `pub` one has (`handle_key`). The members the checker found by a `guest:` target
//! (the `world` and `world.players` receivers, `spawn`, `draw.text`, gizmo parts)
//! carry a role in the profile's lowering instead (`MemberLowering`'s `steady`,
//! `makes_carrier`, `label` and `part`), and the tags' targets are the dialect's. The
//! run's own handle (`block` in a block's code, `item` in an item's) is the global
//! the unit's kind names as its receiver (`Receiver::Global`), and how long a handle
//! type's value lasts is the profile's (`TypeSurface::lasting`), and what a unique
//! value's count is in (`items` on Manifold) is its layout's `counts` word
//! (`Ty::count_word`, `pieces` when it names none).
//!
//! A call family's handlers (`on request` on Manifold) go by the core's name for
//! them (`call_name`, `TriggerClass::Call`), and a host's view files by the core's
//! (`ViewsIn`, `check_views`, `DataFiles::is_view`), so neither word is left. A
//! team is a group kind the profile declares (`SurfaceProfile::groups`,
//! `Audience::Group`); the checker's messages take its word from there, and the
//! part an audience compiles to is the backend's (`part_suffix`). A realm is a scope
//! word the profile declares (`SurfaceProfile::scopes`, `scope_events`), and which
//! units a realm's data lists is the backend's to read.
//!
//! # Entries that stay in other crates, and why
//!
//! Stage 16 renamed the words the core kept in its saved and built formats: a
//! frame's layout text says `conserved` and `unit`, the reload shape `conserved`,
//! `unit`, `load_form` and `authority`, a host's description `rollback` and
//! `assets_rollback`, the remote part a guest reads a replicated var from
//! `replicated`, and a unique value counts in its layout's word. What is left is the
//! core's own:
//!
//! - `patina-lsp.item`: the Language Server Protocol's `items` field of a completion
//!   list, the protocol's spelling.
//! - `patina-ir.block`: the IR printer's `"block"`, the name of the IR's (and
//!   wasm's) block instruction.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// The core crates the guard reads.
const CRATES: &[&str] = &[
    "patina-syntax",
    "patina-host",
    "patina-sema",
    "patina-ir",
    "patina-wasm",
    "patina-interp",
    "patina-backend",
    "patina-link",
    "patina-db",
    "patina-lsp",
    "patina-cli",
    "patina-toy",
    "patina-net",
];

/// Manifold's words (module docs): kinds, modifiers, sides, receivers and the words
/// of its host forms.
const WORDS: &[&str] = &[
    // Kinds.
    "component",
    "block",
    "item",
    "brush",
    "gizmo",
    "amount",
    // Modifiers and sides.
    "client",
    "predicted",
    "sync",
    "server",
    // Receivers and names its dialect resolves.
    "team",
    "realm",
    // Host forms.
    "spawn",
    "screen",
    "request",
    "loot",
    "analytics",
    // Creatures and their brains (stage 25): a brain, its files' `senses` and
    // `memories`, and the calls a script reads and writes a memory with.
    "creature",
    "brain",
    "sense",
    "memories",
    "recall",
    "remember",
    "forget",
];

/// The nouns of Manifold's game that no message of the core needs (module docs,
/// "Prose"): counted in a string literal's prose under `prose:<word>`.
const PROSE: &[&str] = &[
    "player",
    "arrow",
    "coin",
    "creature",
    "screen",
    "team",
    "realm",
    "brain",
    "loot",
    "inventory",
    "mail",
    "gizmo",
    "brush",
];

/// What a literal that is one of Manifold's host targets counts under.
const TARGET: &str = "guest:";

/// Every core crate.
const ALL: &[&str] = CRATES;

/// Identifiers the core uses in a sense of its own (module docs): the crates where
/// each holds, the identifiers, and why. Not counted.
const CORE_SENSES: &[Sense] = &[
    Sense {
        crates: ALL,
        idents: &["Item", "Sync"],
        why: "Rust's own: `Iterator::Item` and the `Sync` marker trait (and the language \
              server's completion `Item`)",
    },
    Sense {
        crates: ALL,
        idents: &[
            "item",
            "items",
            "Items",
            "KindItem",
            "HostItem",
            "EnumItem",
            "ImportItem",
            "StructItem",
            "TraitItem",
            "ExtendItem",
            "ItemShape",
            "MODIFIED_ITEMS",
            "struct_item",
            "trait_item",
            "enum_item",
            "extend_item",
            "host_item",
            "host_items",
            "kind_item",
            "kind_items",
            "items_of",
            "kind_item_shape",
            "has_items",
            "FileItems",
            "file_items",
            "ItemCx",
            "ItemApi",
            "ItemStep",
            "SurfaceItem",
            "item_sig",
            "item_doc",
        ],
        why: "a declaration of the syntax tree (an item: `struct`, `enum`, `trait`, \
              `extend`, `import`, a host kind's) and the checker's reading of one; a \
              bare `item` or `items` is also an element of a list",
    },
    Sense {
        crates: ALL,
        idents: &[
            "item_ty",
            "ListItem",
            "list_item_ok",
            "list_item_written",
            "expr_list_item",
            "for_items",
            "ForItem",
            "for_item",
            "for_item_tys",
            "for_items_first",
            "item_i",
            "item_j",
            "out_item",
            "bulk_item",
        ],
        why: "an element of a list, or of a loop over one",
    },
    Sense {
        crates: &["patina-link"],
        idents: &["WorldItem"],
        why: "`wit_parser`'s: an item of a WIT world, which the generic backend reads",
    },
    Sense {
        crates: &["patina-lsp", "patina-cli"],
        idents: &["spawn", "spawn_scoped"],
        why: "Rust's own: `std::thread::Builder::spawn` and `spawn_scoped`, the \
              threads the language server and the command line run on",
    },
    Sense {
        crates: &["patina-ir"],
        idents: &["forget"],
        why: "the optimiser's: what it knows of the locals a loop writes, forgotten",
    },
    Sense {
        crates: &["patina-lsp"],
        idents: &["op_item", "items_json"],
        why: "the language server's completion items",
    },
    Sense {
        crates: &[
            "patina-syntax",
            "patina-sema",
            "patina-ir",
            "patina-wasm",
            "patina-interp",
            "patina-link",
        ],
        idents: &[
            "Block",
            "block_",
            "BlockType",
            "block_or_error",
            "members_block",
            "bare_block",
            "then_block",
            "skip_block",
            "ContextBlock",
            "at_context_block",
            "value_block",
            "arm_value_block",
            "defer_blocks",
            "open_block",
            "close_block",
            "sites_in_block",
            "emit_block",
            "clone_block",
            "binary_blocks",
            "end_context_blocks",
        ],
        why: "a block of code: the syntax tree's `{ }` (`ast::Block`, `Else::Block`), a \
              context block (`ContextBlock`, the core's node for any host's), and the \
              IR's and wasm's block instructions",
    },
    Sense {
        crates: &["patina-lsp"],
        idents: &["ContextBlock", "Block"],
        why: "the syntax tree's `{ }` (`SyntaxKind::Block`) and its context block, the \
              core's node for any host's `<word> { }`",
    },
    Sense {
        crates: &["patina-syntax"],
        idents: &["block"],
        why: "a block of code: the parser has no other",
    },
    Sense {
        crates: &["patina-wasm"],
        idents: &[
            "component",
            "wit_component",
            "ComponentEncoder",
            "ComponentSection",
            "embed_component_metadata",
        ],
        why: "a wasm component (the component model), which the core builds for every host",
    },
    Sense {
        crates: &["patina-backend", "patina-link", "patina-db", "patina-toy"],
        idents: &["component", "into_component", "from_component"],
        why: "a wasm component's bytes: what a link writes (`Linked::component`), and \
              the reload shape's custom section read from and written into one",
    },
    Sense {
        crates: &["patina-lsp"],
        idents: &[
            "server",
            "Server",
            "request",
            "Request",
            "INVALID_REQUEST",
            "SERVER_NOT_INITIALIZED",
            "REQUEST_CANCELLED",
        ],
        why: "the language server itself and the requests its client sends (LSP)",
    },
];

/// Manifold's words the core still spells a concept of its own with (module docs):
/// counted apart, under `old:<word>`.
const OLD_NAMES: &[&str] = &["component"];

/// One of [`CORE_SENSES`]: identifiers that are the core's own sense of a word in
/// the crates named, and why.
struct Sense {
    crates: &'static [&'static str],
    idents: &'static [&'static str],
    why: &'static str,
}

/// The count of each word in each crate, as `crate.word`.
type Counts = BTreeMap<String, usize>;

#[test]
fn the_core_names_no_more_of_manifolds_words() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut found = Counts::new();
    for krate in CRATES {
        let mut files = Vec::new();
        rust_files(&root.join(krate).join("src"), &mut files);
        for file in files {
            let text = std::fs::read_to_string(&file).expect("a source file reads");
            for word in words_in(krate, &text) {
                *found.entry(format!("{krate}.{word}")).or_default() += 1;
            }
        }
    }
    let list = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/game_words.allow");
    let allowed = read_list(&std::fs::read_to_string(&list).unwrap_or_default());
    if std::env::var_os("PATINA_REGEN_GAME_WORDS").is_some() {
        let raised: Vec<String> = found
            .iter()
            .filter(|(k, n)| allowed.get(*k).is_none_or(|a| *n > a))
            .map(|(k, n)| format!("{k}: {} -> {n}", allowed.get(k).copied().unwrap_or(0)))
            .collect();
        assert!(
            raised.is_empty() || allowed.is_empty(),
            "the allowlist only shrinks; these would rise:\n{}",
            raised.join("\n")
        );
        std::fs::write(&list, write_list(&found)).expect("the allowlist writes");
        return;
    }
    let mut wrong = String::new();
    for key in found.keys().chain(allowed.keys()) {
        let (n, a) = (
            found.get(key).copied().unwrap_or(0),
            allowed.get(key).copied().unwrap_or(0),
        );
        if n > a {
            let _ = writeln!(
                wrong,
                "{key}: {n} places, {a} allowed: the core names a word of Manifold's it didn't"
            );
        } else if n < a {
            let _ = writeln!(
                wrong,
                "{key}: {n} places, {a} allowed: lower the list (PATINA_REGEN_GAME_WORDS=1)"
            );
        }
    }
    let wrong: String = {
        let mut seen = std::collections::BTreeSet::new();
        wrong
            .lines()
            .filter(|l| seen.insert(*l))
            .map(|l| format!("{l}\n"))
            .collect()
    };
    assert!(wrong.is_empty(), "game words in the core's code:\n{wrong}");
}

/// The rules on small pieces of code.
#[test]
fn what_counts_as_a_word() {
    let found = |code: &str| words_in("patina-sema", code);
    assert_eq!(found(r#"let k = "block";"#), ["block"]);
    assert_eq!(found(r#"let k = "items";"#), ["item"]);
    assert_eq!(found(r#"let t = "guest:spawn";"#), ["guest:"]);
    assert_eq!(
        found(r#"let m = "a block's events";"#),
        Vec::<String>::new()
    );
    assert_eq!(found("fn is_block() {}"), ["block"]);
    assert_eq!(found("struct ThisBlock;"), ["block"]);
    assert_eq!(found("const BLOCK_STATES: u8 = 0;"), ["block"]);
    assert_eq!(
        found("// a block\n/// an item\nlet x = 1;"),
        Vec::<String>::new()
    );
    assert_eq!(
        found("/* a block */ let blockade = 'b';"),
        Vec::<String>::new()
    );
    assert_eq!(found(r##"let r = r#"block"#;"##), ["block"]);
    assert_eq!(found("fn f<'a>(x: &'a str) {}"), Vec::<String>::new());
    // A path into Rust's own libraries is Rust's.
    assert_eq!(found("use std::sync::Mutex;"), Vec::<String>::new());
    assert_eq!(found("use crate::sync::Mutex;"), ["sync"]);
    // The core's own senses don't count; a game sense beside one does.
    assert_eq!(found("fn f(b: ast::Block) {}"), Vec::<String>::new());
    assert_eq!(found("impl Iterator<Item = BlockSig> {}"), ["block"]);
    assert_eq!(found("let x = file_items(item_ty);"), Vec::<String>::new());
    // A sense is the core's only in the crates it is listed for.
    assert_eq!(
        words_in("patina-wasm", "let component = 1;"),
        Vec::<String>::new()
    );
    assert_eq!(
        words_in("patina-sema", "let component = 1;"),
        ["old:component"]
    );
    // An old name counts apart.
    assert_eq!(found("cx.components"), ["old:component"]);
    assert_eq!(found("struct BlockComponent;"), ["block", "old:component"]);
    // A message's prose names none of Manifold's game: in any case, a plural as
    // its word; a placeholder is code.
    assert_eq!(
        found(r#"let m = format!("`{name}` might be a dropped item or an arrow");"#),
        ["prose:arrow"]
    );
    assert_eq!(
        found(r#"let m = "for Players carrying coins";"#),
        ["prose:player", "prose:coin"]
    );
    assert_eq!(
        found(r#"let m = format!("{player} and {{teams}}");"#),
        ["prose:team"]
    );
    assert_eq!(
        found(r#"let m = "an entity without one";"#),
        Vec::<String>::new()
    );
}

/// Each sense says why, names only core crates, and lists an identifier once.
#[test]
fn each_core_sense_says_why() {
    let mut seen = std::collections::BTreeSet::new();
    for s in CORE_SENSES {
        assert!(!s.why.is_empty());
        for k in s.crates {
            assert!(CRATES.contains(k), "{k} is no core crate");
        }
        for id in s.idents {
            for k in s.crates {
                assert!(seen.insert((*k, *id)), "{id} is listed twice for {k}");
            }
            let mut words = Vec::new();
            identifier(id, &mut words);
            assert!(!words.is_empty(), "{id} holds none of Manifold's words");
        }
    }
}

/// Every `.rs` file under `dir`.
fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|e| e == "rs") {
            out.push(p);
        }
    }
}

/// The words of [`WORDS`] (and [`TARGET`]) the code `text` of crate `krate` names,
/// in order: an old name's as `old:<word>`.
fn words_in(krate: &str, text: &str) -> Vec<String> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'/' && b.get(i + 1) == Some(&b'/') {
            i = text[i..].find('\n').map_or(b.len(), |n| i + n);
        } else if c == b'/' && b.get(i + 1) == Some(&b'*') {
            i = text[i + 2..].find("*/").map_or(b.len(), |n| i + 2 + n + 2);
        } else if c == b'r' && matches!(b.get(i + 1), Some(b'"' | b'#')) && raw_start(b, i) {
            let hashes = b[i + 1..].iter().take_while(|&&h| h == b'#').count();
            let open = i + 1 + hashes + 1;
            let close = format!("\"{}", "#".repeat(hashes));
            let end = text[open..].find(&close).map_or(b.len(), |n| open + n);
            literal(&text[open..end], &mut out);
            i = (end + close.len()).min(b.len());
        } else if c == b'"' {
            let mut j = i + 1;
            while j < b.len() && b[j] != b'"' {
                j += if b[j] == b'\\' { 2 } else { 1 };
            }
            literal(&text[i + 1..j.min(b.len())], &mut out);
            i = j + 1;
        } else if c == b'\'' {
            // A char literal ('b', '\n', '\u{1}'); a lifetime ('a) is a word.
            match (b.get(i + 1), b.get(i + 2)) {
                (Some(b'\\'), _) => i = text[i + 2..].find('\'').map_or(b.len(), |n| i + 3 + n),
                (Some(_), Some(b'\'')) => i += 3,
                _ => {
                    i += 1;
                    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                        i += 1;
                    }
                }
            }
        } else if c.is_ascii_alphabetic() || c == b'_' {
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            let id = &text[start..i];
            // A segment of a path into Rust's own libraries (`std::sync`) is Rust's.
            let rusts = ["std::", "core::", "alloc::"]
                .iter()
                .any(|p| text[..start].ends_with(p));
            if !rusts && !core_sense(krate, id) {
                identifier(id, &mut out);
            }
        } else if c.is_ascii_digit() {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out
}

/// Whether the `r` at `i` opens a raw string (not the end of an identifier).
fn raw_start(b: &[u8], i: usize) -> bool {
    let after = &b[i + 1..];
    let hashes = after.iter().take_while(|&&h| h == b'#').count();
    let opens = after.get(hashes) == Some(&b'"');
    let alone = i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_');
    opens && alone
}

/// A string literal's content: the word it is, or a host target, else the nouns
/// of Manifold's game its prose says ([`prose`]).
fn literal(s: &str, out: &mut Vec<String>) {
    if s.starts_with(TARGET) {
        out.push(TARGET.to_string());
    } else if let Some(w) = word(s) {
        out.push(w.to_string());
    } else {
        prose(s, out);
    }
}

/// The words of [`PROSE`] a literal's text says, as `prose:<word>`: its words
/// split at anything not a letter, in any case, a plural as its word. A format
/// string's `{placeholder}` is skipped; `{{` is a brace of the text.
fn prose(s: &str, out: &mut Vec<String>) {
    let mut text = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' if chars.peek() == Some(&'{') => {
                chars.next();
                text.push(' ');
            }
            '{' => {
                for c in chars.by_ref() {
                    if c == '}' {
                        break;
                    }
                }
                text.push(' ');
            }
            c => text.push(c),
        }
    }
    for w in text.split(|c: char| !c.is_ascii_alphabetic()) {
        let w = w.to_ascii_lowercase();
        let said = PROSE
            .iter()
            .find(|p| w == **p || w.strip_suffix('s') == Some(**p));
        if let Some(p) = said {
            out.push(format!("prose:{p}"));
        }
    }
}

/// An identifier's words: split at `_` and at each upper-case letter after a lower
/// one, lowercased.
fn identifier(id: &str, out: &mut Vec<String>) {
    let mut parts: Vec<String> = Vec::new();
    for piece in id.split('_') {
        let mut cur = String::new();
        let mut prev_lower = false;
        for ch in piece.chars() {
            if ch.is_ascii_uppercase() && prev_lower && !cur.is_empty() {
                parts.push(std::mem::take(&mut cur));
            }
            prev_lower = ch.is_ascii_lowercase() || ch.is_ascii_digit();
            cur.push(ch.to_ascii_lowercase());
        }
        if !cur.is_empty() {
            parts.push(cur);
        }
    }
    for p in parts {
        match word(&p) {
            Some(w) if OLD_NAMES.contains(&w) => out.push(format!("old:{w}")),
            Some(w) => out.push(w.to_string()),
            None => {}
        }
    }
}

/// Whether identifier `id` is one of the core's own senses in crate `krate`
/// ([`CORE_SENSES`]).
fn core_sense(krate: &str, id: &str) -> bool {
    CORE_SENSES
        .iter()
        .any(|s| s.crates.contains(&krate) && s.idents.contains(&id))
}

/// The word of [`WORDS`] `s` is, or its plural.
fn word(s: &str) -> Option<&'static str> {
    WORDS
        .iter()
        .copied()
        .find(|w| s == *w || s.strip_suffix('s') == Some(w))
}

/// The allowlist's lines: `crate.word = count`, `#` starting a comment.
fn read_list(text: &str) -> Counts {
    text.lines()
        .map(|l| l.split('#').next().unwrap_or("").trim())
        .filter(|l| !l.is_empty())
        .filter_map(|l| {
            let (k, v) = l.split_once('=')?;
            Some((k.trim().to_string(), v.trim().parse().ok()?))
        })
        .collect()
}

/// The allowlist's text for `counts`.
fn write_list(counts: &Counts) -> String {
    let mut out = String::from(
        "# Manifold's words in the core crates' code, by crate and word: an exact list\n\
         # that only shrinks. Written by `PATINA_REGEN_GAME_WORDS=1 cargo test -p\n\
         # patina-syntax --test game_words`; see that test for what counts.\n",
    );
    let mut last = "";
    for (k, n) in counts {
        let krate = k.split('.').next().unwrap_or("");
        if krate != last {
            let (game, old, prose) = total(counts, krate);
            let _ = writeln!(
                out,
                "\n# {krate}: {game} game words, {old} old names, {prose} in prose"
            );
            last = krate;
        }
        let _ = writeln!(out, "{k} = {n}");
    }
    out
}

/// A crate's counts, every word together: its game words, its old names, then the
/// nouns of Manifold's game its messages say.
fn total(counts: &Counts, krate: &str) -> (usize, usize, usize) {
    let mut out = (0, 0, 0);
    for (k, n) in counts {
        match k.split_once('.') {
            Some((c, w)) if c == krate && w.starts_with("old:") => out.1 += n,
            Some((c, w)) if c == krate && w.starts_with("prose:") => out.2 += n,
            Some((c, _)) if c == krate => out.0 += n,
            _ => {}
        }
    }
    out
}
