//! The words the core language owns, which no host may declare.
//!
//! A host adds words to Patina through its surface profile (`host.json`'s `surface`):
//! kinds of declaration, modifiers, contexts, triggers. Those words are the host's,
//! and the core must be able to grow without taking one of them from under a host's
//! scripts. So the core owns three lists, and a profile that declares a word on any of
//! them is refused when it is loaded (`patina_host::surface`):
//!
//! - [`KEYWORDS`]: the words that are never a name ([`crate::is_reserved`]).
//! - [`POSITIONAL`]: the core's words that are words only where the grammar expects
//!   them (`every` after `on`, `struct` at the start of an item, `with` after a type),
//!   and names everywhere else.
//! - [`FUTURE`]: words the core may take later. A future word stays a legal name in
//!   scripts until the core takes it, in a new edition (a mod's `edition` key), so the
//!   list costs existing code nothing: it only stops a host from claiming the word.
//!
//! A host reads [`core_list`] to say which list holds a word.

/// The core's keywords: words that never stand as a name or a value. The parser reads
/// them by their spelling, so a host can't declare one.
pub const KEYWORDS: &[&str] = &[
    "break", "continue", "defer", "else", "emit", "event", "fail", "fn", "for", "if", "in", "let",
    "match", "needs", "on", "pub", "return", "try", "var", "wait", "while",
];

/// The core's words by position: each is a word where the grammar or the checker
/// expects it and a name everywhere else (`start f()` starts a task; `start` is a name
/// in `let start = 1`).
pub const POSITIONAL: &[&str] = &[
    "acts",
    "as",
    "at_most",
    "deprecated",
    "div",
    "down_to",
    "enum",
    "every",
    "extend",
    "fails",
    "false",
    "first",
    "host",
    "import",
    "internal",
    "look",
    "mod",
    "none",
    "ref",
    "self",
    "set",
    "start",
    "step",
    "struct",
    "trait",
    "true",
    "type",
    "until",
    "upgrade",
    "was",
    "when",
    "where",
    "with",
];

/// Words the core may take later, which no host may declare.
///
/// The list is short and each word stands for a feature the language has room for and
/// no decision against: constants (`const`, `static`), implementations and trait values
/// (`impl`, `dyn`), macros (`macro`) and generators (`yield`). Words the language has
/// decided against are not on it, so a host may use them: `async` and `await` (a wait is
/// `wait`, and no function is marked), `loop` (decisions, M8: `while` and `for` only) and
/// `use` (imports are `import`, and `use` is a host's event name).
pub const FUTURE: &[&str] = &["const", "dyn", "impl", "macro", "static", "yield"];

/// One of the core's word lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CoreList {
    /// [`KEYWORDS`].
    Keywords,
    /// [`POSITIONAL`].
    Positional,
    /// [`FUTURE`].
    Future,
}

impl CoreList {
    /// How a message names the list.
    pub fn describe(self) -> &'static str {
        match self {
            CoreList::Keywords => "the core's keywords",
            CoreList::Positional => "the core's words by position",
            CoreList::Future => "the core's future words",
        }
    }

    /// The list's words.
    pub fn words(self) -> &'static [&'static str] {
        match self {
            CoreList::Keywords => KEYWORDS,
            CoreList::Positional => POSITIONAL,
            CoreList::Future => FUTURE,
        }
    }
}

/// The core list that holds `word`, if any: a word a host's profile may not declare.
pub fn core_list(word: &str) -> Option<CoreList> {
    [CoreList::Keywords, CoreList::Positional, CoreList::Future]
        .into_iter()
        .find(|l| l.words().contains(&word))
}

#[cfg(test)]
#[path = "../tests/src/words_test.rs"]
mod tests;
