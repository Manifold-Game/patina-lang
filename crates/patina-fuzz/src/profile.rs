//! A host's profile (`host.json`) changed where hosts write the most: its `surface`
//! (the words its scripts write) and its `guest` (how it runs a mod). A changed
//! profile must load or be refused with an error ([`patina_host::HostBundle`], then
//! [`GenericBackend::new`]); one that loads must take a script through its whole
//! build. Nothing may panic or hang.
//!
//! [`mutate`] reads the profile as JSON and changes one to three of its nodes under
//! `surface` or `guest`: a key or an item dropped, a value replaced by another kind of
//! value or by one found elsewhere in the profile, a key renamed, an item doubled, a key
//! added. Now and then the text itself is cut short.

use std::sync::{Arc, OnceLock};

use patina_backend::{HostBackend, PreludeSource, ShapeLedger};
use patina_db::Db;
use patina_host::{HostBundle, WitSources};
use patina_link::generic::GenericBackend;
use serde_json::{Map, Value};

use crate::rng::Rng;

/// A host whose profile is fuzzed: its `host.json`, its WIT package and its prelude.
#[derive(Clone, Copy, Debug)]
pub struct Host {
    pub id: &'static str,
    pub json: &'static str,
    pub wit: &'static str,
    pub prelude: &'static str,
}

/// The core's two test hosts.
pub const HOSTS: [Host; 2] = [
    Host {
        id: patina_toy::ID,
        json: patina_toy::HOST_JSON,
        wit: patina_toy::WIT,
        prelude: patina_toy::PRELUDE,
    },
    Host {
        id: patina_net::ID,
        json: patina_net::HOST_JSON,
        wit: patina_net::WIT,
        prelude: patina_net::PRELUDE,
    },
];

/// Every place under `surface` and `guest`, as the keys and indices that reach it.
fn places(v: &Value, at: &mut Vec<String>, out: &mut Vec<Vec<String>>) {
    match v {
        Value::Object(m) => {
            for (k, child) in m {
                at.push(k.clone());
                out.push(at.clone());
                places(child, at, out);
                at.pop();
            }
        }
        Value::Array(items) => {
            for (i, child) in items.iter().enumerate() {
                at.push(i.to_string());
                out.push(at.clone());
                places(child, at, out);
                at.pop();
            }
        }
        _ => {}
    }
}

/// Every string and key the profile writes: what replaced values and renamed keys
/// are made of.
fn vocabulary(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) => out.push(s.clone()),
        Value::Object(m) => {
            for (k, child) in m {
                out.push(k.clone());
                vocabulary(child, out);
            }
        }
        Value::Array(items) => items.iter().for_each(|c| vocabulary(c, out)),
        _ => {}
    }
}

/// The node `path` reaches, and the container it is in with its key.
fn parent<'v>(root: &'v mut Value, path: &[String]) -> Option<(&'v mut Value, String)> {
    let (last, up) = path.split_last()?;
    let mut node = root;
    for key in up {
        node = match node {
            Value::Object(m) => m.get_mut(key)?,
            Value::Array(items) => items.get_mut(key.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some((node, last.clone()))
}

/// Some value: of another kind, or one the profile has elsewhere.
fn value(r: &mut Rng, words: &[String], all: &[Value]) -> Value {
    match r.below(10) {
        0 => Value::Null,
        1 => Value::Bool(r.chance(1, 2)),
        2 => Value::from(*r.pick(&[0i64, -1, 1, 7, i64::MAX, i64::MIN])),
        3 => Value::from(*r.pick(&[0.5f64, 1e300, -0.0])),
        4 => Value::String(String::new()),
        5 => Value::Array(Vec::new()),
        6 => Value::Object(Map::new()),
        7 if !all.is_empty() => r.pick(all).clone(),
        _ if !words.is_empty() => Value::String(r.pick(words).clone()),
        _ => Value::Null,
    }
}

/// One change to the node at `path`.
fn change(r: &mut Rng, root: &mut Value, path: &[String], words: &[String], all: &[Value]) {
    let new = value(r, words, all);
    let pick = r.below(5);
    let renamed = if words.is_empty() {
        "x".to_string()
    } else {
        r.pick(words).clone()
    };
    let Some((container, key)) = parent(root, path) else {
        return;
    };
    match container {
        Value::Object(m) => match pick {
            0 => {
                m.remove(&key);
            }
            1 => {
                if let Some(v) = m.remove(&key) {
                    m.insert(renamed, v);
                }
            }
            2 => {
                m.insert(renamed, new);
            }
            _ => {
                m.insert(key, new);
            }
        },
        Value::Array(items) => {
            let Ok(i) = key.parse::<usize>() else { return };
            if i >= items.len() {
                return;
            }
            match pick {
                0 => {
                    items.remove(i);
                }
                1 => {
                    let v = items[i].clone();
                    items.insert(i, v);
                }
                2 => items.push(new),
                _ => items[i] = new,
            }
        }
        _ => {}
    }
}

/// `json` with one to three of its `surface` and `guest` nodes changed, or its text
/// cut short.
pub fn mutate(r: &mut Rng, json: &str) -> String {
    if r.chance(1, 20) {
        let at = r.index(json.len());
        return json.get(..at).unwrap_or(json).to_string();
    }
    let Ok(mut root) = serde_json::from_str::<Value>(json) else {
        return json.to_string();
    };
    let mut words = Vec::new();
    vocabulary(&root, &mut words);
    let mut all_paths = Vec::new();
    for top in ["surface", "guest"] {
        if let Some(v) = root.get(top) {
            let mut at = vec![top.to_string()];
            places(v, &mut at, &mut all_paths);
        }
    }
    let all: Vec<Value> = all_paths
        .iter()
        .filter_map(|p| {
            let mut node = &root;
            for k in p {
                node = match node {
                    Value::Object(m) => m.get(k)?,
                    Value::Array(items) => items.get(k.parse::<usize>().ok()?)?,
                    _ => return None,
                };
            }
            Some(node.clone())
        })
        .collect();
    for _ in 0..1 + r.below(3) {
        if all_paths.is_empty() {
            break;
        }
        let path = all_paths[r.index(all_paths.len())].clone();
        change(r, &mut root, &path, &words, &all);
    }
    serde_json::to_string_pretty(&root).unwrap_or_default()
}

impl Host {
    /// The host's backend over profile `json`, or why it is refused.
    pub fn backend(&self, json: &str) -> Result<Arc<dyn HostBackend>, String> {
        let wit = WitSources {
            packages: vec![(
                self.id.to_string(),
                vec![(format!("{0}/{0}.wit", self.id), self.wit.to_string())],
            )],
        };
        let bundle = HostBundle::from_texts(json, None, None, wit)?;
        let prelude = PreludeSource {
            name: format!("{}.pta", self.id),
            text: self.prelude.to_string(),
        };
        Ok(Arc::new(GenericBackend::new(self.id, bundle, prelude)?))
    }

    /// Scripts of the host's corpus that build clean on its own profile: what a changed
    /// profile that loads is tried with.
    pub fn scripts(&self) -> &'static [String] {
        static SCRIPTS: OnceLock<[Vec<String>; 2]> = OnceLock::new();
        let all = SCRIPTS.get_or_init(|| {
            [0, 1].map(|i| {
                let host = &HOSTS[i];
                let backend = host
                    .backend(host.json)
                    .expect("the host's own profile loads");
                let corpus = if i == 0 {
                    crate::corpus::core()
                } else {
                    crate::corpus::net()
                };
                corpus
                    .entries
                    .iter()
                    .filter(|e| builds(&backend, &e.text))
                    .take(12)
                    .map(|e| e.text.clone())
                    .collect()
            })
        });
        let i = HOSTS
            .iter()
            .position(|h| h.id == self.id)
            .expect("one of the hosts");
        &all[i]
    }
}

/// Whether `script` builds on `backend` with no error.
fn builds(backend: &Arc<dyn HostBackend>, script: &str) -> bool {
    let mut db = Db::new(backend.clone());
    db.set_file("scripts/main.pta", script.to_string());
    let b = db.build("game", &ShapeLedger::default());
    !b.has_errors() && b.linked.is_some()
}

/// `json` as host `host`'s profile: loaded, or refused with an error; when it loads,
/// `script` built against it.
pub fn stage(host: &Host, json: &str, script: &str) -> Result<(), String> {
    let Ok(backend) = host.backend(json) else {
        return Ok(());
    };
    let mut db = Db::new(backend);
    db.set_file("scripts/main.pta", script.to_string());
    let _ = db.build("game", &ShapeLedger::default());
    Ok(())
}
