//! One case at a time, on a worker thread with the compiler's stack
//! (`patina_syntax::COMPILER_STACK`, what every host gives it) and a deadline.
//!
//! - **Panics** are caught, and so are panics the code under test catches itself (the
//!   language server answers a request that panicked with an error, and a hover that
//!   panicked with nothing): a panic hook records every panic on a worker thread.
//! - **Hangs**: a case that runs past its deadline is a failure; its thread is left to
//!   itself and a fresh worker takes the next case.
//! - **Stack overflows** end the process, which no test can catch: before each case
//!   its input is written to `target/fuzz/last-<test>.pta`, so the input that killed
//!   the run is on disk.
//!
//! [`minimise`] shrinks a failing input while it still fails the same way.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::Once;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

/// How a case failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// A panic: its message and where it was raised.
    Panic { message: String, location: String },
    /// It ran past its deadline.
    Hang,
    /// It finished, and broke a property the test checks (the tree's text is not the
    /// file's, the formatter refused, two runs disagree…).
    Wrong(String),
}

impl Failure {
    /// What two failures share when they are the same bug: where the panic was
    /// raised, or the property's name (a `Wrong` message's text before its first `:`).
    pub fn signature(&self) -> String {
        match self {
            Failure::Panic { location, .. } => format!("panic at {location}"),
            Failure::Hang => "hang".into(),
            Failure::Wrong(m) => format!("wrong: {}", m.split(':').next().unwrap_or(m)),
        }
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failure::Panic { message, location } => write!(f, "panicked at {location}: {message}"),
            Failure::Hang => write!(f, "did not finish before its deadline"),
            Failure::Wrong(m) => write!(f, "{m}"),
        }
    }
}

thread_local! {
    static IN_WORKER: Cell<bool> = const { Cell::new(false) };
    static CAUGHT: RefCell<Vec<Failure>> = const { RefCell::new(Vec::new()) };
}

/// Record panics on worker threads instead of printing them; every other thread's
/// panic (a test's own assertion) prints as usual.
fn install_hook() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let default = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if IN_WORKER.with(Cell::get) {
                let message = info
                    .payload()
                    .downcast_ref::<&str>()
                    .map(|s| s.to_string())
                    .or_else(|| info.payload().downcast_ref::<String>().cloned())
                    .unwrap_or_else(|| "a panic".into());
                let location = info
                    .location()
                    .map(|l| format!("{}:{}", l.file().replace('\\', "/"), l.line()))
                    .unwrap_or_default();
                CAUGHT.with(|c| c.borrow_mut().push(Failure::Panic { message, location }));
            } else {
                default(info);
            }
        }));
    });
}

type Job = Box<dyn FnOnce() -> Result<(), String> + Send>;

/// A thread that runs jobs one at a time.
struct Thread {
    jobs: Sender<Job>,
    done: Receiver<Option<Failure>>,
}

fn spawn() -> Thread {
    let (jobs, rx) = channel::<Job>();
    let (tx, done) = channel();
    std::thread::Builder::new()
        .name("patina-fuzz".into())
        .stack_size(patina_syntax::COMPILER_STACK)
        .spawn(move || {
            IN_WORKER.with(|w| w.set(true));
            for job in rx {
                CAUGHT.with(|c| c.borrow_mut().clear());
                let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
                let caught = CAUGHT.with(|c| c.borrow_mut().drain(..).next());
                let failure = match out {
                    // A panic swallowed by the code under test is still one.
                    Ok(Ok(())) => caught,
                    Ok(Err(why)) => Some(caught.unwrap_or(Failure::Wrong(why))),
                    Err(_) => Some(caught.unwrap_or(Failure::Panic {
                        message: "a panic".into(),
                        location: String::new(),
                    })),
                };
                if tx.send(failure).is_err() {
                    break;
                }
            }
        })
        .expect("a worker thread");
    Thread { jobs, done }
}

/// Runs cases one at a time, each with a deadline.
pub struct Worker {
    thread: Thread,
    deadline: Duration,
    last: PathBuf,
}

impl Worker {
    /// A worker for test `name` (its last input goes to `target/fuzz/last-<name>.pta`),
    /// giving each case `deadline`.
    pub fn new(name: &str, deadline: Duration) -> Worker {
        install_hook();
        let dir = crate::root().join("target").join("fuzz");
        let _ = std::fs::create_dir_all(&dir);
        Worker {
            thread: spawn(),
            deadline,
            last: dir.join(format!("last-{name}.pta")),
        }
    }

    /// Run `job` on `input` (written down first, in case it kills the process).
    pub fn run(
        &mut self,
        input: &str,
        job: impl FnOnce() -> Result<(), String> + Send + 'static,
    ) -> Option<Failure> {
        let _ = std::fs::write(&self.last, input);
        self.run_quiet(job)
    }

    /// [`Self::run`] without writing the input down (minimising).
    pub fn run_quiet(
        &mut self,
        job: impl FnOnce() -> Result<(), String> + Send + 'static,
    ) -> Option<Failure> {
        if self.thread.jobs.send(Box::new(job)).is_err() {
            self.thread = spawn();
            return Some(Failure::Wrong("the worker thread died".into()));
        }
        match self.thread.done.recv_timeout(self.deadline) {
            Ok(f) => f,
            Err(RecvTimeoutError::Timeout) => {
                // Leave the stuck thread; the next case gets a fresh one.
                self.thread = spawn();
                Some(Failure::Hang)
            }
            Err(RecvTimeoutError::Disconnected) => {
                self.thread = spawn();
                Some(Failure::Wrong("the worker thread died".into()))
            }
        }
    }
}

/// `input` made as small as it can be while `fails` still says it fails the same
/// way: whole lines taken out, then tokens, then characters (delta debugging, one
/// piece at a time, at most `budget` tries).
pub fn minimise(input: &str, budget: usize, mut fails: impl FnMut(&str) -> bool) -> String {
    let mut tries = 0usize;
    let mut best = input.to_string();
    let pieces_of = |s: &str, level: u8| -> Vec<String> {
        match level {
            0 => s.split_inclusive('\n').map(str::to_string).collect(),
            1 => patina_syntax::lex::lex(s)
                .into_iter()
                .map(|t| t.text)
                .collect(),
            _ => s.chars().map(String::from).collect(),
        }
    };
    for level in 0..3u8 {
        let mut pieces = pieces_of(&best, level);
        if level == 2 && pieces.len() > 4000 {
            break;
        }
        // Chunks from half the pieces down to one.
        let mut chunk = (pieces.len() / 2).max(1);
        loop {
            let mut i = 0;
            let mut changed = false;
            while i < pieces.len() {
                if tries >= budget {
                    return best;
                }
                let end = (i + chunk).min(pieces.len());
                let candidate: String = pieces[..i].concat() + &pieces[end..].concat();
                tries += 1;
                if candidate.len() < best.len() && fails(&candidate) {
                    pieces.drain(i..end);
                    best = candidate;
                    changed = true;
                } else {
                    i += chunk;
                }
            }
            if chunk == 1 && !changed {
                break;
            }
            if !changed {
                chunk = (chunk / 2).max(1);
            }
        }
    }
    best
}
