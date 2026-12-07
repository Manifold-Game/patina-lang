//! Gizmos [E5; rung 18]: a `gizmo for` a component, compiled to a kernel the editor
//! calls on the editing player's machine (`specs/rung-18.md`, section 1). It reads
//! what the editor hands it and draws: it never runs in the game [E1].
//!
//! The point is the editor's: [`POINT`] is the name a host declares it under.
//! Which host that is (Enki or the Manifold Studio) is the owner's call (rung 18's
//! open question 1); the kernel is the same for either. Its wire is postcard, as the
//! brush API's (`brushes.rs`), and versioned by its first two varints: a host reads a
//! reply of its major, and a later minor appends to the end only.
//!
//! The kernel keeps nothing between calls: each `invoke` is one drawing of each row,
//! from the row alone, so the editor calls it each editor tick and a drag's value,
//! given in the row, draws at once [E5; the owner, 2026-11-20].
//!
//! - **`describe(POINT)`** lists the mod's gizmos, each:
//!   - its id, `<mod>:<snake component>` (`game:hinge`);
//!   - the settings component it reads, `<mod>:<snake component>--settings`;
//!   - the settings its handles tie, in field order: each field's index, its name,
//!     its kind (0 an angle in radians, 1 a distance in metres, 2 a number, 3 a
//!     place: three distances in metres, x y z in the entity's frame, since 1.2),
//!     its range (an option of two `f64`s) and its step (an option of an `f64`);
//!
//!   then a list of extensions (none in 1.0).
//! - **`invoke(POINT, id, request)`** runs the gizmo once for each row. The request
//!   is its version, then the rows, each:
//!   - the entity: a varint the host echoes back (its own handle);
//!   - the settings component's bytes, as the engine encodes it;
//!   - the poses the host has for it: a part's name and its world position (three
//!     `f64`s, metres);
//!   - whether it is selected (a byte);
//!   - an option of a handle being dragged: the field it ties and its value (`f64`,
//!     canonical units; a place's three `f64`s), read in place of the stored one, so
//!     the drawing follows the drag;
//!
//!   then a list of extensions. The reply is its version, then a row for each:
//!   the entity, then
//!   - `0`, drawn: the labels (text, and where, three `f64`s), then the handles,
//!     each its case and its numbers, then an option of the field it ties with its
//!     snap (in the field's unit; 0 is the field's step, from `describe`, or none):
//!     - an arc (`0`): where it turns about, its axis (three `f64`s each), from and
//!       to (radians, in the entity's frame: 0 is its facing about the axis, which
//!       the editor turns by; the request carries no facing), its radius (metres);
//!     - an arrow (`1`, since 1.1): where it starts, its direction (three `f64`s
//!       each, as written), its length (metres), the tip dragged along it;
//!     - a point (`2`, since 1.2): its place (three `f64`s, metres, in the entity's
//!       frame, as a place setting is: the editor places it by the entity's
//!       position and facing, which the request doesn't carry), dragged anywhere;
//!     - a box (`3`, since 1.2): its centre and its size (three `f64`s each, metres,
//!       in the entity's frame), a face dragged with its opposite moving with it;
//!   - `1`, wants: the names of the parts it read and was given no pose for. The
//!     host calls again with them: nothing is drawn until it has every one;
//!   - `2`, a fault: `file:line: reason`. Nothing is drawn for that entity.
//!
//!   Then a list of extensions (none in 1.0).
//!
//! A gizmo's frame is its component's settings, decoded from the row's bytes with
//! the component's own codec. A setting that names an asset is left at its declared
//! value: the sandbox can't look its key up, so the checker refuses reading one
//! (P0969). A gizmo reads no var (P0959). Its code calls only its members
//! (`handle.arc(…)`, `handle.arrow(…)`, `handle.point(…)` and `handle.box(…)`, each
//! `.drag(sets:)`, a part's `position`,
//! `draw.label`) and what the compiled code works out itself; the editor runs it in a
//! sandbox (the `pure` kernel profile) where the host has nothing else to answer.

use crate::kinds::ManifoldKinds;
use std::collections::BTreeMap;

use patina_host::BindingId;
use patina_ir::build::{FnBuilder, i32c, i64c, l};
use patina_ir::frame::FrameLayout;
use patina_ir::{
    BinOp, Callee, Expr, Function, GlobalId, Inst, Local, MemTy, Module, Operand, UnOp, ValTy,
    runtime,
};
use patina_sema::{Ty, UnitSig};

use crate::bindings::{ClientMember, EditorMember, Lowering};
use crate::brushes::{Point, Sites, rewrite_faults_to, site_table};
use crate::decls::{self, Part};
use crate::glue::{self, Glue};
use patina_link::codec::{self, read_varint, read_varint32};

/// The editor's kernel point a gizmo extends. Provisional: the host's (rung 18's
/// open question 1).
pub const POINT: &str = "enki:gizmo";
/// The gizmo calls' version this compiler writes and reads.
pub const API_MAJOR: u64 = 1;
/// 1.1 adds the arrow, a handle's case 1 [r6/editor]: a reply with no arrow is 1.0's.
/// 1.2 adds the point and the box, cases 2 and 3, and a place setting's kind 3 [A2]:
/// a gizmo that ties no place describes and replies as 1.1's.
pub const API_MINOR: u64 = 2;

const APPLY: &str = "patina.gizmo.apply.";
const DECODE: &str = "patina.gizmo.decode.";
const NOTE: &str = "patina.gizmo.note";
const SHORT: &str = "patina.gizmo.short";
const NO_KEY: &str = "patina.gizmo.no_key";
const RESERVE: &str = "patina.gizmo.reserve";
const ROW_REPLY: &str = "patina.gizmo.row_reply";
const ARC: &str = "patina.gizmo.arc";
const ARROW: &str = "patina.gizmo.arrow";
const POINT_FN: &str = "patina.gizmo.point";
const BOX: &str = "patina.gizmo.box";
const DRAG: &str = "patina.gizmo.drag";
const PART_POSITION: &str = "patina.gizmo.part_position";
const LABEL: &str = "patina.gizmo.label";

/// A handle as a row keeps it until its reply: its numbers (an arc's nine: where it
/// turns about, its axis, from, to, its radius; an arrow's seven: where it starts,
/// its direction, its length; a point's three: its place; a box's six: its centre
/// and its size), the field it ties (-1: none) at [`TIED`], its case at [`CASE`],
/// its snap at [`SNAP`] and its numbers' bytes at [`BYTES`].
const HANDLE: i32 = 96;
const TIED: u32 = 72;
const CASE: u32 = 76;
const SNAP: u32 = 80;
const BYTES: u32 = 88;
/// A handle's cases on the wire, and how many numbers each is.
const ARC_CASE: i32 = 0;
const ARROW_CASE: i32 = 1;
const POINT_CASE: i32 = 2;
const BOX_CASE: i32 = 3;
const ARC_NUMBERS: u32 = 9;
const ARROW_NUMBERS: u32 = 7;
const POINT_NUMBERS: u32 = 3;
const BOX_NUMBERS: u32 = 6;
/// Most bytes a handle takes in a reply: its case, nine `f64`s, the option's byte,
/// the field's varint and the snap.
const HANDLE_MAX: i32 = 1 + 72 + 1 + 5 + 8;
/// A buffer's header: where it is, how much is written, how much it holds.
const HEADER: i32 = 12;

/// One gizmo of the mod.
pub struct Gizmo<'a> {
    /// Its component's place among the mod's: its frame's slot in its table.
    pub index: usize,
    pub sig: &'a UnitSig,
    /// Its id, `<mod>:<snake component>`.
    pub id: String,
    /// The settings part of its component, and that part's key.
    pub part: Part,
    pub component: String,
    /// Its `on draw`'s function.
    pub draw: String,
    pub layout: FrameLayout,
}

/// What a call keeps in globals: its fault, the row's poses, and the row's labels,
/// handles and wanted parts (each a buffer's header, and how many).
#[derive(Clone, Copy)]
struct State {
    faulted: GlobalId,
    reason: GlobalId,
    reason_len: GlobalId,
    site: GlobalId,
    poses: GlobalId,
    poses_n: GlobalId,
    labels: GlobalId,
    labels_n: GlobalId,
    handles: GlobalId,
    handles_n: GlobalId,
    wants: GlobalId,
    wants_n: GlobalId,
}

impl State {
    fn new(m: &mut Module) -> State {
        let mut g = || m.global(0);
        State {
            faulted: g(),
            reason: g(),
            reason_len: g(),
            site: g(),
            poses: g(),
            poses_n: g(),
            labels: g(),
            labels_n: g(),
            handles: g(),
            handles_n: g(),
            wants: g(),
            wants_n: g(),
        }
    }
}

fn g(id: GlobalId) -> Operand {
    Operand::Global(id)
}

/// Whether function `name` is gizmo `gizmo`'s code.
fn of_gizmo(name: &str, gizmo: &str) -> bool {
    name.split_once('.').is_some_and(|(c, _)| c == gizmo)
}

/// The kind of a setting a handle ties, on the wire.
fn kind_of(ty: Ty) -> Option<u64> {
    match ty {
        Ty::Angle => Some(0),
        Ty::Distance => Some(1),
        Ty::Float => Some(2),
        // A place, in the entity's frame [A2].
        Ty::Host(h) if h.repr.is_layout("point") => Some(3),
        _ => None,
    }
}

/// Whether a setting a handle ties is a place: its dragged value is three numbers.
fn is_place(ty: Ty) -> bool {
    kind_of(ty) == Some(3)
}

/// The fields gizmo `gz`'s code ties a handle to: each `drag`'s first argument, the
/// setting's index the compiled code passes.
fn tied_fields(m: &Module, gz: &Gizmo<'_>) -> Vec<usize> {
    let mut out = Vec::new();
    fn each(body: &[Inst], out: &mut Vec<usize>) {
        for i in body {
            match i {
                Inst::Call {
                    callee: Callee::Func(n),
                    args,
                    ..
                } if n == DRAG => {
                    if let Some(Operand::I32(f)) = args.first()
                        && !out.contains(&(*f as usize))
                    {
                        out.push(*f as usize);
                    }
                }
                Inst::Block(b) | Inst::Loop(b) => each(b, out),
                Inst::If {
                    then, otherwise, ..
                } => {
                    each(then, out);
                    each(otherwise, out);
                }
                _ => {}
            }
        }
    }
    for f in m
        .functions
        .iter()
        .filter(|f| of_gizmo(&f.name, &gz.sig.name))
    {
        each(&f.body, &mut out);
    }
    out.sort_unstable();
    out
}

/// A postcard writer for what `describe` lists, worked out when the mod is built.
#[derive(Default)]
struct Pc(Vec<u8>);

impl Pc {
    fn uint(&mut self, mut v: u64) -> &mut Self {
        loop {
            let byte = (v & 0x7f) as u8;
            v >>= 7;
            if v == 0 {
                self.0.push(byte);
                return self;
            }
            self.0.push(byte | 0x80);
        }
    }
    fn str(&mut self, s: &str) -> &mut Self {
        self.uint(s.len() as u64);
        self.0.extend_from_slice(s.as_bytes());
        self
    }
    fn f64(&mut self, v: f64) -> &mut Self {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    fn byte(&mut self, b: u8) -> &mut Self {
        self.0.push(b);
        self
    }
}

/// What `describe(POINT)` lists: the version, each gizmo, and no extension.
pub fn describe(gizmos: &[Gizmo<'_>], tied: &[Vec<usize>]) -> Vec<u8> {
    let mut w = Pc::default();
    w.uint(API_MAJOR).uint(API_MINOR).uint(gizmos.len() as u64);
    for (gz, fields) in gizmos.iter().zip(tied) {
        w.str(&gz.id).str(&gz.component);
        let fields: Vec<(usize, &patina_sema::SettingSig, u64)> = fields
            .iter()
            .filter_map(|&f| {
                let s = gz.sig.settings.get(f)?;
                Some((f, s, kind_of(s.ty)?))
            })
            .collect();
        w.uint(fields.len() as u64);
        for (f, s, kind) in fields {
            w.uint(f as u64).str(&s.name).uint(kind);
            match s.range.as_ref().map(|r| r.bounds()) {
                Some((low, high, step)) => {
                    w.byte(1).f64(low).f64(high);
                    match step {
                        Some(step) => w.byte(1).f64(step),
                        None => w.byte(0),
                    };
                }
                None => {
                    w.byte(0).byte(0);
                }
            }
        }
    }
    w.uint(0);
    w.0
}

/// Each gizmo's code calls its members, not the host's: the editor runs it in a
/// sandbox. `gizmos` are the gizmos' names. Run before the host's members are
/// lowered.
pub fn lower_members(
    m: &mut Module,
    gizmos: &[String],
    lowerings: &BTreeMap<BindingId, Lowering>,
) -> Result<(), String> {
    for f in &mut m.functions {
        if !gizmos.iter().any(|gz| of_gizmo(&f.name, gz)) {
            continue;
        }
        let body = std::mem::take(&mut f.body);
        f.body = rewrite(body, lowerings, &f.name)?;
    }
    Ok(())
}

fn rewrite(
    body: Vec<Inst>,
    lowerings: &BTreeMap<BindingId, Lowering>,
    func: &str,
) -> Result<Vec<Inst>, String> {
    let mut out = Vec::with_capacity(body.len());
    for i in body {
        match i {
            Inst::HostCall {
                binding,
                args,
                results,
            } => {
                let to = match lowerings.get(&binding) {
                    // What a handle is drawn from, and the frame: nothing to call.
                    Some(Lowering::Editor(EditorMember::Handle))
                    | Some(Lowering::Client(ClientMember::Draw)) => {
                        if !results.is_empty() {
                            return Err(format!(
                                "`{func}`: a gizmo's `handle` or `draw` gives nothing"
                            ));
                        }
                        continue;
                    }
                    Some(Lowering::Editor(EditorMember::Arc)) => ARC,
                    Some(Lowering::Editor(EditorMember::Arrow)) => ARROW,
                    Some(Lowering::Editor(EditorMember::Point)) => POINT_FN,
                    Some(Lowering::Editor(EditorMember::Box)) => BOX,
                    Some(Lowering::Editor(EditorMember::Drag)) => DRAG,
                    Some(Lowering::Editor(EditorMember::PartPosition)) => PART_POSITION,
                    Some(Lowering::Editor(EditorMember::Label)) => LABEL,
                    _ => {
                        out.push(Inst::HostCall {
                            binding,
                            args,
                            results,
                        });
                        continue;
                    }
                };
                out.push(Inst::Call {
                    callee: Callee::Func(to.into()),
                    args,
                    results,
                });
            }
            Inst::Block(b) => out.push(Inst::Block(rewrite(b, lowerings, func)?)),
            Inst::Loop(b) => out.push(Inst::Loop(rewrite(b, lowerings, func)?)),
            Inst::If {
                cond,
                then,
                otherwise,
            } => out.push(Inst::If {
                cond,
                then: rewrite(then, lowerings, func)?,
                otherwise: rewrite(otherwise, lowerings, func)?,
            }),
            other => out.push(other),
        }
    }
    Ok(out)
}

/// The mod's gizmos as an extender of [`POINT`]: their code returning at a fault,
/// their members, and each gizmo's `invoke`. The exports are made with the brushes'
/// ([`crate::brushes::exports`]).
pub fn export(m: &mut Module, gizmos: &[Gizmo<'_>]) -> Result<Point, String> {
    let st = State::new(m);
    glue::add_once(m, codec::varint_read());
    glue::add_once(m, codec::varint_write());
    let tied: Vec<Vec<usize>> = gizmos.iter().map(|gz| tied_fields(m, gz)).collect();
    for (gz, fields) in gizmos.iter().zip(&tied) {
        for &f in fields {
            let s = gz.sig.settings.get(f).ok_or_else(|| {
                format!("gizmo `{}` ties a handle to no setting ({f})", gz.sig.name)
            })?;
            if kind_of(s.ty).is_none() {
                return Err(format!(
                    "gizmo `{}` ties a handle to `{}`, which isn't a number or a place",
                    gz.sig.name, s.name
                ));
            }
        }
    }
    // Each gizmo's settings codec: its component's, with an asset's key left alone
    // and a short read a fault of the gizmo's.
    for gz in gizmos {
        let mut decoder = crate::codec::part_decoder(
            &format!("{DECODE}{}", gz.index),
            gz.sig,
            &gz.part,
            &gz.layout,
            &|ty| names_asset(ty).then(|| NO_KEY.to_string()),
            (i32c(0), i32c(0)),
            false,
        );
        codec::rename_calls(&mut decoder.body, codec::SHORT, SHORT);
        m.functions.push(decoder);
    }
    m.functions.push(no_key_fn());
    let f = short_fn(m);
    m.functions.push(f);
    // The gizmos' own code, and what it calls, returns at a fault.
    let mut names: Vec<String> = m
        .functions
        .iter()
        .filter(|f| gizmos.iter().any(|gz| of_gizmo(&f.name, &gz.sig.name)))
        .map(|f| f.name.clone())
        .collect();
    names.push(SHORT.into());
    for f in &mut m.functions {
        let ours =
            gizmos.iter().any(|gz| of_gizmo(&f.name, &gz.sig.name)) || f.name.starts_with(DECODE);
        if !ours {
            continue;
        }
        let results = f.results.clone();
        let body = std::mem::take(&mut f.body);
        f.body = rewrite_faults_to(body, st.faulted, NOTE, &results, &names);
    }
    crate::client::drop_unused_fault(m);
    m.functions.push(note_fn(st));
    m.functions.push(reserve_fn());
    m.functions.push(handle_fn(st, ARC, ARC_CASE, ARC_NUMBERS));
    m.functions
        .push(handle_fn(st, ARROW, ARROW_CASE, ARROW_NUMBERS));
    m.functions
        .push(handle_fn(st, POINT_FN, POINT_CASE, POINT_NUMBERS));
    m.functions.push(handle_fn(st, BOX, BOX_CASE, BOX_NUMBERS));
    m.functions.push(drag_fn(st));
    m.functions.push(part_position_fn(st));
    m.functions.push(label_fn(st));
    let sites = site_table(m);
    let f = row_reply_fn(st, &sites);
    m.functions.push(f);
    for (i, gz) in gizmos.iter().enumerate() {
        let f = apply_fn(m, gz, i, st, &tied[i])?;
        m.functions.push(f);
    }
    Ok(Point {
        point: POINT,
        listed: describe(gizmos, &tied),
        entries: gizmos
            .iter()
            .enumerate()
            .map(|(i, gz)| (gz.id.clone(), format!("{APPLY}{i}")))
            .collect(),
    })
}

/// Whether a value of type `ty` names an asset.
fn names_asset(ty: Ty) -> bool {
    match ty {
        Ty::Host(h) => h.repr == patina_sema::Repr::Asset,
        Ty::List(t) | Ty::Opt(t) => names_asset(*t),
        _ => false,
    }
}

/// `no_key(id) -> (ptr, len)`: no key, so an asset setting keeps its declared value.
fn no_key_fn() -> Function {
    let mut b = FnBuilder::new(NO_KEY, vec![ValTy::I32], vec![ValTy::I32, ValTy::I32]);
    b.ret(vec![i32c(0), i32c(0)]);
    b.finish()
}

/// Fixed words: their data, and their length.
fn words(m: &mut Module, s: &str) -> (Operand, Operand) {
    (
        Operand::Data(m.data(s.as_bytes().to_vec())),
        i32c(s.len() as i32),
    )
}

/// `short(key, len)`: the row's settings end before every declared field: a fault.
fn short_fn(m: &mut Module) -> Function {
    let (w, wl) = words(
        m,
        "the editor's bytes for the gizmo's settings are shorter than its component's declared fields",
    );
    let mut b = FnBuilder::new(SHORT, vec![ValTy::I32, ValTy::I32], vec![]);
    b.call_fn(NOTE, vec![w, wl, i32c(-1), i64c(0)], &[]);
    b.ret(vec![]);
    b.finish()
}

/// `note(reason, len, site, subject)`: the row's first fault is kept.
fn note_fn(st: State) -> Function {
    let mut b = FnBuilder::new(
        NOTE,
        vec![ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I64],
        vec![],
    );
    let (at, len, site) = (b.param(0), b.param(1), b.param(2));
    let fresh = b.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, g(st.faulted)));
    b.if_(l(fresh), |b| {
        b.emit(Inst::SetGlobal(st.reason, l(at)));
        b.emit(Inst::SetGlobal(st.reason_len, l(len)));
        b.emit(Inst::SetGlobal(st.site, l(site)));
    });
    b.emit(Inst::SetGlobal(st.faulted, i32c(1)));
    b.ret(vec![]);
    b.finish()
}

/// A new buffer's header, empty.
fn new_buffer(b: &mut FnBuilder) -> Local {
    let h = b.call_fn(runtime::ALLOC, vec![i32c(HEADER), i32c(4)], &[ValTy::I32])[0];
    b.emit(Inst::Zero {
        dst: l(h),
        len: i32c(HEADER),
    });
    h
}

/// `reserve(header, n) -> at`: room for `n` more bytes in the buffer, and where they
/// go. The buffer moves when it grows: what was written is copied.
fn reserve_fn() -> Function {
    let mut b = FnBuilder::new(RESERVE, vec![ValTy::I32, ValTy::I32], vec![ValTy::I32]);
    let (h, n) = (b.param(0), b.param(1));
    let ptr = b.load(MemTy::I32, l(h), 0);
    let len = b.load(MemTy::I32, l(h), 4);
    let cap = b.load(MemTy::I32, l(h), 8);
    let need = b.bin32(BinOp::Add, l(len), l(n));
    let short = b.bin32(BinOp::LtU, l(cap), l(need));
    b.if_(l(short), |b| {
        let twice = b.bin32(BinOp::Mul, l(cap), i32c(2));
        let more = b.set(ValTy::I32, Expr::Op(l(need)));
        let wider = b.bin32(BinOp::LtU, l(more), l(twice));
        b.if_(l(wider), |b| b.assign(more, Expr::Op(l(twice))));
        let small = b.bin32(BinOp::LtU, l(more), i32c(64));
        b.if_(l(small), |b| b.assign(more, Expr::Op(i32c(64))));
        let to = b.call_fn(runtime::ALLOC, vec![l(more), i32c(8)], &[ValTy::I32])[0];
        b.emit(Inst::Copy {
            dst: l(to),
            src: l(ptr),
            len: l(len),
        });
        b.store(MemTy::I32, l(h), 0, l(to));
        b.store(MemTy::I32, l(h), 8, l(more));
        b.assign(ptr, Expr::Op(l(to)));
    });
    let at = b.bin32(BinOp::Add, l(ptr), l(len));
    b.ret(vec![l(at)]);
    b.finish()
}

/// Room for `n` bytes in buffer `h` (a header's place), and where they go.
fn reserve(b: &mut FnBuilder, h: Operand, n: Operand) -> Local {
    let at = b.call_fn(RESERVE, vec![h, n], &[ValTy::I32])[0];
    b.set(ValTy::I32, Expr::Op(l(at)))
}

/// What was written up to `w` is the buffer's.
fn commit(b: &mut FnBuilder, h: Operand, w: Local) {
    let ptr = b.load(MemTy::I32, h.clone(), 0);
    let len = b.bin32(BinOp::Sub, l(w), l(ptr));
    b.store(MemTy::I32, h, 4, l(len));
}

fn advance(b: &mut FnBuilder, p: Local, by: Operand) {
    b.assign(p, Expr::Bin(BinOp::Add, ValTy::I32, l(p), by));
}

fn write_varint(b: &mut FnBuilder, w: Local, v: Operand) {
    let next = b.call_fn(codec::VARINT_WRITE, vec![l(w), v], &[ValTy::I32])[0];
    b.assign(w, Expr::Op(l(next)));
}

fn write_byte(b: &mut FnBuilder, w: Local, v: Operand) {
    b.store(MemTy::U8, l(w), 0, v);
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

fn write_f64(b: &mut FnBuilder, w: Local, v: Operand) {
    b.store(MemTy::F64, l(w), 0, v);
    advance(b, w, i32c(8));
}

/// A count of a row's things, plus one.
fn bump(b: &mut FnBuilder, n: GlobalId) {
    let next = b.bin32(BinOp::Add, g(n), i32c(1));
    b.emit(Inst::SetGlobal(n, l(next)));
}

/// A handle drawn, tied to nothing yet: `arc(around x y z, axis x y z, from, to,
/// radius)`, `arrow(from x y z, along x y z, length)`, `point(at x y z)` or
/// `box(at x y z, size x y z)`, its `numbers` as given.
fn handle_fn(st: State, name: &str, case: i32, numbers: u32) -> Function {
    let mut b = FnBuilder::new(name, vec![ValTy::F64; numbers as usize], vec![]);
    let at = reserve(&mut b, g(st.handles), i32c(HANDLE));
    for k in 0..numbers {
        let v = b.param(k as usize);
        b.store(MemTy::F64, l(at), k * 8, l(v));
    }
    b.store(MemTy::I32, l(at), TIED, i32c(-1));
    b.store(MemTy::I32, l(at), CASE, i32c(case));
    b.store(MemTy::F64, l(at), SNAP, Operand::F64(0f64.to_bits()));
    b.store(MemTy::I32, l(at), BYTES, i32c((numbers * 8) as i32));
    let end = b.bin32(BinOp::Add, l(at), i32c(HANDLE));
    commit(&mut b, g(st.handles), end);
    bump(&mut b, st.handles_n);
    b.ret(vec![]);
    b.finish()
}

/// `drag(field, snap)`: the handle just drawn ties the setting (the checker holds
/// `drag` to the handle's own call, P0968).
fn drag_fn(st: State) -> Function {
    let mut b = FnBuilder::new(DRAG, vec![ValTy::I32, ValTy::F64], vec![]);
    let (field, snap) = (b.param(0), b.param(1));
    let any = b.bin32(BinOp::LtS, i32c(0), g(st.handles_n));
    b.if_(l(any), |b| {
        let last = b.bin32(BinOp::Sub, g(st.handles_n), i32c(1));
        let off = b.bin32(BinOp::Mul, l(last), i32c(HANDLE));
        let ptr = b.load(MemTy::I32, g(st.handles), 0);
        let rec = b.bin32(BinOp::Add, l(ptr), l(off));
        b.store(MemTy::I32, l(rec), TIED, l(field));
        b.store(MemTy::F64, l(rec), SNAP, l(snap));
    });
    b.ret(vec![]);
    b.finish()
}

/// `part_position(entity, id, name, len) -> x y z`: the part's place from the row's
/// poses. A part the host gave no pose for is wanted: the row's reply asks for it,
/// and this answers the origin meanwhile.
fn part_position_fn(st: State) -> Function {
    let mut b = FnBuilder::new(
        PART_POSITION,
        vec![ValTy::I64, ValTy::I64, ValTy::I32, ValTy::I32],
        vec![ValTy::F64; 3],
    );
    let (np, nl) = (b.param(2), b.param(3));
    let p = b.set(ValTy::I32, Expr::Op(g(st.poses)));
    let j = b.set(ValTy::I32, Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeU, l(j), g(st.poses_n));
        b.emit(Inst::BrIf(l(done), 1));
        let len = read_varint32(b, p);
        let same = b.call_fn(
            runtime::STR_EQ,
            vec![l(p), l(len), l(np), l(nl)],
            &[ValTy::I32],
        )[0];
        advance(b, p, l(len));
        b.if_(l(same), |b| {
            let x = b.load(MemTy::F64, l(p), 0);
            let y = b.load(MemTy::F64, l(p), 8);
            let z = b.load(MemTy::F64, l(p), 16);
            b.ret(vec![l(x), l(y), l(z)]);
        });
        advance(b, p, i32c(24));
        b.assign(j, Expr::Bin(BinOp::Add, ValTy::I32, l(j), i32c(1)));
        b.emit(Inst::Br(0));
    });
    let room = b.bin32(BinOp::Add, l(nl), i32c(5));
    let w = reserve(&mut b, g(st.wants), l(room));
    let n = b.un(UnOp::ExtendU, ValTy::I32, l(nl));
    write_varint(&mut b, w, l(n));
    write_bytes(&mut b, w, l(np), l(nl));
    commit(&mut b, g(st.wants), w);
    bump(&mut b, st.wants_n);
    let zero = Operand::F64(0f64.to_bits());
    b.ret(vec![zero.clone(), zero.clone(), zero]);
    b.finish()
}

/// `label(text, len, x, y, z)`: a label drawn.
fn label_fn(st: State) -> Function {
    let mut b = FnBuilder::new(
        LABEL,
        vec![ValTy::I32, ValTy::I32, ValTy::F64, ValTy::F64, ValTy::F64],
        vec![],
    );
    let (tp, tl) = (b.param(0), b.param(1));
    let room = b.bin32(BinOp::Add, l(tl), i32c(5 + 24));
    let w = reserve(&mut b, g(st.labels), l(room));
    let n = b.un(UnOp::ExtendU, ValTy::I32, l(tl));
    write_varint(&mut b, w, l(n));
    write_bytes(&mut b, w, l(tp), l(tl));
    for k in 2..5 {
        let v = b.param(k);
        write_f64(&mut b, w, l(v));
    }
    commit(&mut b, g(st.labels), w);
    bump(&mut b, st.labels_n);
    b.ret(vec![]);
    b.finish()
}

/// `row_reply(reply, entity)`: the row's answer, after its run: its fault, else the
/// parts it wants, else what it drew.
fn row_reply_fn(st: State, sites: &Sites) -> Function {
    let mut b = FnBuilder::new(ROW_REPLY, vec![ValTy::I32, ValTy::I64], vec![]);
    let (reply, entity) = (b.param(0), b.param(1));
    b.if_(g(st.faulted), |b| {
        // `file:line: ` for the fault's site, then its reason, as one text.
        let site = b.set(ValTy::I32, Expr::Op(g(st.site)));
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
        let total = b.bin32(BinOp::Add, l(span), g(st.reason_len));
        let room = b.bin32(BinOp::Add, l(total), i32c(10 + 1 + 5));
        let w = reserve(b, l(reply), l(room));
        write_varint(b, w, l(entity));
        write_byte(b, w, i32c(2));
        let n = b.un(UnOp::ExtendU, ValTy::I32, l(total));
        write_varint(b, w, l(n));
        write_bytes(b, w, l(from), l(span));
        write_bytes(b, w, g(st.reason), g(st.reason_len));
        commit(b, l(reply), w);
        b.ret(vec![]);
    });
    let wanting = b.bin32(BinOp::LtS, i32c(0), g(st.wants_n));
    b.if_(l(wanting), |b| {
        let len = b.load(MemTy::I32, g(st.wants), 4);
        let room = b.bin32(BinOp::Add, l(len), i32c(10 + 1 + 5));
        let w = reserve(b, l(reply), l(room));
        write_varint(b, w, l(entity));
        write_byte(b, w, i32c(1));
        let n = b.un(UnOp::ExtendU, ValTy::I32, g(st.wants_n));
        write_varint(b, w, l(n));
        let ptr = b.load(MemTy::I32, g(st.wants), 0);
        write_bytes(b, w, l(ptr), l(len));
        commit(b, l(reply), w);
        b.ret(vec![]);
    });
    let labels = b.load(MemTy::I32, g(st.labels), 4);
    let handles = b.bin32(BinOp::Mul, g(st.handles_n), i32c(HANDLE_MAX));
    let room = b.bin32(BinOp::Add, l(labels), l(handles));
    let room = b.bin32(BinOp::Add, l(room), i32c(10 + 1 + 5 + 5));
    let w = reserve(&mut b, l(reply), l(room));
    write_varint(&mut b, w, l(entity));
    write_byte(&mut b, w, i32c(0));
    let n = b.un(UnOp::ExtendU, ValTy::I32, g(st.labels_n));
    write_varint(&mut b, w, l(n));
    let ptr = b.load(MemTy::I32, g(st.labels), 0);
    write_bytes(&mut b, w, l(ptr), l(labels));
    let n = b.un(UnOp::ExtendU, ValTy::I32, g(st.handles_n));
    write_varint(&mut b, w, l(n));
    let rec = b.load(MemTy::I32, g(st.handles), 0);
    let k = b.set(ValTy::I32, Expr::Op(i32c(0)));
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeU, l(k), g(st.handles_n));
        b.emit(Inst::BrIf(l(done), 1));
        // Its case, and its numbers: an arc's nine, an arrow's seven, a point's
        // three, a box's six.
        let case = b.load(MemTy::I32, l(rec), CASE);
        write_byte(b, w, l(case));
        let bytes = b.load(MemTy::I32, l(rec), BYTES);
        write_bytes(b, w, l(rec), l(bytes));
        let field = b.load(MemTy::I32, l(rec), TIED);
        let tied = b.bin32(BinOp::LeS, i32c(0), l(field));
        b.if_else(
            l(tied),
            |b| {
                write_byte(b, w, i32c(1));
                let f = b.un(UnOp::ExtendU, ValTy::I32, l(field));
                write_varint(b, w, l(f));
                let snap = b.load(MemTy::F64, l(rec), SNAP);
                write_f64(b, w, l(snap));
            },
            |b| write_byte(b, w, i32c(0)),
        );
        advance(b, rec, i32c(HANDLE));
        b.assign(k, Expr::Bin(BinOp::Add, ValTy::I32, l(k), i32c(1)));
        b.emit(Inst::Br(0));
    });
    commit(&mut b, l(reply), w);
    b.ret(vec![]);
    b.finish()
}

/// `apply.<i>(input, len) -> (ok, ptr, len)`: gizmo `i` over a call's rows. A request
/// it can't read is refused with why.
fn apply_fn(
    m: &mut Module,
    gz: &Gizmo<'_>,
    i: usize,
    st: State,
    tied: &[usize],
) -> Result<Function, String> {
    let draw = m
        .function(&gz.draw)
        .ok_or_else(|| format!("the gizmo's `on draw` (`{}`) isn't in the module", gz.draw))?;
    let prefix = patina_ir::lower::HANDLER_PREFIX.len();
    if draw.params.len() != prefix + 1 {
        return Err(format!(
            "the gizmo's `on draw` (`{}`) takes {} values, and `selected` is one",
            gz.draw,
            draw.params.len()
        ));
    }
    let draw_results = draw.results.clone();
    let version = words(
        m,
        "the editor's gizmo call is of a version this mod doesn't read",
    );
    let early = words(m, "the editor's gizmo call ends early");

    let mut b = FnBuilder::new(
        format!("{APPLY}{i}"),
        vec![ValTy::I32, ValTy::I32],
        vec![ValTy::I32, ValTy::I32, ValTy::I32],
    );
    let (input, len) = (b.param(0), b.param(1));
    let end = b.bin32(BinOp::Add, l(input), l(len));
    let p = b.set(ValTy::I32, Expr::Op(l(input)));
    let major = read_varint(&mut b, p);
    let _minor = read_varint(&mut b, p);
    let other = b.set(
        ValTy::I32,
        Expr::Bin(BinOp::Ne, ValTy::I64, l(major), i64c(API_MAJOR as i64)),
    );
    b.if_(l(other), |b| {
        b.ret(vec![i32c(0), version.0.clone(), version.1.clone()])
    });
    let rows = read_varint32(&mut b, p);
    let reply = new_buffer(&mut b);
    let labels = new_buffer(&mut b);
    let handles = new_buffer(&mut b);
    let wants = new_buffer(&mut b);
    b.emit(Inst::SetGlobal(st.labels, l(labels)));
    b.emit(Inst::SetGlobal(st.handles, l(handles)));
    b.emit(Inst::SetGlobal(st.wants, l(wants)));
    let w = reserve(&mut b, l(reply), i32c(15));
    write_varint(&mut b, w, i64c(API_MAJOR as i64));
    write_varint(&mut b, w, i64c(API_MINOR as i64));
    let n = b.un(UnOp::ExtendU, ValTy::I32, l(rows));
    write_varint(&mut b, w, l(n));
    commit(&mut b, l(reply), w);
    let frame_size = gz.layout.size.max(8) as i32;
    let k = b.set(ValTy::I32, Expr::Op(i32c(0)));
    // Where the dragged value is in the request: a number's `f64`, a place's three.
    let dval = b.set(ValTy::I32, Expr::Op(i32c(0)));
    let places: Vec<usize> = tied
        .iter()
        .copied()
        .filter(|&f| gz.sig.settings.get(f).is_some_and(|s| is_place(s.ty)))
        .collect();
    let mut fail = None;
    b.loop_(|b| {
        let done = b.bin32(BinOp::GeU, l(k), l(rows));
        b.emit(Inst::BrIf(l(done), 1));
        let entity = read_varint(b, p);
        let sl = read_varint32(b, p);
        let sp = b.set(ValTy::I32, Expr::Op(l(p)));
        advance(b, p, l(sl));
        let pn = read_varint32(b, p);
        b.emit(Inst::SetGlobal(st.poses, l(p)));
        b.emit(Inst::SetGlobal(st.poses_n, l(pn)));
        let j = b.set(ValTy::I32, Expr::Op(i32c(0)));
        b.loop_(|b| {
            let done = b.bin32(BinOp::GeU, l(j), l(pn));
            b.emit(Inst::BrIf(l(done), 1));
            let nl = read_varint32(b, p);
            let skip = b.bin32(BinOp::Add, l(nl), i32c(24));
            advance(b, p, l(skip));
            b.assign(j, Expr::Bin(BinOp::Add, ValTy::I32, l(j), i32c(1)));
            b.emit(Inst::Br(0));
        });
        let selected = b.load(MemTy::U8, l(p), 0);
        let dtag = b.load(MemTy::U8, l(p), 1);
        advance(b, p, i32c(2));
        let dfield = b.set(ValTy::I32, Expr::Op(i32c(-1)));
        b.if_(l(dtag), |b| {
            let f = read_varint32(b, p);
            b.assign(dfield, Expr::Op(l(f)));
            b.assign(dval, Expr::Op(l(p)));
            let size = b.set(ValTy::I32, Expr::Op(i32c(8)));
            for &pf in &places {
                let is = b.bin32(BinOp::Eq, l(f), i32c(pf as i32));
                b.if_(l(is), |b| b.assign(size, Expr::Op(i32c(24))));
            }
            advance(b, p, l(size));
        });
        let past = b.bin32(BinOp::LtU, l(end), l(p));
        b.if_(l(past), |b| {
            b.ret(vec![i32c(0), early.0.clone(), early.1.clone()])
        });
        // The row: no fault, nothing drawn, nothing wanted.
        b.emit(Inst::SetGlobal(st.faulted, i32c(0)));
        for (h, n) in [
            (st.labels, st.labels_n),
            (st.handles, st.handles_n),
            (st.wants, st.wants_n),
        ] {
            b.store(MemTy::I32, g(h), 4, i32c(0));
            b.emit(Inst::SetGlobal(n, i32c(0)));
        }
        // Its frame: the settings as the editor holds them. An asset setting, which
        // the codec leaves, keeps its declared value.
        let frame = b.call_fn(
            runtime::ALLOC,
            vec![i32c(frame_size), i32c(8)],
            &[ValTy::I32],
        )[0];
        b.emit(Inst::Zero {
            dst: l(frame),
            len: i32c(frame_size),
        });
        for (si, s) in gz.sig.settings.iter().enumerate() {
            if !names_asset(s.ty) {
                continue;
            }
            if let Err(e) = Glue::store_start(
                b,
                m,
                frame,
                gz.layout.setting(si).offset,
                s.ty,
                &s.init,
                None,
            ) {
                fail.get_or_insert(e);
            }
        }
        b.call_fn(
            &format!("{DECODE}{}", gz.index),
            vec![l(sp), l(sl), l(frame)],
            &[],
        );
        // The handle being dragged: its value in place of the stored one.
        for &f in tied {
            let is = b.bin32(BinOp::Eq, l(dfield), i32c(f as i32));
            let off = gz.layout.setting(f).offset;
            let axes = if places.contains(&f) { 3 } else { 1 };
            b.if_(l(is), |b| {
                for k in 0..axes {
                    let v = b.load(MemTy::F64, l(dval), k * 8);
                    b.store(MemTy::F64, l(frame), off + k * 8, l(v));
                }
            });
        }
        let table = b.call_fn(
            runtime::ALLOC,
            vec![i32c(((gz.index + 1) * 4) as i32), i32c(4)],
            &[ValTy::I32],
        )[0];
        b.store(
            MemTy::I32,
            l(table),
            patina_ir::lower::ctx_offset(gz.index as u16),
            l(frame),
        );
        let fine = b.un(UnOp::Eqz, ValTy::I32, g(st.faulted));
        b.if_(l(fine), |b| {
            b.call_fn(
                &gz.draw,
                vec![l(table), i64c(0), i64c(0), l(selected)],
                &draw_results,
            );
        });
        b.call_fn(ROW_REPLY, vec![l(reply), l(entity)], &[]);
        b.assign(k, Expr::Bin(BinOp::Add, ValTy::I32, l(k), i32c(1)));
        b.emit(Inst::Br(0));
    });
    if let Some(e) = fail {
        return Err(e);
    }
    // No extension.
    let w = reserve(&mut b, l(reply), i32c(1));
    write_varint(&mut b, w, i64c(0));
    commit(&mut b, l(reply), w);
    let ptr = b.load(MemTy::I32, l(reply), 0);
    let n = b.load(MemTy::I32, l(reply), 4);
    b.ret(vec![i32c(1), l(ptr), l(n)]);
    Ok(b.finish())
}

/// The mod's gizmos, from its components [E5]: each with its component's settings
/// part, and its `on draw`.
pub fn of_components<'a>(
    m: &Module,
    mod_id: &str,
    components: &'a [UnitSig],
    foreign: &'a [UnitSig],
    prelude: &patina_sema::HostPrelude,
) -> Result<Vec<Gizmo<'a>>, String> {
    let mut out = Vec::new();
    for (ci, c) in components.iter().enumerate() {
        if !c.is_gizmo() || c.foreign.is_some() {
            continue;
        }
        let Some((target, _)) = &c.for_type else {
            continue;
        };
        // The mod's own component, or a dependency's (its surface's) [ladder-on-base C2].
        let Some(comp) = components
            .iter()
            .chain(foreign)
            .find(|x| x.name == *target && x.is_attached())
        else {
            return Err(format!("gizmo `{}`: no component `{target}`", c.name));
        };
        let Some(part) = decls::parts(comp).into_iter().find(|p| p.settings) else {
            return Err(format!(
                "gizmo `{}`: `{target}` has no settings for its handles to set",
                c.name
            ));
        };
        let Some(h) = c.handlers.iter().find(|h| h.event == "draw") else {
            continue;
        };
        if m.function(&h.qualified).is_none() {
            return Err(format!(
                "gizmo `{}`: its `on draw` (`{}`) isn't in the module",
                c.name, h.qualified
            ));
        }
        out.push(Gizmo {
            index: ci,
            sig: c,
            id: format!("{mod_id}:{}", decls::snake(target)),
            // A dependency's component is keyed in its namespace (`base:hinge`)
            // [ladder-on-base C2].
            component: part.key(match &comp.foreign {
                Some(module) => prelude.key_ns(module),
                None => mod_id,
            }),
            part,
            draw: h.qualified.clone(),
            layout: patina_ir::frame::layout(c),
        });
    }
    Ok(out)
}
