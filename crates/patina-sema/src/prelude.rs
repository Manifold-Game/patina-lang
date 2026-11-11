//! The host prelude: a host's surface written in Patina (docs/compiler-architecture.md,
//! "Bindings: Patina names to host functions"). A host ships a `.pta` file of `host`
//! items and enums; each `host fn`, `host let` and `host event` gives a Patina
//! signature and names the host target it is, by the host description's own names
//! (`"Player.tell"`). The checker reads only this; the host backend lowers each target.
//!
//! A target is one of: a member or event of the host description (`"Player.tell"`,
//! `"Entity.interacted"`), something the backend makes in the guest (`"guest:…"`), or
//! nothing: a signature this host has no implementation for yet, which checks but
//! fails the run that calls it.

use patina_host::BindingId;
use patina_syntax::ast::{self, HostKind};
use patina_syntax::{TextRange, parse_file};

use crate::diag::Diagnostic;
use crate::ty::{HostTy, Repr, Ty};

/// A `host type`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostTypeSig {
    pub name: String,
    pub repr: Repr,
    /// For an asset type, the host's asset kind (`item`, `sound`).
    pub asset_kind: Option<String>,
}

/// An enum of the prelude.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnumSig {
    pub name: String,
    pub cases: Vec<String>,
}

/// What predicted code may do with a host binding (P3; the host description's
/// `predicted` column): the backend fills it in from its host.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Predicted {
    /// Answered by the press's reaction on the presser's own body (motion, cues,
    /// cooldowns, traces): predicted and undone with it.
    Route,
    /// A read of what the player's machine has.
    Read,
    /// Only the server may: in predicted code it goes in `server { }`.
    #[default]
    Server,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemberKind {
    /// `host fn`: called with arguments.
    Fn,
    /// `host let`: read as a field.
    Let,
}

/// A parameter: the first is bare, the rest labelled with their names [C12].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParamSig {
    pub name: String,
    pub ty: Ty,
    /// What a labelled parameter takes when the call leaves it out.
    pub default: Option<crate::items::Const>,
}

/// A `host fn` or `host let` on a receiver type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostMember {
    pub receiver: Ty,
    pub name: String,
    pub kind: MemberKind,
    pub params: Vec<ParamSig>,
    pub result: Ty,
    /// The host target; `None` when this host has none yet.
    pub target: Option<String>,
    pub id: BindingId,
    pub doc: String,
    /// What predicted code may do with it [P3].
    pub predicted: Predicted,
}

/// A `host event`: what a component's `on` handler hears.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostEventSig {
    pub name: String,
    /// Parameters by position [D21]. An `Entity` parameter may be filtered to
    /// `Player`.
    pub params: Vec<ParamSig>,
    pub target: Option<String>,
    pub id: BindingId,
    pub doc: String,
}

/// A host's surface, read from its prelude.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostPrelude {
    pub types: Vec<HostTypeSig>,
    pub enums: Vec<EnumSig>,
    pub members: Vec<HostMember>,
    pub events: Vec<HostEventSig>,
    /// Values named on their own: `world`, `Side` (their receiver is `Unit`).
    pub globals: Vec<HostMember>,
}

impl HostPrelude {
    pub fn event(&self, name: &str) -> Option<&HostEventSig> {
        self.events.iter().find(|e| e.name == name)
    }

    /// The member `name` of `receiver`; a `Player` also has its body's (`Entity`)
    /// members.
    pub fn member(&self, receiver: Ty, name: &str) -> Option<&HostMember> {
        self.members
            .iter()
            .find(|m| m.receiver == receiver && m.name == name)
            .or_else(|| {
                (receiver == Ty::Player)
                    .then(|| {
                        self.members
                            .iter()
                            .find(|m| m.receiver == Ty::Entity && m.name == name)
                    })
                    .flatten()
            })
    }

    pub fn members_of(&self, receiver: Ty) -> impl Iterator<Item = &HostMember> {
        self.members.iter().filter(move |m| {
            m.receiver == receiver || (receiver == Ty::Player && m.receiver == Ty::Entity)
        })
    }

    pub fn binding(&self, id: BindingId) -> Option<&HostMember> {
        self.members
            .iter()
            .chain(&self.globals)
            .find(|m| m.id == id)
    }

    /// A value named on its own: `world`.
    pub fn global(&self, name: &str) -> Option<&HostMember> {
        self.globals.iter().find(|m| m.name == name)
    }

    /// Every binding: members, then globals.
    pub fn all_members(&self) -> impl Iterator<Item = &HostMember> {
        self.members.iter().chain(&self.globals)
    }

    /// Say what predicted code may do with binding `id` [P3].
    pub fn set_predicted(&mut self, id: BindingId, p: Predicted) {
        for m in self.members.iter_mut().chain(self.globals.iter_mut()) {
            if m.id == id {
                m.predicted = p;
            }
        }
    }

    /// A type named in source: a built-in or one of the prelude's.
    pub fn ty(&self, name: &str) -> Option<Ty> {
        if let Some(t) = Ty::builtin(name) {
            return Some(t);
        }
        if let Some(i) = self.types.iter().position(|t| t.name == name) {
            return Some(Ty::Host(HostTy {
                id: i as u16,
                repr: self.types[i].repr,
            }));
        }
        self.enums
            .iter()
            .position(|e| e.name == name)
            .map(|i| Ty::Enum(i as u16))
    }

    /// The asset type of asset kind `kind` (`item` to `Item`).
    pub fn asset_type(&self, kind: &str) -> Option<Ty> {
        let i = self
            .types
            .iter()
            .position(|t| t.asset_kind.as_deref() == Some(kind))?;
        Some(Ty::Host(HostTy {
            id: i as u16,
            repr: Repr::Asset,
        }))
    }

    pub fn type_name(&self, id: u16) -> String {
        self.types
            .get(id as usize)
            .map_or_else(|| "?".into(), |t| t.name.clone())
    }

    pub fn enum_name(&self, id: u16) -> String {
        self.enums
            .get(id as usize)
            .map_or_else(|| "?".into(), |e| e.name.clone())
    }
}

/// The `//` comment lines just above `range` in `src`, joined.
fn doc_above(src: &str, range: TextRange) -> String {
    let before = &src[..range.start as usize];
    let mut lines: Vec<&str> = Vec::new();
    for line in before
        .lines()
        .rev()
        .skip(usize::from(!before.ends_with('\n')))
    {
        let t = line.trim();
        if let Some(c) = t.strip_prefix("//") {
            lines.push(c.trim());
        } else {
            break;
        }
    }
    lines.reverse();
    lines.join(" ")
}

/// Read a prelude. Mistakes in it are the host's, reported as diagnostics.
pub fn read(src: &str) -> (HostPrelude, Vec<Diagnostic>) {
    let parse = parse_file(src);
    let mut diags: Vec<Diagnostic> = parse
        .errors
        .iter()
        .map(|e| Diagnostic::error("P0101", e.range, e.message.clone()))
        .collect();
    let mut p = HostPrelude::default();
    let Some(sf) = ast::SourceFile::cast(&parse.tree) else {
        return (p, diags);
    };
    // Types and enums first, so signatures can name them in any order.
    for item in sf.host_items() {
        if item.kind() != Some(HostKind::Type) {
            continue;
        }
        let names = item.names();
        let Some(name) = names.first() else { continue };
        let (repr, asset_kind) = match names.get(1).map(|t| t.text.as_str()) {
            Some("asset") => (Repr::Asset, names.get(2).map(|t| t.text.clone())),
            Some("entity") => (Repr::Entity, None),
            Some("part") => (Repr::EntityName, None),
            Some("unit") => (Repr::Unit, None),
            Some("placed") => (Repr::Placed, None),
            Some("point") => (Repr::Point, None),
            Some("hit") => (Repr::Hit, None),
            other => {
                diags.push(Diagnostic::error(
                    "P0801",
                    item.range(),
                    format!(
                        "a host type is `asset(kind)`, `entity` or `part`, not {}",
                        other.unwrap_or("nothing")
                    ),
                ));
                continue;
            }
        };
        p.types.push(HostTypeSig {
            name: name.text.clone(),
            repr,
            asset_kind,
        });
    }
    for e in sf.enums() {
        let Some(name) = e.name() else { continue };
        p.enums.push(EnumSig {
            name: name.text.clone(),
            cases: e
                .cases()
                .filter_map(|c| c.name().map(|t| t.text.clone()))
                .collect(),
        });
    }
    let mut next_id = 1u32;
    for item in sf.host_items() {
        let Some(kind) = item.kind() else { continue };
        if kind == HostKind::Type {
            continue;
        }
        let names = item.names();
        let doc = doc_above(src, item.range());
        let target = item.target();
        let ty_of = |t: Option<ast::TypeRef<'_>>, diags: &mut Vec<Diagnostic>| -> Ty {
            let Some(n) = t.and_then(|t| t.name()) else {
                return Ty::Unit;
            };
            let optional = t.is_some_and(|t| t.optional());
            p.ty(&n.text)
                .map(|ty| if optional { Ty::opt(ty) } else { ty })
                .unwrap_or_else(|| {
                    diags.push(Diagnostic::error(
                        "P0802",
                        n.range,
                        format!("the prelude names no type `{}`", n.text),
                    ));
                    Ty::Error
                })
        };
        let mut params = Vec::new();
        for param in item.params() {
            let Some(pn) = param.name() else { continue };
            let ty = ty_of(param.ty(), &mut diags);
            // A default is an enum case: `as: Style = .chat`.
            let default = param.default().and_then(|d| match (d.kind(), ty) {
                (ast::ExprKind::DotCase(Some(c)), Ty::Enum(e)) => p.enums[e as usize]
                    .cases
                    .iter()
                    .position(|x| *x == c.text)
                    .map(|i| crate::items::Const::Enum(e, i as u16)),
                _ => None,
            });
            params.push(ParamSig {
                name: pn.text.clone(),
                ty,
                default,
            });
        }
        let id = BindingId(next_id);
        next_id += 1;
        if kind == HostKind::Event {
            let Some(name) = names.first() else { continue };
            p.events.push(HostEventSig {
                name: name.text.clone(),
                params,
                target,
                id,
                doc,
            });
            continue;
        }
        // A value named on its own: `host let world: World`.
        if !item.has_receiver()
            && kind == HostKind::Let
            && let Some(name) = names.first()
        {
            let result = ty_of(item.ty(), &mut diags);
            p.globals.push(HostMember {
                receiver: Ty::Unit,
                name: name.text.clone(),
                kind: MemberKind::Let,
                params,
                result,
                target,
                id,
                doc,
                predicted: Predicted::Server,
            });
            continue;
        }
        let (receiver, name) = match (item.has_receiver(), names.as_slice()) {
            (true, [r, n, ..]) => (r, n),
            _ => {
                diags.push(Diagnostic::error(
                    "P0803",
                    item.range(),
                    "a host function or field names its receiver: `Player.tell`",
                ));
                continue;
            }
        };
        let Some(receiver_ty) = p.ty(&receiver.text) else {
            diags.push(Diagnostic::error(
                "P0802",
                receiver.range,
                format!("the prelude names no type `{}`", receiver.text),
            ));
            continue;
        };
        let result = ty_of(item.ty(), &mut diags);
        p.members.push(HostMember {
            receiver: receiver_ty,
            name: name.text.clone(),
            kind: if kind == HostKind::Let {
                MemberKind::Let
            } else {
                MemberKind::Fn
            },
            params,
            result,
            target,
            id,
            doc,
            predicted: Predicted::Server,
        });
    }
    (p, diags)
}
