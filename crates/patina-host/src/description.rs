//! The host description (`host.json`): the authority for every host name a script
//! uses. Built-in kinds and their members, events with their channel and payload, the
//! effect class, sides and call modes of every host function, and the features the
//! host offers.

use std::collections::BTreeMap;

use serde_json::Value as Json;

/// What a host function does to the world (guest-runtime §1.2, script-host-access §1.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Read,
    Staged,
    Journaled,
    Undoable,
    Kept,
    Other,
}

impl Effect {
    fn parse(s: &str) -> Effect {
        match s {
            "read" => Effect::Read,
            "staged" => Effect::Staged,
            "journaled" => Effect::Journaled,
            "undoable" => Effect::Undoable,
            "kept" => Effect::Kept,
            _ => Effect::Other,
        }
    }

    /// Whether code that "computes only" (H3) may call it.
    pub fn computes_only(self) -> bool {
        matches!(self, Effect::Read | Effect::Kept)
    }
}

/// One member of a built-in kind: a host function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    /// `manifold:entity/messages#tell`; for an op, the function that submits it.
    pub function: String,
    /// For an op: the op record (`EntityOp::Despawn`); empty otherwise.
    pub record: String,
    pub effect: Effect,
    /// `server`, `client` or `both`.
    pub sides: String,
    pub call_modes: Vec<String>,
    /// What predicted code may do with it: `route`, `read` or `server`
    /// (script-host-predicted §3); empty from a host that doesn't say.
    pub predicted: String,
}

/// An event a kind raises.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    /// Its bit in the channel's subscription mask (and its variant index there).
    pub bit: u32,
    /// `entity` or `host`.
    pub channel: String,
    /// `EntityEvent::Interacted`.
    pub payload: String,
    /// The payload schema's name (`entity-events`).
    pub schema: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kind {
    pub members: BTreeMap<String, Member>,
    pub events: BTreeMap<String, Event>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostDescription {
    pub contract_version: String,
    pub contract_hash: String,
    pub kinds: BTreeMap<String, Kind>,
    pub features: BTreeMap<String, bool>,
    /// Each asset type a script names, and the registry an asset reference of
    /// that type resolves in (`sound` → `manifold-audio:sound-event`).
    pub assets: BTreeMap<String, String>,
    /// For each asset kind, whether the player's machine knows its registry too,
    /// so predicted code resolves an asset of that kind alike on both machines
    /// (`assets_predicted`). `None` when the description has no such table: an
    /// engine from before it, where only the server resolves any.
    pub assets_predicted: Option<BTreeMap<String, bool>>,
    /// What the host says of brain hooks (`exports.brain_hooks`, E10, E12); `None`
    /// from a host that publishes no tables.
    pub brain_hooks: Option<BrainHooks>,
    /// The bridged resources a mod's system may read, by name (`frame_clock`):
    /// empty from a host that publishes none (client for rung 14, E3).
    pub resources: BTreeMap<String, Resource>,
}

/// A bridged resource a mod's system may read (`resources.frame_clock`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Resource {
    /// `manifold:frame_clock`.
    pub key: String,
    /// Its type id, as a system's `read_set` names it.
    pub type_id: u64,
    /// Its payload schema's name (`frame-clock`).
    pub payload: String,
    /// `client`, `server` or `both`.
    pub sides: String,
}

/// The host's tables for brain hooks [H2, H4]: where a brain file may name script
/// code and the shape each place expects, and the codes a task's failure and its
/// stop are numbered by. The compiler keeps no list of its own.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BrainHooks {
    /// The fail codes' names, in code order (`full` is 12).
    pub fail_codes: Vec<String>,
    /// Why a task stops (`ExitCode`), in code order.
    pub exit_codes: Vec<String>,
    /// Each place a `Script(…)` may stand: its path in the brain's schema
    /// (`Task.MoveTo.target`, `Cond.All`) and the shape it expects (`score`,
    /// `condition`, `target`, `task`, `event`).
    pub slots: Vec<(Vec<String>, String)>,
}

/// Names of a code table (`[{ "code": 0, "name": "…" }, …]`), in code order.
fn code_names(j: &Json) -> Vec<String> {
    let mut rows: Vec<(u64, String)> = j
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|r| Some((r["code"].as_u64()?, r["name"].as_str()?.to_string())))
                .collect()
        })
        .unwrap_or_default();
    rows.sort();
    rows.into_iter().map(|(_, n)| n).collect()
}

impl HostDescription {
    pub fn parse(text: &str) -> Result<Self, String> {
        let j: Json = serde_json::from_str(text).map_err(|e| format!("host.json: {e}"))?;
        let mut out = HostDescription {
            contract_version: j["contract_version"].as_str().unwrap_or("").to_string(),
            contract_hash: j["contract_hash"].as_str().unwrap_or("").to_string(),
            ..Default::default()
        };
        if let Some(resources) = j["resources"].as_object() {
            for (name, r) in resources {
                out.resources.insert(
                    name.clone(),
                    Resource {
                        key: r["key"].as_str().unwrap_or("").to_string(),
                        type_id: r["type_id"].as_u64().unwrap_or(0),
                        payload: r["payload"].as_str().unwrap_or("").to_string(),
                        sides: r["sides"].as_str().unwrap_or("").to_string(),
                    },
                );
            }
        }
        for (name, kind) in j["kinds"].as_object().ok_or("host.json: kinds")? {
            let mut k = Kind::default();
            if let Some(members) = kind["members"].as_object() {
                for (mname, m) in members {
                    k.members.insert(
                        mname.clone(),
                        Member {
                            function: m["function"]
                                .as_str()
                                .or_else(|| m["op"].as_str())
                                .unwrap_or("")
                                .to_string(),
                            record: m["record"].as_str().unwrap_or("").to_string(),
                            effect: Effect::parse(m["effect"].as_str().unwrap_or("")),
                            sides: m["sides"].as_str().unwrap_or("").to_string(),
                            predicted: m["predicted"].as_str().unwrap_or("").to_string(),
                            call_modes: m["call_modes"]
                                .as_array()
                                .map(|a| {
                                    a.iter()
                                        .filter_map(|x| x.as_str().map(str::to_string))
                                        .collect()
                                })
                                .unwrap_or_default(),
                        },
                    );
                }
            }
            if let Some(events) = kind["events"].as_object() {
                for (ename, e) in events {
                    k.events.insert(
                        ename.clone(),
                        Event {
                            bit: e["bit"].as_u64().unwrap_or(0) as u32,
                            channel: e["channel"].as_str().unwrap_or("").to_string(),
                            payload: e["payload"].as_str().unwrap_or("").to_string(),
                            schema: e["schema"].as_str().unwrap_or("").to_string(),
                        },
                    );
                }
            }
            out.kinds.insert(name.clone(), k);
        }
        if let Some(assets) = j["assets"].as_object() {
            for (kind, registry) in assets {
                if let Some(r) = registry.as_str() {
                    out.assets.insert(kind.clone(), r.to_string());
                }
            }
        }
        if let Some(table) = j["assets_predicted"].as_object() {
            out.assets_predicted = Some(
                table
                    .iter()
                    .map(|(kind, on)| (kind.clone(), on.as_bool().unwrap_or(false)))
                    .collect(),
            );
        }
        let hooks = &j["exports"]["brain_hooks"];
        if hooks["fail_codes"].is_array() || hooks["slots"].is_array() {
            let slots = hooks["slots"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .flat_map(|row| {
                            let shape = row["shape"].as_str().unwrap_or("").to_string();
                            row["at"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter_map(|at| at.as_str())
                                .map(move |at| {
                                    (at.split('.').map(str::to_string).collect(), shape.clone())
                                })
                        })
                        .collect()
                })
                .unwrap_or_default();
            out.brain_hooks = Some(BrainHooks {
                fail_codes: code_names(&hooks["fail_codes"]),
                exit_codes: code_names(&hooks["exit_codes"]),
                slots,
            });
        }
        if let Some(features) = j["features"].as_object() {
            for (name, on) in features {
                out.features
                    .insert(name.clone(), on.as_bool().unwrap_or(false));
            }
        }
        Ok(out)
    }

    /// Whether predicted code can resolve an asset of `kind` outside `server { }`:
    /// both machines know the kind's registry. A kind the table does not name, and
    /// every kind when there is no table, is the server's alone.
    pub fn asset_predicted(&self, kind: &str) -> bool {
        self.assets_predicted
            .as_ref()
            .and_then(|t| t.get(kind))
            .copied()
            .unwrap_or(false)
    }

    /// What a predicted handler may do with host function `function`
    /// (`manifold:entity/entity#players-in`, no version) outside `server { }`:
    /// `route`, `read` or `server`, as the description says of the member that is
    /// that function. `None` when no member is.
    pub fn predicted_of(&self, function: &str) -> Option<&str> {
        self.kinds
            .values()
            .flat_map(|k| k.members.values())
            .find(|m| m.function == function)
            .map(|m| m.predicted.as_str())
    }

    pub fn member(&self, kind: &str, name: &str) -> Result<&Member, String> {
        self.kinds
            .get(kind)
            .and_then(|k| k.members.get(name))
            .ok_or_else(|| format!("the host describes no `{kind}.{name}`"))
    }

    pub fn event(&self, kind: &str, name: &str) -> Result<&Event, String> {
        self.kinds
            .get(kind)
            .and_then(|k| k.events.get(name))
            .ok_or_else(|| format!("the host describes no event `{kind}.{name}`"))
    }
}

#[cfg(test)]
mod assets_predicted_tests {
    use super::*;

    /// Second engine wave: the description says which asset kinds the player's
    /// machine knows. A kind it does not name is the server's alone, and so is
    /// every kind of a description with no table (an engine before it).
    #[test]
    fn the_description_says_which_asset_kinds_both_machines_know() {
        let with = HostDescription::parse(
            r#"{"kinds": {}, "assets": {"sound": "a:sound", "loot_table": "a:loot", "tag": "a:tag"},
                "assets_predicted": {"sound": true, "loot_table": false}}"#,
        )
        .unwrap();
        assert!(with.asset_predicted("sound"));
        assert!(!with.asset_predicted("loot_table"));
        assert!(!with.asset_predicted("tag"), "not named: the server's");
        assert!(with.assets_predicted.is_some());

        let without =
            HostDescription::parse(r#"{"kinds": {}, "assets": {"sound": "a:sound"}}"#).unwrap();
        assert!(without.assets_predicted.is_none());
        assert!(!without.asset_predicted("sound"));
    }
}
