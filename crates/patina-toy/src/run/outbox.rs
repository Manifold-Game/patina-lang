//! What a run sends past its own mod, kept until the outermost run ends.
//!
//! A mod's code never reaches another mod's inside the run that sends to it: an
//! event other mods hear (`mods.raise`), and the answer to another mod's paused
//! call (`tasks.send`), wait in the toy's [`Outbox`] until the run that sent them,
//! and every call it made, has returned. Then the toy hands each on
//! in the order it was sent, each delivery a run of its own; what those runs send
//! joins the back of the queue. A run that faults keeps nothing, so what it sent is
//! dropped with it. Every runner hands things on this way, so the three agree.

use std::collections::VecDeque;

/// One thing a run sent, for the toy to hand on once the outermost run ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sent {
    /// An event other mods may hear (`mods.raise`): the mod that raised it (its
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
}

impl Outbox {
    /// `s` joins the back of the queue.
    pub fn send(&mut self, s: Sent) {
        self.sent.push_back(s);
    }

    /// The oldest thing sent, taken off the queue.
    pub fn take_next(&mut self) -> Option<Sent> {
        self.sent.pop_front()
    }

    /// How much is waiting to be handed on.
    pub fn len(&self) -> usize {
        self.sent.len()
    }

    /// Whether nothing is waiting.
    pub fn is_empty(&self) -> bool {
        self.sent.is_empty()
    }

    /// What was sent after the queue held `len` dropped: the transaction that sent
    /// it was undone.
    pub fn truncate(&mut self, len: usize) {
        self.sent.truncate(len);
    }

    /// Everything sent dropped: the run that sent it faulted.
    pub fn drop_all(&mut self) {
        self.sent.clear();
    }
}
