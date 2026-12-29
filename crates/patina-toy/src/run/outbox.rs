//! What a run sends to be heard after it, kept until the outermost run ends.
//!
//! A mod's code never runs another run's inside its own: an event a handler hears,
//! its own mod's or another's (`mods.raise`), and the answer to another mod's paused
//! call (`tasks.send`), wait in the toy's [`Outbox`] until the run that sent them,
//! and every call it made, has returned. Then the toy hands each on
//! in the order it was sent, an event to each handler that hears it, each delivery a
//! run of its own; what those runs send joins the back of the queue. A run that faults
//! keeps nothing, so what it sent is dropped with it, and nothing else is: what sent
//! it is kept, and the rest is still handed on. Every runner hands things on this way,
//! so the three agree.

use std::collections::VecDeque;

/// One thing a run sent, for the toy to hand on once the outermost run ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sent {
    /// An event handlers hear (`mods.raise`): the mod that raised it (its
    /// index among the mods running together), the event's id, the handle it is
    /// about, and its values' bytes (patina-wire 1).
    Raised {
        /// The raising mod's index.
        from: usize,
        /// The event's id (`<mod>::<Actor>.<event>`, hashed).
        event: u64,
        /// The handle it is about: the toy's one spot, 0.
        handle: u64,
        /// Its values' wire bytes.
        payload: Vec<u8>,
    },
    /// An answer to a paused call (`tasks.send`): the key it is sent on, which the
    /// mod whose call waits listens for, and the result's wire bytes.
    Answer {
        /// The key: the top bit set.
        key: u64,
        /// The result's wire bytes.
        payload: Vec<u8>,
    },
}

/// What the runs sent, in order, until the toy hands it on.
#[derive(Clone, Debug, Default)]
pub struct Outbox {
    sent: VecDeque<Sent>,
    /// How much was handed on since the queue was last empty.
    handed: usize,
    /// Where and why each delivery that faulted did, until the runner takes them.
    faults: Vec<String>,
}

/// How much one run's events may lead to: two handlers that raise each other's events
/// never end, and each run of theirs does, so nothing else stops them.
pub const MOST_HANDED: usize = 100_000;
/// Why the toy stopped handing events on.
pub const ENDLESS: &str = "the events a run raised led to a hundred thousand more: do two \
                           handlers raise each other's events without end?";

impl Outbox {
    /// `s` joins the back of the queue.
    pub fn send(&mut self, s: Sent) {
        self.sent.push_back(s);
    }

    /// The oldest thing sent, taken off the queue. After [`MOST_HANDED`] without the
    /// queue being empty, the rest is dropped, and that is a fault ([`ENDLESS`]).
    pub fn take_next(&mut self) -> Option<Sent> {
        if self.handed >= MOST_HANDED && !self.sent.is_empty() {
            self.sent.clear();
            self.faults.push(ENDLESS.into());
        }
        let next = self.sent.pop_front();
        self.handed = next.as_ref().map_or(0, |_| self.handed + 1);
        next
    }

    /// The run of `by` (a handler's name), started to hand something on, faulted:
    /// `why`, when the mod said.
    pub fn faulted(&mut self, by: &str, why: Option<String>) {
        self.faults.push(match why {
            Some(why) => format!("{by}: {why}"),
            None => by.to_string(),
        });
    }

    /// The deliveries that faulted since the last call, in order.
    pub fn take_faults(&mut self) -> Vec<String> {
        std::mem::take(&mut self.faults)
    }

    /// How much is waiting to be handed on.
    pub fn len(&self) -> usize {
        self.sent.len()
    }

    /// Whether nothing is waiting.
    pub fn is_empty(&self) -> bool {
        self.sent.is_empty()
    }

    /// What was sent after the queue held `len` dropped: the run or the transaction
    /// that sent it was undone.
    pub fn truncate(&mut self, len: usize) {
        self.sent.truncate(len);
    }
}
