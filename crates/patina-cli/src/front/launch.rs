//! Running a host's program in the front-end's place.
//!
//! - Unix: `exec` it, so signals, job control and the exit code are the host's.
//! - Windows: start it on the same console and standard streams, ignore Ctrl+C and
//!   Ctrl+Break in the front-end while it runs (the console sends them to both; the
//!   host decides what they do), wait, and give back its exit code. A `.cmd` or `.bat`
//!   runs through `cmd /c`, its arguments escaped as Rust's `Command` escapes them.

use std::path::Path;
use std::process::Command;

use super::{Failure, Kind};

/// The command that runs `program` with `args`, marked as dispatched: the person
/// typed `patina` (`PATINA_PROGRAM`), and `dispatch` is the chain of hosts this run
/// went through (`PATINA_DISPATCH`).
pub fn command(program: &Path, args: &[String], dispatch: &str) -> Command {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .env("PATINA_PROGRAM", "patina")
        .env("PATINA_DISPATCH", dispatch);
    cmd
}

/// Run `cmd` in the front-end's place: on Unix it never comes back unless the program
/// couldn't start; on Windows, the program's exit code.
pub fn launch(mut cmd: Command, program: &Path) -> Result<i32, Failure> {
    let failed = |e: std::io::Error| {
        Failure::new(
            Kind::Io,
            format!("{} would not start: {e}", program.display()),
        )
    };
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        Err(failed(cmd.exec()))
    }
    #[cfg(not(unix))]
    {
        #[cfg(windows)]
        ignore_ctrl_c();
        let status = cmd.status().map_err(failed)?;
        Ok(status.code().unwrap_or(1))
    }
}

/// Let Ctrl+C and Ctrl+Break reach the host alone: the front-end's handler says each
/// is handled. A handler, not `SetConsoleCtrlHandler(NULL, TRUE)`, whose "ignore" the
/// host would inherit.
#[cfg(windows)]
fn ignore_ctrl_c() {
    use windows_sys::Win32::System::Console::{
        CTRL_BREAK_EVENT, CTRL_C_EVENT, SetConsoleCtrlHandler,
    };
    unsafe extern "system" fn handled(kind: u32) -> windows_sys::core::BOOL {
        (kind == CTRL_C_EVENT || kind == CTRL_BREAK_EVENT).into()
    }
    // SAFETY: `handled` is a plain function that touches nothing, valid for the
    // process's life.
    unsafe {
        SetConsoleCtrlHandler(Some(handled), 1);
    }
}
