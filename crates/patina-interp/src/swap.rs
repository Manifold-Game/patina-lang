//! A world taking over from a world of another build of its mod, as a host swaps a
//! running mod's code: the paused calls the new build can resume, and the count
//! its task ids go on from. Its vars are the host's to carry
//! (`patina_link::carry` says how), through [`World::var`] and [`World::set_var`].

use crate::world::{FrameRec, World};

impl World<'_> {
    /// Whether this build has frame `f`'s wait site, its layout the same: a frame
    /// saved by another build resumes only where this one has its site (M4).
    pub fn knows(&self, f: &FrameRec) -> bool {
        self.mod_.bodies.iter().any(|b| {
            b.lowered
                .sites_wait
                .iter()
                .any(|w| (w.function, w.site, w.layout) == (f.function, f.site, f.layout))
        })
    }

    /// `old`'s paused calls taken over: those whose every frame this build knows
    /// ([`World::knows`]), the rest dropped (M4), as the generic backend drops them
    /// when it reads a task section. Task ids go on from `old`'s. What waits for an
    /// event waits for the ones from now. How many were dropped.
    pub fn take_tasks(&mut self, old: &mut World<'_>) -> usize {
        self.m.host.next_task = old.m.host.next_task;
        let (mut keep, dropped): (Vec<_>, Vec<_>) = std::mem::take(&mut old.tasks)
            .into_iter()
            .partition(|t| t.stack.iter().all(|f| self.knows(f)));
        for t in &mut keep {
            t.events.from = 0;
        }
        self.tasks = keep;
        dropped.len()
    }
}
