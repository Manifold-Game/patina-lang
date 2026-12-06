//! The shape ledger: the persist versions of a mod's releases (decisions O5, D09).
//!
//! A host that keeps a mod's state across releases keeps it in *parts*: named units
//! of saved fields ([`crate::SavedPart`]). Each release that changes a part's saved
//! shape gives it the next version, and the host reads a saved copy by the version it
//! was saved at. The ledger is the record of those versions, one line per part and
//! released version, in the mod's folder (`.patina/shapes.txt`): `patina publish`
//! records a release in it, and every build reads it to declare each part's version.
//!
//! The ledger is host-neutral: a part's id, its shape and its kinds are text it
//! compares. What a kind means is the host's ([`crate::HostBackend::part_kinds`]).

use std::collections::BTreeMap;
use std::fmt::Write as _;

/// How the ledger reads a part's row written before kinds were recorded: the shape
/// column alone says whether it is the part's release, or it never is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KindlessRow {
    /// The row is the part's release when its shape is the part's.
    Adopt,
    /// The row is never the part's release: the compiler that wrote it declared the
    /// part otherwise than this one does (the host says when), so the part is a draft
    /// of its next version.
    Refuse,
}

/// The empty kinds column: a part with no fields.
pub const NO_KINDS: &str = "-";

/// Whether the ledger row id `id` is a host's mark, not a part: a fact a release
/// recorded that every later release keeps to (Manifold's `-patina-run-player`:
/// a release kept the run's player at a paused task's bottom). A mark's id starts
/// with `-`, which no part's does ([`crate::SavedPart::local_id`]).
pub fn is_mark(id: &str) -> bool {
    id.starts_with('-')
}

/// A part's declared kinds as the ledger's one column: each field's kind, `;`
/// between them; [`NO_KINDS`] for a part with no fields. A host spells each kind
/// with no space and no `;`.
pub fn kinds_column(kinds: &[String]) -> String {
    if kinds.is_empty() {
        return NO_KINDS.into();
    }
    kinds.join(";")
}

/// One row of the shape ledger: a version of a part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub version: u16,
    /// The fields by name and type as written: `clicks:int,phase:Phase`.
    pub shape: String,
    /// The fields' declared kinds ([`kinds_column`]); `None` for a row written before
    /// kinds were recorded.
    pub kinds: Option<String>,
}

/// The persist versions of a mod's releases, kept in `.patina/shapes.txt` in the mod's
/// folder: one line per part and released version, `part version shape kinds`. A
/// release whose part's saved shape changed records the next version (O5), and
/// `patina publish` is what records it (D09). A build only reads the ledger: a part
/// whose shape no release has had is a draft of the next version, the same draft
/// however often a session's saves move its shape, and the engine carries a draft's
/// saved copies over by name. The engine refuses a changed shape at an unchanged
/// released version, so the compiler must never get this wrong.
///
/// `shape` is the fields by name and type, as written (`phase:Phase,time_left:time`);
/// `kinds` is what the host is told each field is, in the host's own words
/// (Manifold's: `Enum(waiting|countdown|playing|results);F64`), so adding a case to an
/// enum or a field to a struct is a change though no name is. The version rises when
/// either column changes. The ledger reads both columns as text: what a kind means
/// is the host's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShapeLedger {
    rows: BTreeMap<String, Vec<Row>>,
}

/// Why a ledger's text is not a ledger: the line (from 1) and what is wrong with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LedgerError {
    pub line: usize,
    pub message: String,
}

impl std::fmt::Display for LedgerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.line, self.message)
    }
}

/// What the ledger file says of itself, above its rows.
pub const LEDGER_HEADER: &str = "# Patina's persist versions for this mod's releases, one line per part and released version: part version shape kinds.\n# `patina publish` adds the rows; a build only reads them. Commit this file with the scripts. Do not edit or delete it: saved worlds are read by these versions.\n";

/// A part's persist version as a build declares it (D09): one a release recorded,
/// or a draft of the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Persist {
    pub version: u16,
    /// No release has had this shape: a development build declares the version a
    /// draft, and `patina publish` records it.
    pub draft: bool,
}

impl ShapeLedger {
    /// Read a ledger's text. Anything that is not a row, a comment (`#`) or a blank
    /// line is an error, and so is a version of a part recorded twice with two
    /// shapes, or after a higher one: the ledger is the only record of a mod's
    /// persist versions, so one that cannot be read whole is not guessed at (a file
    /// left with merge markers would otherwise lose rows silently).
    pub fn parse(text: &str) -> Result<Self, LedgerError> {
        let mut rows: BTreeMap<String, Vec<Row>> = BTreeMap::new();
        // Where each row was read, for messages.
        let mut at: BTreeMap<(String, u16), usize> = BTreeMap::new();
        for (i, line) in text.lines().enumerate() {
            let number = i + 1;
            let line = line.trim_end_matches('\r');
            if line.trim().is_empty() || line.starts_with('#') {
                continue;
            }
            let not_a_row = || LedgerError {
                line: number,
                message: format!(
                    "`{line}` is not a row of the shape ledger (`part version shape kinds`): the file holds this mod's persist versions, so fix it by hand or restore it"
                ),
            };
            let fields: Vec<&str> = line.split(' ').collect();
            let (part, version) = match fields.as_slice() {
                [part, version, ..] if fields.len() <= 4 => (*part, *version),
                _ => return Err(not_a_row()),
            };
            let named = !part.is_empty()
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
            let version: u16 = match version.parse() {
                Ok(v) if v >= 1 && named => v,
                _ => return Err(not_a_row()),
            };
            let row = Row {
                version,
                shape: fields.get(2).copied().unwrap_or("").to_string(),
                kinds: fields.get(3).map(|k| k.to_string()),
            };
            let versions = rows.entry(part.to_string()).or_default();
            if let Some(same) = versions.iter_mut().find(|r| r.version == version) {
                // The same row twice (both sides of a merge) is one row; one of the
                // two may be from before kinds were recorded.
                let agree = same.shape == row.shape
                    && (same.kinds == row.kinds || same.kinds.is_none() || row.kinds.is_none());
                if !agree {
                    let first = at[&(part.to_string(), version)];
                    let spell = |r: &Row| match &r.kinds {
                        Some(k) if r.shape == same_shape(&row, same) => {
                            format!("{} {k}", r.shape)
                        }
                        _ => r.shape.clone(),
                    };
                    return Err(LedgerError {
                        line: number,
                        message: format!(
                            "version {version} of `{part}` is recorded twice, as `{}` (line {first}) and as `{}`: two saved shapes cannot share a version, so give one of them the next version by hand",
                            spell(same),
                            spell(&row)
                        ),
                    });
                }
                if same.kinds.is_none() {
                    same.kinds = row.kinds;
                }
                continue;
            }
            if let Some(last) = versions.last()
                && last.version > version
            {
                return Err(LedgerError {
                    line: number,
                    message: format!(
                        "version {version} of `{part}` comes after version {} (line {}): a part's rows go from its oldest version to its newest",
                        last.version,
                        at[&(part.to_string(), last.version)]
                    ),
                });
            }
            at.insert((part.to_string(), version), number);
            versions.push(row);
        }
        Ok(ShapeLedger { rows })
    }

    /// The ledger as its file holds it: [`LEDGER_HEADER`], then the rows.
    pub fn text(&self) -> String {
        let mut out = String::from(LEDGER_HEADER);
        for (part, versions) in &self.rows {
            for row in versions {
                let _ = write!(out, "{part} {} {}", row.version, row.shape);
                if let Some(kinds) = &row.kinds {
                    let _ = write!(out, " {kinds}");
                }
                out.push('\n');
            }
        }
        out
    }

    /// Every part the ledger knows, and every mark ([`is_mark`]).
    pub fn parts(&self) -> Vec<String> {
        self.rows.keys().cloned().collect()
    }

    /// Every version of `part` with its shape, oldest first.
    pub fn rows(&self, part: &str) -> Vec<(u16, String)> {
        self.rows
            .get(part)
            .map(|rows| rows.iter().map(|r| (r.version, r.shape.clone())).collect())
            .unwrap_or_default()
    }

    /// The declared kinds of `part` at `version` ([`kinds_column`]), when its row has
    /// them [O5; versioning-2].
    pub fn kinds_of(&self, part: &str, version: u16) -> Option<&str> {
        self.rows
            .get(part)?
            .iter()
            .find(|r| r.version == version)?
            .kinds
            .as_deref()
    }

    /// The newest row of `part`: the one with its highest version.
    pub fn newest(&self, part: &str) -> Option<&Row> {
        self.rows.get(part)?.last()
    }

    /// The persist version a build declares for `part` with `shape` and `kinds`
    /// (D09): the released one when the part's newest row is this shape, else a
    /// draft one past the part's highest, whatever versions were skipped. Only a
    /// lookup: the ledger is not changed, so every save of a session gives a part
    /// whose shape moves the same draft. A row from before kinds were recorded is
    /// this shape when its fields are ([`KindlessRow::Adopt`]); a host that declared
    /// such a part otherwise then says so with [`ShapeLedger::version_with`].
    ///
    /// An error when the part has had every version there is.
    pub fn version(&self, part: &str, shape: &str, kinds: &str) -> Result<Persist, String> {
        self.version_as(part, shape, kinds, &[])
    }

    /// [`ShapeLedger::version`], with the mod's renamed structs: each struct's name
    /// now and the names it had (`struct Gather: QuestTask was Collect`). A row's
    /// shape spells a struct-typed var's struct by the name it had when the row was
    /// written, so the two shapes are compared with every old name read as the
    /// struct's name now ([`shape_renamed`]): a rename changes no persist version
    /// [Q7]. The kinds column still tells the struct's fields apart.
    pub fn version_as(
        &self,
        part: &str,
        shape: &str,
        kinds: &str,
        renamed: &[(String, Vec<String>)],
    ) -> Result<Persist, String> {
        self.version_with(part, shape, kinds, renamed, KindlessRow::Adopt)
    }

    /// [`ShapeLedger::version_as`], with how a row written before kinds were
    /// recorded reads for this part (`kindless`): a host whose older compiler
    /// declared the part otherwise refuses such a row ([`KindlessRow::Refuse`]), and
    /// the part is a draft of the next version, as any changed kind makes it.
    pub fn version_with(
        &self,
        part: &str,
        shape: &str,
        kinds: &str,
        renamed: &[(String, Vec<String>)],
        kindless: KindlessRow,
    ) -> Result<Persist, String> {
        // Rows are kept in rising order ([`ShapeLedger::parse`] refuses any other).
        let newest = self.newest(part);
        if let Some(row) = newest
            && released_as(row, shape, kinds, renamed, kindless)
        {
            return Ok(Persist {
                version: row.version,
                draft: false,
            });
        }
        let highest = newest.map_or(0, |r| r.version);
        let next = highest.checked_add(1).ok_or_else(|| {
            format!("`{part}` has had {highest} saved shapes, the most a part can have")
        })?;
        Ok(Persist {
            version: next,
            draft: true,
        })
    }

    /// Give the newest row of `part`, when it is `version` and was written before
    /// kinds were recorded, these `kinds` (a session's own reading of it, D09: a
    /// build doesn't write the ledger).
    pub fn adopt_kinds(&mut self, part: &str, version: u16, kinds: &str) {
        if let Some(row) = self.rows.get_mut(part).and_then(|r| r.last_mut())
            && row.version == version
            && row.kinds.is_none()
        {
            row.kinds = Some(kinds.to_string());
        }
    }

    /// Record a release of `part` with `shape` and `kinds` (`patina publish`, D09):
    /// a draft becomes the part's next row, and a row from before kinds were
    /// recorded takes these kinds. The version [`ShapeLedger::version`] gives.
    pub fn record(&mut self, part: &str, shape: &str, kinds: &str) -> Result<u16, String> {
        self.record_as(part, shape, kinds, &[])
    }

    /// [`ShapeLedger::record`], with the mod's renamed structs as
    /// [`ShapeLedger::version_as`] takes them: a part whose shape changed only by a
    /// rename keeps its row, which still spells the struct's old name.
    pub fn record_as(
        &mut self,
        part: &str,
        shape: &str,
        kinds: &str,
        renamed: &[(String, Vec<String>)],
    ) -> Result<u16, String> {
        self.record_with(part, shape, kinds, renamed, KindlessRow::Adopt)
    }

    /// [`ShapeLedger::record_as`] for a part whose rows from before kinds were
    /// recorded read as `kindless` says ([`ShapeLedger::version_with`]).
    pub fn record_with(
        &mut self,
        part: &str,
        shape: &str,
        kinds: &str,
        renamed: &[(String, Vec<String>)],
        kindless: KindlessRow,
    ) -> Result<u16, String> {
        let persist = self.version_with(part, shape, kinds, renamed, kindless)?;
        let versions = self.rows.entry(part.to_string()).or_default();
        if persist.draft {
            versions.push(Row {
                version: persist.version,
                shape: shape.to_string(),
                kinds: Some(kinds.to_string()),
            });
        } else if let Some(row) = versions.last_mut()
            && row.kinds.is_none()
        {
            row.kinds = Some(kinds.to_string());
        }
        Ok(persist.version)
    }
}

/// Whether `row` is the release of a part with `shape` and `kinds`, a struct a
/// row names by an old name being the struct `renamed` names it now.
fn released_as(
    row: &Row,
    shape: &str,
    kinds: &str,
    renamed: &[(String, Vec<String>)],
    kindless: KindlessRow,
) -> bool {
    (row.shape == shape || shape_renamed(&row.shape, renamed) == shape_renamed(shape, renamed))
        && match &row.kinds {
            Some(k) => k == kinds,
            None => kindless == KindlessRow::Adopt,
        }
}

/// A ledger's shape (`last:Collect?,done:[int:Collect]`) with every struct an old name
/// names (`renamed`: each struct's name now and the names it had, `was`) named as it
/// is now. A type's name is capitalized and a var's is not, so a word of the shape
/// that is an old name is a struct's [Q7].
pub fn shape_renamed(shape: &str, renamed: &[(String, Vec<String>)]) -> String {
    if renamed.is_empty() {
        return shape.to_string();
    }
    let now = |word: &str| {
        renamed
            .iter()
            .find(|(_, olds)| olds.iter().any(|o| o == word))
            .map(|(name, _)| name.as_str())
    };
    let mut out = String::with_capacity(shape.len());
    let mut word = String::new();
    for c in shape.chars().chain(std::iter::once(' ')) {
        if c.is_ascii_alphanumeric() || c == '_' {
            word.push(c);
            continue;
        }
        if !word.is_empty() {
            out.push_str(now(&word).unwrap_or(&word));
            word.clear();
        }
        out.push(c);
    }
    // The space that ended the last word.
    out.pop();
    out
}

/// The shape two rows of one version share, if they do (for a message that shows
/// their kinds only when the shapes cannot tell them apart).
fn same_shape<'r>(a: &'r Row, b: &Row) -> &'r str {
    if a.shape == b.shape { &a.shape } else { "" }
}

#[cfg(test)]
#[path = "../tests/src/ledger_test.rs"]
mod tests;
