//! The toy's ledger (`host.json`'s `guest.ledger`, the WIT's `ledger`): where a
//! mod's stocks are kept, outside any one run, and how a run changes them as a
//! transaction. Each runner answers the ledger's calls from this, so the three keep
//! stocks alike.
//!
//! A cell is named by the mod it is of and the module's own name for it
//! (`Bank.vault`, `bank::Bank.vault` among several mods: [`Ledger::cell`]). A held
//! value is a handle from 1, which lives until the outermost run ends. Each `begin`
//! keeps a copy of the cells and the held values, and `end` either drops it (kept)
//! or puts it back (undone): a toy's ledger is small, and a copy is the plainest
//! undo. A host with a large ledger would keep a journal of changes instead.

use std::collections::BTreeMap;

/// The toy's ledger.
#[derive(Clone, Debug, Default)]
pub struct Ledger {
    /// What each cell holds, by its name; a cell that holds nothing is left out.
    cells: BTreeMap<String, i64>,
    /// What the runs hold, by handle less one: `None` once it is spent.
    held: Vec<Option<i64>>,
    /// What the cells and the held values were at each open `begin`, outermost
    /// first.
    marks: Vec<Mark>,
}

/// The cells and the held values at a `begin`: what an undo puts back.
#[derive(Clone, Debug)]
struct Mark {
    cells: BTreeMap<String, i64>,
    held: Vec<Option<i64>>,
}

/// Why the ledger refuses a change: the run traps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// A held handle it never gave, or one spent: the module's code is wrong.
    Spent(u32),
    /// A total past the largest it counts to, which would lose the rest.
    Full,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::Spent(h) => write!(f, "the held value {h} is spent, or was never given"),
            Refused::Full => write!(
                f,
                "the ledger counts to {} in one place, and this would make more",
                i64::MAX
            ),
        }
    }
}

impl Ledger {
    /// The name the toy keeps mod `prefix`'s cell `cell` under, or in its store the
    /// `saved` var's key `cell`: that alone for a mod that runs alone (`prefix`
    /// empty), else `bank::Bank.vault`. Two mods may name a unit alike.
    pub fn cell(prefix: &str, cell: &str) -> String {
        match prefix {
            "" => cell.to_string(),
            p => format!("{p}::{cell}"),
        }
    }

    /// A run, or a call within one that can fail, starts.
    pub fn begin(&mut self) {
        self.marks.push(Mark {
            cells: self.cells.clone(),
            held: self.held.clone(),
        });
    }

    /// The transaction begun last ends: kept when `keep`, else undone. When the
    /// outermost ends kept and still holds a value, it is undone and the answer is
    /// false: the run would lose the value.
    pub fn end(&mut self, keep: bool) -> bool {
        let Some(Mark { cells, held }) = self.marks.pop() else {
            return true;
        };
        let lost = keep && self.marks.is_empty() && self.held.iter().any(Option::is_some);
        if !keep || lost {
            self.cells = cells;
            self.held = held;
        }
        if self.marks.is_empty() {
            self.held.clear();
        }
        !lost
    }

    /// A run that trapped: everything since the outermost open `begin` undone.
    pub fn abort(&mut self) {
        if let Some(mark) = self.marks.first() {
            self.cells = mark.cells.clone();
        }
        self.marks.clear();
        self.held.clear();
    }

    /// `count` made: its handle.
    pub fn mint(&mut self, count: i64) -> u32 {
        self.hold(count)
    }

    /// `count` taken out of `cell`, held now; none when it holds less.
    pub fn take(&mut self, cell: &str, count: i64) -> Option<u32> {
        let have = self.value(cell);
        if count < 0 || count > have {
            return None;
        }
        self.set(cell, have - count);
        Some(self.hold(count))
    }

    /// `held` put into `cell`.
    pub fn put(&mut self, cell: &str, held: u32) -> Result<(), Refused> {
        let v = self.spend(held)?;
        let have = self.value(cell);
        self.set(cell, have.checked_add(v).ok_or(Refused::Full)?);
        Ok(())
    }

    /// How much `cell` holds.
    pub fn value(&self, cell: &str) -> i64 {
        self.cells.get(cell).copied().unwrap_or(0)
    }

    /// `count` split off `held`, held on its own; none when it holds less.
    pub fn split(&mut self, held: u32, count: i64) -> Result<Option<u32>, Refused> {
        let v = self.held_value(held)?;
        if count < 0 || count > v {
            return Ok(None);
        }
        self.held[held as usize - 1] = Some(v - count);
        Ok(Some(self.hold(count)))
    }

    /// `other` joins `into`.
    pub fn merge(&mut self, into: u32, other: u32) -> Result<(), Refused> {
        let v = self.spend(other)?;
        let w = self.held_value(into)?;
        self.held[into as usize - 1] = Some(w.checked_add(v).ok_or(Refused::Full)?);
        Ok(())
    }

    /// `held` ended.
    pub fn burn(&mut self, held: u32) -> Result<(), Refused> {
        self.spend(held).map(|_| ())
    }

    /// How much `held` is.
    pub fn held_value(&self, held: u32) -> Result<i64, Refused> {
        (held as usize)
            .checked_sub(1)
            .and_then(|i| self.held.get(i).copied().flatten())
            .ok_or(Refused::Spent(held))
    }

    /// The cell `from` and every cell under it (`from/<key>…`) named `to` from now on:
    /// what a swap that renames the var keeping them does ([`patina_link::carry::cell_moves`]).
    pub fn rename(&mut self, from: &str, to: &str) {
        let under = format!("{from}/");
        let moved: Vec<String> = (self.cells.keys())
            .filter(|c| *c == from || c.starts_with(&under))
            .cloned()
            .collect();
        for cell in moved {
            if let Some(v) = self.cells.remove(&cell) {
                self.cells.insert(format!("{to}{}", &cell[from.len()..]), v);
            }
        }
    }

    /// Every cell that holds something, by its name: what a transcript shows.
    pub fn cells(&self) -> BTreeMap<String, i64> {
        self.cells.clone()
    }

    fn hold(&mut self, v: i64) -> u32 {
        self.held.push(Some(v));
        self.held.len() as u32
    }

    fn spend(&mut self, held: u32) -> Result<i64, Refused> {
        let v = self.held_value(held)?;
        self.held[held as usize - 1] = None;
        Ok(v)
    }

    fn set(&mut self, cell: &str, v: i64) {
        if v == 0 {
            self.cells.remove(cell);
        } else {
            self.cells.insert(cell.to_string(), v);
        }
    }
}
