//! Group kinds (`"groups"` in `surface`): asset kinds whose entries are groups of
//! players, each entry keyed like a component, so the component names the group's
//! kind.
//!
//! ```json
//! "groups": {
//!   "crew_kind": { "word": "crew", "files": "crew_kinds" }
//! }
//! ```
//!
//! With that table, a component whose key the data declares as a `crew_kind` entry
//! is a kind of crew. Code names that kind by the component where a value of a host
//! type carried as a `crew_kind` asset is wanted (`player.crew(Watch)`), and
//! `sync(Watch) var` shows a var to the players who share a crew of that kind with
//! the entity's owner (`Audience::Group`). The checker's messages call such a group
//! by `word` and point at `data/<files>/` for its declaration.

use std::collections::BTreeMap;

use serde_json::Value as Json;

/// One group kind: what the checker's messages call a group of it, and where a
/// mod's data declares its kinds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupDecl {
    /// What a group of this kind is called in messages (`"team"` makes "the players
    /// who share its team").
    pub word: String,
    /// The data directory that declares its kinds, under `data/` (`"team_kinds"`).
    pub files: String,
}

/// Read the `groups` table: each asset kind with its [`GroupDecl`].
pub(crate) fn from_json(j: Option<&Json>) -> Result<BTreeMap<String, GroupDecl>, String> {
    let mut out = BTreeMap::new();
    let Some(j) = j.filter(|j| !j.is_null()) else {
        return Ok(out);
    };
    let j = j.as_object().ok_or("surface: `groups` is not an object")?;
    for (kind, g) in j {
        let text = |field: &str| {
            g.get(field)
                .and_then(Json::as_str)
                .map(str::to_string)
                .ok_or_else(|| format!("surface: group kind `{kind}` has no `{field}` text"))
        };
        out.insert(
            kind.clone(),
            GroupDecl {
                word: text("word")?,
                files: text("files")?,
            },
        );
    }
    Ok(out)
}
