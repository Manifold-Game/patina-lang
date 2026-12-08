//! Paused calls that wait for an event, in a [`World`]: what a task waits for,
//! and the event that woke it, as the generic backend keeps them
//! (`patina_link::generic::paused`).
//!
//! A pause lists the keys of the events it waits for (`patina.task.on_event`).
//! When the task is kept, it keeps the list and how long the world's log was when
//! it paused. [`World::deliver`] hands an event's values (their wire bytes) to each
//! task that waits for its key, paused before the event, and not woken yet: the task
//! is due at the next resume, where the wait takes the event
//! (`patina.task.take_event`) and reads its values with the event's decoder.
//!
//! A pause may wait for an answer another run sends the same way
//! (`patina.task.on_signal`, `patina.task.take_signal`): a call of another mod's
//! function that waits. An answer's key has the top bit set; an event's is kept
//! less it, so the two never meet ([`World::deliver_answer`]).

use crate::world::{Stub, Task, World};
use crate::{Memory, Trap, Val};

/// What a task waits for of events, and the event that woke it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskEvents {
    /// The keys of the events its pause waits for.
    pub waits: Vec<i64>,
    /// The event that woke it: its key and its values' wire bytes.
    pub woke: Option<(i64, Vec<u8>)>,
    /// How long the world's log was when it paused: events from there on came
    /// after its wait began.
    pub from: usize,
}

/// The most events one pause waits for, as the generic backend keeps them.
const MOST: usize = 16;

impl Stub<'_> {
    /// `on_event(entity, key)`: the pause also waits for the event of that key.
    pub(crate) fn on_event(&mut self, key: i64) -> Result<(), Trap> {
        self.on_key(event_key(key))
    }

    /// `on_signal(key)`: the pause also waits for the answer of that key.
    pub(crate) fn on_signal(&mut self, key: i64) -> Result<(), Trap> {
        self.on_key(key)
    }

    /// The pause waits for `key`, as it is kept, too.
    fn on_key(&mut self, key: i64) -> Result<(), Trap> {
        if self.waiting.len() >= MOST {
            return Err(Trap::Host(
                "a paused call waits for more than 16 events".into(),
            ));
        }
        self.waiting.push(key);
        Ok(())
    }

    /// `take_event(key, id) -> (taken, ptr, len)`.
    pub(crate) fn take_event(&mut self, key: i64) -> Vec<Val> {
        self.take_key(event_key(key))
    }

    /// `take_signal(key) -> (taken, ptr, len)`.
    pub(crate) fn take_signal(&mut self, key: i64) -> Vec<Val> {
        self.take_key(key)
    }

    /// Whether this resume came of `key`, as it is kept: taken, its bytes.
    fn take_key(&mut self, key: i64) -> Vec<Val> {
        match self.woke {
            Some((k, p, n)) if k == key && k != 0 => {
                self.woke = None;
                vec![Val::I32(1), Val::I32(p as i32), Val::I32(n as i32)]
            }
            _ => vec![Val::I32(0), Val::I32(0), Val::I32(0)],
        }
    }

    /// A task's resume begins: the event that woke it, its bytes put in memory for
    /// the wait to take, and a pause that waits for none yet.
    pub(crate) fn begin_events(&mut self, mem: &mut Memory, task: &mut Task) -> Result<(), Trap> {
        self.waiting.clear();
        self.woke = None;
        if let Some((key, bytes)) = task.events.woke.take() {
            let p = self.alloc(mem, bytes.len() as u32 + 8, 8);
            mem.write(p, &bytes)?;
            self.woke = Some((key, p, bytes.len() as u32));
        }
        Ok(())
    }

    /// A task paused again: what its pause waits for, from now.
    pub(crate) fn keep_events(&mut self, task: &mut Task) {
        task.events.waits = std::mem::take(&mut self.waiting);
        task.events.from = self.log.len();
    }
}

/// An event's key as a pause keeps it: less its top bit, which an answer's has.
fn event_key(key: i64) -> i64 {
    key & i64::MAX
}

impl World<'_> {
    /// The event of `key`, logged at `at` (the log's length when it was raised or
    /// fired), with its values' wire bytes: each task that waits for it, paused
    /// before it and not yet woken, is woken by it and due at the next resume.
    pub fn deliver(&mut self, key: i64, at: usize, bytes: &[u8]) {
        self.wake_on(event_key(key), at, bytes);
    }

    /// The answer of `key` (its top bit set) that another run sent, its result's
    /// wire bytes: the task that waits for it is woken by it and due at the next
    /// resume.
    pub fn deliver_answer(&mut self, key: i64, bytes: &[u8]) {
        self.wake_on(key, usize::MAX, bytes);
    }

    /// Whether a kept task waits for `key`, an answer's: what a host hands it to.
    pub fn waits_for_answer(&self, key: i64) -> bool {
        self.tasks.iter().any(|t| t.events.waits.contains(&key))
    }

    /// Each task that waits for `key` (as kept), paused at or before `at` and not
    /// yet woken, woken with `bytes`.
    fn wake_on(&mut self, key: i64, at: usize, bytes: &[u8]) {
        for t in &mut self.tasks {
            let e = &mut t.events;
            if e.woke.is_none() && e.from <= at && e.waits.contains(&key) {
                e.woke = Some((key, bytes.to_vec()));
                e.waits.clear();
            }
        }
    }

    /// How long the log is: where an event raised now stands
    /// ([`World::deliver`]'s `at`).
    pub fn log_len(&self) -> usize {
        self.m.host.log.len()
    }

    /// `bytes` put in the world's heap: where they are. What a host hands a body
    /// (an event's text) goes there.
    pub fn put(&mut self, bytes: &[u8]) -> Result<u32, Trap> {
        let p = self
            .m
            .host
            .alloc(&mut self.m.mem, bytes.len() as u32 + 8, 8);
        self.m.mem.write(p, bytes)?;
        Ok(p)
    }
}
