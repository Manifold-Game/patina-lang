//! Brushes [E1 to E7; rung 16]: a mod's brushes as extenders of the editor's
//! `enki:brush` kernel point, in Enki's brush API 1.1 wire format (postcard; the
//! golden bytes of `enki-brush-api`'s `wire` tests pin it, and this crate's tests
//! copy them). A `cell` brush targets per position; an `on stroke` brush targets the
//! stroke's area, in one call ([`area`]).
//!
//! - **`describe("enki:brush")`** gives the mod's brushes' descriptors, worked out
//!   here when the mod is built: each brush's id `<mod>:<snake name>`, its label (its
//!   name), and its options, which are its settings [E6] (a range a number with its
//!   ends, a `bool`, an enum's cases, a block or a list of blocks). A setting of no
//!   option's kind is a constant of the brush. A list of blueprints is an option too.
//!   A `cell` brush targets per position, an `on stroke` brush its area; each reaches
//!   no farther than its own cells, and is seeded when its code draws. Its row of
//!   `NAMED_BLOCKS` (tag 1) lists the blocks its code names, by key: a bare key is the
//!   block's default state; its row of `TRAITS` (tag 4), the traits its code asks of a
//!   block.
//! - **`invoke("enki:brush", id, request)`** runs one batch: it reads the request,
//!   fills the brush's frame (its settings) from the options, and calls its `cell`
//!   for each target with the target's position and the block there, writing the
//!   block `cell` gives back, and nothing for `none`. The reply holds the writes, in
//!   the targets' order, each with its target's evaluation index. The request's
//!   `NAMED_VALUES` (tag 2) are the named blocks' values, resolved when the stroke
//!   started, and its `VALUE_TYPES` (tag 3) the type of every value the call holds;
//!   `TRAIT_SETS` (tag 5) which of them have each trait. An `on stroke` brush's
//!   request also carries the area's columns (`AREA`, tag 6), and its reply the
//!   blueprints it places (`PLACEMENTS`, tag 7).
//! - **A block** in a brush's code is the host's value and its type (two `i32`s,
//!   where an asset key's pointer and length are): `==` compares types [B6], so two
//!   states of one block are the same block; a value the editor gave no type is the
//!   same only as itself [rung 16, stage 4 decision A].
//! - **`random`** draws from the stroke's seed and the position, the same on every
//!   machine, so the preview is the result [E2, E3].
//! - **A fault** (a `%` by zero, a list with no item where `random(from:)` drew)
//!   returns from the brush's code at once, as client code's does (rung 14), and the
//!   stroke is refused with its file, its line and why [E7]: a `BrushError` whose
//!   text is the engine's verbatim message.
//!
//! The brush's code runs in the editor's sandbox (the `pure` kernel profile): it
//! calls nothing of the host. The checker keeps it so (P0958).

use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::frame::{FrameLayout, Stored, stored};
use patina_ir::{
    BinOp, Callee, Expr, Function, GlobalId, Inst, Local, MemTy, Module, Operand, UnOp, ValTy,
    runtime,
};
use patina_sema::{ComponentSig, Const, HostPrelude, Ty};
use patina_wasm::abi;

use crate::codec::{self, read_varint, read_varint32};
use crate::glue::{self, Glue};

mod area;
pub(crate) use area::SCATTER;
pub use area::lower_members;

/// The editor's kernel point a brush extends [E1].
pub const POINT: &str = "enki:brush";
/// The point's versions a Patina brush implements: brush API 1.1, whose tags
/// carry the blocks its code names and their types (K10).
pub const EXTENDS_VERSION: &str = "^1.1";

/// The brush API's version this compiler writes (Enki's `enki_brush_api::VERSION`);
/// it reads any minor of its major.
pub const API_MAJOR: u64 = 1;
pub const API_MINOR: u64 = 1;

/// The most fuel the engine grants one kernel call (`manifold_hook_abi::fuel::
/// CALL_FUEL_CAP`; the e2e holds the two equal).
pub const CALL_CAP: u64 = 8_000_000;
/// The targets of a full batch: the point's rows a call (`[[extension_points]] rows`
/// in Enki's `mod.toml`, `enki_brush_api::wire::BATCH_TARGETS`; the e2e holds the
/// two equal).
pub const ROWS: u64 = 4_096;
/// A call's base: what a brush's call costs before its first target (strata's call
/// over one target, 7,302 fuel at engine `6d2df9a353`), and a tenth.
pub const CALL_BASE: u64 = 8_032;

/// The fuel hint a mod with brushes declares for `enki:brush` [stage 6]: its calls'
/// [`CALL_BASE`], and per target the share, what a target may cost for a full batch
/// to fit the most a call is granted. The engine grants each call the hint's line at
/// the point's rows, and Enki sizes its batches by it (K5), so a brush whose target
/// costs no more than the share never runs out of a call's fuel. One that costs
/// more is a defect of its code, never a hint to raise (q8).
pub const FUEL: FuelHint = FuelHint {
    base: CALL_BASE,
    per_row: (CALL_CAP - CALL_BASE) / ROWS,
};

/// A kernel point's fuel hint (`[[extends]] fuel = { base, per_row }`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FuelHint {
    pub base: u64,
    pub per_row: u64,
}

/// One `[[extends]]` the mod's code needs: a point, the versions it implements and
/// its fuel hint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Extends {
    pub point: String,
    pub version: String,
    pub fuel: Option<FuelHint>,
}

/// The extension tags of brush API 1.1 (`enki_brush_api::wire::ext`).
const NAMED_BLOCKS: u64 = 1;
const NAMED_VALUES: i32 = 2;
const VALUE_TYPES: i32 = 3;
const TRAITS: u64 = 4;
const TRAIT_SETS: i32 = 5;
const AREA: i32 = 6;
const PLACEMENTS: i64 = 7;
/// Describe: each brush's options' steps, units and tooltips (group 3, K4).
const OPTION_INFO: u64 = 8;
/// The most blocks one brush may name (`enki_brush_api::wire::MAX_NAMED_BLOCKS`).
pub const MAX_NAMED_BLOCKS: usize = 256;
/// The most traits one brush may ask of a block (Enki's `TRAITS` row).
pub const MAX_TRAITS: usize = 16;
/// The block `edit.clear` writes: the engine's air.
const AIR: &str = "manifold:air";

/// A brush fault's note: its reason and site, then the faulted flag set.
const NOTE: &str = "patina.brush.note";
/// `type_of(table, count, value) -> type`: a value's type in the call's table, or
/// [`patina_ir::BRUSH_NO_TYPE`].
const TYPE_OF: &str = "patina.brush.type_of";
/// `patina.brush.apply.<i>(input, len) -> (ok, ptr, len)`.
const APPLY: &str = "patina.brush.apply.";
/// What every brush shares of a call ([`read_fn`], [`next_fn`], [`put_fn`],
/// [`cells_begin_fn`], [`cells_reply_fn`]).
const READ: &str = "patina.brush.read";
const NEXT: &str = "patina.brush.next";
const PUT: &str = "patina.brush.put";
const CELLS_BEGIN: &str = "patina.brush.cells_begin";
const CELLS_REPLY: &str = "patina.brush.cells_reply";
/// An option's record: its id's place and length, its tag, a small value (a bool, a
/// block), a place and a length (a choice's words, a list's rows), as `i32`s; then
/// an `Int` (`i64`, at 24) and a `Float` (`f64`, at 32).
const OPT: i32 = 40;
/// A `cell` target's index and place: four `i64`s.
const CELL: i32 = 32;
const DESCRIBE_EXPORT: &str = "patina.export.ext_describe";
const INVOKE_EXPORT: &str = "patina.export.ext_invoke";
/// Most bytes one write takes: three zigzag `i32`s, a `u32` and a `u64`.
const WRITE_MAX: i32 = 5 * 3 + 5 + 10;

/// One option of a brush, from one of its settings [E6]. A number's values are in the
/// units the panel shows ([`Unit`]), its step its range's notches.
#[derive(Clone, Debug, PartialEq)]
pub enum OptKind {
    Int {
        default: i64,
        min: i64,
        max: i64,
        step: Option<i64>,
    },
    Float {
        default: f64,
        min: f64,
        max: f64,
        step: Option<f64>,
        unit: Unit,
    },
    Boolean(bool),
    Block(String),
    Choice {
        default: String,
        choices: Vec<String>,
    },
    Blocks(Vec<String>),
    /// A list of blueprints, by key; the stroke resolves them to its numbers.
    Blueprints(Vec<String>),
}

/// What a number option's values count, as the panel shows them (`OPTION_INFO`'s
/// unit, tag 8). A brush's code reads an angle in radians, and the panel shows
/// degrees: [`Unit::Degrees`] is converted both ways, as the code's `30deg` is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    Plain,
    Metres,
    Seconds,
    Degrees,
}

impl Unit {
    fn of(ty: Ty) -> Unit {
        match ty {
            Ty::Distance => Unit::Metres,
            Ty::Time => Unit::Seconds,
            Ty::Angle => Unit::Degrees,
            _ => Unit::Plain,
        }
    }

    /// The text after the field: plain, as a label is.
    pub fn text(self) -> Option<&'static str> {
        match self {
            Unit::Plain => None,
            Unit::Metres => Some("m"),
            Unit::Seconds => Some("s"),
            Unit::Degrees => Some("°"),
        }
    }

    /// A value in the code's units (`30deg` is radians) as the panel shows it. A
    /// degree is rounded to the nanodegree, so that `30deg` shows `30`.
    fn shown(self, x: f64) -> f64 {
        match self {
            Unit::Degrees => (x * 180.0 / std::f64::consts::PI * 1e9).round() / 1e9,
            _ => x,
        }
    }
}

/// How a brush is called [E2, E3].
pub enum Kind {
    /// Its `cell`'s function: once a target.
    Cell(String),
    /// Its `on stroke`'s function: once for the stroke's area.
    Stroke(String),
}

/// What a brush is, for the glue.
pub struct Brush<'a> {
    /// Its index among the mod's components (its frame's slot in the table).
    pub index: usize,
    pub sig: &'a ComponentSig,
    /// `<mod>:<snake name>`: its id and its `invoke` entry.
    pub id: String,
    pub kind: Kind,
    pub layout: FrameLayout,
    /// Each setting's option, by the setting's index; `None` for a constant.
    pub options: Vec<Option<OptKind>>,
    /// Its code draws: the descriptor asks for the stroke's seed.
    pub seeded: bool,
    /// A `cell` brush's own `mask`'s function: it narrows where the brush paints
    /// [E3; brush-mask].
    pub mask: Option<String>,
}

/// What a mask's draws are salted with: a stream of its own at each position, so a
/// brush's mask leaves its `cell`'s draws as they are without it [brush-mask, M3].
const MASK_SALT: i64 = 0x6D61_736B_2D64_7261_u64 as i64;

/// The option a setting is, if it is one [E6]: a range a number (its ends; a float
/// in canonical units), a `bool`, an enum's cases, a block, a list of blocks or a
/// list of blueprints.
pub fn option_of(s: &patina_sema::SettingSig, prelude: &HostPrelude) -> Option<OptKind> {
    let block = prelude.host_ty("Block");
    let blueprint = prelude.host_ty("Blueprint");
    let key = |c: &Const| match c {
        Const::Asset(k) => Some(k.clone()),
        _ => None,
    };
    match (&s.range, s.ty) {
        (Some(r), Ty::Int) => Some(OptKind::Int {
            default: match s.init {
                Const::Int(n) => n,
                _ => 0,
            },
            min: patina_sema::items::const_number(&r.low)? as i64,
            max: patina_sema::items::const_number(&r.high)? as i64,
            step: r
                .step
                .as_ref()
                .and_then(patina_sema::items::const_number)
                .map(|v| v as i64),
        }),
        (Some(r), t) if t.is_floating() => {
            let unit = Unit::of(t);
            let (lo, hi, step) = r.bounds();
            Some(OptKind::Float {
                default: unit.shown(patina_sema::items::const_number(&s.init).unwrap_or(0.0)),
                min: unit.shown(lo),
                max: unit.shown(hi),
                step: step.map(|v| unit.shown(v)),
                unit,
            })
        }
        (_, Ty::Bool) => Some(OptKind::Boolean(s.init == Const::Bool(true))),
        (_, Ty::Enum(id)) => {
            let cases = prelude.enums.get(id as usize)?.cases.clone();
            let at = match s.init {
                Const::Enum(_, c) => c as usize,
                _ => 0,
            };
            Some(OptKind::Choice {
                default: cases.get(at)?.clone(),
                choices: cases,
            })
        }
        (_, t) if Some(t) == block => Some(OptKind::Block(key(&s.init)?)),
        (_, Ty::List(_)) if s.ty.item() == block => match &s.init {
            Const::List(items) => Some(OptKind::Blocks(items.iter().filter_map(key).collect())),
            _ => Some(OptKind::Blocks(Vec::new())),
        },
        (_, Ty::List(_)) if s.ty.item() == blueprint => match &s.init {
            Const::List(items) => Some(OptKind::Blueprints(items.iter().filter_map(key).collect())),
            _ => Some(OptKind::Blueprints(Vec::new())),
        },
        _ => None,
    }
}

/// A whole-number option's value as the brush reads it: inside its range and on its
/// step, counted from its low end, the nearest step that is inside. Enki keeps a
/// typed value as typed (only the slider snaps), and the compiler keeps a setting
/// inside its declared rules [E6].
fn kept_int(b: &mut FnBuilder, given: Local, min: i64, max: i64, step: Option<i64>) -> Local {
    let v = b.set(ValTy::I64, Expr::Op(l(given)));
    let low = b.set(
        ValTy::I32,
        Expr::Bin(BinOp::LtS, ValTy::I64, l(v), i64c(min)),
    );
    b.if_(l(low), |b| b.assign(v, Expr::Op(i64c(min))));
    let high = b.set(
        ValTy::I32,
        Expr::Bin(BinOp::GtS, ValTy::I64, l(v), i64c(max)),
    );
    b.if_(l(high), |b| b.assign(v, Expr::Op(i64c(max))));
    if let Some(s) = step.filter(|s| *s > 1) {
        // From the low end, to the nearest step: (v - min + s/2) div s, never below 0.
        let from = b.set(
            ValTy::I64,
            Expr::Bin(BinOp::Sub, ValTy::I64, l(v), i64c(min)),
        );
        let from = b.set(
            ValTy::I64,
            Expr::Bin(BinOp::Add, ValTy::I64, l(from), i64c(s / 2)),
        );
        let k = b.set(
            ValTy::I64,
            Expr::Bin(BinOp::DivS, ValTy::I64, l(from), i64c(s)),
        );
        let on = b.set(ValTy::I64, Expr::Bin(BinOp::Mul, ValTy::I64, l(k), i64c(s)));
        b.assign(v, Expr::Bin(BinOp::Add, ValTy::I64, i64c(min), l(on)));
        let past = b.set(
            ValTy::I32,
            Expr::Bin(BinOp::GtS, ValTy::I64, l(v), i64c(max)),
        );
        b.if_(l(past), |b| {
            b.assign(v, Expr::Bin(BinOp::Sub, ValTy::I64, l(v), i64c(s)))
        });
    }
    v
}

/// A number option's value as the brush reads it: inside its range (a NaN its low
/// end) and on its step, as [`kept_int`], then in the code's units (an angle's
/// degrees to radians, as `30deg` is).
fn kept_float(
    b: &mut FnBuilder,
    given: Local,
    min: f64,
    max: f64,
    step: Option<f64>,
    unit: Unit,
) -> Local {
    let f = |x: f64| Operand::F64(x.to_bits());
    let v = b.set(ValTy::F64, Expr::Op(l(given)));
    let inside = b.set(ValTy::I32, Expr::Bin(BinOp::GeS, ValTy::F64, l(v), f(min)));
    let low = b.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, l(inside)));
    b.if_(l(low), |b| b.assign(v, Expr::Op(f(min))));
    let high = b.set(ValTy::I32, Expr::Bin(BinOp::GtS, ValTy::F64, l(v), f(max)));
    b.if_(l(high), |b| b.assign(v, Expr::Op(f(max))));
    if let Some(s) = step.filter(|s| s.is_finite() && *s > 0.0) {
        let from = b.set(ValTy::F64, Expr::Bin(BinOp::Sub, ValTy::F64, l(v), f(min)));
        let k = b.set(
            ValTy::F64,
            Expr::Bin(BinOp::DivS, ValTy::F64, l(from), f(s)),
        );
        let k = b.set(ValTy::F64, Expr::Bin(BinOp::Add, ValTy::F64, l(k), f(0.5)));
        let k = b.set(ValTy::F64, Expr::Un(UnOp::FFloor, ValTy::F64, l(k)));
        let on = b.set(ValTy::F64, Expr::Bin(BinOp::Mul, ValTy::F64, l(k), f(s)));
        b.assign(v, Expr::Bin(BinOp::Add, ValTy::F64, f(min), l(on)));
        let past = b.set(ValTy::I32, Expr::Bin(BinOp::GtS, ValTy::F64, l(v), f(max)));
        b.if_(l(past), |b| {
            b.assign(v, Expr::Bin(BinOp::Sub, ValTy::F64, l(v), f(s)))
        });
    }
    if unit == Unit::Degrees {
        // As the checker reads `30deg`: n * PI / 180.
        let r = b.set(
            ValTy::F64,
            Expr::Bin(BinOp::Mul, ValTy::F64, l(v), f(std::f64::consts::PI)),
        );
        b.assign(v, Expr::Bin(BinOp::DivS, ValTy::F64, l(r), f(180.0)));
    }
    v
}

/// A postcard writer for the messages worked out when the mod is built.
#[derive(Default)]
struct Pc(Vec<u8>);

impl Pc {
    fn varint(&mut self, mut v: u64) {
        loop {
            let byte = (v & 0x7f) as u8;
            v >>= 7;
            if v == 0 {
                self.0.push(byte);
                return;
            }
            self.0.push(byte | 0x80);
        }
    }
    fn zigzag(&mut self, v: i64) {
        self.varint(((v << 1) ^ (v >> 63)) as u64);
    }
    fn str(&mut self, s: &str) {
        self.varint(s.len() as u64);
        self.0.extend_from_slice(s.as_bytes());
    }
    fn byte(&mut self, b: u8) {
        self.0.push(b);
    }
    /// The engine's verbatim message (`engine.plain`, its `text` argument): a label
    /// that is the code's own name.
    fn plain(&mut self, text: &str) {
        self.str(manifold_plain_key());
        self.varint(1);
        self.str("text");
        self.varint(0); // LocArg::Str
        self.str(text);
    }
}

/// `manifold_l10n_types::PLAIN_KEY`.
fn manifold_plain_key() -> &'static str {
    "engine.plain"
}

/// `describe("enki:brush")`'s answer: the brushes' descriptors (brush API 1.1), the
/// blocks each brush's code names (`named`, by brush), every brush with a row so
/// that its calls carry the types `==` compares, and the traits each asks of a block
/// (`traits`), a row for each brush that asks any.
pub fn describe(brushes: &[Brush<'_>], named: &[Vec<String>], traits: &[Vec<String>]) -> Vec<u8> {
    let mut w = Pc::default();
    w.varint(API_MAJOR);
    w.varint(API_MINOR);
    w.varint(brushes.len() as u64);
    for b in brushes {
        w.str(&b.id);
        w.plain(&b.sig.name);
        let opts: Vec<(&patina_sema::SettingSig, &OptKind)> = b
            .sig
            .settings
            .iter()
            .zip(&b.options)
            .filter_map(|(s, o)| Some((s, o.as_ref()?)))
            .collect();
        w.varint(opts.len() as u64);
        for (s, kind) in opts {
            w.str(&s.name);
            w.plain(&s.name);
            match kind {
                OptKind::Int {
                    default, min, max, ..
                } => {
                    w.varint(0);
                    w.zigzag(*default);
                    w.zigzag(*min);
                    w.zigzag(*max);
                }
                OptKind::Float {
                    default, min, max, ..
                } => {
                    w.varint(1);
                    for v in [default, min, max] {
                        w.0.extend_from_slice(&v.to_le_bytes());
                    }
                }
                OptKind::Boolean(d) => {
                    w.varint(2);
                    w.byte(u8::from(*d));
                }
                OptKind::Block(d) => {
                    w.varint(3);
                    w.str(d);
                }
                OptKind::Choice { default, choices } => {
                    w.varint(4);
                    w.str(default);
                    w.varint(choices.len() as u64);
                    for c in choices {
                        w.str(c);
                    }
                }
                OptKind::Blocks(d) | OptKind::Blueprints(d) => {
                    w.varint(if matches!(kind, OptKind::Blocks(_)) {
                        5
                    } else {
                        6
                    });
                    w.varint(d.len() as u64);
                    for k in d {
                        w.str(k);
                    }
                }
            }
        }
        // Targeting::PerTarget, or ::Area.
        w.varint(match b.kind {
            Kind::Cell(_) => 0,
            Kind::Stroke(_) => 2,
        });
        w.byte(0); // read_reach
        w.byte(0); // write_reach
        w.byte(u8::from(b.seeded));
    }
    // One extension: NAMED_BLOCKS, a row a brush.
    let mut rows = Pc::default();
    rows.varint(brushes.len() as u64);
    for (b, keys) in brushes.iter().zip(named) {
        rows.str(&b.id);
        rows.varint(keys.len() as u64);
        for k in keys {
            rows.str(k);
        }
    }
    // TRAITS, a row for each brush that asks a block's traits.
    let asks: Vec<(&Brush<'_>, &Vec<String>)> = brushes
        .iter()
        .zip(traits)
        .filter(|(_, t)| !t.is_empty())
        .collect();
    let info = option_info(brushes);
    w.varint(1 + u64::from(!asks.is_empty()) + u64::from(info.is_some()));
    w.varint(NAMED_BLOCKS);
    w.varint(rows.0.len() as u64);
    w.0.extend_from_slice(&rows.0);
    if !asks.is_empty() {
        let mut rows = Pc::default();
        rows.varint(asks.len() as u64);
        for (b, keys) in asks {
            rows.str(&b.id);
            rows.varint(keys.len() as u64);
            for k in keys {
                rows.str(k);
            }
        }
        w.varint(TRAITS);
        w.varint(rows.0.len() as u64);
        w.0.extend_from_slice(&rows.0);
    }
    if let Some(rows) = info {
        w.varint(OPTION_INFO);
        w.varint(rows.len() as u64);
        w.0.extend_from_slice(&rows);
    }
    w.0
}

/// `OPTION_INFO` (tag 8)'s rows, none when no brush has an option with any: a row for
/// each brush whose options have a step (its range's notches), a unit (an angle's,
/// a distance's or a time's) or a tooltip (the comment at the end of its setting's
/// line), each of those options with what it has. The panel snaps the slider to the
/// step and shows the unit after the field and the tooltip on the label; they
/// change no value a call carries.
fn option_info(brushes: &[Brush<'_>]) -> Option<Vec<u8>> {
    let mut rows = Pc::default();
    let mut n = 0;
    for b in brushes {
        let infos: Vec<(&patina_sema::SettingSig, Option<f64>, Option<&str>)> = b
            .sig
            .settings
            .iter()
            .zip(&b.options)
            .filter_map(|(s, o)| {
                let (step, unit) = match o.as_ref()? {
                    OptKind::Int { step, .. } => (step.map(|v| v as f64), None),
                    OptKind::Float { step, unit, .. } => (*step, unit.text()),
                    _ => (None, None),
                };
                (step.is_some() || unit.is_some() || s.tooltip.is_some()).then_some((s, step, unit))
            })
            .collect();
        if infos.is_empty() {
            continue;
        }
        n += 1;
        rows.str(&b.id);
        rows.varint(infos.len() as u64);
        for (s, step, unit) in infos {
            rows.str(&s.name);
            match step {
                Some(v) => {
                    rows.byte(1);
                    rows.0.extend_from_slice(&v.to_le_bytes());
                }
                None => rows.byte(0),
            }
            for text in [unit, s.tooltip.as_deref()] {
                match text {
                    Some(t) => {
                        rows.byte(1);
                        rows.plain(t);
                    }
                    None => rows.byte(0),
                }
            }
        }
    }
    (n > 0).then(|| {
        let mut w = Pc::default();
        w.varint(n);
        w.0.extend_from_slice(&rows.0);
        w.0
    })
}

/// The globals a brush's run keeps: what its code and its members read of the call.
#[derive(Clone, Copy)]
pub(crate) struct State {
    /// Its code faulted: it returns at once, up to the batch's loop.
    pub faulted: GlobalId,
    /// The fault's reason (where and how long) and its site.
    pub reason: GlobalId,
    pub reason_len: GlobalId,
    pub site: GlobalId,
    /// Where the draw's state (a `u64`) is, for this target.
    pub rng: GlobalId,
    /// Where the brush's named blocks are for this call: a value and its type each,
    /// eight bytes, in its `NAMED_BLOCKS` order.
    pub named: GlobalId,
    /// Where the stroke's seed (a `u64`) is.
    pub seed: GlobalId,
    /// The snapshot: its corner and size (three `i32`s each), its values, and its
    /// unloaded cells' bits (`words` of eight bytes at `missing`).
    pub min: [GlobalId; 3],
    pub size: [GlobalId; 3],
    pub values: GlobalId,
    pub words: GlobalId,
    pub missing: GlobalId,
    /// The targets, read ([`area::TARGET`] bytes each), and how many.
    pub targets: GlobalId,
    pub targets_n: GlobalId,
    /// The call's types: (value, type) pairs, ascending by value.
    pub types: GlobalId,
    pub types_n: GlobalId,
    /// The area's columns, read ([`area::COLUMN`] bytes each), ascending (x, z).
    pub cols: GlobalId,
    pub cols_n: GlobalId,
    /// The traits the brush asks: each key's place and length, and each one's set of
    /// values (a place and a count), by the brush's `TRAITS` order.
    pub trait_keys: GlobalId,
    pub trait_sets: GlobalId,
    pub traits_n: GlobalId,
    /// The stroke's cell writes and placements so far ([`area::WRITE`] and
    /// [`area::PLACED`] bytes each), and the next emission index both share.
    pub writes: GlobalId,
    pub writes_n: GlobalId,
    pub writes_cap: GlobalId,
    pub places: GlobalId,
    pub places_n: GlobalId,
    pub places_cap: GlobalId,
    pub emit: GlobalId,
    /// Air's value, when the brush clears a cell.
    pub air: GlobalId,
    /// The request's options, decoded ([`OPT`] bytes each), and how many.
    pub opts: GlobalId,
    pub opts_n: GlobalId,
    /// A `cell` brush's batch: its next target's bytes and how many are left, its
    /// writes' buffer, where the next write goes and how many there are, why it
    /// stopped (0 it didn't, 1 a target unloaded, 2 out of reach, 3 a fault), and the
    /// target's index and place (four `i64`s at `cell`).
    pub cursor: GlobalId,
    pub left: GlobalId,
    pub buf: GlobalId,
    pub w: GlobalId,
    pub writes_out: GlobalId,
    pub err: GlobalId,
    pub cell: GlobalId,
}

impl State {
    fn new(m: &mut Module) -> State {
        let mut g = || m.global(0);
        State {
            faulted: g(),
            reason: g(),
            reason_len: g(),
            site: g(),
            rng: g(),
            named: g(),
            seed: g(),
            min: [g(), g(), g()],
            size: [g(), g(), g()],
            values: g(),
            words: g(),
            missing: g(),
            targets: g(),
            targets_n: g(),
            types: g(),
            types_n: g(),
            cols: g(),
            cols_n: g(),
            trait_keys: g(),
            trait_sets: g(),
            traits_n: g(),
            writes: g(),
            writes_n: g(),
            writes_cap: g(),
            places: g(),
            places_n: g(),
            places_cap: g(),
            emit: g(),
            air: g(),
            opts: g(),
            opts_n: g(),
            cursor: g(),
            left: g(),
            buf: g(),
            w: g(),
            writes_out: g(),
            err: g(),
            cell: g(),
        }
    }
}

/// Add the brushes' exports, their `apply` functions and their helpers to `m`, and
/// turn their code's faults into returns. Called once the mod's code is lowered, and
/// its brushes' members ([`lower_members`]).
pub fn export(
    m: &mut Module,
    brushes: &[Brush<'_>],
    prelude: &HostPrelude,
) -> Result<Point, String> {
    let block = prelude.host_ty("Block");
    let trait_ty = prelude.host_ty("BlockTrait");
    let st = State::new(m);
    glue::add_once(m, codec::varint_read());
    glue::add_once(m, codec::varint_write());

    // The blocks each brush names (its constants', then its code's, by key, and air
    // when it clears a cell), and the traits it asks of a block.
    let mut named = Vec::new();
    let mut traits = Vec::new();
    for b in brushes {
        let mut keys = constants_of(b, block);
        keys_called(m, b, patina_ir::BRUSH_NAMED, 0, &mut keys);
        if m.functions
            .iter()
            .any(|f| of_brush(&f.name, &b.sig.name) && crate::calls(&f.body, area::CLEAR))
            && !keys.iter().any(|k| k == AIR)
        {
            keys.push(AIR.into());
        }
        if keys.len() > MAX_NAMED_BLOCKS {
            return Err(format!(
                "brush `{}` names {} blocks, and the editor takes at most {MAX_NAMED_BLOCKS} a brush",
                b.sig.name,
                keys.len()
            ));
        }
        let mut asked = constants_of(b, trait_ty);
        keys_called(m, b, area::HAS_TRAIT, 2, &mut asked);
        if asked.len() > MAX_TRAITS {
            return Err(format!(
                "brush `{}` asks {} traits of a block, and the editor takes at most {MAX_TRAITS} a brush",
                b.sig.name,
                asked.len()
            ));
        }
        named.push(keys);
        traits.push(asked);
    }
    // The brushes' own code, and what it calls, returns at a fault; a block it names
    // is read from the stroke's table.
    let names: Vec<String> = m
        .functions
        .iter()
        .filter(|f| brushes.iter().any(|b| of_brush(&f.name, &b.sig.name)))
        .map(|f| f.name.clone())
        .collect();
    let data = m.data.clone();
    for f in &mut m.functions {
        let Some(bi) = brushes.iter().position(|b| of_brush(&f.name, &b.sig.name)) else {
            continue;
        };
        let results = f.results.clone();
        let body = std::mem::take(&mut f.body);
        let body = rewrite_named(body, st, &named[bi], &data);
        f.body = rewrite_faults(body, st, &results, &names);
    }
    // When only brush code faulted, the trapping fault is unused.
    crate::client::drop_unused_fault(m);

    m.functions.push(note_fn(st));
    m.functions.push(type_of_fn());
    m.functions.push(random_fn(st));
    area::add_members(m, &st);
    let sites = site_table(m);
    // What every brush shares of a call, once; then each brush's own.
    let f = read_fn(m, st);
    m.functions.push(f);
    if brushes.iter().any(|b| matches!(b.kind, Kind::Cell(_))) {
        m.functions.push(cells_begin_fn(st));
        m.functions.push(next_fn(st));
        m.functions.push(put_fn(st));
        let f = cells_reply_fn(m, st, &sites);
        m.functions.push(f);
    }
    if brushes.iter().any(|b| matches!(b.kind, Kind::Stroke(_))) {
        m.functions.push(area::stroke_begin_fn(st));
        let f = area::stroke_reply_fn(m, st, &sites);
        m.functions.push(f);
    }
    for (i, b) in brushes.iter().enumerate() {
        let f = apply_fn(m, b, i, st, block, &named[i], &traits[i])?;
        m.functions.push(f);
    }
    Ok(Point {
        point: POINT,
        listed: describe(brushes, &named, &traits),
        entries: brushes
            .iter()
            .enumerate()
            .map(|(i, br)| (br.id.clone(), format!("{APPLY}{i}")))
            .collect(),
    })
}

/// A kernel point the mod extends: what `describe` lists for it, and each entry's id
/// with the function that answers `invoke` for it, `(input, len) -> (ok, ptr, len)`
/// (a reply, or a failure's words).
pub struct Point {
    pub point: &'static str,
    pub listed: Vec<u8>,
    pub entries: Vec<(String, String)>,
}

/// The keys of brush `b`'s constant settings of type `ty`, each once, in its settings'
/// order.
fn constants_of(b: &Brush<'_>, ty: Option<Ty>) -> Vec<String> {
    let mut out = Vec::new();
    for (si, s) in b.sig.settings.iter().enumerate() {
        if b.options[si].is_none()
            && Some(s.ty) == ty
            && let Const::Asset(key) = &s.init
            && !out.contains(key)
        {
            out.push(key.clone());
        }
    }
    out
}

/// The keys brush `b`'s code passes to function `name` as its argument `at` (the
/// key's words; its length follows), each once, in the module's order.
fn keys_called(m: &Module, b: &Brush<'_>, name: &str, at: usize, out: &mut Vec<String>) {
    fn walk(body: &[Inst], data: &[Vec<u8>], name: &str, at: usize, out: &mut Vec<String>) {
        for i in body {
            match i {
                Inst::Call {
                    callee: Callee::Func(n),
                    args,
                    ..
                } if n == name => {
                    if let Some(Operand::Data(d)) = args.get(at)
                        && let Some(bytes) = data.get(d.0 as usize)
                    {
                        let key = String::from_utf8_lossy(bytes).into_owned();
                        if !out.contains(&key) {
                            out.push(key);
                        }
                    }
                }
                Inst::Block(b) | Inst::Loop(b) => walk(b, data, name, at, out),
                Inst::If {
                    then, otherwise, ..
                } => {
                    walk(then, data, name, at, out);
                    walk(otherwise, data, name, at, out);
                }
                _ => {}
            }
        }
    }
    for f in m
        .functions
        .iter()
        .filter(|f| of_brush(&f.name, &b.sig.name))
    {
        walk(&f.body, &m.data, name, at, out);
    }
}

/// A block the brush's code names (`patina.brush.named(key, len)`) becomes a read of
/// its value and type from the stroke's table, at its index in `keys`.
fn rewrite_named(body: Vec<Inst>, st: State, keys: &[String], data: &[Vec<u8>]) -> Vec<Inst> {
    let mut out = Vec::with_capacity(body.len());
    for i in body {
        match i {
            Inst::Call {
                callee: Callee::Func(name),
                args,
                results,
            } if name == patina_ir::BRUSH_NAMED => {
                let at = match args.first() {
                    Some(Operand::Data(d)) => data.get(d.0 as usize).and_then(|bytes| {
                        let key = String::from_utf8_lossy(bytes);
                        keys.iter().position(|k| *k == key)
                    }),
                    _ => None,
                };
                match (at, results.as_slice()) {
                    (Some(at), [value, ty]) => {
                        for (local, offset) in [(*value, 0), (*ty, 4)] {
                            out.push(Inst::Set(
                                local,
                                Expr::Load {
                                    ty: MemTy::I32,
                                    addr: Operand::Global(st.named),
                                    offset: at as u32 * 8 + offset,
                                },
                            ));
                        }
                    }
                    // Not a key the table was made from: left as it is, so the link
                    // fails loudly rather than reading another block.
                    _ => out.push(Inst::Call {
                        callee: Callee::Func(name),
                        args,
                        results,
                    }),
                }
            }
            Inst::Block(b) => out.push(Inst::Block(rewrite_named(b, st, keys, data))),
            Inst::Loop(b) => out.push(Inst::Loop(rewrite_named(b, st, keys, data))),
            Inst::If {
                cond,
                then,
                otherwise,
            } => out.push(Inst::If {
                cond,
                then: rewrite_named(then, st, keys, data),
                otherwise: rewrite_named(otherwise, st, keys, data),
            }),
            other => out.push(other),
        }
    }
    out
}

/// Whether function `name` is brush `brush`'s code: `Strata.cell`.
fn of_brush(name: &str, brush: &str) -> bool {
    name.split_once('.').is_some_and(|(c, _)| c == brush)
}

/// A fault's `patina.host.fault` and trap become its note and a return; a call of
/// the brush's code is followed by a return when it faulted (rung 14's way).
fn rewrite_faults(body: Vec<Inst>, st: State, results: &[ValTy], names: &[String]) -> Vec<Inst> {
    rewrite_faults_to(body, st.faulted, NOTE, results, names)
}

/// [`rewrite_faults`] for any editor code: its fault becomes a call of `note` and a
/// return, and a call of one of `names` returns when `faulted` is set.
pub(crate) fn rewrite_faults_to(
    body: Vec<Inst>,
    faulted: GlobalId,
    note: &str,
    results: &[ValTy],
    names: &[String],
) -> Vec<Inst> {
    let mut out = Vec::with_capacity(body.len());
    let mut it = body.into_iter().peekable();
    while let Some(i) = it.next() {
        match i {
            Inst::Call {
                callee: Callee::Func(name),
                args,
                ..
            } if name == glue::FAULT && matches!(it.peek(), Some(Inst::Trap)) => {
                it.next();
                out.push(Inst::Call {
                    callee: Callee::Func(note.into()),
                    args,
                    results: vec![],
                });
                out.push(Inst::Return(zeros(results)));
            }
            Inst::Call {
                callee: Callee::Func(name),
                args,
                results: r,
            } if names.contains(&name) => {
                out.push(Inst::Call {
                    callee: Callee::Func(name),
                    args,
                    results: r,
                });
                out.push(Inst::If {
                    cond: Operand::Global(faulted),
                    then: vec![Inst::Return(zeros(results))],
                    otherwise: vec![],
                });
            }
            Inst::Block(b) => out.push(Inst::Block(rewrite_faults_to(
                b, faulted, note, results, names,
            ))),
            Inst::Loop(b) => out.push(Inst::Loop(rewrite_faults_to(
                b, faulted, note, results, names,
            ))),
            Inst::If {
                cond,
                then,
                otherwise,
            } => out.push(Inst::If {
                cond,
                then: rewrite_faults_to(then, faulted, note, results, names),
                otherwise: rewrite_faults_to(otherwise, faulted, note, results, names),
            }),
            other => out.push(other),
        }
    }
    out
}

fn zeros(results: &[ValTy]) -> Vec<Operand> {
    results
        .iter()
        .map(|t| match t {
            ValTy::I32 => i32c(0),
            ValTy::I64 => i64c(0),
            ValTy::F64 => Operand::F64(0),
            ValTy::F32 => Operand::F32(0),
        })
        .collect()
}

/// `note(reason, len, site, subject)`: the first fault of the target is kept.
fn note_fn(st: State) -> Function {
    let mut b = FnBuilder::new(
        NOTE,
        vec![ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I64],
        vec![],
    );
    let (at, len, site) = (b.param(0), b.param(1), b.param(2));
    let fresh = b.set(
        ValTy::I32,
        Expr::Un(UnOp::Eqz, ValTy::I32, Operand::Global(st.faulted)),
    );
    b.if_(l(fresh), |b| {
        b.emit(Inst::SetGlobal(st.reason, l(at)));
        b.emit(Inst::SetGlobal(st.reason_len, l(len)));
        b.emit(Inst::SetGlobal(st.site, l(site)));
    });
    b.emit(Inst::SetGlobal(st.faulted, i32c(1)));
    b.ret(vec![]);
    b.finish()
}

/// `type_of(table, count, value) -> type`: the call's `VALUE_TYPES`, pairs of a value
/// and its type (eight bytes each, ascending by value), searched by halves.
fn type_of_fn() -> Function {
    let mut b = FnBuilder::new(
        TYPE_OF,
        vec![ValTy::I32, ValTy::I32, ValTy::I32],
        vec![ValTy::I32],
    );
    let (table, count, value) = (b.param(0), b.param(1), b.param(2));
    let lo = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let hi = b.set(ValTy::I32, Expr::Op(l(count)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeU, l(lo), l(hi));
        b.emit(Inst::BrIf(l(done), 1));
        let mid = b.bin32(BinOp::Add, l(lo), l(hi));
        let mid = b.bin32(BinOp::ShrU, l(mid), i32c(1));
        let at = b.bin32(BinOp::Mul, l(mid), i32c(8));
        let at = b.bin32(BinOp::Add, l(table), l(at));
        let here = b.load(MemTy::I32, l(at), 0);
        let found = b.bin32(BinOp::Eq, l(here), l(value));
        b.if_(l(found), |b| {
            let ty = b.load(MemTy::I32, l(at), 4);
            b.ret(vec![l(ty)]);
        });
        let below = b.bin32(BinOp::LtU, l(here), l(value));
        b.if_else(
            l(below),
            |b| b.assign(lo, Expr::Bin(BinOp::Add, ValTy::I32, l(mid), i32c(1))),
            |b| b.assign(hi, Expr::Op(l(mid))),
        );
        b.emit(Inst::Br(0));
    });
    b.ret(vec![i32c(patina_ir::BRUSH_NO_TYPE)]);
    b.finish()
}

/// `random(low, high) -> i64`: splitmix64 over the target's state, `low` to `high`
/// both in (the lowering checks `high >= low` first).
fn random_fn(st: State) -> Function {
    let mut b = FnBuilder::new(
        patina_ir::BRUSH_RANDOM,
        vec![ValTy::I64, ValTy::I64],
        vec![ValTy::I64],
    );
    let (lo, hi) = (b.param(0), b.param(1));
    let at = b.set(ValTy::I32, Expr::Op(Operand::Global(st.rng)));
    let s = b.load(MemTy::I64, l(at), 0);
    let s = b.bin64(BinOp::Add, l(s), i64c(0x9E37_79B9_7F4A_7C15_u64 as i64));
    b.store(MemTy::I64, l(at), 0, l(s));
    let z = mix(&mut b, s);
    let span = b.bin64(BinOp::Sub, l(hi), l(lo));
    let span = b.bin64(BinOp::Add, l(span), i64c(1));
    // A span of every `i64` (0 after the add) takes the draw as it is.
    let whole = b.bin64(BinOp::Eq, l(span), i64c(0));
    let out = b.local(ValTy::I64);
    b.if_else(
        l(whole),
        |b| b.assign(out, Expr::Op(l(z))),
        |b| {
            let r = b.bin64(BinOp::RemU, l(z), l(span));
            b.assign(out, Expr::Bin(BinOp::Add, ValTy::I64, l(lo), l(r)));
        },
    );
    b.ret(vec![l(out)]);
    b.finish()
}

/// splitmix64's finish: the bits of `z` mixed.
pub(crate) fn mix(b: &mut FnBuilder, z: Local) -> Local {
    let x = b.bin64(BinOp::ShrU, l(z), i64c(30));
    let z = b.bin64(BinOp::Xor, l(z), l(x));
    let z = b.bin64(BinOp::Mul, l(z), i64c(0xBF58_476D_1CE4_E5B9_u64 as i64));
    let x = b.bin64(BinOp::ShrU, l(z), i64c(27));
    let z = b.bin64(BinOp::Xor, l(z), l(x));
    let z = b.bin64(BinOp::Mul, l(z), i64c(0x94D0_49BB_1331_11EB_u64 as i64));
    let x = b.bin64(BinOp::ShrU, l(z), i64c(31));
    b.bin64(BinOp::Xor, l(z), l(x))
}

/// Each site's place as words (`scripts/strata.pta:9: `), in one data segment, and
/// a table of where each starts in it and how long it is, a site's two `i32`s.
#[derive(Clone)]
pub(crate) struct Sites {
    pub(crate) words: Operand,
    pub(crate) table: Operand,
    pub(crate) count: i32,
}

pub(crate) fn site_table(m: &mut Module) -> Sites {
    let mut words = Vec::new();
    let mut at = Vec::new();
    for s in &m.sites {
        let path = m
            .files
            .get(s.pos.file as usize)
            .map_or("?", |f| f.path.as_str());
        let w = format!("{path}:{}: ", s.pos.line);
        at.push((words.len() as i32, w.len() as i32));
        words.extend_from_slice(w.as_bytes());
    }
    let count = at.len() as i32;
    words.push(0);
    let words = m.data(words);
    let mut table = Vec::with_capacity(at.len() * 8 + 8);
    for (o, n) in at {
        table.extend_from_slice(&o.to_le_bytes());
        table.extend_from_slice(&n.to_le_bytes());
    }
    table.extend_from_slice(&[0; 8]);
    let table = m.data(table);
    Sites {
        words: Operand::Data(words),
        table: Operand::Data(table),
        count,
    }
}

fn g(id: GlobalId) -> Operand {
    Operand::Global(id)
}

fn advance(b: &mut FnBuilder, p: Local, by: Operand) {
    b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), by));
}

/// A zigzag varint read at `p`, as an `i64`.
pub(crate) fn read_zigzag(b: &mut FnBuilder, p: Local) -> Local {
    let v = read_varint(b, p);
    let half = b.bin64(BinOp::ShrU, l(v), i64c(1));
    let sign = b.bin64(BinOp::And, l(v), i64c(1));
    let neg = b.bin64(BinOp::Sub, i64c(0), l(sign));
    b.bin64(BinOp::Xor, l(half), l(neg))
}

fn write_varint(b: &mut FnBuilder, w: Local, v: Operand) {
    let next = b.call_fn(codec::VARINT_WRITE, vec![l(w), v], &[ValTy::I32])[0];
    b.assign(w, Expr::Op(l(next)));
}

fn write_zigzag(b: &mut FnBuilder, w: Local, v: Local) {
    let twice = b.bin64(BinOp::Shl, l(v), i64c(1));
    let sign = b.bin64(BinOp::ShrS, l(v), i64c(63));
    let z = b.bin64(BinOp::Xor, l(twice), l(sign));
    write_varint(b, w, l(z));
}

fn write_byte(b: &mut FnBuilder, w: Local, v: i32) {
    b.store(MemTy::U8, l(w), 0, i32c(v));
    advance(b, w, i32c(1));
}

fn write_bytes(b: &mut FnBuilder, w: Local, src: Operand, len: Operand) {
    b.emit(Inst::Copy {
        dst: l(w),
        src,
        len: len.clone(),
    });
    advance(b, w, len);
}

/// The data and length of fixed words.
fn words(m: &mut Module, s: &str) -> (Operand, Operand) {
    (
        Operand::Data(m.data(s.as_bytes().to_vec())),
        i32c(s.len() as i32),
    )
}

/// Write fixed words as a postcard string: their length, then them.
fn write_str(b: &mut FnBuilder, w: Local, (at, len): (Operand, Operand)) {
    let n = match len {
        Operand::I32(n) => i64::from(n),
        _ => 0,
    };
    write_varint(b, w, i64c(n));
    write_bytes(b, w, at, len);
}

/// A setting that is no option: its default, written into the frame. A block is
/// read from the stroke's table of the brush's named blocks (`named`, its keys).
#[allow(clippy::too_many_arguments)]
fn constant(
    b: &mut FnBuilder,
    m: &mut Module,
    frame: Local,
    offset: u32,
    s: &patina_sema::SettingSig,
    block: Option<Ty>,
    named: &[String],
    st: State,
) -> Result<(), String> {
    match (&s.init, stored(s.ty)) {
        (Const::Int(n), Stored::I64) => b.store(MemTy::I64, l(frame), offset, i64c(*n)),
        (Const::Float(bits), Stored::F64) => {
            b.store(MemTy::F64, l(frame), offset, Operand::F64(*bits))
        }
        (Const::Int(n), Stored::F64) => b.store(
            MemTy::F64,
            l(frame),
            offset,
            Operand::F64((*n as f64).to_bits()),
        ),
        (Const::Bool(v), Stored::I32) => b.store(MemTy::I32, l(frame), offset, i32c(i32::from(*v))),
        (Const::Enum(_, c), Stored::I32) => {
            b.store(MemTy::I32, l(frame), offset, i32c(i32::from(*c)))
        }
        (Const::Asset(key), Stored::Bytes) if Some(s.ty) == block => {
            let Some(at) = named.iter().position(|k| k == key) else {
                return Err(format!("brush block `{key}` isn't in its named blocks"));
            };
            for half in [0, 4] {
                let v = b.load(MemTy::I32, Operand::Global(st.named), at as u32 * 8 + half);
                b.store(MemTy::I32, l(frame), offset + half, l(v));
            }
        }
        (Const::Asset(text) | Const::Str(text), Stored::Bytes) => {
            let (k, kl) = words(m, text);
            b.store(MemTy::I32, l(frame), offset, k);
            b.store(MemTy::I32, l(frame), offset + 4, kl);
        }
        _ => {
            return Err(format!(
                "a brush's setting `{}` of this kind isn't built in this compiler yet",
                s.name
            ));
        }
    }
    Ok(())
}

/// A postcard `BrushError` for a target the call can't read: its code, and Enki's
/// own message with the place (`x`, `y`, `z`).
fn error_at(
    b: &mut FnBuilder,
    r: Local,
    code: (Operand, Operand),
    key: (Operand, Operand),
    xyz: &[(Operand, Operand); 3],
    pos: [Local; 3],
) {
    write_str(b, r, code);
    write_str(b, r, key);
    write_varint(b, r, i64c(3));
    for a in 0..3 {
        write_str(b, r, xyz[a].clone());
        write_varint(b, r, i64c(1)); // LocArg::Int
        write_zigzag(b, r, pos[a]);
    }
}

/// The words of a fault's `BrushError`: its code, the engine's verbatim key and its
/// argument's name.
pub(crate) struct FaultWords {
    pub code: (Operand, Operand),
    pub key: (Operand, Operand),
    pub text: (Operand, Operand),
}

/// A fault's `BrushError` at `r`: `patina.fault`, and its file and line and why,
/// verbatim.
pub(crate) fn write_fault(b: &mut FnBuilder, r: Local, st: State, sites: &Sites, w: &FaultWords) {
    write_str(b, r, w.code.clone());
    write_str(b, r, w.key.clone());
    write_varint(b, r, i64c(1));
    write_str(b, r, w.text.clone());
    write_varint(b, r, i64c(0)); // LocArg::Str
    let reason_len = b.set(ValTy::I32, Expr::Op(Operand::Global(st.reason_len)));
    let site = b.set(ValTy::I32, Expr::Op(Operand::Global(st.site)));
    let known = b.bin32(BinOp::LtU, l(site), i32c(sites.count));
    let from = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let span = b.set(ValTy::I32, Expr::Op(i32c(0)));
    b.if_(l(known), |b| {
        let at = b.bin32(BinOp::Mul, l(site), i32c(8));
        let at = b.bin32(BinOp::Add, sites.table.clone(), l(at));
        let o = b.load(MemTy::I32, l(at), 0);
        let n = b.load(MemTy::I32, l(at), 4);
        let o = b.bin32(BinOp::Add, sites.words.clone(), l(o));
        b.assign(from, Expr::Op(l(o)));
        b.assign(span, Expr::Op(l(n)));
    });
    let total = b.bin32(BinOp::Add, l(span), l(reason_len));
    let total = b.un(UnOp::ExtendU, ValTy::I32, l(total));
    write_varint(b, r, l(total));
    write_bytes(b, r, l(from), l(span));
    write_bytes(b, r, Operand::Global(st.reason), l(reason_len));
}

/// `TRAIT_SETS` (tag 5) at `q` up to `end`: a set of values for each of the brush's
/// `count` traits, each strictly ascending, read into `sets` (a place and a count
/// each). Anything else sets `bad`.
fn read_trait_sets(
    b: &mut FnBuilder,
    q: Local,
    end: Local,
    sets: Local,
    count: Operand,
    bad: Local,
) {
    let n = read_varint32(b, q);
    let wrong = b.bin32(BinOp::Ne, l(n), count);
    b.if_else(
        l(wrong),
        |b| b.assign(bad, Expr::Op(i32c(1))),
        |b| {
            let t = b.set(ValTy::I32, Expr::Op(i32c(0)));
            b.loop_(|b| {
                let done = b.bin32(BinOp::GeU, l(t), l(n));
                b.emit(Inst::BrIf(l(done), 1));
                let k = read_varint32(b, q);
                let bytes = b.bin32(BinOp::Mul, l(k), i32c(4));
                let set = b.call_fn(runtime::ALLOC, vec![l(bytes), i32c(4)], &[ValTy::I32])[0];
                let row = b.bin32(BinOp::Mul, l(t), i32c(8));
                let row = b.bin32(BinOp::Add, l(sets), l(row));
                b.store(MemTy::I32, l(row), 0, l(set));
                b.store(MemTy::I32, l(row), 4, l(k));
                let j = b.set(ValTy::I32, Expr::Op(i32c(0)));
                let last = b.set(ValTy::I32, Expr::Op(i32c(0)));
                b.loop_(|b| {
                    let done = b.bin32(BinOp::GeU, l(j), l(k));
                    b.emit(Inst::BrIf(l(done), 1));
                    let v = read_varint32(b, q);
                    let later = b.bin32(BinOp::LtU, l(last), l(v));
                    let first = b.bin32(BinOp::Eq, l(j), i32c(0));
                    let ascends = b.bin32(BinOp::Or, l(later), l(first));
                    let not = b.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, l(ascends)));
                    b.if_(l(not), |b| b.assign(bad, Expr::Op(i32c(1))));
                    let at = b.bin32(BinOp::Mul, l(j), i32c(4));
                    let at = b.bin32(BinOp::Add, l(set), l(at));
                    b.store(MemTy::I32, l(at), 0, l(v));
                    b.assign(last, Expr::Op(l(v)));
                    b.assign(j, Expr::Bin(BinOp::Add, ValTy::I32, l(j), i32c(1)));
                    b.emit(Inst::Br(0));
                });
                b.assign(t, Expr::Bin(BinOp::Add, ValTy::I32, l(t), i32c(1)));
                b.emit(Inst::Br(0));
            });
            let off = b.bin32(BinOp::Ne, l(q), l(end));
            b.if_(l(off), |b| b.assign(bad, Expr::Op(i32c(1))));
        },
    );
}

/// `AREA` (tag 6) at `q` up to `end`: the area's columns, strictly ascending by
/// (x, z), each read into [`area::COLUMN`] bytes at `cols` (`cols_n` of them): x, z,
/// whether it has a top, the top's y and block, whether it has a slope, the slope.
/// Anything else sets `bad`.
fn read_area(b: &mut FnBuilder, q: Local, end: Local, cols: Local, cols_n: Local, bad: Local) {
    let n = read_varint32(b, q);
    let bytes = b.bin32(BinOp::Mul, l(n), i32c(area::COLUMN));
    let table = b.call_fn(runtime::ALLOC, vec![l(bytes), i32c(8)], &[ValTy::I32])[0];
    b.assign(cols, Expr::Op(l(table)));
    b.assign(cols_n, Expr::Op(l(n)));
    let j = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let (lx, lz) = (b.local(ValTy::I32), b.local(ValTy::I32));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeU, l(j), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        let at = b.bin32(BinOp::Mul, l(j), i32c(area::COLUMN));
        let at = b.bin32(BinOp::Add, l(table), l(at));
        b.emit(Inst::Zero {
            dst: l(at),
            len: i32c(area::COLUMN),
        });
        let x = read_zigzag(b, q);
        let x = b.un(UnOp::Wrap, ValTy::I64, l(x));
        let z = read_zigzag(b, q);
        let z = b.un(UnOp::Wrap, ValTy::I64, l(z));
        b.store(MemTy::I32, l(at), 0, l(x));
        b.store(MemTy::I32, l(at), 4, l(z));
        // Strictly after the column before it, by x then z.
        let x_after = b.bin32(BinOp::LtS, l(lx), l(x));
        let same_x = b.bin32(BinOp::Eq, l(lx), l(x));
        let z_after = b.bin32(BinOp::LtS, l(lz), l(z));
        let z_after = b.bin32(BinOp::And, l(same_x), l(z_after));
        let after = b.bin32(BinOp::Or, l(x_after), l(z_after));
        let first = b.bin32(BinOp::Eq, l(j), i32c(0));
        let after = b.bin32(BinOp::Or, l(after), l(first));
        let not = b.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, l(after)));
        b.if_(l(not), |b| b.assign(bad, Expr::Op(i32c(1))));
        b.assign(lx, Expr::Op(l(x)));
        b.assign(lz, Expr::Op(l(z)));
        let top = b.load(MemTy::U8, l(q), 0);
        advance(b, q, i32c(1));
        b.store(MemTy::I32, l(at), 8, l(top));
        b.if_(l(top), |b| {
            let y = read_zigzag(b, q);
            let y = b.un(UnOp::Wrap, ValTy::I64, l(y));
            b.store(MemTy::I32, l(at), 12, l(y));
            let v = read_varint32(b, q);
            b.store(MemTy::I32, l(at), 16, l(v));
            let slope = b.load(MemTy::U8, l(q), 0);
            advance(b, q, i32c(1));
            b.store(MemTy::I32, l(at), 20, l(slope));
            b.if_(l(slope), |b| {
                let deg = b.load(MemTy::U8, l(q), 0);
                advance(b, q, i32c(1));
                b.store(MemTy::I32, l(at), 24, l(deg));
            });
        });
        b.assign(j, Expr::Bin(BinOp::Add, ValTy::I32, l(j), i32c(1)));
        b.emit(Inst::Br(0));
    });
    let off = b.bin32(BinOp::Ne, l(q), l(end));
    b.if_(l(off), |b| b.assign(bad, Expr::Op(i32c(1))));
}

/// `patina.brush.read(input, named_n, traits_n, area) -> (ok, ptr, len)`: what every
/// brush's call reads of its request, once for the mod. The snapshot, the targets
/// (passed over, or for an area call read into [`area::TARGET`] records), the options
/// (decoded into [`OPT`] records at `opts`), the seed, and the extensions: the named
/// blocks' values (as many as the brush names, `named_n`), the call's types, the trait
/// sets (`traits_n` of them) and the area, each the first of its tag. The named
/// blocks' types filled. Not ok: the words of a request this compiler can't read.
fn read_fn(m: &mut Module, st: State) -> Function {
    let other_major = words(m, "the request isn't brush API 1.x, which this brush reads");
    let untyped = words(
        m,
        "the request lacks a tag this brush reads (brush API 1.1: named blocks' values 2, block types 3, trait sets 5, the area 6)",
    );
    let malformed = words(
        m,
        "the request's named blocks' values, block types, trait sets or area (tags 2, 3, 5 and 6) are malformed",
    );
    let mut b = FnBuilder::new(
        READ,
        vec![ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I32],
        vec![ValTy::I32, ValTy::I32, ValTy::I32],
    );
    let (input, named_n, traits_n, stroke) = (b.param(0), b.param(1), b.param(2), b.param(3));
    let p = b.set(ValTy::I32, Expr::Op(l(input)));
    let major = read_varint(&mut b, p);
    let _minor = read_varint(&mut b, p);
    let other = b.bin64(BinOp::Ne, l(major), i64c(API_MAJOR as i64));
    b.if_(l(other), |b| {
        b.ret(vec![i32c(0), other_major.0.clone(), other_major.1.clone()]);
    });
    // The region: its corner, its size, its values (four bytes each), and the cells
    // whose chunks weren't loaded.
    for a in 0..3 {
        let lo = read_zigzag(&mut b, p);
        let lo = b.un(UnOp::Wrap, ValTy::I64, l(lo));
        b.emit(Inst::SetGlobal(st.min[a], l(lo)));
    }
    for a in 0..3 {
        let n = read_varint(&mut b, p);
        let n = b.un(UnOp::Wrap, ValTy::I64, l(n));
        b.emit(Inst::SetGlobal(st.size[a], l(n)));
    }
    let values_len = read_varint32(&mut b, p);
    b.emit(Inst::SetGlobal(st.values, l(p)));
    advance(&mut b, p, l(values_len));
    let words_n = read_varint32(&mut b, p);
    let bytes = b.bin32(BinOp::Mul, l(words_n), i32c(8));
    let missing = b.call_fn(runtime::ALLOC, vec![l(bytes), i32c(8)], &[ValTy::I32])[0];
    let k = b.set(ValTy::I32, Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeU, l(k), l(words_n));
        b.emit(Inst::BrIf(l(done), 1));
        let wv = read_varint(b, p);
        let at = b.bin32(BinOp::Mul, l(k), i32c(8));
        let at = b.bin32(BinOp::Add, l(missing), l(at));
        b.store(MemTy::I64, l(at), 0, l(wv));
        b.assign(k, Expr::Bin(BinOp::Add, ValTy::I32, l(k), i32c(1)));
        b.emit(Inst::Br(0));
    });
    b.emit(Inst::SetGlobal(st.words, l(words_n)));
    b.emit(Inst::SetGlobal(st.missing, l(missing)));
    // The targets: kept where they are (a `cell` brush reads them one by one,
    // [`next_fn`]) and passed over to reach the options, or, for an area call, read
    // for its members.
    let n = read_varint32(&mut b, p);
    b.emit(Inst::SetGlobal(st.cursor, l(p)));
    b.emit(Inst::SetGlobal(st.left, l(n)));
    b.emit(Inst::SetGlobal(st.targets_n, l(n)));
    let read = b.set(ValTy::I32, Expr::Op(i32c(0)));
    b.if_(l(stroke), |b| {
        let bytes = b.bin32(BinOp::Mul, l(n), i32c(area::TARGET));
        let at = b.call_fn(runtime::ALLOC, vec![l(bytes), i32c(8)], &[ValTy::I32])[0];
        b.assign(read, Expr::Op(l(at)));
    });
    b.emit(Inst::SetGlobal(st.targets, l(read)));
    let k = b.set(ValTy::I32, Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeU, l(k), l(n));
        b.emit(Inst::BrIf(l(done), 1));
        let at = b.bin32(BinOp::Mul, l(k), i32c(area::TARGET));
        let at = b.bin32(BinOp::Add, l(read), l(at));
        for a in 0..3 {
            let v = read_zigzag(b, p);
            let v = b.un(UnOp::Wrap, ValTy::I64, l(v));
            b.if_(l(stroke), |b| b.store(MemTy::I32, l(at), a * 4, l(v)));
        }
        read_varint(b, p);
        b.assign(k, Expr::Bin(BinOp::Add, ValTy::I32, l(k), i32c(1)));
        b.emit(Inst::Br(0));
    });
    // The options, each decoded (ResolvedValue: Int, Float, Boolean, Block, Choice,
    // Blocks, Blueprints) into a record: its id's place and length, its tag, and its
    // value where its kind keeps it.
    let count = read_varint32(&mut b, p);
    let bytes = b.bin32(BinOp::Mul, l(count), i32c(OPT));
    let opts = b.call_fn(runtime::ALLOC, vec![l(bytes), i32c(8)], &[ValTy::I32])[0];
    b.emit(Inst::SetGlobal(st.opts, l(opts)));
    b.emit(Inst::SetGlobal(st.opts_n, l(count)));
    let k = b.set(ValTy::I32, Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeU, l(k), l(count));
        b.emit(Inst::BrIf(l(done), 1));
        let rec = b.bin32(BinOp::Mul, l(k), i32c(OPT));
        let rec = b.bin32(BinOp::Add, l(opts), l(rec));
        b.emit(Inst::Zero {
            dst: l(rec),
            len: i32c(OPT),
        });
        let id_len = read_varint32(b, p);
        b.store(MemTy::I32, l(rec), 0, l(p));
        b.store(MemTy::I32, l(rec), 4, l(id_len));
        advance(b, p, l(id_len));
        let tag = read_varint32(b, p);
        b.store(MemTy::I32, l(rec), 8, l(tag));
        for t in 0..7 {
            let is = b.bin32(BinOp::Eq, l(tag), i32c(t));
            b.if_(l(is), |b| match t {
                0 => {
                    let v = read_zigzag(b, p);
                    b.store(MemTy::I64, l(rec), 24, l(v));
                }
                1 => {
                    let v = b.load(MemTy::F64, l(p), 0);
                    b.store(MemTy::F64, l(rec), 32, l(v));
                    advance(b, p, i32c(8));
                }
                2 => {
                    let v = b.load(MemTy::U8, l(p), 0);
                    b.store(MemTy::I32, l(rec), 12, l(v));
                    advance(b, p, i32c(1));
                }
                3 => {
                    let v = read_varint32(b, p);
                    b.store(MemTy::I32, l(rec), 12, l(v));
                }
                4 => {
                    let n = read_varint32(b, p);
                    b.store(MemTy::I32, l(rec), 16, l(p));
                    b.store(MemTy::I32, l(rec), 20, l(n));
                    advance(b, p, l(n));
                }
                _ => {
                    // A list of blocks: a row each, its value then its type (filled
                    // once the call's types are read). A list of blueprints: a row
                    // each, its number.
                    let n = read_varint32(b, p);
                    let rows = b.bin32(BinOp::Mul, l(n), i32c(16));
                    let rows = b.call_fn(runtime::ALLOC, vec![l(rows), i32c(8)], &[ValTy::I32])[0];
                    let j = b.set(ValTy::I32, Expr::Op(i32c(0)));
                    b.loop_(|b| {
                        let done = b.bin32(BinOp::GeU, l(j), l(n));
                        b.emit(Inst::BrIf(l(done), 1));
                        let v = read_varint32(b, p);
                        let row = b.bin32(BinOp::Mul, l(j), i32c(16));
                        let row = b.bin32(BinOp::Add, l(rows), l(row));
                        b.store(MemTy::I32, l(row), 0, l(v));
                        b.assign(j, Expr::Bin(BinOp::Add, ValTy::I32, l(j), i32c(1)));
                        b.emit(Inst::Br(0));
                    });
                    b.store(MemTy::I32, l(rec), 16, l(rows));
                    b.store(MemTy::I32, l(rec), 20, l(n));
                }
            });
        }
        b.assign(k, Expr::Bin(BinOp::Add, ValTy::I32, l(k), i32c(1)));
        b.emit(Inst::Br(0));
    });
    let seed = read_varint(&mut b, p);
    let seed_at = b.call_fn(runtime::ALLOC, vec![i32c(8), i32c(8)], &[ValTy::I32])[0];
    b.store(MemTy::I64, l(seed_at), 0, l(seed));
    b.emit(Inst::SetGlobal(st.seed, l(seed_at)));
    // write_reach (a byte), resume (an option of bytes), max_writes, value_count.
    advance(&mut b, p, i32c(1));
    let resumes = b.load(MemTy::U8, l(p), 0);
    advance(&mut b, p, i32c(1));
    b.if_(l(resumes), |b| {
        let n = read_varint32(b, p);
        advance(b, p, l(n));
    });
    read_varint(&mut b, p);
    read_varint(&mut b, p);
    // The extensions: the named blocks' values (tag 2), the call's types (tag 3), the
    // trait sets (tag 5) and the area (tag 6), the first of each; any other tag is
    // passed over.
    let types = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let types_n = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let named_bytes = b.bin32(BinOp::Mul, l(named_n), i32c(8));
    let named_bytes = b.bin32(BinOp::Add, l(named_bytes), i32c(8));
    let named_at = b.call_fn(runtime::ALLOC, vec![l(named_bytes), i32c(8)], &[ValTy::I32])[0];
    b.emit(Inst::SetGlobal(st.named, l(named_at)));
    let has_named = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let has_types = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let has_sets = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let has_area = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let sets_bytes = b.bin32(BinOp::Mul, l(traits_n), i32c(8));
    let sets_bytes = b.bin32(BinOp::Add, l(sets_bytes), i32c(8));
    let sets = b.call_fn(runtime::ALLOC, vec![l(sets_bytes), i32c(8)], &[ValTy::I32])[0];
    let cols = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let cols_n = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let bad = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let exts = read_varint32(&mut b, p);
    let k = b.set(ValTy::I32, Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeU, l(k), l(exts));
        b.emit(Inst::BrIf(l(done), 1));
        b.assign(k, Expr::Bin(BinOp::Add, ValTy::I32, l(k), i32c(1)));
        let tag = read_varint32(b, p);
        let len = read_varint32(b, p);
        let end = b.bin32(BinOp::Add, l(p), l(len));
        let q = b.set(ValTy::I32, Expr::Op(l(p)));
        let is_named = b.bin32(BinOp::Eq, l(tag), i32c(NAMED_VALUES));
        let first = b.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, l(has_named)));
        let is_named = b.bin32(BinOp::And, l(is_named), l(first));
        b.if_(l(is_named), |b| {
            b.assign(has_named, Expr::Op(i32c(1)));
            // As many values as the brush names blocks, in its order.
            let n = read_varint32(b, q);
            let wrong = b.bin32(BinOp::Ne, l(n), l(named_n));
            b.if_else(
                l(wrong),
                |b| b.assign(bad, Expr::Op(i32c(1))),
                |b| {
                    let j = b.set(ValTy::I32, Expr::Op(i32c(0)));
                    b.loop_(|b| {
                        let done = b.bin32(BinOp::GeU, l(j), l(n));
                        b.emit(Inst::BrIf(l(done), 1));
                        let v = read_varint32(b, q);
                        let at = b.bin32(BinOp::Mul, l(j), i32c(8));
                        let at = b.bin32(BinOp::Add, l(named_at), l(at));
                        b.store(MemTy::I32, l(at), 0, l(v));
                        b.assign(j, Expr::Bin(BinOp::Add, ValTy::I32, l(j), i32c(1)));
                        b.emit(Inst::Br(0));
                    });
                    let off = b.bin32(BinOp::Ne, l(q), l(end));
                    b.if_(l(off), |b| b.assign(bad, Expr::Op(i32c(1))));
                },
            );
        });
        let is_types = b.bin32(BinOp::Eq, l(tag), i32c(VALUE_TYPES));
        let first = b.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, l(has_types)));
        let is_types = b.bin32(BinOp::And, l(is_types), l(first));
        b.if_(l(is_types), |b| {
            b.assign(has_types, Expr::Op(i32c(1)));
            // (value, type) pairs, strictly ascending by value.
            let n = read_varint32(b, q);
            let bytes = b.bin32(BinOp::Mul, l(n), i32c(8));
            let table = b.call_fn(runtime::ALLOC, vec![l(bytes), i32c(8)], &[ValTy::I32])[0];
            b.assign(types, Expr::Op(l(table)));
            b.assign(types_n, Expr::Op(l(n)));
            let j = b.set(ValTy::I32, Expr::Op(i32c(0)));
            let last = b.set(ValTy::I32, Expr::Op(i32c(0)));
            b.loop_(|b| {
                let done = b.bin32(BinOp::GeU, l(j), l(n));
                b.emit(Inst::BrIf(l(done), 1));
                let v = read_varint32(b, q);
                let t = read_varint32(b, q);
                let later = b.bin32(BinOp::LtU, l(last), l(v));
                let first = b.bin32(BinOp::Eq, l(j), i32c(0));
                let ascends = b.bin32(BinOp::Or, l(later), l(first));
                let not = b.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, l(ascends)));
                b.if_(l(not), |b| b.assign(bad, Expr::Op(i32c(1))));
                let at = b.bin32(BinOp::Mul, l(j), i32c(8));
                let at = b.bin32(BinOp::Add, l(table), l(at));
                b.store(MemTy::I32, l(at), 0, l(v));
                b.store(MemTy::I32, l(at), 4, l(t));
                b.assign(last, Expr::Op(l(v)));
                b.assign(j, Expr::Bin(BinOp::Add, ValTy::I32, l(j), i32c(1)));
                b.emit(Inst::Br(0));
            });
            let off = b.bin32(BinOp::Ne, l(q), l(end));
            b.if_(l(off), |b| b.assign(bad, Expr::Op(i32c(1))));
        });
        let is_sets = b.bin32(BinOp::Eq, l(tag), i32c(TRAIT_SETS));
        let first = b.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, l(has_sets)));
        let is_sets = b.bin32(BinOp::And, l(is_sets), l(first));
        b.if_(l(is_sets), |b| {
            b.assign(has_sets, Expr::Op(i32c(1)));
            read_trait_sets(b, q, end, sets, l(traits_n), bad);
        });
        let is_area = b.bin32(BinOp::Eq, l(tag), i32c(AREA));
        let first = b.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, l(has_area)));
        let is_area = b.bin32(BinOp::And, l(is_area), l(first));
        b.if_(l(is_area), |b| {
            b.assign(has_area, Expr::Op(i32c(1)));
            read_area(b, q, end, cols, cols_n, bad);
        });
        b.assign(p, Expr::Op(l(end)));
        b.emit(Inst::Br(0));
    });
    b.if_(l(bad), |b| {
        b.ret(vec![i32c(0), malformed.0.clone(), malformed.1.clone()]);
    });
    // Every brush reads named blocks and types; one that asks traits, their sets; an
    // area call, its area.
    let all = b.bin32(BinOp::And, l(has_named), l(has_types));
    let no_traits = b.bin32(BinOp::Eq, l(traits_n), i32c(0));
    let sets_ok = b.bin32(BinOp::Or, l(no_traits), l(has_sets));
    let all = b.bin32(BinOp::And, l(all), l(sets_ok));
    let no_area = b.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, l(stroke)));
    let area_ok = b.bin32(BinOp::Or, l(no_area), l(has_area));
    let all = b.bin32(BinOp::And, l(all), l(area_ok));
    let lacks = b.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, l(all)));
    b.if_(l(lacks), |b| {
        b.ret(vec![i32c(0), untyped.0.clone(), untyped.1.clone()]);
    });
    // Each named block's type.
    let j = b.set(ValTy::I32, Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeU, l(j), l(named_n));
        b.emit(Inst::BrIf(l(done), 1));
        let at = b.bin32(BinOp::Mul, l(j), i32c(8));
        let at = b.bin32(BinOp::Add, l(named_at), l(at));
        let v = b.load(MemTy::I32, l(at), 0);
        let t = b.call_fn(TYPE_OF, vec![l(types), l(types_n), l(v)], &[ValTy::I32])[0];
        b.store(MemTy::I32, l(at), 4, l(t));
        b.assign(j, Expr::Bin(BinOp::Add, ValTy::I32, l(j), i32c(1)));
        b.emit(Inst::Br(0));
    });
    // What the brush's members read of the call: its types, its area and its trait
    // sets.
    b.emit(Inst::SetGlobal(st.types, l(types)));
    b.emit(Inst::SetGlobal(st.types_n, l(types_n)));
    b.emit(Inst::SetGlobal(st.cols, l(cols)));
    b.emit(Inst::SetGlobal(st.cols_n, l(cols_n)));
    b.emit(Inst::SetGlobal(st.trait_sets, l(sets)));
    b.emit(Inst::SetGlobal(st.traits_n, l(traits_n)));
    b.emit(Inst::SetGlobal(st.faulted, i32c(0)));
    b.ret(vec![i32c(1), i32c(0), i32c(0)]);
    b.finish()
}

/// `patina.brush.cells_begin()`: a `cell` brush's batch starts: room for a write a
/// target, none made, nothing wrong.
fn cells_begin_fn(st: State) -> Function {
    let mut b = FnBuilder::new(CELLS_BEGIN, vec![], vec![]);
    let cap = b.bin32(BinOp::Mul, g(st.left), i32c(WRITE_MAX));
    let buf = b.call_fn(runtime::ALLOC, vec![l(cap), i32c(1)], &[ValTy::I32])[0];
    b.emit(Inst::SetGlobal(st.buf, l(buf)));
    b.emit(Inst::SetGlobal(st.w, l(buf)));
    b.emit(Inst::SetGlobal(st.writes_out, i32c(0)));
    b.emit(Inst::SetGlobal(st.err, i32c(0)));
    let cell = b.call_fn(runtime::ALLOC, vec![i32c(CELL), i32c(8)], &[ValTy::I32])[0];
    b.emit(Inst::SetGlobal(st.cell, l(cell)));
    b.finish()
}

/// `patina.brush.next() -> (more, x, y, z, now, now_type)`: a `cell` brush's next
/// target: where it is, the block there and its type, its draw's state seeded from
/// the stroke's seed and the place. None when the batch is done, or when the target
/// can't be read (outside the snapshot, or unloaded), which stops the batch with why.
fn next_fn(st: State) -> Function {
    let mut b = FnBuilder::new(
        NEXT,
        vec![],
        vec![
            ValTy::I32,
            ValTy::I64,
            ValTy::I64,
            ValTy::I64,
            ValTy::I32,
            ValTy::I32,
        ],
    );
    let none = || vec![i32c(0), i64c(0), i64c(0), i64c(0), i32c(0), i32c(0)];
    let done = b.bin32(BinOp::Eq, g(st.left), i32c(0));
    b.if_(l(done), |b| b.ret(none()));
    let left = b.bin32(BinOp::Sub, g(st.left), i32c(1));
    b.emit(Inst::SetGlobal(st.left, l(left)));
    let q = b.set(ValTy::I32, Expr::Op(g(st.cursor)));
    let pos = [
        read_zigzag(&mut b, q),
        read_zigzag(&mut b, q),
        read_zigzag(&mut b, q),
    ];
    let index = read_varint(&mut b, q);
    b.emit(Inst::SetGlobal(st.cursor, l(q)));
    // Its index for its write, and its place for an error.
    let cell = b.set(ValTy::I32, Expr::Op(g(st.cell)));
    b.store(MemTy::I64, l(cell), 0, l(index));
    for (a, at) in pos.iter().enumerate() {
        b.store(MemTy::I64, l(cell), 8 + a as u32 * 8, l(*at));
    }
    // Where it is in the region, if it is in it.
    let mut rel = Vec::new();
    let mut inside = b.set(ValTy::I32, Expr::Op(i32c(1)));
    for (a, at) in pos.iter().enumerate() {
        let lo = b.un(UnOp::ExtendS, ValTy::I32, g(st.min[a]));
        let r = b.bin64(BinOp::Sub, l(*at), l(lo));
        let n = b.un(UnOp::ExtendU, ValTy::I32, g(st.size[a]));
        let ok = b.bin64(BinOp::LtU, l(r), l(n));
        inside = b.bin32(BinOp::And, l(inside), l(ok));
        rel.push((r, n));
    }
    let outside = b.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, l(inside)));
    b.if_(l(outside), |b| {
        b.emit(Inst::SetGlobal(st.err, i32c(2)));
        b.ret(none());
    });
    let row = b.bin64(BinOp::Mul, l(rel[1].1), l(rel[2].0));
    let row = b.bin64(BinOp::Add, l(row), l(rel[1].0));
    let at = b.bin64(BinOp::Mul, l(row), l(rel[0].1));
    let at = b.bin64(BinOp::Add, l(at), l(rel[0].0));
    let at32 = b.un(UnOp::Wrap, ValTy::I64, l(at));
    // Not loaded: reading it is an error, never a default.
    let word = b.bin32(BinOp::ShrU, l(at32), i32c(6));
    let listed = b.bin32(BinOp::LtU, l(word), g(st.words));
    b.if_(l(listed), |b| {
        let w = b.bin32(BinOp::Mul, l(word), i32c(8));
        let w = b.bin32(BinOp::Add, g(st.missing), l(w));
        let bits = b.load(MemTy::I64, l(w), 0);
        let bit = b.bin64(BinOp::And, l(at), i64c(63));
        let bit = b.bin64(BinOp::ShrU, l(bits), l(bit));
        let bit = b.bin64(BinOp::And, l(bit), i64c(1));
        let gone = b.un(UnOp::Wrap, ValTy::I64, l(bit));
        b.if_(l(gone), |b| {
            b.emit(Inst::SetGlobal(st.err, i32c(1)));
            b.ret(none());
        });
    });
    let v = b.bin32(BinOp::Mul, l(at32), i32c(4));
    let v = b.bin32(BinOp::Add, g(st.values), l(v));
    let now = b.load(MemTy::I32, l(v), 0);
    let now_type = b.call_fn(
        TYPE_OF,
        vec![g(st.types), g(st.types_n), l(now)],
        &[ValTy::I32],
    )[0];
    // The draw's state for this position: the stroke's seed and the place.
    let s = b.bin64(
        BinOp::Mul,
        l(pos[0]),
        i64c(0x9E37_79B9_7F4A_7C15_u64 as i64),
    );
    let t = b.bin64(
        BinOp::Mul,
        l(pos[1]),
        i64c(0xC2B2_AE3D_27D4_EB4F_u64 as i64),
    );
    let u = b.bin64(
        BinOp::Mul,
        l(pos[2]),
        i64c(0x1656_67B1_9E37_79F9_u64 as i64),
    );
    let s = b.bin64(BinOp::Xor, l(s), l(t));
    let s = b.bin64(BinOp::Xor, l(s), l(u));
    let seed = b.load(MemTy::I64, g(st.seed), 0);
    let s = b.bin64(BinOp::Xor, l(s), l(seed));
    let s = mix(&mut b, s);
    b.store(MemTy::I64, g(st.rng), 0, l(s));
    b.ret(vec![
        i32c(1),
        l(pos[0]),
        l(pos[1]),
        l(pos[2]),
        l(now),
        l(now_type),
    ]);
    b.finish()
}

/// `patina.brush.put(x, y, z, value)`: a `cell` brush's write at the target
/// [`next_fn`] gave, with that target's index.
fn put_fn(st: State) -> Function {
    let mut b = FnBuilder::new(
        PUT,
        vec![ValTy::I64, ValTy::I64, ValTy::I64, ValTy::I32],
        vec![],
    );
    let w = b.set(ValTy::I32, Expr::Op(g(st.w)));
    for a in 0..3 {
        let v = b.param(a);
        write_zigzag(&mut b, w, v);
    }
    let value = b.param(3);
    let v = b.un(UnOp::ExtendU, ValTy::I32, l(value));
    write_varint(&mut b, w, l(v));
    let index = b.load(MemTy::I64, g(st.cell), 0);
    write_varint(&mut b, w, l(index));
    b.emit(Inst::SetGlobal(st.w, l(w)));
    let n = b.bin32(BinOp::Add, g(st.writes_out), i32c(1));
    b.emit(Inst::SetGlobal(st.writes_out, l(n)));
    b.finish()
}

/// `patina.brush.cells_reply() -> (1, ptr, len)`: a `cell` brush's reply, version
/// 1.1: its writes, or why the batch stopped (a fault, or a target it couldn't
/// read), then no extensions.
fn cells_reply_fn(m: &mut Module, st: State, sites: &Sites) -> Function {
    let fault = FaultWords {
        code: words(m, "patina.fault"),
        key: words(m, manifold_plain_key()),
        text: words(m, "text"),
    };
    let unloaded = (
        words(m, "read-unloaded"),
        words(m, "enki.brush.error.read_unloaded"),
    );
    let outside = (
        words(m, "read-out-of-reach"),
        words(m, "enki.brush.error.read_out_of_reach"),
    );
    let xyz = [words(m, "x"), words(m, "y"), words(m, "z")];
    let mut b = FnBuilder::new(
        CELLS_REPLY,
        vec![],
        vec![ValTy::I32, ValTy::I32, ValTy::I32],
    );
    let buf = b.set(ValTy::I32, Expr::Op(g(st.buf)));
    let wrote = b.bin32(BinOp::Sub, g(st.w), l(buf));
    let room = b.bin32(BinOp::Add, l(wrote), i32c(512));
    let room = b.bin32(BinOp::Add, l(room), g(st.reason_len));
    let reply = b.call_fn(runtime::ALLOC, vec![l(room), i32c(1)], &[ValTy::I32])[0];
    let r = b.set(ValTy::I32, Expr::Op(l(reply)));
    write_byte(&mut b, r, API_MAJOR as i32);
    write_byte(&mut b, r, API_MINOR as i32);
    let err = b.set(ValTy::I32, Expr::Op(g(st.err)));
    let fine = b.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, l(err)));
    let cell = b.set(ValTy::I32, Expr::Op(g(st.cell)));
    let at: Vec<Local> = (0..3)
        .map(|a| b.load(MemTy::I64, l(cell), 8 + a * 8))
        .collect();
    let at = [at[0], at[1], at[2]];
    b.if_else(
        l(fine),
        |b| {
            write_byte(b, r, 0); // Ok
            let n64 = b.un(UnOp::ExtendU, ValTy::I32, g(st.writes_out));
            write_varint(b, r, l(n64));
            write_bytes(b, r, l(buf), l(wrote));
            write_byte(b, r, 0); // more: none
        },
        |b| {
            write_byte(b, r, 1); // Err
            let faulted = b.bin32(BinOp::Eq, l(err), i32c(3));
            b.if_else(
                l(faulted),
                |b| write_fault(b, r, st, sites, &fault),
                |b| {
                    let unl = b.bin32(BinOp::Eq, l(err), i32c(1));
                    let (u, o) = (unloaded.clone(), outside.clone());
                    let xyz = xyz.clone();
                    b.if_else(
                        l(unl),
                        |b| error_at(b, r, u.0, u.1, &xyz, at),
                        |b| error_at(b, r, o.0, o.1, &xyz, at),
                    );
                },
            );
        },
    );
    write_byte(&mut b, r, 0); // no extensions
    let len = b.bin32(BinOp::Sub, l(r), l(reply));
    b.ret(vec![i32c(1), l(reply), l(len)]);
    b.finish()
}

/// `apply(input, len) -> (ok, ptr, len)`: one batch of brush `br` (the `i`th): the
/// reply's bytes when `ok`, else the words of a request this compiler can't read.
/// What every brush reads of its request is [`read_fn`]'s, once for the mod; what is
/// the brush's own is here: its frame (its options and constants), its blocks' types,
/// the traits it asks, and the calls of its own code.
#[allow(clippy::too_many_arguments)]
fn apply_fn(
    m: &mut Module,
    br: &Brush<'_>,
    i: usize,
    st: State,
    block: Option<Ty>,
    named: &[String],
    traits: &[String],
) -> Result<Function, String> {
    let stroke = matches!(br.kind, Kind::Stroke(_));
    let trait_words: Vec<(Operand, Operand)> = traits.iter().map(|t| words(m, t)).collect();
    let opt_ids: Vec<(Operand, Operand)> =
        br.sig.settings.iter().map(|s| words(m, &s.name)).collect();
    // A choice's words, by setting.
    let choice_words: Vec<Vec<(Operand, Operand)>> = br
        .options
        .iter()
        .map(|o| match o {
            Some(OptKind::Choice { choices, .. }) => choices.iter().map(|c| words(m, c)).collect(),
            _ => Vec::new(),
        })
        .collect();

    let mut b = FnBuilder::new(
        format!("{APPLY}{i}"),
        vec![ValTy::I32, ValTy::I32],
        vec![ValTy::I32, ValTy::I32, ValTy::I32],
    );
    let input = b.param(0);
    let read = b.call_fn(
        READ,
        vec![
            l(input),
            i32c(named.len() as i32),
            i32c(traits.len() as i32),
            i32c(i32::from(stroke)),
        ],
        &[ValTy::I32, ValTy::I32, ValTy::I32],
    );
    let refused = b.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, l(read[0])));
    b.if_(l(refused), |b| {
        b.ret(vec![i32c(0), l(read[1]), l(read[2])]);
    });
    // The brush's frame: its options as the stroke set them, then its constants.
    let frame_size = br.layout.size.max(8) as i32;
    let frame = b.call_fn(
        runtime::ALLOC,
        vec![i32c(frame_size), i32c(8)],
        &[ValTy::I32],
    )[0];
    b.emit(Inst::Zero {
        dst: l(frame),
        len: i32c(frame_size),
    });
    if br.options.iter().any(Option::is_some) {
        let k = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeU, l(k), g(st.opts_n));
            b.emit(Inst::BrIf(l(done), 1));
            let rec = b.bin32(BinOp::Mul, l(k), i32c(OPT));
            let rec = b.bin32(BinOp::Add, g(st.opts), l(rec));
            b.assign(k, Expr::Bin(BinOp::Add, ValTy::I32, l(k), i32c(1)));
            let id = b.load(MemTy::I32, l(rec), 0);
            let id_len = b.load(MemTy::I32, l(rec), 4);
            for (si, kind) in br.options.iter().enumerate() {
                let Some(kind) = kind else { continue };
                let (d, dl) = opt_ids[si].clone();
                let same = b.call_fn(
                    runtime::STR_EQ,
                    vec![l(id), l(id_len), d, dl],
                    &[ValTy::I32],
                )[0];
                let off = br.layout.setting(si).offset;
                let choices = &choice_words[si];
                b.if_(l(same), |b| match kind {
                    &OptKind::Int { min, max, step, .. } => {
                        let given = b.load(MemTy::I64, l(rec), 24);
                        let v = kept_int(b, given, min, max, step);
                        b.store(MemTy::I64, l(frame), off, l(v));
                    }
                    &OptKind::Float {
                        min,
                        max,
                        step,
                        unit,
                        ..
                    } => {
                        let given = b.load(MemTy::F64, l(rec), 32);
                        let v = kept_float(b, given, min, max, step, unit);
                        b.store(MemTy::F64, l(frame), off, l(v));
                    }
                    OptKind::Boolean(_) | OptKind::Block(_) => {
                        let v = b.load(MemTy::I32, l(rec), 12);
                        b.store(MemTy::I32, l(frame), off, l(v));
                    }
                    OptKind::Choice { .. } => {
                        let at = b.load(MemTy::I32, l(rec), 16);
                        let len = b.load(MemTy::I32, l(rec), 20);
                        for (c, (cw, cl)) in choices.iter().enumerate() {
                            let is = b.call_fn(
                                runtime::STR_EQ,
                                vec![l(at), l(len), cw.clone(), cl.clone()],
                                &[ValTy::I32],
                            )[0];
                            b.if_(l(is), |b| {
                                b.store(MemTy::I32, l(frame), off, i32c(c as i32))
                            });
                        }
                    }
                    OptKind::Blocks(_) | OptKind::Blueprints(_) => {
                        let at = b.load(MemTy::I32, l(rec), 16);
                        let len = b.load(MemTy::I32, l(rec), 20);
                        b.store(MemTy::I32, l(frame), off, l(at));
                        b.store(MemTy::I32, l(frame), off + 4, l(len));
                    }
                });
            }
            b.emit(Inst::Br(0));
        });
    }
    // Each block option's type.
    let type_of = |b: &mut FnBuilder, at: Local, offset: u32| {
        let v = b.load(MemTy::I32, l(at), offset);
        let t = b.call_fn(
            TYPE_OF,
            vec![g(st.types), g(st.types_n), l(v)],
            &[ValTy::I32],
        )[0];
        b.store(MemTy::I32, l(at), offset + 4, l(t));
    };
    for (si, kind) in br.options.iter().enumerate() {
        let off = br.layout.setting(si).offset;
        match kind {
            Some(OptKind::Block(_)) => type_of(&mut b, frame, off),
            Some(OptKind::Blocks(_)) => {
                let rows = b.load(MemTy::I32, l(frame), off);
                let n = b.load(MemTy::I32, l(frame), off + 4);
                let j = b.set(ValTy::I32, Expr::Op(i32c(0)));
                b.loop_(|b| {
                    let done = b.bin32(BinOp::GeU, l(j), l(n));
                    b.emit(Inst::BrIf(l(done), 1));
                    let row = b.bin32(BinOp::Mul, l(j), i32c(16));
                    let row = b.bin32(BinOp::Add, l(rows), l(row));
                    type_of(b, row, 0);
                    b.assign(j, Expr::Bin(BinOp::Add, ValTy::I32, l(j), i32c(1)));
                    b.emit(Inst::Br(0));
                });
            }
            _ => {}
        }
    }
    // The traits it asks (each key's words), and air's value.
    if !traits.is_empty() {
        let keys = b.call_fn(
            runtime::ALLOC,
            vec![i32c((traits.len() * 8) as i32), i32c(4)],
            &[ValTy::I32],
        )[0];
        for (t, (kw, kl)) in trait_words.iter().enumerate() {
            b.store(MemTy::I32, l(keys), t as u32 * 8, kw.clone());
            b.store(MemTy::I32, l(keys), t as u32 * 8 + 4, kl.clone());
        }
        b.emit(Inst::SetGlobal(st.trait_keys, l(keys)));
    }
    if let Some(at) = named.iter().position(|k| k == AIR) {
        let v = b.load(MemTy::I32, g(st.named), at as u32 * 8);
        b.emit(Inst::SetGlobal(st.air, l(v)));
    }
    // The brush's constants, a block among them from the named table.
    for (si, s) in br.sig.settings.iter().enumerate() {
        if br.options[si].is_none() {
            constant(
                &mut b,
                m,
                frame,
                br.layout.setting(si).offset,
                s,
                block,
                named,
                st,
            )?;
        }
    }
    // The frame table: the brush's frame at its component's slot.
    let table = b.call_fn(
        runtime::ALLOC,
        vec![i32c(((br.index + 1) * 4) as i32), i32c(4)],
        &[ValTy::I32],
    )[0];
    b.store(
        MemTy::I32,
        l(table),
        patina_ir::lower::ctx_offset(br.index as u16),
        l(frame),
    );
    let rng = b.call_fn(runtime::ALLOC, vec![i32c(8), i32c(8)], &[ValTy::I32])[0];
    b.emit(Inst::SetGlobal(st.rng, l(rng)));
    match &br.kind {
        Kind::Stroke(handler) => area::stroke_body(&mut b, m, handler, table)?,
        Kind::Cell(cell) => {
            // The mask's function and its results, as it was compiled.
            let mask = match &br.mask {
                Some(name) => {
                    let f = m
                        .function(name)
                        .ok_or_else(|| format!("brush mask `{name}` was not compiled"))?;
                    Some((name.clone(), f.results.clone()))
                }
                None => None,
            };
            // Each target: where it is and the block there, then `cell`'s answer.
            b.call_fn(CELLS_BEGIN, vec![], &[]);
            b.loop_(|b| {
                let t = b.call_fn(
                    NEXT,
                    vec![],
                    &[
                        ValTy::I32,
                        ValTy::I64,
                        ValTy::I64,
                        ValTy::I64,
                        ValTy::I32,
                        ValTy::I32,
                    ],
                );
                let done = b.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, l(t[0])));
                b.emit(Inst::BrIf(l(done), 1));
                // The brush's own mask first [E3; brush-mask]: given what `cell` is
                // given, drawing from a stream of its own; where it gives `false`, the
                // target is left and `cell` isn't called.
                if let Some((mask, results)) = &mask {
                    let state = b.load(MemTy::I64, g(st.rng), 0);
                    let salted = b.bin64(BinOp::Xor, l(state), i64c(MASK_SALT));
                    let salted = mix(b, salted);
                    b.store(MemTy::I64, g(st.rng), 0, l(salted));
                    let paints = b.call_fn(
                        mask,
                        vec![
                            l(table),
                            i64c(0),
                            i64c(0),
                            l(t[1]),
                            l(t[2]),
                            l(t[3]),
                            l(t[4]),
                            l(t[5]),
                        ],
                        results,
                    );
                    b.if_(Operand::Global(st.faulted), |b| {
                        b.emit(Inst::SetGlobal(st.err, i32c(3)));
                        // Out of the `if` and the loop.
                        b.emit(Inst::Br(2));
                    });
                    b.store(MemTy::I64, g(st.rng), 0, l(state));
                    let left = b.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, l(paints[0])));
                    // The next target.
                    b.emit(Inst::BrIf(l(left), 0));
                }
                let out = b.call_fn(
                    cell,
                    vec![
                        l(table),
                        i64c(0),
                        i64c(0),
                        l(t[1]),
                        l(t[2]),
                        l(t[3]),
                        l(t[4]),
                        l(t[5]),
                    ],
                    &[ValTy::I32, ValTy::I32, ValTy::I32],
                );
                b.if_(Operand::Global(st.faulted), |b| {
                    b.emit(Inst::SetGlobal(st.err, i32c(3)));
                    // Out of the `if` and the loop.
                    b.emit(Inst::Br(2));
                });
                b.if_(l(out[0]), |b| {
                    b.call_fn(PUT, vec![l(t[1]), l(t[2]), l(t[3]), l(out[1])], &[]);
                });
                b.emit(Inst::Br(0));
            });
            let reply = b.call_fn(CELLS_REPLY, vec![], &[ValTy::I32, ValTy::I32, ValTy::I32]);
            b.ret(vec![l(reply[0]), l(reply[1]), l(reply[2])]);
        }
    }
    Ok(b.finish())
}

/// `plugin-extensions`' `describe` and `invoke`, over the brushes.
/// `describe` and `invoke` of `plugin-extensions` for every kernel point the mod
/// extends (`enki:brush`, a gizmo's point): one export each, which answers the point
/// it is asked about. A mod with brushes alone is the one point's code it was.
pub fn exports(g: &Glue<'_>, m: &mut Module, points: &[Point]) -> Result<(), String> {
    let iface = format!("manifold:interop/plugin-extensions@{}", g.resolved.version);
    // Each point's name and what it lists, then its entries' ids, in order.
    let mut words_of = Vec::new();
    for p in points {
        let point = words(m, p.point);
        let listed_len = p.listed.len() as i32;
        let listed = Operand::Data(m.data(p.listed.clone()));
        words_of.push((point, listed, listed_len));
    }
    let sig = abi::export_sig(g.types.resolve, &iface, "describe")?;
    let mut b = FnBuilder::new(DESCRIBE_EXPORT, sig.params.clone(), sig.results.clone());
    let (pp, pl) = (b.param(0), b.param(1));
    let rp = b.call_fn(runtime::ALLOC, vec![i32c(8), i32c(4)], &[ValTy::I32])[0];
    // The first point asked about lists its own; any other lists nothing.
    fn listing(
        b: &mut FnBuilder,
        (pp, pl, rp): (Local, Local, Local),
        points: &[((Operand, Operand), Operand, i32)],
    ) {
        let Some(((point, listed, listed_len), rest)) = points.split_first() else {
            b.store(MemTy::I32, l(rp), 0, i32c(0));
            b.store(MemTy::I32, l(rp), 4, i32c(0));
            return;
        };
        let ours = b.call_fn(
            runtime::STR_EQ,
            vec![l(pp), l(pl), point.0.clone(), point.1.clone()],
            &[ValTy::I32],
        )[0];
        b.if_else(
            l(ours),
            |b| {
                b.store(MemTy::I32, l(rp), 0, listed.clone());
                b.store(MemTy::I32, l(rp), 4, i32c(*listed_len));
            },
            |b| listing(b, (pp, pl, rp), rest),
        );
    }
    listing(&mut b, (pp, pl, rp), &words_of);
    b.ret(vec![l(rp)]);
    let describe_fn = (sig.module.clone(), b.finish());

    // `result<list<u8>, invoke-failure>`: its case at 0, its payload at 4 (a list's
    // pointer and length, or the failure's case at 4 and its words at 8 and 12).
    let sig = abi::export_sig(g.types.resolve, &iface, "invoke")?;
    let ret = g.types.result_of(&iface, "invoke")?;
    let size = g.types.size(&ret).max(16);
    let ids: Vec<Vec<((Operand, Operand), String)>> = points
        .iter()
        .map(|p| {
            p.entries
                .iter()
                .map(|(id, apply)| (words(m, id), apply.clone()))
                .collect()
        })
        .collect();
    let mut b = FnBuilder::new(INVOKE_EXPORT, sig.params.clone(), sig.results.clone());
    let (pp, pl, ep, el, ip, il) = (
        b.param(0),
        b.param(1),
        b.param(2),
        b.param(3),
        b.param(4),
        b.param(5),
    );
    let rp = b.call_fn(
        runtime::ALLOC,
        vec![i32c(size as i32), i32c(4)],
        &[ValTy::I32],
    )[0];
    // Each entry of a point: its answer, else `unknown-entry`.
    let entries = |b: &mut FnBuilder, ids: Vec<((Operand, Operand), String)>| {
        for ((d, dl), apply) in ids {
            let is = b.call_fn(runtime::STR_EQ, vec![l(ep), l(el), d, dl], &[ValTy::I32])[0];
            b.if_(l(is), |b| {
                let out = b.call_fn(
                    &apply,
                    vec![l(ip), l(il)],
                    &[ValTy::I32, ValTy::I32, ValTy::I32],
                );
                b.if_else(
                    l(out[0]),
                    |b| {
                        b.store(MemTy::U8, l(rp), 0, i32c(0));
                        b.store(MemTy::I32, l(rp), 4, l(out[1]));
                        b.store(MemTy::I32, l(rp), 8, l(out[2]));
                    },
                    |b| {
                        b.store(MemTy::U8, l(rp), 0, i32c(1));
                        b.store(MemTy::U8, l(rp), 4, i32c(2)); // bad-input
                        b.store(MemTy::I32, l(rp), 8, l(out[1]));
                        b.store(MemTy::I32, l(rp), 12, l(out[2]));
                    },
                );
                b.ret(vec![l(rp)]);
            });
        }
        b.store(MemTy::U8, l(rp), 0, i32c(1));
        b.store(MemTy::U8, l(rp), 4, i32c(1)); // unknown-entry
        b.ret(vec![l(rp)]);
    };
    if let [((point, _, _), ids)] = &words_of.iter().zip(ids.clone()).collect::<Vec<_>>()[..] {
        // One point: not it is `unknown-point`, then its entries.
        let ours = b.call_fn(
            runtime::STR_EQ,
            vec![l(pp), l(pl), point.0.clone(), point.1.clone()],
            &[ValTy::I32],
        )[0];
        let theirs = b.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, l(ours)));
        b.if_(l(theirs), |b| {
            b.store(MemTy::U8, l(rp), 0, i32c(1));
            b.store(MemTy::U8, l(rp), 4, i32c(0)); // unknown-point
            b.ret(vec![l(rp)]);
        });
        entries(&mut b, ids.clone());
    } else {
        for ((point, _, _), ids) in words_of.iter().zip(ids) {
            let ours = b.call_fn(
                runtime::STR_EQ,
                vec![l(pp), l(pl), point.0.clone(), point.1.clone()],
                &[ValTy::I32],
            )[0];
            b.if_(l(ours), |b| entries(b, ids));
        }
        b.store(MemTy::U8, l(rp), 0, i32c(1));
        b.store(MemTy::U8, l(rp), 4, i32c(0)); // unknown-point
        b.ret(vec![l(rp)]);
    }
    let invoke_fn = (sig.module.clone(), b.finish());

    for (name, f) in [describe_fn, invoke_fn] {
        m.exports.push(patina_ir::Export {
            name: name.clone(),
            func: f.name.clone(),
        });
        m.exports.push(patina_ir::Export {
            name: format!("cabi_post_{name}"),
            func: glue::POST.into(),
        });
        m.functions.push(f);
    }
    Ok(())
}
