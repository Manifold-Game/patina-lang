//! What an editor reads of a host's data files: the strings in them that name the
//! mod's components and state, so that a rename follows into them and a definition
//! is found from them ([`crate::HostBackend::data_files`]).

use patina_syntax::TextRange;

/// A string a data file writes, and where: the text it stands for and its byte
/// range in the file. A string written with escapes is not its text at that range,
/// so an editor that compares the two leaves it alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    /// What the string says (a key's text, or a field's name).
    pub text: String,
    /// Where it starts in the file: for a quoted string, inside its quotes.
    pub start: usize,
    /// Where it ends.
    pub end: usize,
}

/// How a host's data files name the mod's components and state. The language
/// server reads a mod's view files (files that show the mod's state and bind to
/// it: Manifold's screens) and archetype files through it; a host without such
/// files has none ([`crate::HostBackend::data_files`]).
pub trait DataFiles {
    /// Whether the file at `rel` (a path in the mod) is one of the host's view
    /// files. None is, unless the host says so.
    fn is_view(&self, rel: &str) -> bool {
        let _ = rel;
        false
    }

    /// Each path a view file `text` binds to the mod's state
    /// (`game:score.points`, `all(game:score, by: points)`), with where it is.
    fn view_bindings(&self, text: &str) -> Vec<(String, TextRange)>;

    /// The component a view file `text` shows the state of, when it names one
    /// (Manifold's block screens), with where it is.
    fn view_subject(&self, text: &str) -> Option<(String, TextRange)>;

    /// Each component key an archetype file `text` writes: a map's key or a
    /// patch's path (`game:magpie--settings`).
    fn archetype_keys(&self, text: &str) -> Vec<Written>;

    /// Each field an archetype file `text` sets in a component's value, with the
    /// key of the part it sets it in (`"game:sign--public": (label: …)`).
    fn archetype_fields(&self, text: &str) -> Vec<(String, Written)>;
}
