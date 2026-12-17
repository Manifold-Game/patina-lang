//! What a host's program says of itself (`patina-<id> --describe`), and the cache that
//! keeps each answer until the program changes.
//!
//! The cache is `hosts.json` in the front-end's cache folder: each program by its path,
//! with the size and modified time it had when it answered. A rebuilt program has a
//! new size or time, so it is asked again; one that didn't change isn't, so a command
//! starts one program, not two.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, UNIX_EPOCH};

use serde_json::{Map, Value};

use super::{Failure, Kind};
use crate::HOST_PROTOCOL;

/// The oldest protocol this front-end still speaks.
pub const OLDEST_PROTOCOL: u64 = 1;

/// How long a program has to answer `--describe`.
const ANSWER_TIME: Duration = Duration::from_secs(10);

/// What a host's program says of itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Describe {
    /// The protocol it speaks (`patina-host`).
    pub protocol: u64,
    pub id: String,
    /// Its `--version` text; may hold several lines.
    pub version: String,
    /// The manifest files it owns.
    pub manifests: Vec<String>,
    /// Its commands, one a line, as its usage lists them.
    pub usage: Vec<String>,
}

impl Describe {
    /// `text`, a program's answer, read: one JSON object.
    pub fn parse(text: &str) -> Result<Describe, String> {
        let value: Value = serde_json::from_str(text.trim())
            .map_err(|_| "its answer to `--describe` is not a JSON object".to_string())?;
        Describe::from_json(&value)
    }

    fn from_json(value: &Value) -> Result<Describe, String> {
        let obj = value
            .as_object()
            .ok_or("its answer to `--describe` is not a JSON object")?;
        let protocol = obj
            .get("patina-host")
            .and_then(Value::as_u64)
            .ok_or("its answer to `--describe` has no `patina-host` version")?;
        let id = obj
            .get("id")
            .and_then(Value::as_str)
            .ok_or("its answer to `--describe` has no `id`")?
            .to_string();
        let strings = |key: &str| -> Vec<String> {
            obj.get(key)
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default()
        };
        Ok(Describe {
            protocol,
            id,
            version: obj
                .get("version")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            manifests: strings("manifests"),
            usage: strings("usage"),
        })
    }

    /// Whether the program makes projects: its usage lists `new` (`new <path>`), the
    /// command `patina new` runs.
    pub fn makes_projects(&self) -> bool {
        self.usage
            .iter()
            .any(|line| line.split_whitespace().next() == Some("new"))
    }

    fn to_json(&self) -> Value {
        serde_json::json!({
            "patina-host": self.protocol,
            "id": self.id,
            "version": self.version,
            "manifests": self.manifests,
            "usage": self.usage,
        })
    }

    /// Whether this front-end can run the program at `program`, found for host `id`:
    /// it speaks a protocol the front-end knows, and is the host it was found for.
    pub fn check(&self, id: &str, program: &Path) -> Result<(), Failure> {
        if self.protocol > HOST_PROTOCOL {
            return Err(Failure::new(
                Kind::Protocol,
                format!(
                    "{} speaks host protocol {}, newer than this patina's ({HOST_PROTOCOL})",
                    program.display(),
                    self.protocol
                ),
            )
            .hint("update patina")
            .host(id));
        }
        if self.protocol < OLDEST_PROTOCOL {
            return Err(Failure::new(
                Kind::Protocol,
                format!(
                    "{} speaks host protocol {}, older than this patina supports ({OLDEST_PROTOCOL})",
                    program.display(),
                    self.protocol
                ),
            )
            .hint(format!("update the \"{id}\" host"))
            .host(id));
        }
        if self.id != id {
            return Err(Failure::new(
                Kind::NotAHost,
                format!(
                    "{} says it is host \"{}\", not \"{id}\"",
                    program.display(),
                    self.id
                ),
            )
            .hint(format!(
                "rename it patina-{}, or link the \"{id}\" host's own program with `patina hosts link {id} <path>`",
                self.id
            ))
            .host(id));
        }
        Ok(())
    }
}

/// The describe cache.
#[derive(Debug, Default)]
pub struct Cache {
    file: Option<PathBuf>,
    programs: Map<String, Value>,
    changed: bool,
}

/// The cache file's name, in the cache folder.
pub const CACHE_FILE: &str = "hosts.json";

impl Cache {
    /// The cache kept in `file` (none: nothing is kept between runs).
    pub fn load(file: Option<PathBuf>) -> Cache {
        let programs = file
            .as_deref()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| v.get("programs").and_then(Value::as_object).cloned())
            .unwrap_or_default();
        Cache {
            file,
            programs,
            changed: false,
        }
    }

    /// What the program at `program` says of itself: the cached answer while the file
    /// is the one that gave it, else asked again. A failure is cached too, so a
    /// program that is not a host costs one start per build, not one per command.
    pub fn describe(&mut self, program: &Path) -> Result<Describe, String> {
        let key = program.to_string_lossy().into_owned();
        let stamp = stamp(program);
        if let (Some(stamp), Some(entry)) = (stamp, self.programs.get(&key))
            && entry.get("size").and_then(Value::as_u64) == Some(stamp.0)
            && entry.get("modified").and_then(Value::as_u64) == Some(stamp.1)
        {
            if let Some(d) = entry.get("describe") {
                return Describe::from_json(d);
            }
            if let Some(e) = entry.get("error").and_then(Value::as_str) {
                return Err(e.to_string());
            }
        }
        let answer = ask(program).and_then(|text| Describe::parse(&text));
        if let Some((size, modified)) = stamp {
            let mut entry = Map::new();
            entry.insert("size".into(), size.into());
            entry.insert("modified".into(), modified.into());
            match &answer {
                Ok(d) => entry.insert("describe".into(), d.to_json()),
                Err(e) => entry.insert("error".into(), e.clone().into()),
            };
            self.programs.insert(key, Value::Object(entry));
            self.changed = true;
        }
        answer
    }

    /// Write the cache back, if it changed, dropping programs that are gone. A cache
    /// that can't be written is no error: the next run asks again.
    pub fn save(&mut self) {
        let Some(file) = &self.file else {
            return;
        };
        if !self.changed {
            return;
        }
        self.programs.retain(|path, _| Path::new(path).is_file());
        let text = serde_json::to_string_pretty(&serde_json::json!({
            "cache": 1,
            "programs": Value::Object(self.programs.clone()),
        }))
        .unwrap_or_default();
        if let Some(dir) = file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = file.with_extension(format!("json.{}", std::process::id()));
        if std::fs::write(&tmp, text).is_ok() && std::fs::rename(&tmp, file).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        self.changed = false;
    }
}

/// A program file's size and modified time (nanoseconds since 1970).
fn stamp(program: &Path) -> Option<(u64, u64)> {
    let meta = std::fs::metadata(program).ok()?;
    let modified = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some((meta.len(), u64::try_from(modified.as_nanos()).ok()?))
}

/// Ask the program at `program` to describe itself: what it printed, or why it
/// couldn't.
fn ask(program: &Path) -> Result<String, String> {
    let mut child = Command::new(program)
        .arg("--describe")
        .env_remove("PATINA_PROGRAM")
        .env_remove("PATINA_DISPATCH")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("it would not start: {e}"))?;
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut text = String::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_string(&mut text);
            }
            text
        })
    };
    let out = read(
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let err = read(
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < ANSWER_TIME => {
                std::thread::sleep(Duration::from_millis(5));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "it gave no answer to `--describe` in {} seconds",
                    ANSWER_TIME.as_secs()
                ));
            }
            Err(e) => return Err(format!("it could not be waited for: {e}")),
        }
    };
    let out = out.join().unwrap_or_default();
    let err = err.join().unwrap_or_default();
    if !status.success() {
        let said = err.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
        return Err(match status.code() {
            Some(code) if said.is_empty() => {
                format!("it answered `--describe` with exit code {code}")
            }
            Some(code) => format!("it answered `--describe` with exit code {code}: {said}"),
            None => "it stopped on a signal when asked to `--describe` itself".to_string(),
        });
    }
    Ok(out)
}

#[cfg(test)]
#[path = "../../tests/src/front/describe_test.rs"]
mod tests;
