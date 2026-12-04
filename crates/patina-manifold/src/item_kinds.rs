//! An item kind's behaviour on Manifold (O6; items-1): `item Lantern { … }`.
//!
//! An item's vars live on each stack, in the mod's own item components, which this
//! module writes as data files the engine already declares, saves, migrates by
//! field name and replicates by audience (`data/item_components/<item>.ron`, the
//! engine's I-E1 to I-E9):
//!
//! | Part | Component key | Audience | Holds |
//! |---|---|---|---|
//! | base | `<ns>:<snake>` | `ServerOnly` | its `var`s; written for every item (a marker with no fields when it has none) |
//! | `--public` | `<ns>:<snake>--public` | `Public` | its `sync var`s |
//! | `--owner` | `<ns>:<snake>--owner` | `Owner` | its `sync(owner) var`s |
//!
//! Each is `identity: false` (a stack's state, never what the item is), so writing
//! a var is never an unequip and an equip, and stacks still merge by their kind and
//! other data; each var's field takes its merge rule (`merge .mean`). The item's
//! kind lists the components, and `Carried` sets where it is active, through a
//! patch of the kind this module writes too (`data/items/<item>.update.ron`): the
//! kind's own file is the author's, and the compiler never has to read it.
//!
//! An item's run is about one active stack: the engine delivers its activity
//! (`EntityEvent::ItemActive`) to the handler system its item scope names; the
//! run's frame is decoded from the stack's state (`amounts.read-state`) and each
//! changed part written back (`amounts.write-state`) when the run commits.

use std::collections::BTreeMap;

use patina_sema::Audience;
use patina_sema::items::{ComponentSig, Const, MergeRule};
use patina_sema::prelude::HostPrelude;
use patina_sema::ty::{Repr, Ty};

use crate::decls::{Part, snake};

/// The parts of an item: its state by audience, and its settings, which are its
/// kind's (`KindSettingsDecl`, registry `manifold:item-kind`). The base part comes
/// first and always: it is the item's key in the engine.
pub fn item_parts(c: &ComponentSig) -> Vec<Part> {
    let base = snake(&c.name);
    let mut out = vec![Part {
        local_id: base.clone(),
        audience: Audience::Server,
        vars: Vec::new(),
        settings: false,
    }];
    for (i, v) in c.vars.iter().enumerate() {
        let local_id = match v.audience.part_suffix() {
            None => base.clone(),
            Some(s) => format!("{base}--{s}"),
        };
        match out.iter_mut().find(|p| p.local_id == local_id) {
            Some(p) => p.vars.push(i),
            None => out.push(Part {
                local_id,
                audience: v.audience,
                vars: vec![i],
                settings: false,
            }),
        }
    }
    if !c.settings.is_empty() {
        out.push(Part {
            local_id: format!("{base}--settings"),
            audience: Audience::Server,
            vars: (0..c.settings.len()).collect(),
            settings: true,
        });
    }
    out
}

/// The item field type (`data/item_components` syntax) a var of `ty` is kept as:
/// the same layout as the field kind an entity part declares for it
/// ([`crate::decls`]), so one part codec serves both.
pub fn field_type(
    ty: Ty,
    prelude: &HostPrelude,
    registries: &BTreeMap<String, String>,
) -> Result<String, String> {
    if let Some(r) = crate::decls::asset_registry_of(ty, prelude, registries) {
        return Ok(format!("RegistryRef({r:?})"));
    }
    let record = |fields: &[(String, Ty)]| -> Result<String, String> {
        let mut out = Vec::new();
        for (n, t) in fields {
            out.push(format!(
                "(name: {n:?}, type: {})",
                field_type(*t, prelude, registries)?
            ));
        }
        Ok(format!("Record([{}])", out.join(", ")))
    };
    Ok(match ty {
        Ty::Host(h) if h.repr == Repr::Point => record(&[
            ("x".into(), Ty::Float),
            ("y".into(), Ty::Float),
            ("z".into(), Ty::Float),
        ])?,
        Ty::Host(h) if h.repr == Repr::BlockPos => record(&[
            ("x".into(), Ty::Int),
            ("y".into(), Ty::Int),
            ("z".into(), Ty::Int),
        ])?,
        Ty::Struct(s) => record(&s.fields)?,
        Ty::Payload(p) => {
            let mut cases = Vec::new();
            for (name, fields) in &p.cases {
                if fields.is_empty() {
                    cases.push(format!("{name:?}"));
                } else {
                    let mut fs = Vec::new();
                    for (n, t) in fields {
                        fs.push(format!(
                            "(name: {n:?}, type: {})",
                            field_type(*t, prelude, registries)?
                        ));
                    }
                    cases.push(format!("(name: {name:?}, payload: [{}])", fs.join(", ")));
                }
            }
            format!("Enum([{}])", cases.join(", "))
        }
        Ty::Opt(t) if !t.has_niche() || matches!(*t, Ty::Enum(_)) => {
            format!("Option({})", field_type(*t, prelude, registries)?)
        }
        Ty::Int | Ty::Moment | Ty::TimeOfDay | Ty::Opt(_) => "I64".into(),
        Ty::Bool => "Bool".into(),
        Ty::Float
        | Ty::Angle
        | Ty::Time
        | Ty::Distance
        | Ty::Speed
        | Ty::Acceleration
        | Ty::Rate => "F64".into(),
        Ty::Str => "String(max_graphemes: 256)".into(),
        Ty::List(item) => format!(
            "List(of: {}, max: 256)",
            field_type(*item, prelude, registries)?
        ),
        Ty::Map(kv) => format!(
            "List(of: {}, max: 256)",
            record(&[("key".into(), kv.0), ("value".into(), kv.1)])?
        ),
        Ty::Enum(e) => format!(
            "Enum([{}])",
            prelude.enums[e as usize]
                .cases
                .iter()
                .map(|c| format!("{c:?}"))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        other => {
            return Err(format!(
                "an item var can't keep {other:?} (the checker says so first: P0877)"
            ));
        }
    })
}

/// A var's starting value as a field's `default`, in the data syntax; `None` for
/// one the engine's zero already is (and for an empty list or map).
fn default_text(c: &Const, ty: Ty, prelude: &HostPrelude) -> Option<String> {
    match c {
        Const::Int(n) => Some(n.to_string()),
        Const::Bool(b) => Some(b.to_string()),
        Const::Float(bits) => {
            let v = f64::from_bits(*bits);
            Some(if v.fract() == 0.0 && v.is_finite() {
                format!("{v:.1}")
            } else {
                format!("{v:?}")
            })
        }
        Const::Str(s) | Const::Asset(s) => Some(format!("{s:?}")),
        Const::Enum(e, case) => prelude
            .enums
            .get(*e as usize)
            .and_then(|en| en.cases.get(*case as usize))
            .map(|name| format!("{name:?}")),
        Const::None if matches!(ty, Ty::Opt(t) if !t.has_niche() || matches!(*t, Ty::Enum(_))) => {
            Some("None".into())
        }
        _ => None,
    }
}

/// The data file declaring item `c`'s state: one `ItemComponent` per part, the
/// base part always (a marker with no fields when the item has no `var`s).
/// `versions` gives each part's persist version and whether it is a draft (the
/// shape ledger's word).
pub fn component_file(
    key_ns: &str,
    c: &ComponentSig,
    prelude: &HostPrelude,
    registries: &BTreeMap<String, String>,
    version_of: &dyn Fn(&Part) -> (u32, bool),
) -> Result<(String, String), String> {
    let item = c
        .item
        .as_ref()
        .ok_or_else(|| format!("`{}` is not an item", c.name))?;
    let mut entries = Vec::new();
    for part in item_parts(c) {
        if part.settings {
            continue;
        }
        let (version, draft) = version_of(&part);
        let audience = match part.audience {
            Audience::Server => "ServerOnly",
            Audience::Public => "Public",
            Audience::Owner => "Owner",
        };
        let key = part.key(key_ns);
        if part.vars.is_empty() {
            // The marker: what the kind lists, so the engine finds the item.
            entries.push(format!(
                "    // `{}`'s mark on its kind.\n    ItemComponent(id: {key:?}, version: {version}{draft}, audience: {audience}, fields: []),",
                c.name,
                draft = if draft { ", draft: true" } else { "" },
            ));
            continue;
        }
        let mut fields = Vec::new();
        let mut merge = Vec::new();
        for &i in &part.vars {
            let v = &c.vars[i];
            let ty = field_type(v.ty, prelude, registries)?;
            let mut field = format!("(name: {:?}, type: {ty}", v.name);
            if let Some(d) = default_text(&v.init, v.ty, prelude) {
                field.push_str(&format!(", default: {d}"));
            }
            if let Some(old) = v.was.first() {
                field.push_str(&format!(", renamed_from: {old:?}"));
            }
            field.push(')');
            fields.push(field);
            let role = match item.merge.get(i).copied().unwrap_or_default() {
                MergeRule::Keep => None,
                MergeRule::Equal => Some("Equal".to_string()),
                MergeRule::Mean => {
                    Some("Anchor(reducer: WeightedMean, max_distance: Unlimited)".into())
                }
                MergeRule::Min => Some("Anchor(reducer: Min, max_distance: Unlimited)".into()),
                MergeRule::Max => Some("Anchor(reducer: Max, max_distance: Unlimited)".into()),
            };
            if let Some(role) = role {
                merge.push(format!("{:?}: {role}", v.name));
            }
        }
        let merge = if merge.is_empty() {
            String::new()
        } else {
            format!(",\n        stack_merge: {{ {} }}", merge.join(", "))
        };
        entries.push(format!(
            "    ItemComponent(id: {key:?}, version: {version}{draft}, audience: {audience}, patchable: true,\n        identity: false, max_encoded: 1024,\n        fields: [\n            {}\n        ]{merge}),",
            fields.join(",\n            "),
            draft = if draft { ", draft: true" } else { "" },
        ));
    }
    let s = snake(&c.name);
    Ok((
        format!("data/item_components/{s}.ron"),
        format!(
            "// Generated by patina from `item {}`: each stack's state, by who sees it.\n[\n{}\n]\n",
            c.name,
            entries.join("\n")
        ),
    ))
}

/// The patch that lists item `c`'s components on its kind (`<ns>:<snake>`, the
/// mod's own), so a new stack starts at their defaults and the engine finds the
/// item; with `Carried`, the kind is active anywhere in its holder's inventory.
pub fn kind_patch(key_ns: &str, c: &ComponentSig) -> (String, String) {
    let s = snake(&c.name);
    let kind = format!("{key_ns}:{s}");
    let mut ops = Vec::new();
    for part in item_parts(c) {
        if part.settings {
            continue;
        }
        ops.push(format!(
            "        Set(path: [\"components\", {:?}], value: ()),",
            part.key(key_ns)
        ));
    }
    if c.item.as_ref().is_some_and(|i| i.carried) {
        ops.push(
            "        Set(path: [\"components\", \"manifold:active\"], value: (carried: true)),"
                .into(),
        );
    }
    (
        format!("data/items/{s}.update.ron"),
        format!(
            "// Generated by patina from `item {}`: its kind carries its state.\n[ Patch(target: {kind:?}, ops: [\n{}\n]) ]\n",
            c.name,
            ops.join("\n")
        ),
    )
}

// ---- the run's stack -----------------------------------------------------------------

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::{BinOp, Expr, Function, Inst, Local, MemTy, Module, Operand, UnOp, ValTy};

use crate::codec::{read_varint, read_varint32};
use crate::glue::{Frame, Glue, fill};
use crate::glue_ext::FAIL_HERE;

/// The record of the stack an item's run is about, at the item global while the run
/// lasts:
///
/// | Offset | What | Type |
/// |---|---|---|
/// | [`REC_HOLDER`] | the holder's handle | `u64` |
/// | [`REC_HOLDER_ID`] | its lasting id | `u64` |
/// | [`REC_SECTION`], [`REC_INDEX`] | the stack's slot in the holder's root container | `u32` each |
/// | [`REC_KIND`] | the kind's key (pointer, length) | `u32` each |
/// | [`REC_HAS_UID`], [`REC_UID`] | a Unique stack's uid | `u32`, `u64` |
/// | [`REC_COUNT`] | how many items it holds | `u32` |
/// | [`REC_SLOT`] | `Slot`'s case, and an equipment slot's key (pointer, length) | `u32` each |
/// | [`REC_IDENTITY`] | the item's lasting identity (what its tasks are owned by) | `u64` |
/// Each part's starting bytes, in [`item_parts`]' order (empty for settings and
/// parts with no vars).
pub fn item_defaults(
    c: &ComponentSig,
    prelude: &HostPrelude,
    registries: &BTreeMap<String, String>,
    text: Option<&patina_ir::text::TextForm>,
) -> Result<Vec<Vec<u8>>, String> {
    item_parts(c)
        .iter()
        .map(|part| {
            if part.settings || part.vars.is_empty() {
                Ok(Vec::new())
            } else {
                // A var part: data-text-keys' `setting_words` reads only a settings part.
                crate::decls::default_bytes(c, part, prelude, registries, text, false)
            }
        })
        .collect()
}

/// The parts an item's run read, by their index in [`item_parts`], each with the
/// bytes it started from (pointer, length).
pub(crate) type StartedParts = Vec<(usize, (Local, Local))>;

/// How a run reads and writes its item's parts [items-1].
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReadVia {
    /// A server run's: `amounts.read-state` through the tick's drafts, and
    /// `write-state`.
    Drafts,
    /// A predicted run's: on the server in a server block of its own (`read-state`,
    /// `write-state`); on the presser's machine its synced parts as it shows them
    /// (`amounts.state-of`), the server's own part its starting values, and nothing
    /// written (the machine's run is a prediction; the server's writes come back).
    Predicted,
}

/// Where `amounts.active-item`'s fields are in its canonical form: each field's
/// offset, an `option`'s payload offsets, and the record's size.
pub(crate) struct ActiveItemFields {
    pub size: u32,
    pub kind: u32,
    pub uid: u32,
    pub count: u32,
    pub slot: u32,
    pub place: u32,
    pub identity: u32,
    pub shared: u32,
    /// An `option<u64>`'s payload offset (`uid`, `identity`).
    pub opt_u64: u32,
    /// An `option<string>`'s payload offset (`slot`).
    pub opt_str: u32,
    /// `place`'s section and index, from the option's start.
    pub place_section: u32,
    pub place_index: u32,
}

pub const REC_HOLDER: u32 = 0;
pub const REC_HOLDER_ID: u32 = 8;
pub const REC_SECTION: u32 = 16;
pub const REC_INDEX: u32 = 20;
pub const REC_KIND: u32 = 24;
pub const REC_HAS_UID: u32 = 32;
pub const REC_UID: u32 = 40;
pub const REC_COUNT: u32 = 48;
pub const REC_SLOT: u32 = 52;
/// The item's identity within the session (`active-item.shared`, the event's
/// `shared`), the same on the server and the holder's machine: what its
/// cooldowns key on [items-1, R5]. 0 when the item is gone (a cancelled task's
/// resume).
pub const REC_SHARED: u32 = 64;
/// The item's lasting identity (the server's; 0 on the holder's machine).
pub const REC_IDENTITY: u32 = 72;
/// The record's size.
pub const REC_SIZE: u32 = 80;

/// `count() -> int`: the run's stack's count.
pub const ITEM_COUNT: &str = "patina.item.count";
/// `kind() -> (ptr, len)`: the run's stack's kind's key.
pub const ITEM_KIND: &str = "patina.item.kind";
/// `slot() -> (case, ptr, len)`: where the run's stack is active.
pub const ITEM_SLOT: &str = "patina.item.slot";
/// `cooldown_ready(group ptr, len) -> bool`: whether the item's reaction cooldown
/// `group` on its holder has run out [items-1, R5].
pub const ITEM_COOLDOWN_READY: &str = "patina.item.cooldown_ready";
/// `start_cooldown(group ptr, len, time)`: start the item's reaction cooldown `group`
/// on its holder.
pub const ITEM_START_COOLDOWN: &str = "patina.item.start_cooldown";

/// `id() -> i64`: the run's item's id, its identity within the session
/// ([`REC_SHARED`]) [O6, the owner's decision of 2026-12-04].
pub const ITEM_ID: &str = "patina.item.id";
/// `item_cooldown_ready(entity, entity id, group ptr, len, item) -> bool`: whether
/// the entity's reaction cooldown `group` for the item `item` has run out [O6].
pub const ENTITY_ITEM_COOLDOWN_READY: &str = "patina.item.cooldown_ready_of";
/// `start_item_cooldown(entity, entity id, group ptr, len, item, time)`: start it.
pub const ENTITY_ITEM_START_COOLDOWN: &str = "patina.item.start_cooldown_of";

/// The dispatch of item component `c`'s activity.
pub fn dispatch_name(c: usize) -> String {
    format!("patina.item.dispatch.{c}")
}

/// The entry of an item's offered trait function `qualified`, run on a stack
/// another mod's call names [items-1, R12.5].
pub fn item_offer_name(qualified: &str) -> String {
    format!("patina.item_offer.{qualified}")
}

/// One item's handlers, ready to dispatch: its frame's index, its kind's key, and
/// the handler for each of its events with its cost label.
pub struct ItemRun<'a> {
    pub component: usize,
    pub kind: String,
    pub equipped: Option<(&'a patina_sema::items::HandlerSig, u32)>,
    pub unequipped: Option<(&'a patina_sema::items::HandlerSig, u32)>,
    pub load: Option<(&'a patina_sema::items::HandlerSig, u32)>,
}

const AMOUNT_WORDS: [(&str, &str); 3] = [
    ("not-permitted", "the mod may write only its own item state"),
    ("unknown-kind", "the game has no such item kind"),
    ("busy", "another run is open"),
];

impl Glue<'_> {
    /// The item global: the record of the stack the run is about, 0 outside one.
    pub(crate) fn item_global(&self, m: &mut Module) -> patina_ir::GlobalId {
        *self
            .item_rec
            .borrow_mut()
            .get_or_insert_with(|| m.global(0))
    }

    /// [`ITEM_COUNT`].
    pub fn item_count_fn(&self, m: &mut Module) -> Function {
        let g = self.item_global(m);
        let mut b = FnBuilder::new(ITEM_COUNT, vec![], vec![ValTy::I64]);
        let r = b.set(ValTy::I32, Expr::Op(Operand::Global(g)));
        let n = b.load(MemTy::I32, l(r), REC_COUNT);
        let n = b.un(UnOp::ExtendU, ValTy::I32, l(n));
        b.ret(vec![l(n)]);
        b.finish()
    }

    /// [`ITEM_KIND`].
    pub fn item_kind_fn(&self, m: &mut Module) -> Function {
        let g = self.item_global(m);
        let mut b = FnBuilder::new(ITEM_KIND, vec![], vec![ValTy::I32, ValTy::I32]);
        let r = b.set(ValTy::I32, Expr::Op(Operand::Global(g)));
        let p = b.load(MemTy::I32, l(r), REC_KIND);
        let n = b.load(MemTy::I32, l(r), REC_KIND + 4);
        b.ret(vec![l(p), l(n)]);
        b.finish()
    }

    /// [`ITEM_SLOT`].
    pub fn item_slot_fn(&self, m: &mut Module) -> Function {
        let g = self.item_global(m);
        let mut b = FnBuilder::new(ITEM_SLOT, vec![], vec![ValTy::I32; 3]);
        let r = b.set(ValTy::I32, Expr::Op(Operand::Global(g)));
        let case = b.load(MemTy::I32, l(r), REC_SLOT);
        let p = b.load(MemTy::I32, l(r), REC_SLOT + 4);
        let n = b.load(MemTy::I32, l(r), REC_SLOT + 8);
        b.ret(vec![l(case), l(p), l(n)]);
        b.finish()
    }

    /// [`patina_ir::lower::held_item_name`]`(c)`: `me.<item>` in client code
    /// [items-1, R12.3]. The local player's first active item carrying item `c`'s
    /// component (`held.active-with`), its synced parts read as their machine shows
    /// them (`held.state-of`) into a frame of the item over its declared starts, and
    /// its synced vars answered as the `T?` the checker typed
    /// ([`patina_sema::check::held_view`]): 1 and the vars, or 0 and zeros when the
    /// player holds none or the engine refuses the read.
    pub fn held_item_fn(
        &self,
        m: &mut Module,
        c: usize,
        frames: &[Frame<'_>],
        prelude: &HostPrelude,
        registries: &BTreeMap<String, String>,
    ) -> Result<Function, String> {
        use patina_ir::frame::{SLOT, Stored, stored};
        let fr = &frames[c];
        let comp = fr.component;
        let view = patina_sema::check::held_view(comp);
        let results = patina_ir::lower::flat(patina_sema::Ty::opt(view));
        let mut b = FnBuilder::new(patina_ir::lower::held_item_name(c), vec![], results.clone());
        let none: Vec<Operand> = results
            .iter()
            .map(|t| match t {
                ValTy::I64 => i64c(0),
                ValTy::F64 => Operand::F64(0),
                ValTy::F32 => Operand::F32(0),
                _ => i32c(0),
            })
            .collect();
        let iface = format!("manifold:item/held@{}", self.resolved.version);
        // The local player's active items carrying the item's component.
        let (aw, aw_sig) = self.import(m, &iface, "active-with")?;
        let ret = self.types.result_of(&iface, "active-with")?;
        let (po, ok, _) = self.types.result_payload(&ret)?;
        let item = self
            .types
            .list_element(&ok.ok_or("`held.active-with` gives nothing")?)?;
        let (place_at, place_ty) = self.types.field(&item, "place")?;
        let (opt_place, place_rec) = self.types.option_payload(&place_ty)?;
        let (section_at, _) = self.types.field(&place_rec, "section")?;
        let (index_at, _) = self.types.field(&place_rec, "index")?;
        let (key, key_len) = Self::text(m, &format!("{}:{}", self.key_ns, snake(&comp.name)));
        let rp = Self::alloc(&mut b, self.types.size(&ret).max(16), 8);
        let args = vec![key, key_len, l(rp)];
        self.checked_read(&aw_sig, &args, &b)?;
        b.emit(Inst::Call {
            callee: aw,
            args,
            results: vec![],
        });
        let failed = b.load(MemTy::U8, l(rp), 0);
        b.if_(l(failed), |b| b.ret(none.clone()));
        let at = b.load(MemTy::I32, l(rp), po);
        let n = b.load(MemTy::I32, l(rp), po + 4);
        let empty = b.un(UnOp::Eqz, ValTy::I32, l(n));
        b.if_(l(empty), |b| b.ret(none.clone()));
        let placed = b.load(MemTy::U8, l(at), place_at);
        let unplaced = b.un(UnOp::Eqz, ValTy::I32, l(placed));
        b.if_(l(unplaced), |b| b.ret(none.clone()));
        let section = b.load(MemTy::U8, l(at), place_at + opt_place + section_at);
        let index = b.load(MemTy::I32, l(at), place_at + opt_place + index_at);
        // A frame of the item: each synced part from the stack, else its start.
        let frame = Self::alloc(&mut b, fr.layout.size.max(SLOT), 8);
        let defaults = item_defaults(comp, prelude, registries, self.text_form().as_ref())?;
        let (so, so_sig) = self.import(m, &iface, "state-of")?;
        let so_ret = self.types.result_of(&iface, "state-of")?;
        let (spo, sok, _) = self.types.result_payload(&so_ret)?;
        let (opt_po, _) = self
            .types
            .option_payload(&sok.ok_or("`held.state-of` gives nothing")?)?;
        for (part, default) in item_parts(comp).iter().zip(&defaults) {
            if part.settings || part.vars.is_empty() {
                continue;
            }
            let start = Operand::Data(m.data(default.clone()));
            let sp = b.set(ValTy::I32, Expr::Op(start));
            let sl = b.set(ValTy::I32, Expr::Op(i32c(default.len() as i32)));
            if part.audience != Audience::Server {
                let (pk, pkl) = Self::text(m, &part.key(self.key_ns));
                let rp = Self::alloc(&mut b, self.types.size(&so_ret).max(16), 8);
                let args = vec![l(section), l(index), pk, pkl, l(rp)];
                self.checked_read(&so_sig, &args, &b)?;
                b.emit(Inst::Call {
                    callee: so.clone(),
                    args,
                    results: vec![],
                });
                let failed = b.load(MemTy::U8, l(rp), 0);
                let fine = b.un(UnOp::Eqz, ValTy::I32, l(failed));
                let some = b.load(MemTy::U8, l(rp), spo);
                let read = b.bin32(BinOp::And, l(fine), l(some));
                b.if_(l(read), |b| {
                    let p = b.load(MemTy::I32, l(rp), spo + opt_po);
                    let n = b.load(MemTy::I32, l(rp), spo + opt_po + 4);
                    b.assign(sp, Expr::Op(l(p)));
                    b.assign(sl, Expr::Op(l(n)));
                });
            }
            b.call_fn(
                &crate::glue::decode_name(self.key_ns, part),
                vec![l(sp), l(sl), l(frame)],
                &[],
            );
        }
        // The answer: it is there, then each synced var's values from its slot.
        let mut out = vec![i32c(1)];
        for (vi, v) in comp.vars.iter().enumerate() {
            if v.audience == Audience::Server {
                continue;
            }
            let slot = fr.layout.var(vi);
            match stored(slot.ty) {
                Stored::I64 => out.push(l(b.load(MemTy::I64, l(frame), slot.offset))),
                Stored::F64 => out.push(l(b.load(MemTy::F64, l(frame), slot.offset))),
                Stored::I32 => out.push(l(b.load(MemTy::I32, l(frame), slot.offset))),
                Stored::Bytes => {
                    out.push(l(b.load(MemTy::I32, l(frame), slot.offset)));
                    out.push(l(b.load(MemTy::I32, l(frame), slot.offset + 4)));
                }
                Stored::Cells(_) => {
                    for (k, t) in patina_ir::lower::flat(slot.ty).into_iter().enumerate() {
                        let mem = match t {
                            ValTy::I64 => MemTy::I64,
                            ValTy::F64 => MemTy::F64,
                            _ => MemTy::I32,
                        };
                        out.push(l(b.load(mem, l(frame), slot.offset + SLOT * k as u32)));
                    }
                }
            }
        }
        b.ret(out);
        Ok(b.finish())
    }

    /// The key of the item's cooldown `group` (pointer `gp`, length `gn`) in the
    /// record `rec`: `<group>#<shared>`, a cooldown on the holder's body for this
    /// item alone. Both machines know the item's `shared` identity, so a predicted
    /// press keys it alike on each; two stacks of one kind and data are one item
    /// and share it, two Unique items never do [items-1, R5]. The host keeps every
    /// key under the mod's id.
    fn item_cooldown_key(b: &mut FnBuilder, rec: Local, gp: Local, gn: Local) -> (Local, Local) {
        let shared = b.load(MemTy::I64, l(rec), REC_SHARED);
        Self::cooldown_key_of(b, shared, gp, gn)
    }

    /// The key of the cooldown `group` for the item whose id is `shared`:
    /// `<group>#<shared>`, what [`Self::item_cooldown_key`] makes for the run's own
    /// item, so `item.cooldown_ready(g)` and `holder.item_cooldown_ready(g, item:
    /// item.id)` are one cooldown [O6].
    fn cooldown_key_of(b: &mut FnBuilder, shared: Local, gp: Local, gn: Local) -> (Local, Local) {
        let digits = b.call_fn(
            patina_ir::runtime::INT_TO_STR,
            vec![l(shared)],
            &[ValTy::I32, ValTy::I32],
        );
        let (dp, dn) = (digits[0], digits[1]);
        let head = b.bin32(BinOp::Add, l(gn), i32c(1));
        let n = b.bin32(BinOp::Add, l(head), l(dn));
        let buf = b.call_fn(
            patina_ir::runtime::ALLOC,
            vec![l(n), i32c(1)],
            &[ValTy::I32],
        )[0];
        b.emit(Inst::Copy {
            dst: l(buf),
            src: l(gp),
            len: l(gn),
        });
        let hash = b.bin32(BinOp::Add, l(buf), l(gn));
        b.store(MemTy::U8, l(hash), 0, i32c(i32::from(b'#')));
        let tail = b.bin32(BinOp::Add, l(buf), l(head));
        b.emit(Inst::Copy {
            dst: l(tail),
            src: l(dp),
            len: l(dn),
        });
        (buf, n)
    }

    /// [`ITEM_ID`]: the run's item's id, 0 when it is gone (a cancelled task's
    /// resume), which no item has.
    pub fn item_id_fn(&self, m: &mut Module) -> Function {
        let g = self.item_global(m);
        let mut b = FnBuilder::new(ITEM_ID, vec![], vec![ValTy::I64]);
        let r = b.set(ValTy::I32, Expr::Op(Operand::Global(g)));
        let shared = b.load(MemTy::I64, l(r), REC_SHARED);
        b.ret(vec![l(shared)]);
        b.finish()
    }

    /// [`ENTITY_ITEM_COOLDOWN_READY`]: the entity's
    /// [`crate::predicted::COOLDOWN_READY`] for the item's key. No item's (an id of
    /// 0) is ready [O6].
    pub fn entity_item_cooldown_ready_fn() -> Function {
        let mut b = FnBuilder::new(
            ENTITY_ITEM_COOLDOWN_READY,
            vec![ValTy::I64, ValTy::I64, ValTy::I32, ValTy::I32, ValTy::I64],
            vec![ValTy::I32],
        );
        let shared = b.param(4);
        let gone = b.un(UnOp::Eqz, ValTy::I64, l(shared));
        b.if_(l(gone), |b| b.ret(vec![i32c(1)]));
        let (gp, gn) = (b.param(2), b.param(3));
        let (kp, kn) = Self::cooldown_key_of(&mut b, shared, gp, gn);
        let ready = b.call_fn(
            crate::predicted::COOLDOWN_READY,
            vec![l(b.param(0)), l(b.param(1)), l(kp), l(kn)],
            &[ValTy::I32],
        )[0];
        b.ret(vec![l(ready)]);
        b.finish()
    }

    /// [`ENTITY_ITEM_START_COOLDOWN`]: the entity's
    /// [`crate::predicted::START_COOLDOWN`] for the item's key. No item has nothing
    /// to cool [O6].
    pub fn entity_item_start_cooldown_fn() -> Function {
        let mut b = FnBuilder::new(
            ENTITY_ITEM_START_COOLDOWN,
            vec![
                ValTy::I64,
                ValTy::I64,
                ValTy::I32,
                ValTy::I32,
                ValTy::I64,
                ValTy::F64,
            ],
            vec![],
        );
        let shared = b.param(4);
        let gone = b.un(UnOp::Eqz, ValTy::I64, l(shared));
        b.if_(l(gone), |b| b.ret(vec![]));
        let (gp, gn) = (b.param(2), b.param(3));
        let (kp, kn) = Self::cooldown_key_of(&mut b, shared, gp, gn);
        b.call_fn(
            crate::predicted::START_COOLDOWN,
            vec![l(b.param(0)), l(b.param(1)), l(kp), l(kn), l(b.param(5))],
            &[],
        );
        b.ret(vec![]);
        b.finish()
    }

    /// [`ITEM_COOLDOWN_READY`]: the holder's [`crate::predicted::COOLDOWN_READY`]
    /// for the item's key. A gone item's (a cancelled task's resume) is ready.
    pub fn item_cooldown_ready_fn(&self, m: &mut Module) -> Function {
        let g = self.item_global(m);
        let mut b = FnBuilder::new(
            ITEM_COOLDOWN_READY,
            vec![ValTy::I32, ValTy::I32],
            vec![ValTy::I32],
        );
        let r = b.set(ValTy::I32, Expr::Op(Operand::Global(g)));
        let shared = b.load(MemTy::I64, l(r), REC_SHARED);
        let gone = b.un(UnOp::Eqz, ValTy::I64, l(shared));
        b.if_(l(gone), |b| b.ret(vec![i32c(1)]));
        let (gp, gn) = (b.param(0), b.param(1));
        let (kp, kn) = Self::item_cooldown_key(&mut b, r, gp, gn);
        let holder = b.load(MemTy::I64, l(r), REC_HOLDER);
        let holder_id = b.load(MemTy::I64, l(r), REC_HOLDER_ID);
        let ready = b.call_fn(
            crate::predicted::COOLDOWN_READY,
            vec![l(holder), l(holder_id), l(kp), l(kn)],
            &[ValTy::I32],
        )[0];
        b.ret(vec![l(ready)]);
        b.finish()
    }

    /// [`ITEM_START_COOLDOWN`]: the holder's [`crate::predicted::START_COOLDOWN`]
    /// for the item's key. A gone item has nothing to cool.
    pub fn item_start_cooldown_fn(&self, m: &mut Module) -> Function {
        let g = self.item_global(m);
        let mut b = FnBuilder::new(
            ITEM_START_COOLDOWN,
            vec![ValTy::I32, ValTy::I32, ValTy::F64],
            vec![],
        );
        let r = b.set(ValTy::I32, Expr::Op(Operand::Global(g)));
        let shared = b.load(MemTy::I64, l(r), REC_SHARED);
        let gone = b.un(UnOp::Eqz, ValTy::I64, l(shared));
        b.if_(l(gone), |b| b.ret(vec![]));
        let (gp, gn) = (b.param(0), b.param(1));
        let (kp, kn) = Self::item_cooldown_key(&mut b, r, gp, gn);
        let holder = b.load(MemTy::I64, l(r), REC_HOLDER);
        let holder_id = b.load(MemTy::I64, l(r), REC_HOLDER_ID);
        b.call_fn(
            crate::predicted::START_COOLDOWN,
            vec![l(holder), l(holder_id), l(kp), l(kn), l(b.param(2))],
            &[],
        );
        b.ret(vec![]);
        b.finish()
    }

    /// One part of the run's stack's state (`amounts.read-state`), else the part's
    /// declared starting values: the bytes, decoded into `frame`. Gives the bytes the
    /// run started from.
    #[allow(clippy::too_many_arguments)]
    fn item_read_part(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        part: &Part,
        default: &[u8],
        rec: Local,
        frame: Local,
        found: Option<Local>,
        via: ReadVia,
    ) -> Result<(Local, Local), String> {
        let iface = self.amounts_if();
        let (read, sig) = self.import(m, &iface, "read-state")?;
        let shown = match via {
            ReadVia::Predicted => Some(self.import(m, &iface, "state-of")?.0),
            ReadVia::Drafts => None,
        };
        let ret = self.types.result_of(&iface, "read-state")?;
        let (po, ok, _) = self.types.result_payload(&ret)?;
        let (opt_po, _) = self
            .types
            .option_payload(&ok.ok_or("`amounts.read-state` gives nothing")?)?;
        let (key, key_len) = Self::text(m, &part.key(self.key_ns));
        let rp = Self::alloc(b, self.types.size(&ret).max(16), 8);
        let holder = b.load(MemTy::I64, l(rec), REC_HOLDER);
        let section = b.load(MemTy::I32, l(rec), REC_SECTION);
        let index = b.load(MemTy::I32, l(rec), REC_INDEX);
        let args = vec![l(holder), l(section), l(index), key, key_len, l(rp)];
        self.checked_read(&sig, &args, b)?;
        let (def, def_len) = (
            Operand::Data(m.data(default.to_vec())),
            i32c(default.len() as i32),
        );
        let sp = b.set(ValTy::I32, Expr::Op(def));
        let sl = b.set(ValTy::I32, Expr::Op(def_len));
        // Not found (a task's item that stopped being active): its starting values.
        let go = match found {
            Some(f) => l(f),
            None => i32c(1),
        };
        let mut failed = Ok(());
        b.if_(go, |b| {
            match &shown {
                None => b.emit(Inst::Call {
                    callee: read,
                    args,
                    results: vec![],
                }),
                // On the server, in a block of its own; on the presser's machine its
                // synced parts as it shows them, the server's own its starting values.
                Some(state_of) => {
                    let on_server =
                        b.call_fn(patina_ir::lower::SERVER_BEGIN, vec![], &[ValTy::I32])[0];
                    b.if_else(
                        l(on_server),
                        |b| {
                            b.emit(Inst::Call {
                                callee: read.clone(),
                                args: args.clone(),
                                results: vec![],
                            });
                            b.call_fn(patina_ir::lower::SERVER_END, vec![], &[]);
                        },
                        |b| {
                            if part.audience == Audience::Server {
                                // Nothing read: an ok of none.
                                b.store(MemTy::I32, l(rp), 0, i32c(0));
                                b.store(MemTy::I32, l(rp), po, i32c(0));
                            } else {
                                b.emit(Inst::Call {
                                    callee: state_of.clone(),
                                    args: args.clone(),
                                    results: vec![],
                                });
                            }
                        },
                    );
                }
            }
            failed = self.refuse_saying(
                b,
                m,
                &ret,
                rp,
                "the item's state was not read from its stack",
                &[],
                &AMOUNT_WORDS,
            );
            let some = b.load(MemTy::U8, l(rp), po);
            b.if_(l(some), |b| {
                let p = b.load(MemTy::I32, l(rp), po + opt_po);
                let n = b.load(MemTy::I32, l(rp), po + opt_po + 4);
                b.assign(sp, Expr::Op(l(p)));
                b.assign(sl, Expr::Op(l(n)));
            });
        });
        failed?;
        b.call_fn(
            &crate::glue::decode_name(self.key_ns, part),
            vec![l(sp), l(sl), l(frame)],
            &[],
        );
        Ok((sp, sl))
    }

    /// One part written back to the run's stack when it differs from what the run
    /// started from (`amounts.write-state`, checked at the call, applied when the
    /// run commits). In a predicted run a synced part is written on both machines,
    /// the reaction's write (the server applies it at once, the player's machine
    /// shows it until its container covers it; R12.4), and a plain part on the
    /// server, in a block of its own.
    #[allow(clippy::too_many_arguments)]
    fn item_write_part(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        part: &Part,
        rec: Local,
        frame: Local,
        started: (Local, Local),
        found: Option<Local>,
        via: ReadVia,
    ) -> Result<(), String> {
        let iface = self.amounts_if();
        let (write, sig) = self.import(m, &iface, "write-state")?;
        let ret = self.types.result_of(&iface, "write-state")?;
        let uid_ty = self.types.param_of(&iface, "write-state", "uid")?;
        let uid_flat = self.types.flat(&uid_ty)?;
        let r = b.call_fn(
            &crate::glue::encode_name(self.key_ns, part),
            vec![l(frame)],
            &[ValTy::I32, ValTy::I32],
        );
        let (bytes, len) = (r[0], r[1]);
        let same = b.call_fn(
            patina_ir::runtime::STR_EQ,
            vec![l(bytes), l(len), l(started.0), l(started.1)],
            &[ValTy::I32],
        )[0];
        let changed = b.un(UnOp::Eqz, ValTy::I32, l(same));
        // A task's item that stopped being active keeps nothing.
        let changed = match found {
            Some(f) => b.bin32(BinOp::And, l(changed), l(f)),
            None => changed,
        };
        let (key, key_len) = Self::text(m, &part.key(self.key_ns));
        let rp = Self::alloc(b, self.types.size(&ret).max(16), 8);
        let holder = b.load(MemTy::I64, l(rec), REC_HOLDER);
        let section = b.load(MemTy::I32, l(rec), REC_SECTION);
        let index = b.load(MemTy::I32, l(rec), REC_INDEX);
        let kind = b.load(MemTy::I32, l(rec), REC_KIND);
        let kind_len = b.load(MemTy::I32, l(rec), REC_KIND + 4);
        let has_uid = b.load(MemTy::I32, l(rec), REC_HAS_UID);
        let uid = b.load(MemTy::I64, l(rec), REC_UID);
        let mut args = vec![l(holder), l(section), l(index), l(kind), l(kind_len)];
        args.extend(fill(vec![l(has_uid), l(uid)], &uid_flat));
        args.extend([key, key_len, l(bytes), l(len), l(rp)]);
        self.checked_read(&sig, &args, b)?;
        let predicted_synced = via == ReadVia::Predicted && part.audience != Audience::Server;
        if predicted_synced && !self.resolved.item_predicted_writes {
            return Err(format!(
                "this engine predicts no item var write (`{}`): its contract lacks `features.item_predicted_writes`",
                part.key(self.key_ns)
            ));
        }
        let mut failed = Ok(());
        b.if_(l(changed), |b| {
            // A plain part of a predicted run is written on the server, in a block
            // of its own.
            let on_server = match via {
                ReadVia::Predicted if !predicted_synced => {
                    Some(b.call_fn(patina_ir::lower::SERVER_BEGIN, vec![], &[ValTy::I32])[0])
                }
                ReadVia::Predicted | ReadVia::Drafts => None,
            };
            let go = on_server.map_or(i32c(1), l);
            b.if_(go, |b| {
                b.emit(Inst::Call {
                    callee: write.clone(),
                    args,
                    results: vec![],
                });
                failed = self.refuse_saying(
                    b,
                    m,
                    &ret,
                    rp,
                    "the item's state was not kept on its stack",
                    &[],
                    &AMOUNT_WORDS,
                );
                if on_server.is_some() {
                    b.call_fn(patina_ir::lower::SERVER_END, vec![], &[]);
                }
            });
        });
        failed
    }

    /// The item's settings into its frame: `kind-settings.of("manifold:item-kind",
    /// key)`, a postcard list of each declared setting's name and its value as RON
    /// text, in the mod's order, defaults filled [O6, as a block's B1].
    fn item_settings_into(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        fr: &Frame<'_>,
        kind: &str,
        frame: Local,
    ) -> Result<(), String> {
        let c = fr.component;
        let iface = format!("manifold:storage/kind-settings@{}", self.resolved.version);
        let (of, sig) = self.import(m, &iface, "of")?;
        let ret = self.types.result_of(&iface, "of")?;
        let (opt_po, _) = self.types.option_payload(&ret)?;
        let (reg, reg_len) = Self::text(m, "manifold:item-kind");
        let (key_at, key_len) = Self::text(m, kind);
        let (odd, odd_len) = Self::text(
            m,
            &format!(
                "the game's settings for `{}` are not the ones its script declares",
                c.name
            ),
        );
        if m.function(crate::blocks::TEXT_INT).is_none() {
            m.functions.push(crate::blocks::text_int_fn());
        }
        if m.function(crate::blocks::TEXT_FLOAT).is_none() {
            m.functions.push(crate::blocks::text_float_fn());
        }
        let rp = Self::alloc(b, self.types.size(&ret).max(16), 8);
        let args = vec![reg, reg_len, key_at, key_len, l(rp)];
        self.checked(&sig, &args, b)?;
        b.emit(Inst::Call {
            callee: of,
            args,
            results: vec![],
        });
        // A kind that gives no settings keeps the declared starting values.
        let some = b.load(MemTy::U8, l(rp), 0);
        let mut failure = Ok(());
        b.if_(l(some), |b| {
            let ptr = b.load(MemTy::I32, l(rp), opt_po);
            let p = b.set(ValTy::I32, Expr::Op(l(ptr)));
            let count = read_varint32(b, p);
            let wrong = b.bin32(BinOp::Ne, l(count), i32c(c.settings.len() as i32));
            b.if_(l(wrong), |b| {
                b.call_fn(FAIL_HERE, vec![odd.clone(), odd_len.clone()], &[]);
            });
            for (i, s) in c.settings.iter().enumerate() {
                let n = read_varint32(b, p);
                b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(n)));
                let vl = read_varint32(b, p);
                let vp = b.set(ValTy::I32, Expr::Op(l(p)));
                b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(vl)));
                let slot = fr.layout.setting(i);
                match patina_ir::frame::stored(s.ty) {
                    patina_ir::frame::Stored::I64 => {
                        let v = b.call_fn(crate::blocks::TEXT_INT, vec![l(vp), l(vl)], &[ValTy::I64])[0];
                        b.store(MemTy::I64, l(frame), slot.offset, l(v));
                    }
                    patina_ir::frame::Stored::F64 => {
                        let v =
                            b.call_fn(crate::blocks::TEXT_FLOAT, vec![l(vp), l(vl)], &[ValTy::F64])[0];
                        b.store(MemTy::F64, l(frame), slot.offset, l(v));
                    }
                    patina_ir::frame::Stored::I32 if s.ty == Ty::Bool => {
                        let c0 = b.load(MemTy::U8, l(vp), 0);
                        let t = b.bin32(BinOp::Eq, l(c0), i32c(i32::from(b't')));
                        b.store(MemTy::I32, l(frame), slot.offset, l(t));
                    }
                    patina_ir::frame::Stored::Bytes => {
                        let (at, len) = (
                            b.set(ValTy::I32, Expr::Op(l(vp))),
                            b.set(ValTy::I32, Expr::Op(l(vl))),
                        );
                        let c0 = b.load(MemTy::U8, l(vp), 0);
                        let quoted = b.bin32(BinOp::Eq, l(c0), i32c(i32::from(b'"')));
                        b.if_(l(quoted), |b| {
                            b.assign(at, Expr::Bin(BinOp::Add, ValTy::I32, l(at), i32c(1)));
                            b.assign(len, Expr::Bin(BinOp::Sub, ValTy::I32, l(len), i32c(2)));
                        });
                        b.store(MemTy::I32, l(frame), slot.offset, l(at));
                        b.store(MemTy::I32, l(frame), slot.offset + 4, l(len));
                    }
                    _ => {
                        failure = Err(format!(
                            "`{}`'s setting `{}` is of a type an item's kind settings don't carry in this compiler",
                            c.name, s.name
                        ));
                    }
                }
            }
        });
        failure
    }

    /// [`dispatch_name`]`(c)`: run item `c`'s handler for one record of its
    /// activity, in its own nested run. Its parameters: the bundle, the holder
    /// (handle, lasting id), whether it became active, the cause (0 changed, 1
    /// loaded, 2 unloaded), the slot (case, key pointer, length), the kind's key
    /// (pointer, length), the uid (whether, value), the count, the stack's place
    /// (whether, section, index), its lasting identity and its identity within the
    /// session (`shared`). A load runs `on load`, a real equip `on equipped`
    /// and a real unequip `on unequipped`; an unload runs nothing [items-1, R7].
    #[allow(clippy::too_many_arguments)]
    pub fn item_dispatch_fn(
        &self,
        m: &mut Module,
        run: &ItemRun<'_>,
        frames: &[Frame<'_>],
        prelude: &HostPrelude,
        registries: &BTreeMap<String, String>,
    ) -> Result<Function, String> {
        let fr = &frames[run.component];
        let c = fr.component;
        let v = &self.resolved.version;
        let journal = format!("manifold:core/journal@{v}");
        let (begin, _) = self.import(m, &journal, "begin")?;
        let (commit, _) = self.import(m, &journal, "commit")?;
        let diag = format!("manifold:core/diagnostics@{v}");
        let (enter, _) = self.import(m, &diag, "enter")?;
        let (leave, _) = self.import(m, &diag, "leave")?;
        let g = self.item_global(m);
        let mut params = vec![
            ValTy::I32, // bundle
            ValTy::I64, // holder
            ValTy::I64, // holder id
            ValTy::I32, // equipped
            ValTy::I32, // cause
            ValTy::I32, // slot case
            ValTy::I32, // slot key
            ValTy::I32,
            ValTy::I32, // kind key
            ValTy::I32,
            ValTy::I32, // has uid
            ValTy::I64, // uid
            ValTy::I32, // count
            ValTy::I32, // has place
            ValTy::I32, // section
            ValTy::I32, // index
            ValTy::I64, // identity
            ValTy::I64, // shared
        ];
        params.shrink_to_fit();
        let mut b = FnBuilder::new(dispatch_name(run.component), params, vec![]);
        let p = |b: &FnBuilder, i: usize| b.param(i);
        let (bundle, holder, holder_id, equipped, cause) =
            (p(&b, 0), p(&b, 1), p(&b, 2), p(&b, 3), p(&b, 4));
        let (slot_case, slot_p, slot_n) = (p(&b, 5), p(&b, 6), p(&b, 7));
        let (kind_p, kind_n, has_uid, uid, count) =
            (p(&b, 8), p(&b, 9), p(&b, 10), p(&b, 11), p(&b, 12));
        let (has_place, section, index) = (p(&b, 13), p(&b, 14), p(&b, 15));
        let (identity, shared) = (p(&b, 16), p(&b, 17));
        // A holder that is gone: no stack to run for.
        let gone = b.un(UnOp::Eqz, ValTy::I32, l(has_place));
        b.if_(l(gone), |b| b.ret(vec![]));
        let defaults = item_defaults(c, prelude, registries, self.text_form().as_ref())?;
        let mut failure = Ok(());
        let mut each = |b: &mut FnBuilder,
                        which: Option<(&patina_sema::items::HandlerSig, u32)>,
                        when: Operand| {
            let Some((h, label)) = which else { return };
            b.if_(when, |b| {
                b.call(begin.clone(), vec![], &[ValTy::I32]);
                b.emit(Inst::Call {
                    callee: enter.clone(),
                    args: vec![i32c(label as i32), i64c(0)],
                    results: vec![],
                });
                // The stack's record, at the item global for the run.
                let rec = Self::alloc(b, REC_SIZE, 8);
                b.store(MemTy::I64, l(rec), REC_HOLDER, l(holder));
                b.store(MemTy::I64, l(rec), REC_HOLDER_ID, l(holder_id));
                b.store(MemTy::I32, l(rec), REC_SECTION, l(section));
                b.store(MemTy::I32, l(rec), REC_INDEX, l(index));
                b.store(MemTy::I32, l(rec), REC_KIND, l(kind_p));
                b.store(MemTy::I32, l(rec), REC_KIND + 4, l(kind_n));
                b.store(MemTy::I32, l(rec), REC_HAS_UID, l(has_uid));
                b.store(MemTy::I64, l(rec), REC_UID, l(uid));
                b.store(MemTy::I32, l(rec), REC_COUNT, l(count));
                b.store(MemTy::I32, l(rec), REC_SLOT, l(slot_case));
                b.store(MemTy::I32, l(rec), REC_SLOT + 4, l(slot_p));
                b.store(MemTy::I32, l(rec), REC_SLOT + 8, l(slot_n));
                b.store(MemTy::I64, l(rec), REC_SHARED, l(shared));
                b.store(MemTy::I64, l(rec), REC_IDENTITY, l(identity));
                let before = b.set(ValTy::I32, Expr::Op(Operand::Global(g)));
                b.emit(Inst::SetGlobal(g, l(rec)));
                match self.item_open(
                    m,
                    b,
                    run.component,
                    fr,
                    &run.kind,
                    rec,
                    holder,
                    bundle,
                    &defaults,
                    None,
                    ReadVia::Drafts,
                ) {
                    Ok((ctx, frame, started)) => {
                        let mut args = vec![l(ctx), l(holder), l(holder_id)];
                        if !h.params.is_empty() {
                            args.extend([l(slot_case), l(slot_p), l(slot_n)]);
                        }
                        b.call_fn(&h.qualified, args, &[]);
                        if let Err(e) =
                            self.item_close(m, b, c, rec, frame, &started, None, ReadVia::Drafts)
                        {
                            failure = Err(e);
                        }
                    }
                    Err(e) => failure = Err(e),
                }
                b.emit(Inst::SetGlobal(g, l(before)));
                b.emit(Inst::Call {
                    callee: leave.clone(),
                    args: vec![i64c(0)],
                    results: vec![],
                });
                b.call(commit.clone(), vec![], &[ValTy::I32]);
            });
        };
        let changed = b.bin32(BinOp::Eq, l(cause), i32c(0));
        let loaded = b.bin32(BinOp::Eq, l(cause), i32c(1));
        let unequipped = b.un(UnOp::Eqz, ValTy::I32, l(equipped));
        let on_equip = b.bin32(BinOp::And, l(changed), l(equipped));
        let on_unequip = b.bin32(BinOp::And, l(changed), l(unequipped));
        let on_load = b.bin32(BinOp::And, l(loaded), l(equipped));
        each(&mut b, run.equipped, l(on_equip));
        each(&mut b, run.unequipped, l(on_unequip));
        each(&mut b, run.load, l(on_load));
        failure?;
        b.ret(vec![]);
        Ok(b.finish())
    }

    /// An item's offered trait function on a stack another mod's call names
    /// (`plugin-item-calls`) [items-1, R12.5]: the stack's run as an equip event's
    /// is, inside the caller's run (no journal of its own): the stack's record at
    /// the item global, the item's frame read from the stack through the run's
    /// drafts, the function on it, what it changed written back, and the reply's
    /// bytes. `(bundle, holder, holder id, section, index, kind (pointer, length),
    /// has uid, uid, count, shared, identity, args (pointer, length)) -> reply`.
    pub fn item_offer_entry(
        &self,
        m: &mut Module,
        o: &crate::offers::Offered<'_>,
        prelude: &HostPrelude,
        frames: &[Frame<'_>],
        kind: &str,
        defaults: &[Vec<u8>],
    ) -> Result<Function, String> {
        let tf = &prelude.traits[o.trait_id as usize].fns[o.method];
        let fr = &frames[o.component];
        let c = fr.component;
        let g = self.item_global(m);
        let mut b = FnBuilder::new(
            item_offer_name(&o.func.qualified),
            vec![
                ValTy::I32, // bundle
                ValTy::I64, // holder
                ValTy::I64, // holder id
                ValTy::I32, // section
                ValTy::I32, // index
                ValTy::I32, // kind key
                ValTy::I32,
                ValTy::I32, // has uid
                ValTy::I64, // uid
                ValTy::I32, // count
                ValTy::I64, // shared
                ValTy::I64, // identity
                ValTy::I32, // args
                ValTy::I32,
            ],
            vec![ValTy::I32, ValTy::I32],
        );
        let p = |b: &FnBuilder, i: usize| b.param(i);
        let (bundle, holder, holder_id, section, index) =
            (p(&b, 0), p(&b, 1), p(&b, 2), p(&b, 3), p(&b, 4));
        let (kind_p, kind_n, has_uid, uid, count) =
            (p(&b, 5), p(&b, 6), p(&b, 7), p(&b, 8), p(&b, 9));
        let (shared, identity, args) = (p(&b, 10), p(&b, 11), p(&b, 12));
        b.emit(Inst::SetGlobal(self.bundle_global, l(bundle)));
        // The stack's record: carried, as far as its code can tell (a call names a
        // stack, not where it is active).
        let rec = Self::alloc(&mut b, REC_SIZE, 8);
        b.store(MemTy::I64, l(rec), REC_HOLDER, l(holder));
        b.store(MemTy::I64, l(rec), REC_HOLDER_ID, l(holder_id));
        b.store(MemTy::I32, l(rec), REC_SECTION, l(section));
        b.store(MemTy::I32, l(rec), REC_INDEX, l(index));
        b.store(MemTy::I32, l(rec), REC_KIND, l(kind_p));
        b.store(MemTy::I32, l(rec), REC_KIND + 4, l(kind_n));
        b.store(MemTy::I32, l(rec), REC_HAS_UID, l(has_uid));
        b.store(MemTy::I64, l(rec), REC_UID, l(uid));
        b.store(MemTy::I32, l(rec), REC_COUNT, l(count));
        b.store(MemTy::I32, l(rec), REC_SLOT, i32c(1));
        b.store(MemTy::I32, l(rec), REC_SLOT + 4, i32c(0));
        b.store(MemTy::I32, l(rec), REC_SLOT + 8, i32c(0));
        b.store(MemTy::I64, l(rec), REC_SHARED, l(shared));
        b.store(MemTy::I64, l(rec), REC_IDENTITY, l(identity));
        let before = b.set(ValTy::I32, Expr::Op(Operand::Global(g)));
        b.emit(Inst::SetGlobal(g, l(rec)));
        let (ctx, frame, started) = self.item_open(
            m,
            &mut b,
            o.component,
            fr,
            kind,
            rec,
            holder,
            bundle,
            defaults,
            None,
            ReadVia::Drafts,
        )?;
        let at = b.set(ValTy::I32, Expr::Op(l(args)));
        let mut call_args = vec![l(ctx), l(holder), l(holder_id)];
        for (_, ty) in &tf.params {
            let outs: Vec<Local> = patina_ir::lower::flat(*ty)
                .into_iter()
                .map(|t| b.local(t))
                .collect();
            crate::wire::decode(&mut b, *ty, &outs, &mut 0, at);
            call_args.extend(outs.into_iter().map(l));
        }
        let r = b.call_fn(
            &o.func.qualified,
            call_args,
            &patina_ir::lower::flat(tf.ret),
        );
        self.item_close(m, &mut b, c, rec, frame, &started, None, ReadVia::Drafts)?;
        b.emit(Inst::SetGlobal(g, l(before)));
        let reply = crate::offers::reply_bytes(&mut b, tf.ret, &r);
        b.ret(reply.to_vec());
        Ok(b.finish())
    }

    /// `manifold:ecs/plugin-item-calls#call-on-item`: another mod's call of a
    /// function one of the mod's items offers, on a stack of its kind, by the
    /// function's id [items-1, R12.5]. `offered`: each id and its entry
    /// ([`Self::item_offer_entry`]). Its parameters are over the canonical ABI's
    /// flat limit, so they come as one record in memory, read field by field.
    pub fn item_calls_export(
        &self,
        m: &mut Module,
        offered: &[(u64, String)],
    ) -> Result<(), String> {
        let v = &self.resolved.version;
        let iface = format!("manifold:ecs/plugin-item-calls@{v}");
        let sig = patina_wasm::abi::export_sig(self.types.resolve, &iface, "call-on-item")?;
        if !sig.indirect_params || sig.params != [ValTy::I32] {
            return Err(format!(
                "plugin-item-calls.call-on-item takes {:?} here, not what this compiler knows",
                sig.params
            ));
        }
        // Where each parameter, and each field of the stack's record, is.
        let names = ["bundle", "caller", "item", "function", "args"];
        let tys = names
            .iter()
            .map(|n| self.types.param_of(&iface, "call-on-item", n))
            .collect::<Result<Vec<_>, _>>()?;
        let at = self.types.layouts.offsets(&tys);
        let item = at[2];
        let field =
            |name: &str| -> Result<u32, String> { Ok(item + self.types.field(&tys[2], name)?.0) };
        let holder = field("holder")?;
        let holder_id = field("holder-id")?;
        let section = field("section")?;
        let index = field("index")?;
        let kind = field("kind")?;
        let uid = field("uid")?;
        let (_, uid_ty) = self.types.field(&tys[2], "uid")?;
        let (uid_payload, _) = self.types.option_payload(&uid_ty)?;
        let count = field("count")?;
        let shared = field("shared")?;
        let identity = field("identity")?;
        let mut b = FnBuilder::new(
            "patina.export.item_call",
            sig.params.clone(),
            sig.results.clone(),
        );
        let rp_in = b.param(0);
        let handle = b.load(MemTy::I32, l(rp_in), at[0]);
        let function = b.load(MemTy::I64, l(rp_in), at[3]);
        let args = b.load(MemTy::I32, l(rp_in), at[4]);
        let len = b.load(MemTy::I32, l(rp_in), at[4] + 4);
        let subject = [
            b.load(MemTy::I64, l(rp_in), holder),
            b.load(MemTy::I64, l(rp_in), holder_id),
            b.load(MemTy::U8, l(rp_in), section),
            b.load(MemTy::I32, l(rp_in), index),
            b.load(MemTy::I32, l(rp_in), kind),
            b.load(MemTy::I32, l(rp_in), kind + 4),
            b.load(MemTy::U8, l(rp_in), uid),
            b.load(MemTy::I64, l(rp_in), uid + uid_payload),
            b.load(MemTy::I32, l(rp_in), count),
            b.load(MemTy::I64, l(rp_in), shared),
            b.load(MemTy::I64, l(rp_in), identity),
        ];
        let out = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let out_len = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let found = b.set(ValTy::I32, Expr::Op(i32c(1)));
        b.block_(|b| {
            for (id, entry) in offered {
                let is = b.bin64(BinOp::Eq, l(function), i64c(*id as i64));
                b.if_(l(is), |b| {
                    let mut a = vec![l(handle)];
                    a.extend(subject.iter().map(|x| l(*x)));
                    a.extend([l(args), l(len)]);
                    let r = b.call_fn(entry, a, &[ValTy::I32, ValTy::I32]);
                    b.assign(out, Expr::Op(l(r[0])));
                    b.assign(out_len, Expr::Op(l(r[1])));
                    b.emit(Inst::Br(1));
                });
            }
            // No arm was the function's.
            b.assign(found, Expr::Op(i32c(0)));
        });
        // The bundle is lent for the call: give the borrow back before returning.
        let drop = patina_ir::Import {
            module: format!("manifold:ecs/resource-bundle@{v}"),
            name: "[resource-drop]resource-bundle-handle".into(),
            params: vec![ValTy::I32],
            results: vec![],
        };
        m.import(drop.clone());
        b.emit(Inst::Call {
            callee: patina_ir::Callee::Import {
                module: drop.module,
                name: drop.name,
            },
            args: vec![l(handle)],
            results: vec![],
        });
        // reply: returned(list<u8>) | failed(list<u8>), an unknown function failing.
        let rp = Self::answer_area(m, 16);
        let failed = b.un(UnOp::Eqz, ValTy::I32, l(found));
        b.store(MemTy::U8, rp.clone(), 0, l(failed));
        b.store(MemTy::I32, rp.clone(), 4, l(out));
        b.store(MemTy::I32, rp.clone(), 8, l(out_len));
        b.ret(vec![rp]);
        let name = sig.module.clone();
        let f = b.finish();
        m.exports.push(patina_ir::Export {
            name: name.clone(),
            func: f.name.clone(),
        });
        m.exports.push(patina_ir::Export {
            name: format!("cabi_post_{name}"),
            func: crate::glue::POST.into(),
        });
        m.functions.push(f);
        Ok(())
    }

    /// The item's frame for a run on the stack the record `rec` names: a frame table
    /// for `holder` with the item's frame at its place, its vars from the stack
    /// (`amounts.read-state`; with `found` false, their starting values), its
    /// settings from kind `kind`. The table, the frame, and each part read with the
    /// bytes it started from, for [`Self::item_close`].
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn item_open(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        component: usize,
        fr: &Frame<'_>,
        kind: &str,
        rec: Local,
        holder: Local,
        bundle: Local,
        defaults: &[Vec<u8>],
        found: Option<Local>,
        via: ReadVia,
    ) -> Result<(Local, Local, StartedParts), String> {
        let c = fr.component;
        let ctx = b.call_fn(
            crate::frames::TABLE,
            vec![l(holder), l(bundle)],
            &[ValTy::I32],
        )[0];
        let frame = b.call_fn(
            crate::frames::NEW,
            vec![i32c(fr.layout.size.max(8) as i32)],
            &[ValTy::I32],
        )[0];
        let text = self.text_form();
        for (i, var) in c.vars.iter().enumerate() {
            Self::store_start(
                b,
                m,
                frame,
                fr.layout.var(i).offset,
                var.ty,
                &var.init,
                text.as_ref(),
            )?;
        }
        for (i, s) in c.settings.iter().enumerate() {
            Self::store_start(
                b,
                m,
                frame,
                fr.layout.setting(i).offset,
                s.ty,
                &s.init,
                text.as_ref(),
            )?;
        }
        if !c.settings.is_empty() {
            self.item_settings_into(m, b, fr, kind, frame)?;
        }
        let mut started = Vec::new();
        for (pi, (part, default)) in item_parts(c).iter().zip(defaults).enumerate() {
            if part.settings || part.vars.is_empty() {
                continue;
            }
            started.push((
                pi,
                self.item_read_part(m, b, part, default, rec, frame, found, via)?,
            ));
        }
        b.store(
            MemTy::I32,
            l(ctx),
            patina_ir::lower::ctx_offset(component as u16),
            l(frame),
        );
        Ok((ctx, frame, started))
    }

    /// The parts a run changed written back to its stack ([`Self::item_open`]'s).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn item_close(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        c: &ComponentSig,
        rec: Local,
        frame: Local,
        started: &[(usize, (Local, Local))],
        found: Option<Local>,
        via: ReadVia,
    ) -> Result<(), String> {
        let parts = item_parts(c);
        for (pi, s) in started {
            self.item_write_part(m, b, &parts[*pi], rec, frame, *s, found, via)?;
        }
        Ok(())
    }

    /// The active item of the entity with handle `holder` (lasting id `holder_id`)
    /// whose lasting identity is `identity`, among those of kind `kind`'s item
    /// component (`amounts.active-with`), into the record `rec`; whether one was
    /// found [items-1, I-E5].
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn item_find(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        kind: &str,
        holder: Local,
        holder_id: Local,
        identity: Local,
        rec: Local,
    ) -> Result<Local, String> {
        let list = self.active_with(m, b, kind, holder)?;
        let found = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let i = b.set(ValTy::I32, Expr::Op(i32c(0)));
        let n = b.load(MemTy::I32, l(list), 4);
        let at = b.load(MemTy::I32, l(list), 0);
        let size = self.active_item_size()? as i32;
        let mut failure = Ok(());
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeS, l(i), l(n));
            b.emit(Inst::BrIf(l(done), 1));
            let off = b.bin32(BinOp::Mul, l(i), i32c(size));
            let e = b.bin32(BinOp::Add, l(at), l(off));
            b.assign(i, Expr::Bin(BinOp::Add, ValTy::I32, l(i), i32c(1)));
            match self.active_item_fields() {
                Ok(f) => {
                    let has = b.load(MemTy::U8, l(e), f.identity);
                    let id = b.load(MemTy::I64, l(e), f.identity + f.opt_u64);
                    let same = b.bin64(BinOp::Eq, l(id), l(identity));
                    let hit = b.bin32(BinOp::And, l(has), l(same));
                    let placed = b.load(MemTy::U8, l(e), f.place);
                    let hit = b.bin32(BinOp::And, l(hit), l(placed));
                    b.if_(l(hit), |b| {
                        self.active_item_into_rec(b, &f, e, holder, holder_id, rec);
                        b.store(MemTy::I64, l(rec), REC_IDENTITY, l(identity));
                        b.assign(found, Expr::Op(i32c(1)));
                        b.emit(Inst::Br(2));
                    });
                }
                Err(err) => failure = Err(err),
            }
            b.emit(Inst::Br(0));
        });
        failure?;
        Ok(found)
    }

    /// `amounts.active-with(holder, kind)`: the list's (pointer, length) pair, at the
    /// returned address. A refusal fails the run in its words.
    pub(crate) fn active_with(
        &self,
        m: &mut Module,
        b: &mut FnBuilder,
        kind: &str,
        holder: Local,
    ) -> Result<Local, String> {
        let iface = self.amounts_if();
        let (f, sig) = self.import(m, &iface, "active-with")?;
        let ret = self.types.result_of(&iface, "active-with")?;
        let (po, _, _) = self.types.result_payload(&ret)?;
        let (key, key_len) = Self::text(m, kind);
        let rp = Self::alloc(b, self.types.size(&ret).max(16), 8);
        let args = vec![l(holder), key, key_len, l(rp)];
        self.checked_read(&sig, &args, b)?;
        b.emit(Inst::Call {
            callee: f,
            args,
            results: vec![],
        });
        self.refuse_saying(
            b,
            m,
            &ret,
            rp,
            "the holder's active items were not read",
            &[],
            &AMOUNT_WORDS,
        )?;
        Ok(b.bin32(BinOp::Add, l(rp), i32c(po as i32)))
    }

    /// Where `amounts.active-item`'s fields are, by the contract's types.
    fn active_item_fields(&self) -> Result<ActiveItemFields, String> {
        let iface = self.amounts_if();
        let ret = self.types.result_of(&iface, "active-with")?;
        let (_, ok, _) = self.types.result_payload(&ret)?;
        let item = self
            .types
            .list_element(&ok.ok_or("`amounts.active-with` gives nothing")?)?;
        let (kind, _) = self.types.field(&item, "kind")?;
        let (uid, uid_ty) = self.types.field(&item, "uid")?;
        let (count, _) = self.types.field(&item, "count")?;
        let (slot, slot_ty) = self.types.field(&item, "slot")?;
        let (place, place_ty) = self.types.field(&item, "place")?;
        let (identity, _) = self.types.field(&item, "identity")?;
        let (shared, _) = self.types.field(&item, "shared")?;
        let (opt_u64, _) = self.types.option_payload(&uid_ty)?;
        let (opt_str, _) = self.types.option_payload(&slot_ty)?;
        let (opt_place, place_rec) = self.types.option_payload(&place_ty)?;
        let (section, _) = self.types.field(&place_rec, "section")?;
        let (index, _) = self.types.field(&place_rec, "index")?;
        Ok(ActiveItemFields {
            size: self.types.size(&item),
            kind,
            uid,
            count,
            slot,
            place,
            identity,
            shared,
            opt_u64,
            opt_str,
            place_section: opt_place + section,
            place_index: opt_place + index,
        })
    }

    fn active_item_size(&self) -> Result<u32, String> {
        Ok(self.active_item_fields()?.size)
    }

    /// The `ordinal`th entry of the list at `list` (`amounts.active-with`'s) into the
    /// record `rec`, its lasting identity with it when the machine knows it.
    pub(crate) fn active_item_at(
        &self,
        b: &mut FnBuilder,
        list: Local,
        ordinal: Local,
        holder: Local,
        holder_id: Local,
        rec: Local,
    ) -> Result<(), String> {
        let f = self.active_item_fields()?;
        let at = b.load(MemTy::I32, l(list), 0);
        let off = b.bin32(BinOp::Mul, l(ordinal), i32c(f.size as i32));
        let e = b.bin32(BinOp::Add, l(at), l(off));
        self.active_item_into_rec(b, &f, e, holder, holder_id, rec);
        let has = b.load(MemTy::U8, l(e), f.identity);
        b.if_(l(has), |b| {
            let id = b.load(MemTy::I64, l(e), f.identity + f.opt_u64);
            b.store(MemTy::I64, l(rec), REC_IDENTITY, l(id));
        });
        Ok(())
    }

    /// The active item at `e` into the record `rec`, for the holder with handle
    /// `holder` and lasting id `holder_id`.
    fn active_item_into_rec(
        &self,
        b: &mut FnBuilder,
        f: &ActiveItemFields,
        e: Local,
        holder: Local,
        holder_id: Local,
        rec: Local,
    ) {
        b.store(MemTy::I64, l(rec), REC_HOLDER, l(holder));
        b.store(MemTy::I64, l(rec), REC_HOLDER_ID, l(holder_id));
        let section = b.load(MemTy::U8, l(e), f.place + f.place_section);
        let index = b.load(MemTy::I32, l(e), f.place + f.place_index);
        b.store(MemTy::I32, l(rec), REC_SECTION, l(section));
        b.store(MemTy::I32, l(rec), REC_INDEX, l(index));
        let kp = b.load(MemTy::I32, l(e), f.kind);
        let kn = b.load(MemTy::I32, l(e), f.kind + 4);
        b.store(MemTy::I32, l(rec), REC_KIND, l(kp));
        b.store(MemTy::I32, l(rec), REC_KIND + 4, l(kn));
        let has_uid = b.load(MemTy::U8, l(e), f.uid);
        let uid = b.load(MemTy::I64, l(e), f.uid + f.opt_u64);
        b.store(MemTy::I32, l(rec), REC_HAS_UID, l(has_uid));
        b.store(MemTy::I64, l(rec), REC_UID, l(uid));
        let count = b.load(MemTy::I32, l(e), f.count);
        b.store(MemTy::I32, l(rec), REC_COUNT, l(count));
        let shared = b.load(MemTy::I64, l(e), f.shared);
        b.store(MemTy::I64, l(rec), REC_SHARED, l(shared));
        // `Slot`: 0 `equipment(key)`, 1 `carried` (no equipment slot's key).
        let equipped = b.load(MemTy::U8, l(e), f.slot);
        let case = b.un(UnOp::Eqz, ValTy::I32, l(equipped));
        let sp = b.load(MemTy::I32, l(e), f.slot + f.opt_str);
        let sn = b.load(MemTy::I32, l(e), f.slot + f.opt_str + 4);
        b.store(MemTy::I32, l(rec), REC_SLOT, l(case));
        b.store(MemTy::I32, l(rec), REC_SLOT + 4, l(sp));
        b.store(MemTy::I32, l(rec), REC_SLOT + 8, l(sn));
    }

    /// An `EntityEvent::ItemActive` record at `p`: its fields read, and the dispatch
    /// of the item whose kind it is run [items-1].
    #[allow(clippy::too_many_arguments)]
    pub fn item_active_event(
        &self,
        b: &mut FnBuilder,
        fields: &[patina_host::schema::Field],
        p: Local,
        handle: Local,
        runs: &[ItemRun<'_>],
        keys: &[(Operand, Operand)],
        skips: &mut crate::codec::Skips<'_>,
    ) -> Result<(), String> {
        use patina_host::schema::{Prim, Ty as STy};
        let text = |b: &mut FnBuilder| {
            let n = read_varint32(b, p);
            let at = b.set(ValTy::I32, Expr::Op(l(p)));
            b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), l(n)));
            (at, n)
        };
        let byte = |b: &mut FnBuilder| {
            let v = b.load(MemTy::U8, l(p), 0);
            b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), i32c(1)));
            v
        };
        let mut holder = None;
        let mut equipped = None;
        let mut slot = None;
        let mut item = None;
        let mut uid = None;
        let mut count = None;
        let mut cause = None;
        let mut place = None;
        let mut identity = None;
        let mut shared = None;
        for f in fields {
            match (f.name.as_str(), &f.ty) {
                ("holder", STy::Ref(r)) => {
                    let mut pair = (None, None);
                    for rf in self.bundle.schemas.fields(r)? {
                        match (rf.name.as_str(), &rf.ty) {
                            ("entity", STy::Prim(Prim::U64)) => pair.0 = Some(read_varint(b, p)),
                            ("id", STy::Prim(Prim::U64)) => pair.1 = Some(read_varint(b, p)),
                            _ => skips.skip(b, &rf.ty, p),
                        }
                    }
                    holder = Some((
                        pair.0.ok_or("an entity reference without its handle")?,
                        pair.1.ok_or("an entity reference without its id")?,
                    ));
                }
                ("equipped", _) => equipped = Some(byte(b)),
                ("slot", _) => {
                    // `ActiveSlot`: 0 `Equipment(key)`, 1 `Carried`.
                    let case = read_varint32(b, p);
                    let sp = b.set(ValTy::I32, Expr::Op(i32c(0)));
                    let sn = b.set(ValTy::I32, Expr::Op(i32c(0)));
                    let equipment = b.un(UnOp::Eqz, ValTy::I32, l(case));
                    b.if_(l(equipment), |b| {
                        let (at, n) = text(b);
                        b.assign(sp, Expr::Op(l(at)));
                        b.assign(sn, Expr::Op(l(n)));
                    });
                    slot = Some((case, sp, sn));
                }
                ("item", _) => item = Some(text(b)),
                ("uid", _) => {
                    let has = byte(b);
                    let v = b.set(ValTy::I64, Expr::Op(i64c(0)));
                    b.if_(l(has), |b| {
                        let x = read_varint(b, p);
                        b.assign(v, Expr::Op(l(x)));
                    });
                    uid = Some((has, v));
                }
                ("count", _) => count = Some(read_varint32(b, p)),
                ("cause", _) => cause = Some(read_varint32(b, p)),
                ("place", _) => {
                    let has = byte(b);
                    let section = b.set(ValTy::I32, Expr::Op(i32c(0)));
                    let index = b.set(ValTy::I32, Expr::Op(i32c(0)));
                    b.if_(l(has), |b| {
                        let s = byte(b);
                        b.assign(section, Expr::Op(l(s)));
                        let i = read_varint32(b, p);
                        b.assign(index, Expr::Op(l(i)));
                    });
                    place = Some((has, section, index));
                }
                ("identity", _) => identity = Some(read_varint(b, p)),
                ("shared", _) => shared = Some(read_varint(b, p)),
                _ => skips.skip(b, &f.ty, p),
            }
        }
        let (
            Some(holder),
            Some(equipped),
            Some(slot),
            Some(item),
            Some(uid),
            Some(count),
            Some(cause),
            Some(place),
            Some(identity),
            Some(shared),
        ) = (
            holder, equipped, slot, item, uid, count, cause, place, identity, shared,
        )
        else {
            return Err("an item's activity lacks one of its fields (update the backend)".into());
        };
        for (run, (key, key_len)) in runs.iter().zip(keys) {
            let is = b.call_fn(
                patina_ir::runtime::STR_EQ,
                vec![l(item.0), l(item.1), key.clone(), key_len.clone()],
                &[ValTy::I32],
            )[0];
            b.if_(l(is), |b| {
                b.call_fn(
                    &dispatch_name(run.component),
                    vec![
                        l(handle),
                        l(holder.0),
                        l(holder.1),
                        l(equipped),
                        l(cause),
                        l(slot.0),
                        l(slot.1),
                        l(slot.2),
                        l(item.0),
                        l(item.1),
                        l(uid.0),
                        l(uid.1),
                        l(count),
                        l(place.0),
                        l(place.1),
                        l(place.2),
                        l(identity),
                        l(shared),
                    ],
                    &[],
                );
            });
        }
        Ok(())
    }
}
