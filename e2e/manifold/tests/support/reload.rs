//! Whether this server took a save, read from this server alone.
//!
//! The engine's code watch is a thread the file system wakes when a mod folder's
//! files change; it hands the tick thread the folders that changed; the tick thread reloads them
//! between two ticks. A test that waits for that by reading the process's log reads a
//! log every server of the test binary writes to, and a test that ticks while it
//! waits lets an unknown stretch of game time pass. So (and a refusal's words come
//! from the test's own client, [`refusal_words`]):
//!
//! 1. [`staged`] waits, **without a tick**, until the tick thread holds the saved
//!    folder (`manifold_server::code_watch::StagedCodeReloads`, which the engine
//!    publishes for this: its own `shutdown_defers_code_reload` test waits the same
//!    way).
//! 2. The caller's one step runs the reload (it happens before that step's tick).
//! 3. The outcome is this server's own state: its code for the mod is new
//!    ([`Answer::Reloaded`]) or it is the code it had ([`Answer::Refused`]).
//!
//! Exactly one tick of game time passes across a reload, however loaded the machine.

use std::sync::Arc;
use std::time::{Duration, Instant};

use manifold_mod_test::{Client, CodeReloadFrame, Presser, Server};
use manifold_server::code_watch::StagedCodeReloads;
use manifold_wasm_host_core::script_host::ScriptRegistry;

/// What the engine did with a save.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// It runs the new code.
    Reloaded,
    /// It keeps the code it had (the edit needs a restart, or the new code did not
    /// load).
    Refused,
}

/// How long a wait may take in wall time before the test gives up: a backstop for a
/// hang, never what ends a wait.
const BACKSTOP: Duration = Duration::from_secs(120);

/// A value that changes exactly when this server's code of `mod_id` does: the
/// address of the declarations its running instance was loaded with, which a
/// committed reload replaces (`manifold_host_core::code_reload`, `set_registry`) and
/// a refused one leaves.
pub fn code_of(server: &mut Server, mod_id: &str) -> usize {
    let mod_id = mod_id.to_string();
    server
        .read_world(move |world| {
            world
                .resource::<ScriptRegistry>()
                .mods
                .iter()
                .find(|m| m.mod_id == mod_id)
                .map(|m| Arc::as_ptr(&m.decls) as usize)
                .unwrap_or_else(|| panic!("`{mod_id}` runs no script code on this server"))
        })
        .unwrap()
}

fn staged_now(server: &mut Server) -> usize {
    server
        .read_world(|world| world.resource::<StagedCodeReloads>().0)
        .unwrap()
}

/// Wait, without a tick, until this server's tick thread holds a saved folder. How
/// long it took, to the millisecond (the file system wakes the watch, which waits
/// for the save's files to be still).
pub fn staged(server: &mut Server) -> Duration {
    let started = Instant::now();
    while staged_now(server) == 0 {
        assert!(
            started.elapsed() < BACKSTOP,
            "the engine's code watch never saw the save: {:#?}",
            server.warnings()
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    started.elapsed()
}

/// The engine's answer to the save just made: wait until it is staged, run `step`
/// (the caller's one tick, with its clients), and read what this server did. Returns
/// the answer and how long the watch took to see the save.
pub fn answer(
    server: &mut Server,
    mod_id: &str,
    step: impl FnOnce(&mut Server),
) -> (Answer, Duration) {
    let took = staged(server);
    let before = code_of(server, mod_id);
    step(server);
    assert_eq!(
        staged_now(server),
        0,
        "the step took the staged save (a stopping server would not)"
    );
    let answer = if code_of(server, mod_id) == before {
        Answer::Refused
    } else {
        Answer::Reloaded
    };
    (answer, took)
}

/// The save just made reloads on this server, in one plain step.
pub fn reloaded(server: &mut Server, mod_id: &str) -> Duration {
    let (answer, took) = answer(server, mod_id, |s| {
        s.step(1).unwrap();
    });
    assert_eq!(
        answer,
        Answer::Reloaded,
        "the engine reloads the save: {:#?}",
        server.warnings()
    );
    took
}

/// The save just made reloads on this server, in one step with `clients`.
pub fn reloaded_with(server: &mut Server, clients: &mut [&mut Client], mod_id: &str) -> Duration {
    let (answer, took) = answer(server, mod_id, |s| {
        s.step_with(clients, 1).unwrap();
    });
    assert_eq!(
        answer,
        Answer::Reloaded,
        "the engine reloads the save: {:#?}",
        server.warnings()
    );
    took
}

/// The save just made is refused by this server, in one step with `clients`: it
/// keeps the code it had.
pub fn refused_with(server: &mut Server, clients: &mut [&mut Client], mod_id: &str) {
    let (answer, _) = answer(server, mod_id, |s| {
        s.step_with(clients, 1).unwrap();
    });
    assert_eq!(answer, Answer::Refused, "the engine refuses the save");
}

/// Step until `client` has been told of `n` reloads of `mod_id` in all, and give the
/// last one's frame. The server has reloaded already ([`reloaded_with`]); this waits
/// for the message to cross the link, a tick at a time.
pub fn frame(
    server: &mut Server,
    client: &mut Client,
    mod_id: &str,
    n: usize,
    mut before_step: impl FnMut(&mut Server),
) -> CodeReloadFrame {
    let started = Instant::now();
    loop {
        let told: Vec<&CodeReloadFrame> = client
            .code_reloads()
            .iter()
            .filter(|r| r.mod_id == mod_id)
            .collect();
        assert!(
            told.len() <= n,
            "{n} reload(s) of `{mod_id}`, not more: {told:#?}"
        );
        if told.len() == n {
            return told[n - 1].clone();
        }
        assert!(
            started.elapsed() < BACKSTOP,
            "the client was never told of reload {n} of `{mod_id}`"
        );
        before_step(server);
        server.step_with(&mut [client], 1).unwrap();
    }
}

/// The save just made reloads on this server and on `presser`'s own machine: one
/// step for the server's reload, then steps until the presser's client instance has
/// swapped (the message waits out its latency). Gives the wall time from the call to
/// the swap. `others` are the plain clients stepped with it.
pub fn reloaded_on_presser(
    server: &mut Server,
    presser: &mut Presser,
    others: &mut [&mut Client],
    mod_id: &str,
) -> Duration {
    let started = Instant::now();
    let had = presser.code_reloads().len();
    let (answer, _) = answer(server, mod_id, |s| {
        s.step_with_pressers(others, &mut [presser], 1).unwrap();
    });
    assert_eq!(
        answer,
        Answer::Reloaded,
        "the engine reloads the save: {:#?}",
        server.warnings()
    );
    while presser.code_reloads().len() == had {
        assert!(
            started.elapsed() < BACKSTOP,
            "the presser's own code never reloaded"
        );
        server
            .step_with_pressers(others, &mut [presser], 1)
            .unwrap();
    }
    let (id, outcome) = &presser.code_reloads()[had];
    assert_eq!(id, mod_id);
    assert!(
        outcome.is_ok(),
        "the presser's instance swapped: {outcome:?}"
    );
    started.elapsed()
}

/// Every reload of this server that changed a component's layout, oldest first: the
/// mod, its code generation after the reload, and what its clients are sent to move
/// their copies (`manifold_host_core::code_reload::CodeReloadHistory`).
pub fn history(server: &mut Server) -> Vec<(String, u32, Vec<u8>)> {
    use manifold_host_core::code_reload::CodeReloadHistory;
    server
        .read_world(|world| {
            if world.contains_resource::<CodeReloadHistory>() {
                world.resource::<CodeReloadHistory>().changes.clone()
            } else {
                Vec::new()
            }
        })
        .unwrap()
}

/// The engine's words for refusing a save, as this server told `client`: the
/// reason of the last console line `engine.code_watch.refused` the client holds.
///
/// A client hears only its own server, so this reads no log (the process's log is
/// every server's of the test binary, and names none). The line is sent in the
/// step that refused the save ([`refused_with`], which steps with the client).
pub fn refusal_words(client: &Client) -> String {
    client
        .console()
        .iter()
        .rev()
        .find(|line| line.key == "engine.code_watch.refused")
        .and_then(|line| line.arg("reason"))
        .unwrap_or_else(|| {
            panic!(
                "no refused save among the client's console lines: {:#?}",
                client.console()
            )
        })
        .to_string()
}
