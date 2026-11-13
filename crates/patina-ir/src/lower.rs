//! Lowering a typed body to PIR.
//!
//! A handler or function becomes one function: `Counter.use(ctx, self_handle, self_id,
//! params…)`. `ctx` points at the run's frame table: one `i32` per component of the mod,
//! the address of that component's state frame ([`crate::frame`]) on the run's entity,
//! filled by the host backend for the components the run can reach. `self_handle` and
//! `self_id` are the entity the run is about; the values follow, flattened. A call to a
//! function of the mod (`hinge.toggle()`) passes the same table and entity, so sibling
//! components share one run. Statements start with a [`Inst::Pos`], so the line table
//! has a row for each. Integer arithmetic that overflows faults (decisions, "Types and
//! values": the run fails, the same way in dev and release); `div` and `%` round down
//! [B8] and fault on a zero divisor, saying so before they trap. Floats and quantities
//! are `f64`s in their canonical unit.
//!
//! Data segments and fault sites are numbered within the function; the module that
//! takes the function renumbers them ([`Lowered`]), so a function lowered once is
//! reused in any module.

use std::collections::BTreeMap;

use patina_sema::thir::{
    AmountOp, BinOp as TB, BodyKind, Expr as TE, ExprKind as TK, InterpPart, LocalId, Pat, Place,
    RoundMode, Stmt, Trigger, UnOp as TU, WaitKind,
};
use patina_sema::{Repr, Ty, TypedBody};
use patina_syntax::{LineIndex, TextRange};

use crate::frame::{FrameLayout, Slot, Stored, stored};
use crate::suspend::{self, Analysis, Hidden, Live};
use crate::{
    BinOp, Callee, DataId, Expr, Function, Inst, Local, MemTy, Operand, SrcPos, UnOp, ValTy,
};

/// A lowered function with its own data segments and fault sites.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Lowered {
    pub function: Function,
    /// Data segments, by the `DataId`s the function uses.
    pub data: Vec<Vec<u8>>,
    /// Fault sites, by the site numbers the function uses.
    pub sites: Vec<SrcPos>,
    /// The body's cost label: its name and where it is declared.
    pub label: (String, SrcPos),
    /// A function that waits: its wait sites, for the declarations [M4].
    pub sites_wait: Vec<WaitSite>,
}

/// A wait site of a resumable function, as the engine is told it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct WaitSite {
    pub function: u32,
    pub site: u32,
    pub layout: u64,
    pub name: String,
    pub line: u32,
}

/// The mod's and the host's names, by the numbers types carry: what lowering needs
/// to spell a type out (a wait's layout, [`crate::suspend`]) and to give an enum
/// case's name. Hashable, so a cache of lowered bodies can key on it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Names {
    /// Each enum's name and its cases' names, by enum id.
    pub enums: Vec<(String, Vec<String>)>,
    /// The host's types, by id.
    pub host_types: Vec<String>,
    /// The mod's components (and other holders of functions), by index.
    pub components: Vec<String>,
    /// The mod's amount types, by index.
    pub amounts: Vec<String>,
    /// Traits, by index.
    pub traits: Vec<String>,
}

impl Names {
    pub fn of(
        prelude: &patina_sema::HostPrelude,
        components: &[patina_sema::ComponentSig],
        amounts: &[String],
    ) -> Names {
        Names {
            enums: prelude
                .enums
                .iter()
                .map(|e| (e.name.clone(), e.cases.clone()))
                .collect(),
            host_types: prelude.types.iter().map(|t| t.name.clone()).collect(),
            components: components.iter().map(|c| c.name.clone()).collect(),
            amounts: amounts.to_vec(),
            traits: prelude.traits.iter().map(|t| t.name.clone()).collect(),
        }
    }
}

/// The machine values a language type is flattened into.
pub fn flat(ty: Ty) -> Vec<ValTy> {
    match ty {
        Ty::Int => vec![ValTy::I64],
        Ty::Float | Ty::Angle | Ty::Time | Ty::Distance | Ty::Speed => vec![ValTy::F64],
        Ty::Bool | Ty::Enum(_) => vec![ValTy::I32],
        // A struct is its fields in order [A4].
        Ty::Struct(s) => s.fields.iter().flat_map(|(_, t)| flat(*t)).collect(),
        // An enum whose cases carry values: its case, then every case's values.
        Ty::Payload(p) => {
            let mut v = vec![ValTy::I32];
            for (_, fields) in &p.cases {
                for (_, t) in fields {
                    v.extend(flat(*t));
                }
            }
            v
        }
        Ty::Str | Ty::Text => vec![ValTy::I32, ValTy::I32],
        Ty::Entity => vec![ValTy::I64, ValTy::I64],
        // peer, durable id high and low, and its body's handle and durable id.
        Ty::Player => vec![ValTy::I64; 5],
        Ty::Host(h) => match h.repr {
            Repr::Asset => vec![ValTy::I32, ValTy::I32],
            Repr::Entity => vec![ValTy::I64, ValTy::I64],
            Repr::EntityName => vec![ValTy::I64, ValTy::I64, ValTy::I32, ValTy::I32],
            Repr::Unit => vec![],
            Repr::Placed => vec![ValTy::I64],
            // x, y, z.
            Repr::Point => vec![ValTy::F64; 3],
            // Its point, its distance, and its entity as an `Entity?`.
            Repr::Hit => vec![
                ValTy::F64,
                ValTy::F64,
                ValTy::F64,
                ValTy::F64,
                ValTy::I32,
                ValTy::I64,
                ValTy::I64,
            ],
        },
        Ty::Remote(_) => vec![ValTy::I64, ValTy::I64],
        Ty::Amount(_) => vec![ValTy::I32],
        // A task by its id; `none` is 0 (ids are never 0) [M3].
        Ty::Task => vec![ValTy::I64],
        // A `T?` whose `T` has a value it never takes is carried as a `T`; any
        // other says whether it is there first [F1].
        Ty::Opt(t) if t.has_niche() => flat(*t),
        Ty::Opt(t) => {
            let mut v = vec![ValTy::I32];
            v.extend(flat(*t));
            v
        }
        // A value passed where a trait is wanted: its type's name, then its bytes.
        Ty::Trait(_) => vec![ValTy::I32; 4],
        Ty::Component(_) | Ty::Unit | Ty::Error | Ty::None => vec![],
    }
}

/// Where field `index` of a struct (or a place's coordinate) starts among its flat
/// values, and how many it has.
pub fn field_span(ty: Ty, index: usize) -> (usize, usize) {
    match ty {
        Ty::Struct(s) => {
            let start = s.fields[..index].iter().map(|(_, t)| flat(*t).len()).sum();
            (start, flat(s.fields[index].1).len())
        }
        _ => (index, 1),
    }
}

/// Where case `case`'s values start among an enum's flat values (after its case
/// number), and how many there are.
pub fn case_span(ty: Ty, case: usize) -> (usize, usize) {
    let Ty::Payload(p) = ty else { return (1, 0) };
    let width = |c: usize| -> usize { p.cases[c].1.iter().map(|(_, t)| flat(*t).len()).sum() };
    let start = 1 + (0..case).map(width).sum::<usize>();
    (start, width(case))
}

/// A missing value of optional type `T?`: a task id of 0, an enum case of -1,
/// and for any other `T`, "not there" and zeros.
pub fn none_of(ty: Ty) -> Vec<Operand> {
    match ty.inner().unwrap_or(ty) {
        Ty::Task => vec![Operand::I64(0)],
        Ty::Enum(_) => vec![Operand::I32(-1)],
        Ty::Host(h) if h.repr == Repr::Placed => vec![Operand::I64(0)],
        other if other.has_niche() => flat(other).into_iter().map(zero_of).collect(),
        other => {
            let mut v = vec![Operand::I32(0)];
            v.extend(flat(other).into_iter().map(zero_of));
            v
        }
    }
}

/// `server { }` begins: true on the server, where the block runs; false on the
/// presser's machine, which skips it [P2]. The host backend provides it.
pub const SERVER_BEGIN: &str = "patina.predicted.server_begin";
/// `server { }` ends.
pub const SERVER_END: &str = "patina.predicted.server_end";

/// `patina.has.<Component>(handle) -> bool`: whether an entity carries one of the
/// mod's components (an `if let … with` narrows by it) [F2].
pub fn has_component(component: &str) -> String {
    format!("patina.has.{component}")
}

/// What a function gives back, flattened: a function that can fail gives its
/// status first (-1 for success, else its error's case) [A1].
pub fn flat_result(ret: Ty, fails: Option<Ty>) -> Vec<ValTy> {
    let mut out = Vec::new();
    if fails.is_some() {
        out.push(ValTy::I32);
    }
    out.extend(flat(ret));
    out
}

fn zero_of(t: ValTy) -> Operand {
    match t {
        ValTy::I32 => Operand::I32(0),
        ValTy::I64 => Operand::I64(0),
        ValTy::F64 => Operand::F64(0),
        ValTy::F32 => Operand::F32(0),
    }
}

/// The parameters every handler and function takes before its own: the frame table,
/// the entity's handle and its durable id.
pub const HANDLER_PREFIX: [ValTy; 3] = [ValTy::I32, ValTy::I64, ValTy::I64];

/// The frame table's slot for component `index`.
pub fn ctx_offset(index: u16) -> u32 {
    u32::from(index) * 4
}

/// Lower a body of the component whose frame is `layout`.
pub fn lower_handler(
    body: &TypedBody,
    layout: &FrameLayout,
    index: &LineIndex,
    file: u32,
) -> Lowered {
    lower_body(body, layout, index, file, false, &Names::default())
}

/// Lower a body; `resumable` for a function that waits (module docs of
/// [`crate::suspend`]).
/// `patina.upgrade.mark(var)`: an upgrade set component var `var` [O5].
pub const UPGRADE_MARK: &str = "patina.upgrade.mark";

/// `patina.upgrade.old.<Component>.<name>() -> (there, value…)`: an older copy's
/// var [O5].
pub fn upgrade_old(component: &str, name: &str) -> String {
    format!("patina.upgrade.old.{component}.{name}")
}

pub fn lower_body(
    body: &TypedBody,
    layout: &FrameLayout,
    index: &LineIndex,
    file: u32,
    resumable: bool,
    names: &Names,
) -> Lowered {
    let mut params: Vec<ValTy> = HANDLER_PREFIX.to_vec();
    for p in &body.params {
        params.extend(flat(body.local(*p).ty));
    }
    let mut results = flat_result(body.ret, body.fails);
    if resumable {
        params.push(ValTy::I32);
        results.insert(0, ValTy::I32);
    }
    let mut f = Function::new(body.qualified.clone(), params, results);
    let pos = |r: TextRange| {
        let lc = index.line_col(r.start);
        SrcPos {
            file,
            line: lc.line,
            col: lc.col,
        }
    };
    f.decl = Some(pos(body.header));
    // THIR locals to PIR slots: parameters take the function's parameters.
    let mut slots: Vec<Vec<Local>> = vec![Vec::new(); body.locals.len()];
    let mut next = HANDLER_PREFIX.len() as u32;
    for p in &body.params {
        let n = flat(body.local(*p).ty).len() as u32;
        slots[p.0 as usize] = (next..next + n).map(Local).collect();
        next += n;
    }
    let mode = resumable.then_some(Local(next));
    // Every local has its slots from the start: a resumed call fills them before
    // the statements that declared them, which it skips.
    for (i, l) in body.locals.iter().enumerate() {
        if slots[i].is_empty() {
            slots[i] = flat(l.ty).into_iter().map(|t| f.local(t)).collect();
        }
    }
    // The component's own frame, from the run's table.
    let frame = f.local(ValTy::I32);
    let analysis = resumable.then(|| suspend::analyze(body, names));
    let mut lw = Lw {
        f,
        layout,
        index,
        file,
        slots,
        data: Vec::new(),
        sites: Vec::new(),
        out: vec![Vec::new()],
        frame,
        component: &body.component,
        ret: body.ret,
        fails: body.fails,
        body,
        res: None,
        defer_flags: BTreeMap::new(),
        for_slots: BTreeMap::new(),
        for_items: BTreeMap::new(),
        defer_blocks: Vec::new(),
        plain: 0,
        names,
        server_blocks: Vec::new(),
    };
    lw.emit(Inst::Set(
        frame,
        Expr::Load {
            ty: MemTy::I32,
            addr: Operand::Local(CTX),
            offset: ctx_offset(body.component_index),
        },
    ));
    // Every `for` and `defer` of the body has its slot from the start, found by its
    // statement: a `defer`'s body is lowered once for each way out of its block,
    // and each time its loops and its own `defer`s are the same ones. The flags are
    // cleared: a fresh call has reached no `defer`.
    let made = suspend::slots(&body.stmts);
    for key in made.fors {
        let place = lw.temp(ValTy::I64);
        lw.for_slots.insert(key, place);
    }
    for (key, k, ty) in made.for_items {
        let slots = flat(ty).into_iter().map(|t| lw.temp(t)).collect();
        lw.for_items.insert((key, k), (ty, slots));
    }
    for key in made.defers {
        let flag = lw.temp(ValTy::I32);
        lw.emit(Inst::Set(flag, Expr::Op(Operand::I32(0))));
        lw.defer_flags.insert(key, flag);
    }
    let mut wait_sites = Vec::new();
    if let (Some(analysis), Some(mode)) = (analysis, mode) {
        let fid = suspend::function_id(&body.qualified);
        for s in &analysis.sites {
            let p = lw.pos(s.range);
            wait_sites.push(WaitSite {
                function: fid,
                site: s.id,
                layout: s.layout,
                name: s.name.clone(),
                line: p.line,
            });
        }
        let param_tys: Vec<Ty> = body.params.iter().map(|p| body.local(*p).ty).collect();
        wait_sites.push(WaitSite {
            function: fid,
            site: suspend::start_site_id(&body.qualified),
            layout: suspend::start_layout(&param_tys, names),
            name: suspend::START_SITE.into(),
            line: pos(body.header).line,
        });
        lw.begin_resumable(analysis, mode, fid);
    }
    lw.open_block();
    for s in &body.stmts {
        lw.stmt(s);
    }
    lw.close_block();
    if !body.ret.eq(&Ty::Unit) && !body.ret.is_error() {
        // The checker makes a function that gives a value end with `return`.
        lw.emit(Inst::Trap);
    } else if body.fails.is_some() {
        // Falling off the end of a function that can fail is its success.
        lw.emit(Inst::Return(vec![Operand::I32(-1)]));
    } else if lw.res.is_some() {
        lw.emit(Inst::Return(vec![Operand::I32(0)]));
    }
    let code = lw.out.pop().expect("the body");
    lw.f.body = code;
    Lowered {
        label: (body.qualified.clone(), pos(body.header)),
        function: lw.f,
        data: lw.data,
        sites: lw.sites,
        sites_wait: wait_sites,
    }
}

struct Lw<'a> {
    f: Function,
    layout: &'a FrameLayout,
    index: &'a LineIndex,
    file: u32,
    slots: Vec<Vec<Local>>,
    data: Vec<Vec<u8>>,
    sites: Vec<SrcPos>,
    /// Instruction lists being filled, innermost last.
    out: Vec<Vec<Inst>>,
    /// The component's frame.
    frame: Local,
    /// The body's component's name.
    component: &'a str,
    ret: Ty,
    fails: Option<Ty>,
    body: &'a TypedBody,
    /// A function that waits: how it resumes.
    res: Option<Res>,
    /// Each `defer`'s flag (reached and not yet run), by where the `defer` starts.
    defer_flags: BTreeMap<u32, Local>,
    /// Each `for` loop's place (which item is next), by where the loop starts.
    for_slots: BTreeMap<u32, Local>,
    /// The items of each `for` loop that are worked out before its first pass (all
    /// but literals), by loop and place in the list: the type and the slots.
    for_items: BTreeMap<(u32, u32), (Ty, Vec<Local>)>,
    /// Open blocks, innermost last: the `defer`s each has reached (by where each
    /// starts), with their bodies.
    defer_blocks: Vec<Vec<(u32, Vec<Stmt>)>>,
    /// Inside a statement with no wait site: no guards are needed.
    plain: u32,
    /// The mod's names: an enum's cases (for `.name`), and how a layout spells a
    /// type.
    names: &'a Names,
    /// The `server { }` blocks the code being lowered is in, innermost last: for
    /// each, how many blocks were open when it began. A `return` ends each after
    /// the defers of the blocks inside it and before those of the blocks around.
    server_blocks: Vec<usize>,
}

/// How a resumable function resumes (module docs of [`crate::suspend`]).
struct Res {
    analysis: Analysis,
    /// The site being resumed, or 0 when running.
    rs: Local,
    fid: u32,
    /// Compiler-made values' slots.
    hidden: BTreeMap<Hidden, Local>,
}

const CTX: Local = Local(0);
const SELF_HANDLE: Local = Local(1);
const SELF_ID: Local = Local(2);

impl Lw<'_> {
    fn emit(&mut self, i: Inst) {
        self.out.last_mut().expect("an open list").push(i);
    }

    fn pos(&self, r: TextRange) -> SrcPos {
        let lc = self.index.line_col(r.start);
        SrcPos {
            file: self.file,
            line: lc.line,
            col: lc.col,
        }
    }

    fn temp(&mut self, ty: ValTy) -> Local {
        self.f.local(ty)
    }

    fn set(&mut self, ty: ValTy, e: Expr) -> Operand {
        let t = self.temp(ty);
        self.emit(Inst::Set(t, e));
        Operand::Local(t)
    }

    fn data(&mut self, bytes: Vec<u8>) -> DataId {
        if let Some(i) = self.data.iter().position(|d| *d == bytes) {
            return DataId(i as u32);
        }
        self.data.push(bytes);
        DataId(self.data.len() as u32 - 1)
    }

    fn fault_if(&mut self, cond: Operand, reason: String, at: TextRange) {
        let pos = self.pos(at);
        self.sites.push(pos);
        let site = self.sites.len() as u32 - 1;
        self.emit(Inst::If {
            cond,
            then: vec![Inst::Fault {
                site,
                reason,
                subject: Some(Operand::Local(SELF_ID)),
            }],
            otherwise: vec![],
        });
    }

    fn block(&mut self, stmts: &[Stmt]) -> Vec<Inst> {
        self.out.push(Vec::new());
        self.open_block();
        for s in stmts {
            self.stmt(s);
        }
        self.close_block();
        self.out.pop().expect("the block")
    }

    /// A statement. In a function that waits, a statement with no site runs only
    /// when the call isn't resuming; one with sites takes the resume to them.
    fn stmt(&mut self, s: &Stmt) {
        if self.res.is_none() || self.plain > 0 {
            return self.stmt_plain(s);
        }
        let (a, b) = self.sites_in(s.range());
        if a == b {
            let running = self.running();
            self.out.push(Vec::new());
            self.plain += 1;
            self.stmt_plain(s);
            self.plain -= 1;
            let then = self.out.pop().expect("the statement");
            self.emit(Inst::If {
                cond: running,
                then,
                otherwise: vec![],
            });
            return;
        }
        // Run it when running, or when the site resumed is in it.
        let running = self.running();
        let into = self.resuming_in(a, b);
        let go = self.set(ValTy::I32, Expr::Bin(BinOp::Or, ValTy::I32, running, into));
        self.out.push(Vec::new());
        self.stmt_sites(s);
        let then = self.out.pop().expect("the statement");
        self.emit(Inst::If {
            cond: go,
            then,
            otherwise: vec![],
        });
    }

    fn stmt_plain(&mut self, s: &Stmt) {
        let p = self.pos(s.range());
        self.emit(Inst::Pos(p));
        match s {
            Stmt::Let { local, init, .. } => {
                let vals = self.expr(init);
                self.bind(*local, vals);
            }
            Stmt::Assign {
                place, op, value, ..
            } => {
                let rhs = self.expr(value);
                let new = self.assigned(*place, *op, value, rhs);
                self.write_place(*place, new);
                // An upgrade answers with the vars it set [O5].
                if let (Place::Var(i), BodyKind::Upgrade) = (place, self.body.kind) {
                    self.emit(Inst::Call {
                        callee: Callee::Func(UPGRADE_MARK.into()),
                        args: vec![Operand::I32(*i as i32)],
                        results: vec![],
                    });
                }
            }
            Stmt::If {
                cond,
                then,
                otherwise,
                ..
            } => {
                let c = self.expr(cond);
                let then = self.block(then);
                let otherwise = self.block(otherwise);
                self.emit(Inst::If {
                    cond: c[0].clone(),
                    then,
                    otherwise,
                });
            }
            Stmt::Expr(e) => {
                self.expr(e);
            }
            Stmt::Emit { name, public, .. } => self.emit(Inst::Emit {
                component: self.component.to_string(),
                event: name.clone(),
                public: *public,
                subject: Operand::Local(SELF_ID),
            }),
            Stmt::Return { value, .. } => {
                let vals = match value {
                    Some(v) => self.expr(v),
                    None => vec![],
                };
                self.ret(vals);
            }
            Stmt::While { cond, body, .. } => {
                // block { loop { if !cond { leave } body; again } }
                self.out.push(Vec::new());
                let c = self.expr(cond);
                let stop = self.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, c[0].clone()));
                self.emit(Inst::BrIf(stop, 1));
                let b = self.block(body);
                for i in b {
                    self.emit(i);
                }
                self.emit(Inst::Br(0));
                let l = self.out.pop().expect("the loop");
                self.emit(Inst::Block(vec![Inst::Loop(l)]));
            }
            Stmt::For {
                local,
                items,
                body,
                range,
            } => {
                let i = self.for_slots[&range.start];
                self.emit(Inst::Set(i, Expr::Op(Operand::I64(0))));
                self.for_items_first(range.start, items);
                self.out.push(Vec::new());
                let done = self.set(
                    ValTy::I32,
                    Expr::Bin(
                        BinOp::GeS,
                        ValTy::I64,
                        Operand::Local(i),
                        Operand::I64(items.len() as i64),
                    ),
                );
                self.emit(Inst::BrIf(done, 1));
                self.for_item(range.start, *local, items, i);
                let b = self.block(body);
                for x in b {
                    self.emit(x);
                }
                self.emit(Inst::Set(
                    i,
                    Expr::Bin(BinOp::Add, ValTy::I64, Operand::Local(i), Operand::I64(1)),
                ));
                self.emit(Inst::Br(0));
                let l = self.out.pop().expect("the loop");
                self.emit(Inst::Block(vec![Inst::Loop(l)]));
            }
            Stmt::Defer { body, range } => {
                let d = range.start;
                let flag = self.defer_flags[&d];
                self.emit(Inst::Set(flag, Expr::Op(Operand::I32(1))));
                if let Some(b) = self.defer_blocks.last_mut() {
                    b.push((d, body.clone()));
                }
            }
            Stmt::IfLet {
                local,
                value,
                with,
                then,
                otherwise,
                ..
            } => {
                let v = self.expr(value);
                let (some, inner) = self.let_some(value.ty, v, with);
                self.out.push(Vec::new());
                self.bind(*local, inner);
                let t = self.block(then);
                for x in t {
                    self.emit(x);
                }
                let then = self.out.pop().expect("the branch");
                let otherwise = self.block(otherwise);
                self.emit(Inst::If {
                    cond: some,
                    then,
                    otherwise,
                });
            }
            Stmt::Fail { case, .. } => {
                let mut vals = vec![Operand::I32(i32::from(*case))];
                vals.extend(flat(self.ret).into_iter().map(zero_of));
                self.end_server_blocks();
                self.emit(Inst::Return(vals));
            }
            Stmt::Server { body, .. } => {
                // On the server the block runs, between `server-begin` and
                // `server-end`; the presser's machine skips it [P2].
                let begin = self.temp(ValTy::I32);
                self.emit(Inst::Call {
                    callee: Callee::Func(SERVER_BEGIN.into()),
                    args: vec![],
                    results: vec![begin],
                });
                self.server_blocks.push(self.defer_blocks.len());
                let mut b = self.block(body);
                self.server_blocks.pop();
                b.push(Inst::Call {
                    callee: Callee::Func(SERVER_END.into()),
                    args: vec![],
                    results: vec![],
                });
                self.emit(Inst::If {
                    cond: Operand::Local(begin),
                    then: b,
                    otherwise: vec![],
                });
            }
        }
    }

    /// What `place op= value` puts in the place, `rhs` being the value's operands:
    /// the right side is worked out first, then the place is read and the operator
    /// applied, so the place is never held across a call or a wait (call A).
    fn assigned(
        &mut self,
        place: Place,
        op: Option<TB>,
        value: &TE,
        rhs: Vec<Operand>,
    ) -> Vec<Operand> {
        match op {
            None => rhs,
            Some(bop) if value.ty.is_floating() => {
                let cur = self.read_place(place);
                let o = match bop {
                    TB::Sub => BinOp::Sub,
                    TB::Mul => BinOp::Mul,
                    // `/=` on a float or a quantity [C6].
                    TB::FDiv => BinOp::DivS,
                    _ => BinOp::Add,
                };
                vec![self.set(
                    ValTy::F64,
                    Expr::Bin(o, ValTy::F64, cur[0].clone(), rhs[0].clone()),
                )]
            }
            Some(bop) => {
                let cur = self.read_place(place);
                vec![self.int_op(bop, cur[0].clone(), rhs[0].clone(), value.range)]
            }
        }
    }

    /// Before leaving the function from inside `server { }` blocks: end each.
    fn end_server_blocks(&mut self) {
        for _ in 0..self.server_blocks.len() {
            self.emit(Inst::Call {
                callee: Callee::Func(SERVER_END.into()),
                args: vec![],
                results: vec![],
            });
        }
    }

    /// `if let x = v` (with components `with`): whether the branch runs, and the
    /// value it binds.
    fn let_some(&mut self, ty: Ty, v: Vec<Operand>, with: &[String]) -> (Operand, Vec<Operand>) {
        let some = self.is_some(ty, &v);
        let inner = self.unwrap_opt(ty, v);
        if with.is_empty() {
            return (some, inner);
        }
        // An entity is its handle and durable id; the handle reaches its parts. A
        // player's parts are its body's: the last two of its values, where a call
        // on it goes too ([`TK::BodyOf`]).
        let handle = match ty.inner().unwrap_or(ty) {
            Ty::Player => inner.get(inner.len().saturating_sub(2)),
            _ => inner.first(),
        }
        .cloned()
        .unwrap_or(Operand::I64(0));
        let ok = self.temp(ValTy::I32);
        self.emit(Inst::Set(ok, Expr::Op(some.clone())));
        let mut checks = Vec::new();
        for c in with {
            let has = self.temp(ValTy::I32);
            checks.push(Inst::If {
                cond: Operand::Local(ok),
                then: vec![
                    Inst::Call {
                        callee: Callee::Func(has_component(c)),
                        args: vec![handle.clone()],
                        results: vec![has],
                    },
                    Inst::Set(ok, Expr::Op(Operand::Local(has))),
                ],
                otherwise: vec![],
            });
        }
        for c in checks {
            self.emit(c);
        }
        (Operand::Local(ok), inner)
    }

    /// The value inside a `T?` that isn't `none`.
    fn unwrap_opt(&mut self, ty: Ty, mut v: Vec<Operand>) -> Vec<Operand> {
        match ty {
            Ty::Opt(t) if !t.has_niche() && !v.is_empty() => {
                v.remove(0);
                v
            }
            _ => v,
        }
    }

    /// A value kept as cells, one flat value each [A4, F1].
    fn load_cells(&mut self, slot: Slot) -> Vec<Operand> {
        let frame = Operand::Local(self.frame);
        flat(slot.ty)
            .into_iter()
            .enumerate()
            .map(|(k, t)| {
                let ty = match t {
                    ValTy::I32 => MemTy::I32,
                    ValTy::I64 => MemTy::I64,
                    _ => MemTy::F64,
                };
                let load = Expr::Load {
                    ty,
                    addr: frame.clone(),
                    offset: slot.offset + crate::frame::SLOT * k as u32,
                };
                self.set(if ty == MemTy::F64 { ValTy::F64 } else { t }, load)
            })
            .collect()
    }

    fn read_place(&mut self, place: Place) -> Vec<Operand> {
        match place {
            Place::Local(id) => self.slots[id.0 as usize]
                .iter()
                .map(|l| Operand::Local(*l))
                .collect(),
            Place::Var(i) => self.load_slot(self.layout.var(i)),
        }
    }

    fn write_place(&mut self, place: Place, vals: Vec<Operand>) {
        match place {
            Place::Local(id) => {
                let ls = self.slots[id.0 as usize].clone();
                for (l, v) in ls.into_iter().zip(vals) {
                    self.emit(Inst::Set(l, Expr::Op(v)));
                }
            }
            Place::Var(i) => {
                let slot = self.layout.var(i);
                let frame = Operand::Local(self.frame);
                match stored(slot.ty) {
                    Stored::I64 => self.emit(Inst::Store {
                        ty: MemTy::I64,
                        addr: frame,
                        offset: slot.offset,
                        value: vals[0].clone(),
                    }),
                    Stored::F64 => self.emit(Inst::Store {
                        ty: MemTy::F64,
                        addr: frame,
                        offset: slot.offset,
                        value: vals[0].clone(),
                    }),
                    Stored::I32 => self.emit(Inst::Store {
                        ty: MemTy::I32,
                        addr: frame,
                        offset: slot.offset,
                        value: vals[0].clone(),
                    }),
                    Stored::Bytes => {
                        for (k, v) in vals.into_iter().enumerate() {
                            self.emit(Inst::Store {
                                ty: MemTy::I32,
                                addr: frame.clone(),
                                offset: slot.offset + 4 * k as u32,
                                value: v,
                            });
                        }
                    }
                    Stored::Cells(_) => {
                        for ((k, t), v) in flat(slot.ty).into_iter().enumerate().zip(vals) {
                            let ty = match t {
                                ValTy::I32 => MemTy::I32,
                                ValTy::I64 => MemTy::I64,
                                _ => MemTy::F64,
                            };
                            self.emit(Inst::Store {
                                ty,
                                addr: frame.clone(),
                                offset: slot.offset + crate::frame::SLOT * k as u32,
                                value: v,
                            });
                        }
                    }
                }
            }
        }
    }

    /// A var's or setting's value from the frame.
    fn load_slot(&mut self, slot: Slot) -> Vec<Operand> {
        let frame = Operand::Local(self.frame);
        let load = |ty, offset| Expr::Load {
            ty,
            addr: frame.clone(),
            offset,
        };
        let stored_vals = match stored(slot.ty) {
            Stored::Cells(_) => return self.load_cells(slot),
            Stored::I64 => vec![self.set(ValTy::I64, load(MemTy::I64, slot.offset))],
            Stored::F64 => vec![self.set(ValTy::F64, load(MemTy::F64, slot.offset))],
            Stored::I32 => vec![self.set(ValTy::I32, load(MemTy::I32, slot.offset))],
            Stored::Bytes => vec![
                self.set(ValTy::I32, load(MemTy::I32, slot.offset)),
                self.set(ValTy::I32, load(MemTy::I32, slot.offset + 4)),
            ],
        };
        // A part is kept by its name; its value is the entity's part.
        match slot.ty {
            Ty::Host(h) if h.repr == Repr::EntityName => {
                let mut v = vec![Operand::Local(SELF_HANDLE), Operand::Local(SELF_ID)];
                v.extend(stored_vals);
                v
            }
            _ => stored_vals,
        }
    }

    /// An integer operation, with the faults the language defines.
    fn int_op(&mut self, op: TB, a: Operand, b: Operand, at: TextRange) -> Operand {
        let simple = match op {
            TB::Add => Some(BinOp::Add),
            TB::Sub => Some(BinOp::Sub),
            TB::Mul => Some(BinOp::Mul),
            _ => None,
        };
        if let Some(o) = simple {
            let r = self.set(ValTy::I64, Expr::Bin(o, ValTy::I64, a.clone(), b.clone()));
            let over = match op {
                TB::Add => self.add_overflowed(a, b, r.clone()),
                TB::Sub => self.sub_overflowed(a, b, r.clone()),
                _ => self.mul_overflowed(a, b, r.clone()),
            };
            self.fault_if(
                over,
                format!(
                    "`{}` overflowed: the result doesn't fit in an int",
                    op.symbol()
                ),
                at,
            );
            return r;
        }
        match op {
            TB::Div | TB::Rem => {
                let zero = self.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I64, b.clone()));
                let what = if op == TB::Div { "`div`" } else { "`%`" };
                self.fault_if(zero, format!("{what} by zero"), at);
                let min = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::Eq, ValTy::I64, a.clone(), Operand::I64(i64::MIN)),
                );
                let neg1 = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::Eq, ValTy::I64, b.clone(), Operand::I64(-1)),
                );
                let both = self.set(ValTy::I32, Expr::Bin(BinOp::And, ValTy::I32, min, neg1));
                if op == TB::Div {
                    self.fault_if(
                        both,
                        "`div` overflowed: the smallest int divided by -1".into(),
                        at,
                    );
                    // Truncated quotient, then one less when the signs differ and
                    // something was left over: rounding down.
                    let q = self.set(
                        ValTy::I64,
                        Expr::Bin(BinOp::DivS, ValTy::I64, a.clone(), b.clone()),
                    );
                    let r = self.set(
                        ValTy::I64,
                        Expr::Bin(BinOp::RemS, ValTy::I64, a.clone(), b.clone()),
                    );
                    let fix = self.round_down_needed(r, b);
                    let fix64 = self.set(ValTy::I64, Expr::Un(UnOp::ExtendU, ValTy::I32, fix));
                    self.set(ValTy::I64, Expr::Bin(BinOp::Sub, ValTy::I64, q, fix64))
                } else {
                    // MIN % -1 is 0; wasm traps on it, so answer it directly.
                    let out = self.temp(ValTy::I64);
                    let r = self.temp(ValTy::I64);
                    self.out.push(Vec::new());
                    self.emit(Inst::Set(
                        r,
                        Expr::Bin(BinOp::RemS, ValTy::I64, a.clone(), b.clone()),
                    ));
                    let fix = self.round_down_needed(Operand::Local(r), b.clone());
                    let fix64 = self.set(ValTy::I64, Expr::Un(UnOp::ExtendU, ValTy::I32, fix));
                    let add = self.set(
                        ValTy::I64,
                        Expr::Bin(BinOp::Mul, ValTy::I64, fix64, b.clone()),
                    );
                    self.emit(Inst::Set(
                        out,
                        Expr::Bin(BinOp::Add, ValTy::I64, Operand::Local(r), add),
                    ));
                    let otherwise = self.out.pop().expect("the branch");
                    self.emit(Inst::If {
                        cond: both,
                        then: vec![Inst::Set(out, Expr::Op(Operand::I64(0)))],
                        otherwise,
                    });
                    Operand::Local(out)
                }
            }
            _ => unreachable!("not an int operation: {op:?}"),
        }
    }

    /// Whether `a + b`, which wrapped to `r`, overflowed: both operands have the
    /// same sign and the result's differs, `((a ^ r) & (b ^ r)) < 0`.
    fn add_overflowed(&mut self, a: Operand, b: Operand, r: Operand) -> Operand {
        let ar = self.set(ValTy::I64, Expr::Bin(BinOp::Xor, ValTy::I64, a, r.clone()));
        let br = self.set(ValTy::I64, Expr::Bin(BinOp::Xor, ValTy::I64, b, r));
        let both = self.set(ValTy::I64, Expr::Bin(BinOp::And, ValTy::I64, ar, br));
        self.set(
            ValTy::I32,
            Expr::Bin(BinOp::LtS, ValTy::I64, both, Operand::I64(0)),
        )
    }

    /// Whether `a - b`, which wrapped to `r`, overflowed: the operands' signs differ
    /// and the result's differs from `a`'s, `((a ^ b) & (a ^ r)) < 0`.
    fn sub_overflowed(&mut self, a: Operand, b: Operand, r: Operand) -> Operand {
        let ab = self.set(ValTy::I64, Expr::Bin(BinOp::Xor, ValTy::I64, a.clone(), b));
        let ar = self.set(ValTy::I64, Expr::Bin(BinOp::Xor, ValTy::I64, a, r));
        let both = self.set(ValTy::I64, Expr::Bin(BinOp::And, ValTy::I64, ab, ar));
        self.set(
            ValTy::I32,
            Expr::Bin(BinOp::LtS, ValTy::I64, both, Operand::I64(0)),
        )
    }

    /// Whether `a * b`, which wrapped to `r`, overflowed. With `a` 0 it cannot; with
    /// `a` -1 it does only for the smallest int; otherwise it did when `r div a`
    /// is not `b` (a division that cannot trap: `a` is neither 0 nor -1).
    fn mul_overflowed(&mut self, a: Operand, b: Operand, r: Operand) -> Operand {
        let out = self.temp(ValTy::I32);
        self.emit(Inst::Set(out, Expr::Op(Operand::I32(0))));
        let zero = self.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I64, a.clone()));
        let neg1 = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::Eq, ValTy::I64, a.clone(), Operand::I64(-1)),
        );
        // a == -1: overflow exactly when b is the smallest int.
        self.out.push(Vec::new());
        let min = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::Eq, ValTy::I64, b.clone(), Operand::I64(i64::MIN)),
        );
        self.emit(Inst::Set(out, Expr::Op(min)));
        let when_neg1 = self.out.pop().expect("the branch");
        // Otherwise: r div a != b.
        self.out.push(Vec::new());
        let q = self.set(ValTy::I64, Expr::Bin(BinOp::DivS, ValTy::I64, r, a));
        let differs = self.set(ValTy::I32, Expr::Bin(BinOp::Ne, ValTy::I64, q, b));
        self.emit(Inst::Set(out, Expr::Op(differs)));
        let otherwise = self.out.pop().expect("the branch");
        self.emit(Inst::If {
            cond: zero,
            then: vec![],
            otherwise: vec![Inst::If {
                cond: neg1,
                then: when_neg1,
                otherwise,
            }],
        });
        Operand::Local(out)
    }

    /// `r != 0 && (r < 0) != (b < 0)`, as an `i32`.
    fn round_down_needed(&mut self, r: Operand, b: Operand) -> Operand {
        let nz = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::Ne, ValTy::I64, r.clone(), Operand::I64(0)),
        );
        let rneg = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::LtS, ValTy::I64, r, Operand::I64(0)),
        );
        let bneg = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::LtS, ValTy::I64, b, Operand::I64(0)),
        );
        let differ = self.set(ValTy::I32, Expr::Bin(BinOp::Ne, ValTy::I32, rneg, bneg));
        self.set(ValTy::I32, Expr::Bin(BinOp::And, ValTy::I32, nz, differ))
    }

    fn expr(&mut self, e: &TE) -> Vec<Operand> {
        match &e.kind {
            TK::OldField(name) => {
                let inner = e.ty.inner().unwrap_or(e.ty);
                let mut tys = vec![ValTy::I32];
                tys.extend(flat(inner));
                let outs: Vec<Local> = tys.iter().map(|t| self.temp(*t)).collect();
                self.emit(Inst::Call {
                    callee: Callee::Func(upgrade_old(self.component, name)),
                    args: vec![],
                    results: outs.clone(),
                });
                outs.into_iter().map(Operand::Local).collect()
            }
            TK::Some(x) => {
                let mut v = vec![Operand::I32(1)];
                v.extend(self.expr(x));
                v
            }
            TK::OptOr { value, default } => {
                let v = self.expr(value);
                let some = self.is_some(value.ty, &v);
                let inner = self.unwrap_opt(value.ty, v);
                let outs: Vec<Local> = flat(e.ty).into_iter().map(|t| self.temp(t)).collect();
                self.out.push(Vec::new());
                let d = self.expr(default);
                for (o, x) in outs.iter().zip(d) {
                    self.emit(Inst::Set(*o, Expr::Op(x)));
                }
                let missing = self.out.pop().expect("the branch");
                let there = outs
                    .iter()
                    .zip(inner)
                    .map(|(o, x)| Inst::Set(*o, Expr::Op(x)))
                    .collect();
                self.emit(Inst::If {
                    cond: some,
                    then: there,
                    otherwise: missing,
                });
                outs.into_iter().map(Operand::Local).collect()
            }
            TK::OptExit { value, exit } => {
                let v = self.expr(value);
                let some = self.is_some(value.ty, &v);
                let inner = self.unwrap_opt(value.ty, v);
                let outs: Vec<Local> = flat(e.ty).into_iter().map(|t| self.temp(t)).collect();
                for (o, x) in outs.iter().zip(inner) {
                    self.emit(Inst::Set(*o, Expr::Op(x)));
                }
                let none = self.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, some));
                self.out.push(Vec::new());
                self.stmt_plain(exit);
                let leave = self.out.pop().expect("the way out");
                self.emit(Inst::If {
                    cond: none,
                    then: leave,
                    otherwise: vec![],
                });
                outs.into_iter().map(Operand::Local).collect()
            }
            // An int as the float of the same value (`total / among`) [B8].
            TK::ToFloat(x) => {
                let v = self.expr(x);
                vec![self.set(
                    ValTy::F64,
                    Expr::Un(UnOp::I64ToF64, ValTy::I64, v[0].clone()),
                )]
            }
            TK::ToInt(mode, x) => {
                let v = self.expr(x)[0].clone();
                let r = match mode {
                    RoundMode::Floor => self.set(ValTy::F64, Expr::Un(UnOp::FFloor, ValTy::F64, v)),
                    RoundMode::Ceil => self.set(ValTy::F64, Expr::Un(UnOp::FCeil, ValTy::F64, v)),
                    RoundMode::Nearest => {
                        // Halves away from zero, exactly (call F): the whole part
                        // towards zero, and one more when what is left is a half
                        // or over. `x - trunc(x)` is exact for every float (from
                        // 2^52 it is 0), where `x + 0.5` can round: the largest
                        // float under a half would come to 1, and an odd whole
                        // number from 2^52 to the even one above.
                        let half = Operand::F64(0.5f64.to_bits());
                        let one = Operand::F64(1f64.to_bits());
                        let neg = self.set(
                            ValTy::I32,
                            Expr::Bin(BinOp::LtS, ValTy::F64, v.clone(), Operand::F64(0)),
                        );
                        let down =
                            self.set(ValTy::F64, Expr::Un(UnOp::FFloor, ValTy::F64, v.clone()));
                        let up = self.set(ValTy::F64, Expr::Un(UnOp::FCeil, ValTy::F64, v.clone()));
                        let whole = self.temp(ValTy::F64);
                        self.emit(Inst::If {
                            cond: neg.clone(),
                            then: vec![Inst::Set(whole, Expr::Op(up))],
                            otherwise: vec![Inst::Set(whole, Expr::Op(down))],
                        });
                        let left = self.set(
                            ValTy::F64,
                            Expr::Bin(BinOp::Sub, ValTy::F64, v, Operand::Local(whole)),
                        );
                        let over = self.set(
                            ValTy::I32,
                            Expr::Bin(BinOp::GeS, ValTy::F64, left.clone(), half),
                        );
                        let under = self.set(
                            ValTy::I32,
                            Expr::Bin(
                                BinOp::LeS,
                                ValTy::F64,
                                left,
                                Operand::F64((-0.5f64).to_bits()),
                            ),
                        );
                        let out = self.temp(ValTy::F64);
                        self.emit(Inst::Set(out, Expr::Op(Operand::Local(whole))));
                        self.emit(Inst::If {
                            cond: over,
                            then: vec![Inst::Set(
                                out,
                                Expr::Bin(
                                    BinOp::Add,
                                    ValTy::F64,
                                    Operand::Local(whole),
                                    one.clone(),
                                ),
                            )],
                            otherwise: vec![],
                        });
                        self.emit(Inst::If {
                            cond: under,
                            then: vec![Inst::Set(
                                out,
                                Expr::Bin(BinOp::Sub, ValTy::F64, Operand::Local(whole), one),
                            )],
                            otherwise: vec![],
                        });
                        Operand::Local(out)
                    }
                };
                vec![self.set(ValTy::I64, Expr::Un(UnOp::F64ToI64, ValTy::F64, r))]
            }
            TK::Int(n) => vec![Operand::I64(*n)],
            TK::Float(b) => vec![Operand::F64(*b)],
            TK::Bool(b) => vec![Operand::I32(i32::from(*b))],
            TK::Str(s) | TK::Asset(s) => {
                let len = s.len() as i32;
                let d = self.data(s.as_bytes().to_vec());
                vec![Operand::Data(d), Operand::I32(len)]
            }
            TK::EnumCase(_, case) => vec![Operand::I32(i32::from(*case))],
            TK::StructLit { fields, order } => {
                // Each field's value is worked out in the order the literal writes
                // them (the checker's `order`: call A), and the struct is its
                // fields' values in declared order.
                let mut vals: Vec<Vec<Operand>> = vec![Vec::new(); fields.len()];
                for &i in order {
                    vals[i] = self.expr(&fields[i]);
                }
                vals.into_iter().flatten().collect()
            }
            TK::Field { base, index } => {
                let v = self.expr(base);
                let (start, len) = field_span(base.ty, *index);
                v[start..start + len].to_vec()
            }
            TK::CaseValue { case, args } => {
                let mut v: Vec<Operand> = flat(e.ty).into_iter().map(zero_of).collect();
                v[0] = Operand::I32(i32::from(*case));
                let (start, _) = case_span(e.ty, usize::from(*case));
                let mut k = start;
                for a in args {
                    for x in self.expr(a) {
                        v[k] = x;
                        k += 1;
                    }
                }
                v
            }
            TK::ToTrait { value, name } => {
                // The type's name, then its value's bytes (postcard): what a host
                // function taking a trait reads [X3].
                let vals = self.expr(value);
                let len = name.len() as i32;
                let d = self.data(name.as_bytes().to_vec());
                let size = postcard_size(value.ty);
                let buf = self.temp(ValTy::I32);
                self.emit(Inst::Call {
                    callee: Callee::Func(crate::runtime::ALLOC.into()),
                    args: vec![Operand::I32(size as i32), Operand::I32(8)],
                    results: vec![buf],
                });
                let p = self.temp(ValTy::I32);
                self.emit(Inst::Set(p, Expr::Op(Operand::Local(buf))));
                let mut k = 0;
                self.postcard_out(value.ty, &vals, &mut k, p, e.range);
                let n = self.set(
                    ValTy::I32,
                    Expr::Bin(
                        BinOp::Sub,
                        ValTy::I32,
                        Operand::Local(p),
                        Operand::Local(buf),
                    ),
                );
                vec![Operand::Data(d), Operand::I32(len), Operand::Local(buf), n]
            }
            TK::VecOp(op, x) => {
                let v = self.expr(x);
                let sq = |s: &mut Self, a: &Operand| {
                    s.set(
                        ValTy::F64,
                        Expr::Bin(BinOp::Mul, ValTy::F64, a.clone(), a.clone()),
                    )
                };
                let (x2, y2, z2) = (sq(self, &v[0]), sq(self, &v[1]), sq(self, &v[2]));
                let s = self.set(ValTy::F64, Expr::Bin(BinOp::Add, ValTy::F64, x2, y2));
                let s = self.set(ValTy::F64, Expr::Bin(BinOp::Add, ValTy::F64, s, z2));
                let len = self.set(ValTy::F64, Expr::Un(UnOp::FSqrt, ValTy::F64, s));
                match op {
                    patina_sema::thir::VecOp::Length => vec![len],
                    patina_sema::thir::VecOp::Normal => {
                        // A zero vector has no direction: it stays zero.
                        let zero = self.set(
                            ValTy::I32,
                            Expr::Bin(BinOp::Eq, ValTy::F64, len.clone(), Operand::F64(0)),
                        );
                        let outs: Vec<Local> = (0..3).map(|_| self.temp(ValTy::F64)).collect();
                        let then = outs
                            .iter()
                            .map(|o| Inst::Set(*o, Expr::Op(Operand::F64(0))))
                            .collect();
                        let otherwise = outs
                            .iter()
                            .zip(&v)
                            .map(|(o, c)| {
                                Inst::Set(
                                    *o,
                                    Expr::Bin(BinOp::DivS, ValTy::F64, c.clone(), len.clone()),
                                )
                            })
                            .collect();
                        self.emit(Inst::If {
                            cond: zero,
                            then,
                            otherwise,
                        });
                        outs.into_iter().map(Operand::Local).collect()
                    }
                }
            }
            TK::Local(id) => {
                let slots = self.slots[id.0 as usize].clone();
                if !self.body.local(*id).mutable {
                    // A `let`, a parameter or a loop's name never changes while
                    // its value is in use: its slots are its value.
                    return slots.into_iter().map(Operand::Local).collect();
                }
                // A `var` can be assigned by what is worked out next (a later
                // operand, a later argument, the statement's own assignment), so
                // its value is copied now: a value is what it was when it was
                // worked out (call A).
                slots
                    .into_iter()
                    .map(|l| {
                        let t = self.f.ty_of(l);
                        self.set(t, Expr::Op(Operand::Local(l)))
                    })
                    .collect()
            }
            TK::Var(i) => self.load_slot(self.layout.var(*i)),
            TK::Setting(i) => self.load_slot(self.layout.setting(*i)),
            TK::SelfEntity => vec![Operand::Local(SELF_HANDLE), Operand::Local(SELF_ID)],
            TK::Need(_) => vec![],
            // Client code's read of a needed component's var: client components are
            // not built yet (the build refuses them before lowering), so this never
            // runs.
            TK::NeedVar { .. } => {
                self.emit(Inst::Trap);
                flat(e.ty).into_iter().map(zero_of).collect()
            }
            TK::Unary(op, x) => {
                let v = self.expr(x);
                match op {
                    TU::Neg if is_vec(x.ty) => v
                        .into_iter()
                        .map(|c| self.set(ValTy::F64, Expr::Un(UnOp::FNeg, ValTy::F64, c)))
                        .collect(),
                    TU::Neg if x.ty.is_floating() => {
                        vec![self.set(ValTy::F64, Expr::Un(UnOp::FNeg, ValTy::F64, v[0].clone()))]
                    }
                    TU::Neg => {
                        let min = self.set(
                            ValTy::I32,
                            Expr::Bin(BinOp::Eq, ValTy::I64, v[0].clone(), Operand::I64(i64::MIN)),
                        );
                        self.fault_if(
                            min,
                            "`-` overflowed: the smallest int has no positive int".into(),
                            e.range,
                        );
                        vec![self.set(
                            ValTy::I64,
                            Expr::Bin(BinOp::Sub, ValTy::I64, Operand::I64(0), v[0].clone()),
                        )]
                    }
                    TU::Not => {
                        vec![self.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, v[0].clone()))]
                    }
                }
            }
            TK::Binary(op, a, b) => self.binary(*op, a, b, e.range),
            TK::BodyOf(p) => {
                // A player is its peer, durable id and body: the body is the last two.
                let v = self.expr(p);
                v[v.len().saturating_sub(2)..].to_vec()
            }
            TK::HostCall {
                missing: Some(reason),
                ..
            } => {
                self.fault_if(Operand::I32(1), reason.clone(), e.range);
                flat(e.ty)
                    .into_iter()
                    .map(|t| match t {
                        ValTy::I32 => Operand::I32(0),
                        ValTy::I64 => Operand::I64(0),
                        ValTy::F64 => Operand::F64(0),
                        ValTy::F32 => Operand::F32(0),
                    })
                    .collect()
            }
            TK::HostCall {
                binding,
                receiver,
                args,
                missing: None,
            } => {
                let mut flat_args = self.expr(receiver);
                for a in args {
                    flat_args.extend(self.expr(a));
                }
                let results: Vec<Local> = flat(e.ty).into_iter().map(|t| self.temp(t)).collect();
                // The run's entity, for a binding that needs to know it (a fault's
                // subject, a sound's source).
                self.emit(Inst::HostCall {
                    binding: *binding,
                    args: flat_args,
                    results: results.clone(),
                });
                results.into_iter().map(Operand::Local).collect()
            }
            TK::Call { waits: Some(_), .. } => {
                self.emit(Inst::Trap);
                flat(e.ty).into_iter().map(zero_of).collect()
            }
            TK::Call {
                qualified,
                args,
                fails,
                ..
            } => {
                let mut flat_args = vec![
                    Operand::Local(CTX),
                    Operand::Local(SELF_HANDLE),
                    Operand::Local(SELF_ID),
                ];
                for a in args {
                    flat_args.extend(self.expr(a));
                }
                self.call_fn(
                    Callee::Func(qualified.clone()),
                    flat_args,
                    e.ty,
                    *fails,
                    true,
                )
            }
            TK::RemoteCall {
                entity,
                qualified,
                args,
                fails,
                ..
            } => {
                let mut flat_args = self.expr(entity);
                for a in args {
                    flat_args.extend(self.expr(a));
                }
                self.call_fn(
                    Callee::Func(crate::remote_entry(qualified)),
                    flat_args,
                    e.ty,
                    *fails,
                    false,
                )
            }
            TK::Mint {
                amount: _,
                count,
                reason,
            } => {
                let n = self.expr(count);
                let r = self.expr(reason);
                let neg = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::LtS, ValTy::I64, n[0].clone(), Operand::I64(0)),
                );
                self.fault_if(neg, "`mint` can't make a negative amount".into(), e.range);
                let held = self.temp(ValTy::I32);
                let mut args = vec![n[0].clone()];
                args.extend(r);
                let kind = self.amount_name(e.ty);
                self.emit(Inst::Amount {
                    op: crate::AmountInst::Mint { kind },
                    args,
                    results: vec![held],
                });
                vec![Operand::Local(held)]
            }
            TK::AmountVar { op, name, args, .. } => {
                let (component, var) = (self.component.to_string(), name.clone());
                let vals: Vec<Vec<Operand>> = args.iter().map(|a| self.expr(a)).collect();
                let id = Operand::Local(SELF_ID);
                match op {
                    AmountOp::Merge => {
                        self.emit(Inst::Amount {
                            op: crate::AmountInst::Put { component, var },
                            args: vec![id, vals[0][0].clone()],
                            results: vec![],
                        });
                        vec![]
                    }
                    AmountOp::Split => {
                        let n = vals[0][0].clone();
                        self.negative_count(n.clone(), e.range);
                        let (s, h) = (self.temp(ValTy::I32), self.temp(ValTy::I32));
                        self.emit(Inst::Amount {
                            op: crate::AmountInst::Take { component, var },
                            args: vec![id, n],
                            results: vec![s, h],
                        });
                        vec![Operand::Local(s), Operand::Local(h)]
                    }
                    AmountOp::Value => {
                        let v = self.temp(ValTy::I64);
                        self.emit(Inst::Amount {
                            op: crate::AmountInst::ValueOf { component, var },
                            args: vec![id],
                            results: vec![v],
                        });
                        vec![Operand::Local(v)]
                    }
                    AmountOp::Burn => {
                        // The cell's whole value, taken and burned.
                        let (s, h) = (self.temp(ValTy::I32), self.temp(ValTy::I32));
                        let all = self.temp(ValTy::I64);
                        self.emit(Inst::Amount {
                            op: crate::AmountInst::ValueOf {
                                component: component.clone(),
                                var: var.clone(),
                            },
                            args: vec![id.clone()],
                            results: vec![all],
                        });
                        self.emit(Inst::Amount {
                            op: crate::AmountInst::Take { component, var },
                            args: vec![id, Operand::Local(all)],
                            results: vec![s, h],
                        });
                        let mut a = vec![Operand::Local(h)];
                        a.extend(vals[0].clone());
                        self.emit(Inst::Amount {
                            op: crate::AmountInst::Burn,
                            args: a,
                            results: vec![],
                        });
                        vec![]
                    }
                }
            }
            TK::AmountHeld { op, target, args } => {
                let t = self.expr(target);
                let vals: Vec<Vec<Operand>> = args.iter().map(|a| self.expr(a)).collect();
                match op {
                    AmountOp::Merge => {
                        self.emit(Inst::Amount {
                            op: crate::AmountInst::Merge,
                            args: vec![t[0].clone(), vals[0][0].clone()],
                            results: vec![],
                        });
                        vec![]
                    }
                    AmountOp::Split => {
                        let n = vals[0][0].clone();
                        self.negative_count(n.clone(), e.range);
                        let (s, h) = (self.temp(ValTy::I32), self.temp(ValTy::I32));
                        self.emit(Inst::Amount {
                            op: crate::AmountInst::Split,
                            args: vec![t[0].clone(), n],
                            results: vec![s, h],
                        });
                        vec![Operand::Local(s), Operand::Local(h)]
                    }
                    AmountOp::Burn => {
                        let mut a = vec![t[0].clone()];
                        a.extend(vals[0].clone());
                        self.emit(Inst::Amount {
                            op: crate::AmountInst::Burn,
                            args: a,
                            results: vec![],
                        });
                        vec![]
                    }
                    AmountOp::Value => {
                        let v = self.temp(ValTy::I64);
                        self.emit(Inst::Amount {
                            op: crate::AmountInst::HeldValue,
                            args: vec![t[0].clone()],
                            results: vec![v],
                        });
                        vec![Operand::Local(v)]
                    }
                }
            }
            TK::Try(x) => {
                let v = self.expr(x);
                let failed = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::Ne, ValTy::I32, v[0].clone(), Operand::I32(-1)),
                );
                let mut out = vec![v[0].clone()];
                out.extend(flat(self.ret).into_iter().map(zero_of));
                self.emit(Inst::If {
                    cond: failed,
                    then: vec![Inst::Return(out)],
                    otherwise: vec![],
                });
                v[1..].to_vec()
            }
            TK::OrElse { value, default } => {
                let v = self.expr(value);
                let outs: Vec<Local> = flat(e.ty).into_iter().map(|t| self.temp(t)).collect();
                let failed = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::Ne, ValTy::I32, v[0].clone(), Operand::I32(-1)),
                );
                self.out.push(Vec::new());
                let d = self.expr(default);
                for (o, x) in outs.iter().zip(d) {
                    self.emit(Inst::Set(*o, Expr::Op(x)));
                }
                let then = self.out.pop().expect("the branch");
                let otherwise = outs
                    .iter()
                    .zip(v[1..].iter())
                    .map(|(o, x)| Inst::Set(*o, Expr::Op(x.clone())))
                    .collect();
                self.emit(Inst::If {
                    cond: failed,
                    then,
                    otherwise,
                });
                outs.into_iter().map(Operand::Local).collect()
            }
            TK::OrExit { value, exit } => {
                let v = self.expr(value);
                let failed = self.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::Ne, ValTy::I32, v[0].clone(), Operand::I32(-1)),
                );
                let then = self.block(std::slice::from_ref(exit));
                self.emit(Inst::If {
                    cond: failed,
                    then,
                    otherwise: vec![],
                });
                v[1..].to_vec()
            }
            TK::Match { scrutinee, arms } => {
                let v = self.expr(scrutinee);
                let status = v[0].clone();
                let rest = v[1..].to_vec();
                let outs: Vec<Local> = flat(e.ty).into_iter().map(|t| self.temp(t)).collect();
                // Arms in order, each an `if` around the ones after it.
                let mut chain: Vec<Inst> = Vec::new();
                for arm in arms.iter().rev() {
                    // An arm is a block: a `defer` in it runs when the arm ends,
                    // after the arm's value is worked out (call B).
                    self.out.push(Vec::new());
                    self.open_block();
                    if let Pat::Ok(Some(id)) = &arm.pat {
                        self.bind(*id, rest.clone());
                    }
                    for s in &arm.stmts {
                        self.stmt(s);
                    }
                    if let Some(val) = &arm.value {
                        let x = self.expr(val);
                        for (o, x) in outs.iter().zip(x) {
                            self.emit(Inst::Set(*o, Expr::Op(x)));
                        }
                    }
                    self.close_block();
                    let body = self.out.pop().expect("the arm");
                    let cond = match &arm.pat {
                        Pat::Ok(_) => Some(Expr::Bin(
                            BinOp::Eq,
                            ValTy::I32,
                            status.clone(),
                            Operand::I32(-1),
                        )),
                        Pat::Case(c) => Some(Expr::Bin(
                            BinOp::Eq,
                            ValTy::I32,
                            status.clone(),
                            Operand::I32(i32::from(*c)),
                        )),
                        Pat::Else => None,
                    };
                    chain = match cond {
                        None => body,
                        Some(c) => {
                            let t = self.temp(ValTy::I32);
                            vec![
                                Inst::Set(t, c),
                                Inst::If {
                                    cond: Operand::Local(t),
                                    then: body,
                                    otherwise: chain,
                                },
                            ]
                        }
                    };
                }
                for i in chain {
                    self.emit(i);
                }
                outs.into_iter().map(Operand::Local).collect()
            }
            TK::If {
                cond,
                then,
                then_value,
                otherwise,
                else_value,
            } => {
                let c = self.expr(cond);
                let outs: Vec<Local> = flat(e.ty).into_iter().map(|t| self.temp(t)).collect();
                // Each branch is a block: a `defer` in it runs when the branch
                // ends, after the branch's value is worked out (call B).
                self.out.push(Vec::new());
                self.open_block();
                for s in then {
                    self.stmt(s);
                }
                let v = self.expr(then_value);
                for (o, x) in outs.iter().zip(v) {
                    self.emit(Inst::Set(*o, Expr::Op(x)));
                }
                self.close_block();
                let then_code = self.out.pop().expect("the branch");
                self.out.push(Vec::new());
                self.open_block();
                for s in otherwise {
                    self.stmt(s);
                }
                let v = self.expr(else_value);
                for (o, x) in outs.iter().zip(v) {
                    self.emit(Inst::Set(*o, Expr::Op(x)));
                }
                self.close_block();
                let else_code = self.out.pop().expect("the branch");
                self.emit(Inst::If {
                    cond: c[0].clone(),
                    then: then_code,
                    otherwise: else_code,
                });
                outs.into_iter().map(Operand::Local).collect()
            }
            TK::None => none_of(e.ty),
            TK::OptChain { value, local, then } => {
                let v = self.expr(value);
                let some = self.is_some(value.ty, &v);
                let v = self.unwrap_opt(value.ty, v);
                self.out.push(Vec::new());
                self.bind(*local, v);
                self.expr(then);
                let t = self.out.pop().expect("the branch");
                self.emit(Inst::If {
                    cond: some,
                    then: t,
                    otherwise: vec![],
                });
                vec![]
            }
            TK::EnumName(x) => {
                let v = self.expr(x);
                let Ty::Enum(en) = x.ty else {
                    return vec![Operand::I32(0), Operand::I32(0)];
                };
                let names = self
                    .names
                    .enums
                    .get(en as usize)
                    .map(|(_, cases)| cases.clone())
                    .unwrap_or_default();
                let (ptr, len) = (self.temp(ValTy::I32), self.temp(ValTy::I32));
                self.emit(Inst::Set(ptr, Expr::Op(Operand::I32(0))));
                self.emit(Inst::Set(len, Expr::Op(Operand::I32(0))));
                for (i, n) in names.iter().enumerate() {
                    let d = self.data(display_name(n).into_bytes());
                    let is = self.set(
                        ValTy::I32,
                        Expr::Bin(BinOp::Eq, ValTy::I32, v[0].clone(), Operand::I32(i as i32)),
                    );
                    self.emit(Inst::If {
                        cond: is,
                        then: vec![
                            Inst::Set(ptr, Expr::Op(Operand::Data(d))),
                            Inst::Set(len, Expr::Op(Operand::I32(display_name(n).len() as i32))),
                        ],
                        otherwise: vec![],
                    });
                }
                vec![Operand::Local(ptr), Operand::Local(len)]
            }
            TK::Interp(parts) => self.interp(parts),
            TK::Start {
                component,
                qualified,
                args,
                params,
                ..
            } => {
                // The start's frame: the arguments, as the function's parameters.
                let mut vals: Vec<(Ty, Vec<Local>)> = Vec::new();
                for (x, ty) in args.iter().zip(params) {
                    let v = self.expr(x);
                    let v = if *ty == Ty::Entity && x.ty == Ty::Player {
                        v[v.len().saturating_sub(2)..].to_vec()
                    } else {
                        v
                    };
                    let ls: Vec<Local> = flat(*ty).into_iter().map(|t| self.temp(t)).collect();
                    for (l, o) in ls.iter().zip(v) {
                        self.emit(Inst::Set(*l, Expr::Op(o)));
                    }
                    vals.push((*ty, ls));
                }
                let mut size = 16i32;
                let mut strings = Vec::new();
                for (ty, ls) in &vals {
                    let mut j = 0;
                    for piece in Self::shape(*ty) {
                        match piece {
                            Piece::Str => {
                                size += 10;
                                strings.push(ls[j + 1]);
                                j += 2;
                            }
                            _ => {
                                size += 10;
                                j += 1;
                            }
                        }
                    }
                }
                let total = self.temp(ValTy::I32);
                self.emit(Inst::Set(total, Expr::Op(Operand::I32(size))));
                for st in strings {
                    self.emit(Inst::Set(
                        total,
                        Expr::Bin(
                            BinOp::Add,
                            ValTy::I32,
                            Operand::Local(total),
                            Operand::Local(st),
                        ),
                    ));
                }
                let buf = self.temp(ValTy::I32);
                self.emit(Inst::Call {
                    callee: Callee::Func(crate::runtime::ALLOC.into()),
                    args: vec![Operand::Local(total), Operand::I32(8)],
                    results: vec![buf],
                });
                let p = self.temp(ValTy::I32);
                self.emit(Inst::Set(p, Expr::Op(Operand::Local(buf))));
                for (ty, ls) in &vals {
                    self.encode(*ty, ls, p);
                }
                let len = self.set(
                    ValTy::I32,
                    Expr::Bin(
                        BinOp::Sub,
                        ValTy::I32,
                        Operand::Local(p),
                        Operand::Local(buf),
                    ),
                );
                let id = self.temp(ValTy::I64);
                self.emit(Inst::Call {
                    callee: Callee::Func(SPAWN.into()),
                    args: vec![
                        Operand::I32(i32::from(*component)),
                        Operand::Local(SELF_ID),
                        Operand::I32(suspend::function_id(qualified) as i32),
                        Operand::I32(suspend::start_site_id(qualified) as i32),
                        Operand::I64(suspend::start_layout(params, self.names) as i64),
                        Operand::Local(buf),
                        len,
                    ],
                    results: vec![id],
                });
                vec![Operand::Local(id)]
            }
            TK::Wait(_) => {
                // Only a function that waits has waits; its statements reach them
                // through `stmt_sites`.
                self.emit(Inst::Trap);
                flat(e.ty).into_iter().map(zero_of).collect()
            }
            TK::Error => vec![],
        }
    }

    /// The amount type's name for a `Ty::Amount`: the guest names kinds by it.
    fn amount_name(&self, ty: Ty) -> String {
        match ty {
            Ty::Amount(a) => format!("#{a}"),
            _ => String::new(),
        }
    }

    /// A negative count to split or take is a fault [O7].
    fn negative_count(&mut self, n: Operand, at: TextRange) {
        let neg = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::LtS, ValTy::I64, n, Operand::I64(0)),
        );
        self.fault_if(
            neg,
            "an amount can't be split by a negative count".into(),
            at,
        );
    }

    /// Call a function of the mod: a function that can fail runs in a nested run,
    /// undone with the frames it changed when it fails [A1, A2]. `frames`: the call
    /// shares this run's frame table (a call on the same entity).
    fn call_fn(
        &mut self,
        callee: Callee,
        args: Vec<Operand>,
        ret: Ty,
        fails: Option<Ty>,
        frames: bool,
    ) -> Vec<Operand> {
        let results: Vec<Local> = flat_result(ret, fails)
            .into_iter()
            .map(|t| self.temp(t))
            .collect();
        if fails.is_none() {
            self.emit(Inst::Call {
                callee,
                args,
                results: results.clone(),
            });
            return results.into_iter().map(Operand::Local).collect();
        }
        let saved = self.temp(ValTy::I32);
        if frames {
            self.emit(Inst::Call {
                callee: Callee::Func(crate::SAVE_FRAMES.into()),
                args: vec![Operand::Local(CTX)],
                results: vec![saved],
            });
        }
        self.emit(Inst::RunBegin);
        self.emit(Inst::Call {
            callee,
            args,
            results: results.clone(),
        });
        let ok = self.set(
            ValTy::I32,
            Expr::Bin(
                BinOp::Eq,
                ValTy::I32,
                Operand::Local(results[0]),
                Operand::I32(-1),
            ),
        );
        self.emit(Inst::RunEnd { ok: ok.clone() });
        if frames {
            self.emit(Inst::If {
                cond: ok,
                then: vec![],
                otherwise: vec![Inst::Call {
                    callee: Callee::Func(crate::RESTORE_FRAMES.into()),
                    args: vec![Operand::Local(CTX), Operand::Local(saved)],
                    results: vec![],
                }],
            });
        }
        results.into_iter().map(Operand::Local).collect()
    }

    fn binary(&mut self, op: TB, a: &TE, b: &TE, at: TextRange) -> Vec<Operand> {
        match op {
            TB::And | TB::Or => {
                let out = self.temp(ValTy::I32);
                let av = self.expr(a);
                self.emit(Inst::Set(out, Expr::Op(av[0].clone())));
                self.out.push(Vec::new());
                let bv = self.expr(b);
                self.emit(Inst::Set(out, Expr::Op(bv[0].clone())));
                let right = self.out.pop().expect("the branch");
                let (then, otherwise) = if op == TB::And {
                    (right, vec![])
                } else {
                    (vec![], right)
                };
                self.emit(Inst::If {
                    cond: Operand::Local(out),
                    then,
                    otherwise,
                });
                vec![Operand::Local(out)]
            }
            _ if is_vec(a.ty) || is_vec(b.ty) => {
                let av = self.expr(a);
                let bv = self.expr(b);
                let o = match op {
                    TB::Add => BinOp::Add,
                    TB::Sub => BinOp::Sub,
                    TB::Mul => BinOp::Mul,
                    _ => BinOp::DivS,
                };
                let pick = |v: &[Operand], k: usize| -> Operand {
                    if v.len() == 3 {
                        v[k].clone()
                    } else {
                        v[0].clone()
                    }
                };
                (0..3)
                    .map(|k| {
                        self.set(
                            ValTy::F64,
                            Expr::Bin(o, ValTy::F64, pick(&av, k), pick(&bv, k)),
                        )
                    })
                    .collect()
            }
            _ => {
                let av = self.expr(a);
                let bv = self.expr(b);
                if av.is_empty() || bv.is_empty() {
                    return vec![];
                }
                let cmp = match op {
                    TB::Lt => Some(BinOp::LtS),
                    TB::Le => Some(BinOp::LeS),
                    TB::Gt => Some(BinOp::GtS),
                    TB::Ge => Some(BinOp::GeS),
                    TB::Eq => Some(BinOp::Eq),
                    TB::Ne => Some(BinOp::Ne),
                    _ => None,
                };
                if a.ty.is_floating() || b.ty.is_floating() {
                    // Floats and quantities: no overflow to check (they go to infinity).
                    let o = cmp.unwrap_or(match op {
                        TB::Add => BinOp::Add,
                        TB::Sub => BinOp::Sub,
                        TB::Mul => BinOp::Mul,
                        _ => BinOp::DivS,
                    });
                    let ty = if cmp.is_some() {
                        ValTy::I32
                    } else {
                        ValTy::F64
                    };
                    return vec![
                        self.set(ty, Expr::Bin(o, ValTy::F64, av[0].clone(), bv[0].clone())),
                    ];
                }
                match (op, a.ty) {
                    (TB::Add | TB::Sub | TB::Mul | TB::Div | TB::Rem, _) => {
                        vec![self.int_op(op, av[0].clone(), bv[0].clone(), at)]
                    }
                    (_, Ty::Str | Ty::Text) => {
                        let r = self.temp(ValTy::I32);
                        self.emit(Inst::Call {
                            callee: Callee::Func(crate::runtime::STR_EQ.into()),
                            args: vec![av[0].clone(), av[1].clone(), bv[0].clone(), bv[1].clone()],
                            results: vec![r],
                        });
                        if op == TB::Ne {
                            vec![self.set(
                                ValTy::I32,
                                Expr::Un(UnOp::Eqz, ValTy::I32, Operand::Local(r)),
                            )]
                        } else {
                            vec![Operand::Local(r)]
                        }
                    }
                    (_, Ty::Bool | Ty::Enum(_)) => vec![self.set(
                        ValTy::I32,
                        Expr::Bin(
                            cmp.expect("a comparison"),
                            ValTy::I32,
                            av[0].clone(),
                            bv[0].clone(),
                        ),
                    )],
                    _ => vec![self.set(
                        ValTy::I32,
                        Expr::Bin(
                            cmp.expect("a comparison"),
                            ValTy::I64,
                            av[0].clone(),
                            bv[0].clone(),
                        ),
                    )],
                }
            }
        }
    }
}

/// The most bytes [`Lw::postcard_out`] writes for a value of type `ty`.
fn postcard_size(ty: Ty) -> u32 {
    match ty {
        Ty::Struct(s) => s
            .fields
            .iter()
            .map(|(_, t)| postcard_size(*t))
            .sum::<u32>()
            .max(1),
        Ty::Host(h) if h.repr == Repr::Point => 24,
        Ty::Int => 10,
        Ty::Bool => 1,
        Ty::Enum(_) => 5,
        t if t.is_floating() => 8,
        // Whether it is there, then the value.
        Ty::Opt(t) => 1 + postcard_size(*t),
        // The case, then the widest case's values.
        Ty::Payload(p) => {
            5 + p
                .cases
                .iter()
                .map(|(_, fields)| fields.iter().map(|(_, t)| postcard_size(*t)).sum::<u32>())
                .max()
                .unwrap_or(0)
        }
        _ => 0,
    }
}

/// A place (`Vec3`): three floats.
fn is_vec(ty: Ty) -> bool {
    matches!(ty, Ty::Host(h) if h.repr == Repr::Point)
}

/// A case name as players read it: `red` is `Red`, `in_out` is `In out`.
pub fn display_name(case: &str) -> String {
    let words = case.replace('_', " ");
    let mut c = words.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// `spawn(component, owner, function, site, layout, locals, len) -> task`: the
/// host backend's entry that starts a task.
pub const SPAWN: &str = "patina.task.spawn";

/// The task runtime the host backend provides (module docs of [`crate::suspend`]).
pub mod task_rt {
    /// `() -> (site, locals_ptr)`: the frame being resumed, and move to the next.
    pub const NEXT_FRAME: &str = "patina.task.next_frame";
    /// `(function, site, layout, ptr, len)`: push this call's frame (innermost first).
    pub const PUSH_FRAME: &str = "patina.task.push_frame";
    /// `() -> i32`: the task is being cancelled.
    pub const CANCELLING: &str = "patina.task.cancelling";
    pub const SET_CANCELLING: &str = "patina.task.set_cancelling";
    /// `() -> i64`: the world's tick.
    pub const NOW: &str = "patina.task.now";
    /// `(seconds f64) -> i64`: a time in ticks.
    pub const TICKS: &str = "patina.task.ticks";
    /// `() -> (at i64, every i32)` and `(at, every)`: the wake being built.
    pub const WAKE_GET: &str = "patina.task.wake_get";
    pub const WAKE_SET: &str = "patina.task.wake_set";
    /// `()`: push the frames below this call again, as they were.
    pub const KEEP_INNER: &str = "patina.task.keep_inner";
}

impl Lw<'_> {
    fn running(&mut self) -> Operand {
        let rs = self.res.as_ref().expect("resumable").rs;
        self.set(
            ValTy::I32,
            Expr::Un(UnOp::Eqz, ValTy::I32, Operand::Local(rs)),
        )
    }

    /// `rs` is in `a..b`.
    fn resuming_in(&mut self, a: u32, b: u32) -> Operand {
        let rs = self.res.as_ref().expect("resumable").rs;
        let lo = self.set(
            ValTy::I32,
            Expr::Bin(
                BinOp::GeS,
                ValTy::I32,
                Operand::Local(rs),
                Operand::I32(a as i32),
            ),
        );
        let hi = self.set(
            ValTy::I32,
            Expr::Bin(
                BinOp::LtS,
                ValTy::I32,
                Operand::Local(rs),
                Operand::I32(b as i32),
            ),
        );
        self.set(ValTy::I32, Expr::Bin(BinOp::And, ValTy::I32, lo, hi))
    }

    /// The sites that stand in `range`, as numbers `a..b` (empty when none do).
    fn sites_in(&self, range: TextRange) -> (u32, u32) {
        self.res
            .as_ref()
            .map_or((0, 0), |r| r.analysis.sites_in(range))
    }

    /// The sites in a block's statements and its value, as numbers `a..b`.
    fn sites_in_block(&self, stmts: &[Stmt], value: Option<&TE>) -> (u32, u32) {
        let mut out = (0, 0);
        let ranges = stmts.iter().map(Stmt::range).chain(value.map(|v| v.range));
        for r in ranges {
            let (a, b) = self.sites_in(r);
            if a == b {
                continue;
            }
            out = if out.0 == out.1 {
                (a, b)
            } else {
                (out.0.min(a), out.1.max(b))
            };
        }
        out
    }

    /// The number of the site expression `e` is.
    fn site_at(&self, e: &TE) -> u32 {
        self.res
            .as_ref()
            .and_then(|r| r.analysis.site_at(e.range))
            .expect("a site lowering meets is one the analysis numbered")
    }

    /// Put values into a local's slots.
    fn bind(&mut self, local: LocalId, vals: Vec<Operand>) {
        let ls = self.slots[local.0 as usize].clone();
        for (l, v) in ls.into_iter().zip(vals) {
            self.emit(Inst::Set(l, Expr::Op(v)));
        }
    }

    /// Whether an optional value isn't `none`.
    fn is_some(&mut self, ty: Ty, v: &[Operand]) -> Operand {
        if let Ty::Opt(t) = ty
            && !t.has_niche()
        {
            return v.first().cloned().unwrap_or(Operand::I32(0));
        }
        let none = none_of(ty);
        match (v.first(), none.first()) {
            (Some(x), Some(Operand::I64(n))) => self.set(
                ValTy::I32,
                Expr::Bin(BinOp::Ne, ValTy::I64, x.clone(), Operand::I64(*n)),
            ),
            (Some(x), Some(Operand::I32(n))) => self.set(
                ValTy::I32,
                Expr::Bin(BinOp::Ne, ValTy::I32, x.clone(), Operand::I32(*n)),
            ),
            _ => Operand::I32(1),
        }
    }

    /// Before a `for` loop's first pass: every item is worked out once, in order
    /// (call A). A literal has no slot; it is read where it is used.
    fn for_items_first(&mut self, key: u32, items: &[TE]) {
        for (k, item) in items.iter().enumerate() {
            let Some((_, slots)) = self.for_items.get(&(key, k as u32)).cloned() else {
                continue;
            };
            let v = self.expr(item);
            for (l, x) in slots.into_iter().zip(v) {
                self.emit(Inst::Set(l, Expr::Op(x)));
            }
        }
    }

    /// The `for` loop's variable takes item `i`.
    fn for_item(&mut self, key: u32, local: LocalId, items: &[TE], i: Local) {
        for (k, item) in items.iter().enumerate() {
            let is = self.set(
                ValTy::I32,
                Expr::Bin(
                    BinOp::Eq,
                    ValTy::I64,
                    Operand::Local(i),
                    Operand::I64(k as i64),
                ),
            );
            self.out.push(Vec::new());
            let v = match self.for_items.get(&(key, k as u32)) {
                Some((_, slots)) => slots.iter().map(|l| Operand::Local(*l)).collect(),
                None => self.expr(item),
            };
            self.bind(local, v);
            let then = self.out.pop().expect("the item");
            self.emit(Inst::If {
                cond: is,
                then,
                otherwise: vec![],
            });
        }
    }

    fn open_block(&mut self) {
        self.defer_blocks.push(Vec::new());
    }

    /// The block ends: its reached `defer`s run, last first [H5].
    fn close_block(&mut self) {
        let defers = self.defer_blocks.pop().unwrap_or_default();
        for (d, body) in defers.into_iter().rev() {
            self.run_defer(d, &body);
        }
    }

    fn run_defer(&mut self, d: u32, body: &[Stmt]) {
        let flag = self.defer_flags[&d];
        self.out.push(Vec::new());
        self.emit(Inst::Set(flag, Expr::Op(Operand::I32(0))));
        self.plain += 1;
        // The body is a block of its own: a `defer` in it runs when it ends, and
        // nothing in it reaches the blocks around.
        let saved = std::mem::take(&mut self.defer_blocks);
        self.open_block();
        for s in body {
            self.stmt_plain(s);
        }
        self.close_block();
        self.defer_blocks = saved;
        self.plain -= 1;
        let then = self.out.pop().expect("the defer");
        self.emit(Inst::If {
            cond: Operand::Local(flag),
            then,
            otherwise: vec![],
        });
    }

    /// Every reached `defer` of every open block, innermost first: the body is
    /// leaving early (a cancel at a wait).
    fn run_all_defers(&mut self) {
        self.run_defers(0, self.defer_blocks.len());
    }

    /// The reached `defer`s of open blocks `from..to` (outermost is 0), innermost
    /// first.
    fn run_defers(&mut self, from: usize, to: usize) {
        let blocks = self.defer_blocks[from..to].to_vec();
        for b in blocks.iter().rev() {
            for (d, body) in b.iter().rev() {
                self.run_defer(*d, body);
            }
        }
    }

    /// `return vals`: the `defer`s run first; a resumable function says it returned.
    fn ret(&mut self, mut vals: Vec<Operand>) {
        // The values are computed before the defers run: copy them out.
        let mut kept = Vec::new();
        for v in vals.drain(..) {
            match v {
                Operand::Local(l) => {
                    let t = self.f.ty_of(l);
                    let c = self.temp(t);
                    self.emit(Inst::Set(c, Expr::Op(Operand::Local(l))));
                    kept.push(Operand::Local(c));
                }
                other => kept.push(other),
            }
        }
        // Leaving through `server { }` blocks: each ends after the defers of the
        // blocks inside it and before the defers of the blocks around it, which
        // are predicted code's own and run as such.
        let mut upto = self.defer_blocks.len();
        for mark in self.server_blocks.clone().into_iter().rev() {
            let mark = mark.min(upto);
            self.run_defers(mark, upto);
            self.emit(Inst::Call {
                callee: Callee::Func(SERVER_END.into()),
                args: vec![],
                results: vec![],
            });
            upto = mark;
        }
        self.run_defers(0, upto);
        if self.fails.is_some() {
            kept.insert(0, Operand::I32(-1));
        }
        if self.res.is_some() {
            kept.insert(0, Operand::I32(0));
        }
        self.emit(Inst::Return(kept));
    }

    /// Leave with status `status` (1: paused, 2: cancelled) and no values.
    fn leave(&mut self, status: i32) {
        let mut vals = vec![Operand::I32(status)];
        vals.extend(flat(self.ret).into_iter().map(zero_of));
        self.emit(Inst::Return(vals));
    }

    fn begin_resumable(&mut self, analysis: Analysis, mode: Local, fid: u32) {
        let rs = self.temp(ValTy::I32);
        self.emit(Inst::Set(rs, Expr::Op(Operand::I32(0))));
        let mut hidden = BTreeMap::new();
        for (key, place) in &self.for_slots {
            hidden.insert(Hidden::ForIndex(*key), *place);
        }
        for (key, flag) in &self.defer_flags {
            hidden.insert(Hidden::Defer(*key), *flag);
        }
        for s in &analysis.sites {
            for l in &s.live {
                if let Live::Hidden(h) = l
                    && !hidden.contains_key(h)
                    && !matches!(h, Hidden::ForItem(..))
                {
                    let t = match h {
                        Hidden::RaceEvery(_) => ValTy::I32,
                        _ => ValTy::I64,
                    };
                    let x = self.temp(t);
                    hidden.insert(*h, x);
                }
            }
        }
        self.res = Some(Res {
            analysis,
            rs,
            fid,
            hidden,
        });
        // Resuming: read this call's frame, put its values back, and go to its site.
        self.out.push(Vec::new());
        let r = self.temp(ValTy::I32);
        let ptr = self.temp(ValTy::I32);
        self.emit(Inst::Call {
            callee: Callee::Func(task_rt::NEXT_FRAME.into()),
            args: vec![],
            results: vec![r, ptr],
        });
        let p = self.temp(ValTy::I32);
        self.emit(Inst::Set(p, Expr::Op(Operand::Local(ptr))));
        // Whether the frame is one of this function's: its start, or a site.
        let known = self.temp(ValTy::I32);
        self.emit(Inst::Set(known, Expr::Op(Operand::I32(0))));
        // The start: the arguments.
        let start = suspend::start_site_id(&self.body.qualified);
        let is = self.set(
            ValTy::I32,
            Expr::Bin(
                BinOp::Eq,
                ValTy::I32,
                Operand::Local(r),
                Operand::I32(start as i32),
            ),
        );
        self.out.push(Vec::new());
        self.emit(Inst::Set(known, Expr::Op(Operand::I32(1))));
        {
            // A task cancelled before its first lines run never runs them (call
            // E): it has reached no `defer`, so there is nothing to unwind.
            let c = self.temp(ValTy::I32);
            self.emit(Inst::Call {
                callee: Callee::Func(task_rt::CANCELLING.into()),
                args: vec![],
                results: vec![c],
            });
            self.out.push(Vec::new());
            self.leave(2);
            let then = self.out.pop().expect("the cancel");
            self.emit(Inst::If {
                cond: Operand::Local(c),
                then,
                otherwise: vec![],
            });
        }
        let params: Vec<(Ty, Vec<Local>)> = self
            .body
            .params
            .iter()
            .map(|id| (self.body.local(*id).ty, self.slots[id.0 as usize].clone()))
            .collect();
        for (ty, ls) in &params {
            self.decode(*ty, ls, p);
        }
        let then = self.out.pop().expect("the start");
        self.emit(Inst::If {
            cond: is,
            then,
            otherwise: vec![],
        });
        let sites = self
            .res
            .as_ref()
            .map(|r| r.analysis.sites.clone())
            .unwrap_or_default();
        for (k, site) in sites.iter().enumerate() {
            let is = self.set(
                ValTy::I32,
                Expr::Bin(
                    BinOp::Eq,
                    ValTy::I32,
                    Operand::Local(r),
                    Operand::I32(site.id as i32),
                ),
            );
            self.out.push(Vec::new());
            self.emit(Inst::Set(known, Expr::Op(Operand::I32(1))));
            for l in &site.live {
                let (ty, ls) = self.live_slots(*l);
                self.decode(ty, &ls, p);
            }
            self.emit(Inst::Set(rs, Expr::Op(Operand::I32(k as i32 + 1))));
            let then = self.out.pop().expect("the site");
            self.emit(Inst::If {
                cond: is,
                then,
                otherwise: vec![],
            });
        }
        // A frame that is none of them: the engine handed over a place this code
        // never declared. The run fails; it never runs from the first line (call
        // C).
        let unknown = self.set(
            ValTy::I32,
            Expr::Un(UnOp::Eqz, ValTy::I32, Operand::Local(known)),
        );
        self.fault_if(
            unknown,
            format!(
                "a paused call of `{}` was resumed at a wait this code does not have",
                self.body.qualified
            ),
            self.body.header,
        );
        let resume = self.out.pop().expect("the resume");
        let m = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::Ne, ValTy::I32, Operand::Local(mode), Operand::I32(0)),
        );
        self.emit(Inst::If {
            cond: m,
            then: resume,
            otherwise: vec![],
        });
    }

    /// A live value's type and slots.
    fn live_slots(&self, l: Live) -> (Ty, Vec<Local>) {
        match l {
            Live::Local(id) => (self.body.local(id).ty, self.slots[id.0 as usize].clone()),
            Live::Hidden(Hidden::ForItem(key, k)) => self
                .for_items
                .get(&(key, k))
                .cloned()
                .unwrap_or((Ty::Unit, Vec::new())),
            Live::Hidden(h) => {
                let slot = self.res.as_ref().and_then(|r| r.hidden.get(&h).copied());
                let ty = match h {
                    Hidden::Defer(_) | Hidden::RaceEvery(_) => Ty::Bool,
                    _ => Ty::Int,
                };
                (ty, slot.into_iter().collect())
            }
        }
    }

    // ---- the frame codec: postcard, as state is [M4] ----

    /// Write flat values `vals` (from `*k`) of a value of type `ty` at `p` as
    /// postcard, advancing `p`: what the host and the value's own decoder in the
    /// guest read (`patina-manifold`'s cell codec, `decode_cells`, which this
    /// mirrors kind for kind). Plain values, places, structs of them, a `T?` as
    /// whether it is there and then its value, an enum with values as its case and
    /// that case's values. The checker keeps anything else out of a value handed
    /// over as bytes (P0427); if one arrives all the same, the run fails at `at`
    /// rather than hand over bytes whose reader would be one field off.
    fn postcard_out(&mut self, ty: Ty, vals: &[Operand], k: &mut usize, p: Local, at: TextRange) {
        let float = |s: &mut Self, v: Operand| {
            s.emit(Inst::Store {
                ty: MemTy::F64,
                addr: Operand::Local(p),
                offset: 0,
                value: v,
            });
            s.emit(Inst::Set(
                p,
                Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(p), Operand::I32(8)),
            ));
        };
        let byte = |s: &mut Self, v: Operand| {
            s.emit(Inst::Store {
                ty: MemTy::U8,
                addr: Operand::Local(p),
                offset: 0,
                value: v,
            });
            s.emit(Inst::Set(
                p,
                Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(p), Operand::I32(1)),
            ));
        };
        // A case or an enum's number: a plain varint.
        let number = |s: &mut Self, v: Operand| {
            let v64 = s.set(ValTy::I64, Expr::Un(UnOp::ExtendU, ValTy::I32, v));
            let next = s.temp(ValTy::I32);
            s.emit(Inst::Call {
                callee: Callee::Func(VARINT_WRITE.into()),
                args: vec![Operand::Local(p), v64],
                results: vec![next],
            });
            s.emit(Inst::Set(p, Expr::Op(Operand::Local(next))));
        };
        match ty {
            Ty::Struct(s) => {
                for (_, t) in &s.fields {
                    self.postcard_out(*t, vals, k, p, at);
                }
            }
            Ty::Host(h) if h.repr == Repr::Point => {
                for _ in 0..3 {
                    float(self, vals[*k].clone());
                    *k += 1;
                }
            }
            Ty::Int => {
                self.varint_out(p, vals[*k].clone(), false);
                *k += 1;
            }
            Ty::Bool => {
                byte(self, vals[*k].clone());
                *k += 1;
            }
            Ty::Enum(_) => {
                number(self, vals[*k].clone());
                *k += 1;
            }
            t if t.is_floating() => {
                float(self, vals[*k].clone());
                *k += 1;
            }
            Ty::Opt(t) => {
                let start = if t.has_niche() { *k } else { *k + 1 };
                let there = if t.has_niche() {
                    // There unless it holds the value its type never takes.
                    self.is_some(ty, &vals[*k..])
                } else {
                    vals[*k].clone()
                };
                byte(self, there.clone());
                let mut inner = start;
                self.out.push(Vec::new());
                self.postcard_out(*t, vals, &mut inner, p, at);
                let then = self.out.pop().expect("the value");
                self.emit(Inst::If {
                    cond: there,
                    then,
                    otherwise: vec![],
                });
                *k = start + flat(*t).len();
            }
            Ty::Payload(pl) => {
                let case = vals[*k].clone();
                *k += 1;
                number(self, case.clone());
                for (ci, (_, fields)) in pl.cases.iter().enumerate() {
                    let start = *k;
                    let width: usize = fields.iter().map(|(_, t)| flat(*t).len()).sum();
                    if width > 0 {
                        let is = self.set(
                            ValTy::I32,
                            Expr::Bin(BinOp::Eq, ValTy::I32, case.clone(), Operand::I32(ci as i32)),
                        );
                        let mut inner = start;
                        self.out.push(Vec::new());
                        for (_, t) in fields {
                            self.postcard_out(*t, vals, &mut inner, p, at);
                        }
                        let then = self.out.pop().expect("the case");
                        self.emit(Inst::If {
                            cond: is,
                            then,
                            otherwise: vec![],
                        });
                    }
                    *k = start + width;
                }
            }
            other => {
                let n = flat(other).len();
                if n > 0 {
                    self.fault_if(
                        Operand::I32(1),
                        "this value holds something the engine can't carry as plain values".into(),
                        at,
                    );
                }
                *k += n;
            }
        }
    }

    fn varint_out(&mut self, p: Local, v: Operand, signed32: bool) {
        let v64 = if signed32 {
            self.set(ValTy::I64, Expr::Un(UnOp::ExtendS, ValTy::I32, v))
        } else {
            v
        };
        // zigzag: (v << 1) ^ (v >> 63)
        let a = self.set(
            ValTy::I64,
            Expr::Bin(BinOp::Shl, ValTy::I64, v64.clone(), Operand::I64(1)),
        );
        let b = self.set(
            ValTy::I64,
            Expr::Bin(BinOp::ShrS, ValTy::I64, v64, Operand::I64(63)),
        );
        let z = self.set(ValTy::I64, Expr::Bin(BinOp::Xor, ValTy::I64, a, b));
        let next = self.temp(ValTy::I32);
        self.emit(Inst::Call {
            callee: Callee::Func(VARINT_WRITE.into()),
            args: vec![Operand::Local(p), z],
            results: vec![next],
        });
        self.emit(Inst::Set(p, Expr::Op(Operand::Local(next))));
    }

    fn varint_in(&mut self, p: Local) -> Operand {
        let (v, next) = (self.temp(ValTy::I64), self.temp(ValTy::I32));
        self.emit(Inst::Call {
            callee: Callee::Func(VARINT_READ.into()),
            args: vec![Operand::Local(p)],
            results: vec![v, next],
        });
        self.emit(Inst::Set(p, Expr::Op(Operand::Local(next))));
        // unzigzag: (u >> 1) ^ -(u & 1)
        let a = self.set(
            ValTy::I64,
            Expr::Bin(BinOp::ShrU, ValTy::I64, Operand::Local(v), Operand::I64(1)),
        );
        let b = self.set(
            ValTy::I64,
            Expr::Bin(BinOp::And, ValTy::I64, Operand::Local(v), Operand::I64(1)),
        );
        let nb = self.set(
            ValTy::I64,
            Expr::Bin(BinOp::Sub, ValTy::I64, Operand::I64(0), b),
        );
        self.set(ValTy::I64, Expr::Bin(BinOp::Xor, ValTy::I64, a, nb))
    }

    /// How a type's flat values cross a frame: varints, floats, strings.
    fn shape(ty: Ty) -> Vec<Piece> {
        match ty {
            Ty::Int | Ty::Task => vec![Piece::Long],
            Ty::Opt(t) if t.has_niche() => Self::shape(*t),
            Ty::Opt(t) => {
                let mut v = vec![Piece::Int];
                v.extend(Self::shape(*t));
                v
            }
            Ty::Bool | Ty::Enum(_) | Ty::Amount(_) => vec![Piece::Int],
            Ty::Float | Ty::Angle | Ty::Time | Ty::Distance | Ty::Speed => vec![Piece::Float],
            Ty::Struct(s) => s.fields.iter().flat_map(|(_, t)| Self::shape(*t)).collect(),
            Ty::Payload(p) => {
                let mut v = vec![Piece::Int];
                for (_, fields) in &p.cases {
                    for (_, t) in fields {
                        v.extend(Self::shape(*t));
                    }
                }
                v
            }
            Ty::Str | Ty::Text => vec![Piece::Str],
            Ty::Entity | Ty::Remote(_) => vec![Piece::Long, Piece::Long],
            Ty::Player => vec![Piece::Long; 5],
            Ty::Host(h) => match h.repr {
                Repr::Asset => vec![Piece::Str],
                Repr::Entity => vec![Piece::Long, Piece::Long],
                Repr::EntityName => vec![Piece::Long, Piece::Long, Piece::Str],
                Repr::Placed => vec![Piece::Long],
                Repr::Unit => vec![],
                Repr::Point => vec![Piece::Float; 3],
                Repr::Hit => vec![
                    Piece::Float,
                    Piece::Float,
                    Piece::Float,
                    Piece::Float,
                    Piece::Int,
                    Piece::Long,
                    Piece::Long,
                ],
            },
            _ => vec![],
        }
    }

    fn encode(&mut self, ty: Ty, ls: &[Local], p: Local) {
        let mut k = 0;
        for piece in Self::shape(ty) {
            match piece {
                Piece::Long => {
                    self.varint_out(p, Operand::Local(ls[k]), false);
                    k += 1;
                }
                Piece::Int => {
                    self.varint_out(p, Operand::Local(ls[k]), true);
                    k += 1;
                }
                Piece::Float => {
                    self.emit(Inst::Store {
                        ty: MemTy::F64,
                        addr: Operand::Local(p),
                        offset: 0,
                        value: Operand::Local(ls[k]),
                    });
                    self.emit(Inst::Set(
                        p,
                        Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(p), Operand::I32(8)),
                    ));
                    k += 1;
                }
                Piece::Str => {
                    let len64 = self.set(
                        ValTy::I64,
                        Expr::Un(UnOp::ExtendU, ValTy::I32, Operand::Local(ls[k + 1])),
                    );
                    let next = self.temp(ValTy::I32);
                    self.emit(Inst::Call {
                        callee: Callee::Func(VARINT_WRITE.into()),
                        args: vec![Operand::Local(p), len64],
                        results: vec![next],
                    });
                    self.emit(Inst::Copy {
                        dst: Operand::Local(next),
                        src: Operand::Local(ls[k]),
                        len: Operand::Local(ls[k + 1]),
                    });
                    self.emit(Inst::Set(
                        p,
                        Expr::Bin(
                            BinOp::Add,
                            ValTy::I32,
                            Operand::Local(next),
                            Operand::Local(ls[k + 1]),
                        ),
                    ));
                    k += 2;
                }
            }
        }
    }

    fn decode(&mut self, ty: Ty, ls: &[Local], p: Local) {
        let mut k = 0;
        for piece in Self::shape(ty) {
            match piece {
                Piece::Long => {
                    let v = self.varint_in(p);
                    self.emit(Inst::Set(ls[k], Expr::Op(v)));
                    k += 1;
                }
                Piece::Int => {
                    let v = self.varint_in(p);
                    self.emit(Inst::Set(ls[k], Expr::Un(UnOp::Wrap, ValTy::I64, v)));
                    k += 1;
                }
                Piece::Float => {
                    self.emit(Inst::Set(
                        ls[k],
                        Expr::Load {
                            ty: MemTy::F64,
                            addr: Operand::Local(p),
                            offset: 0,
                        },
                    ));
                    self.emit(Inst::Set(
                        p,
                        Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(p), Operand::I32(8)),
                    ));
                    k += 1;
                }
                Piece::Str => {
                    let n = self.varint_in(p);
                    let n32 = self.set(ValTy::I32, Expr::Un(UnOp::Wrap, ValTy::I64, n));
                    self.emit(Inst::Set(ls[k], Expr::Op(Operand::Local(p))));
                    self.emit(Inst::Set(ls[k + 1], Expr::Op(n32.clone())));
                    self.emit(Inst::Set(
                        p,
                        Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(p), n32),
                    ));
                    k += 2;
                }
            }
        }
    }

    /// Pause at site `k`: this call's live values into its frame, the frame pushed,
    /// and leave saying so. The wake was set by the caller of this.
    fn suspend_at(&mut self, k: u32) {
        let (fid, site) = {
            let r = self.res.as_ref().expect("resumable");
            let s = &r.analysis.sites[k as usize - 1];
            (r.fid, s.clone())
        };
        // Room: 10 bytes a varint, 8 a float, 10 and its bytes a string.
        let mut fixed = 0i32;
        let mut strings = Vec::new();
        let lives: Vec<(Ty, Vec<Local>)> = site.live.iter().map(|l| self.live_slots(*l)).collect();
        for (ty, ls) in &lives {
            let mut j = 0;
            for piece in Self::shape(*ty) {
                match piece {
                    Piece::Long | Piece::Int => {
                        fixed += 10;
                        j += 1;
                    }
                    Piece::Float => {
                        fixed += 8;
                        j += 1;
                    }
                    Piece::Str => {
                        fixed += 10;
                        strings.push(ls[j + 1]);
                        j += 2;
                    }
                }
            }
        }
        let size = self.temp(ValTy::I32);
        self.emit(Inst::Set(size, Expr::Op(Operand::I32(fixed.max(1)))));
        for s in strings {
            self.emit(Inst::Set(
                size,
                Expr::Bin(
                    BinOp::Add,
                    ValTy::I32,
                    Operand::Local(size),
                    Operand::Local(s),
                ),
            ));
        }
        let buf = self.temp(ValTy::I32);
        self.emit(Inst::Call {
            callee: Callee::Func(crate::runtime::ALLOC.into()),
            args: vec![Operand::Local(size), Operand::I32(8)],
            results: vec![buf],
        });
        let p = self.temp(ValTy::I32);
        self.emit(Inst::Set(p, Expr::Op(Operand::Local(buf))));
        for (ty, ls) in &lives {
            self.encode(*ty, ls, p);
        }
        let len = self.set(
            ValTy::I32,
            Expr::Bin(
                BinOp::Sub,
                ValTy::I32,
                Operand::Local(p),
                Operand::Local(buf),
            ),
        );
        self.emit(Inst::Call {
            callee: Callee::Func(task_rt::PUSH_FRAME.into()),
            args: vec![
                Operand::I32(fid as i32),
                Operand::I32(site.id as i32),
                Operand::I64(site.layout as i64),
                Operand::Local(buf),
                len,
            ],
            results: vec![],
        });
        self.leave(1);
    }

    /// At a resumed site: a cancelled task runs its `defer`s here and ends [H5].
    fn cancel_check(&mut self) {
        let c = self.temp(ValTy::I32);
        self.emit(Inst::Call {
            callee: Callee::Func(task_rt::CANCELLING.into()),
            args: vec![],
            results: vec![c],
        });
        self.out.push(Vec::new());
        self.run_all_defers();
        self.leave(2);
        let then = self.out.pop().expect("the cancel");
        self.emit(Inst::If {
            cond: Operand::Local(c),
            then,
            otherwise: vec![],
        });
    }

    fn rs_is(&mut self, k: u32) -> Operand {
        let rs = self.res.as_ref().expect("resumable").rs;
        self.set(
            ValTy::I32,
            Expr::Bin(
                BinOp::Eq,
                ValTy::I32,
                Operand::Local(rs),
                Operand::I32(k as i32),
            ),
        )
    }

    fn clear_rs(&mut self) {
        let rs = self.res.as_ref().expect("resumable").rs;
        self.emit(Inst::Set(rs, Expr::Op(Operand::I32(0))));
    }

    fn now(&mut self) -> Operand {
        let t = self.temp(ValTy::I64);
        self.emit(Inst::Call {
            callee: Callee::Func(task_rt::NOW.into()),
            args: vec![],
            results: vec![t],
        });
        Operand::Local(t)
    }

    /// The tick a time from now is due.
    fn due_in(&mut self, secs: Operand) -> Operand {
        let n = self.now();
        let t = self.temp(ValTy::I64);
        self.emit(Inst::Call {
            callee: Callee::Func(task_rt::TICKS.into()),
            args: vec![secs],
            results: vec![t],
        });
        self.set(
            ValTy::I64,
            Expr::Bin(BinOp::Add, ValTy::I64, n, Operand::Local(t)),
        )
    }

    fn wake_set(&mut self, at: Operand, every: Operand) {
        self.emit(Inst::Call {
            callee: Callee::Func(task_rt::WAKE_SET.into()),
            args: vec![at, every],
            results: vec![],
        });
    }

    /// A statement holding sites.
    fn stmt_sites(&mut self, s: &Stmt) {
        // A predicted handler never waits: its `server { }` holds no sites.
        if let Stmt::Server { .. } = s {
            return self.stmt_plain(s);
        }
        let p = self.pos(s.range());
        self.emit(Inst::Pos(p));
        match s {
            Stmt::Server { .. } => {}
            Stmt::Let { local, init, .. } => {
                let v = self.site_expr(init);
                self.bind(*local, v);
            }
            Stmt::Assign {
                place, op, value, ..
            } => {
                // The place is read once the call or wait has come back.
                let v = self.site_expr(value);
                let new = self.assigned(*place, *op, value, v);
                self.write_place(*place, new);
            }
            Stmt::Expr(e) => {
                self.site_expr(e);
            }
            Stmt::Return { value, .. } => {
                let v = match value {
                    Some(v) => self.site_expr(v),
                    None => vec![],
                };
                self.ret(v);
            }
            Stmt::If {
                cond,
                then,
                otherwise,
                ..
            } => {
                let (a, b) = self.sites_in_block(then, None);
                let c = self.temp(ValTy::I32);
                let running = self.running();
                self.out.push(Vec::new());
                self.plain += 1;
                let x = self.expr(cond);
                self.plain -= 1;
                self.emit(Inst::Set(c, Expr::Op(x[0].clone())));
                let when_running = self.out.pop().expect("the condition");
                self.out.push(Vec::new());
                let into = self.resuming_in(a, b);
                self.emit(Inst::Set(c, Expr::Op(into)));
                let when_resuming = self.out.pop().expect("the resume");
                self.emit(Inst::If {
                    cond: running,
                    then: when_running,
                    otherwise: when_resuming,
                });
                let then = self.block(then);
                let otherwise = self.block(otherwise);
                self.emit(Inst::If {
                    cond: Operand::Local(c),
                    then,
                    otherwise,
                });
            }
            Stmt::IfLet {
                local,
                value,
                with,
                then,
                otherwise,
                ..
            } => {
                let (a, b) = self.sites_in_block(then, None);
                let c = self.temp(ValTy::I32);
                let running = self.running();
                self.out.push(Vec::new());
                self.plain += 1;
                let v = self.expr(value);
                let (some, inner) = self.let_some(value.ty, v, with);
                self.emit(Inst::Set(c, Expr::Op(some)));
                self.bind(*local, inner);
                self.plain -= 1;
                let when_running = self.out.pop().expect("the value");
                self.out.push(Vec::new());
                let into = self.resuming_in(a, b);
                self.emit(Inst::Set(c, Expr::Op(into)));
                let when_resuming = self.out.pop().expect("the resume");
                self.emit(Inst::If {
                    cond: running,
                    then: when_running,
                    otherwise: when_resuming,
                });
                let then = self.block(then);
                let otherwise = self.block(otherwise);
                self.emit(Inst::If {
                    cond: Operand::Local(c),
                    then,
                    otherwise,
                });
            }
            Stmt::While { cond, body, .. } => {
                self.out.push(Vec::new());
                let running = self.running();
                self.out.push(Vec::new());
                self.plain += 1;
                let c = self.expr(cond);
                self.plain -= 1;
                let stop = self.set(ValTy::I32, Expr::Un(UnOp::Eqz, ValTy::I32, c[0].clone()));
                // In the `if`: 0 is the if, 1 the loop, 2 the block around it.
                self.emit(Inst::BrIf(stop, 2));
                let check = self.out.pop().expect("the check");
                self.emit(Inst::If {
                    cond: running,
                    then: check,
                    otherwise: vec![],
                });
                let b = self.block(body);
                for i in b {
                    self.emit(i);
                }
                self.emit(Inst::Br(0));
                let l = self.out.pop().expect("the loop");
                self.emit(Inst::Block(vec![Inst::Loop(l)]));
            }
            Stmt::For {
                local,
                items,
                body,
                range,
            } => {
                let i = self.for_slots[&range.start];
                let running = self.running();
                // Reaching the loop: its place, and its items. A resume inside the
                // loop has both from the frame.
                self.out.push(Vec::new());
                self.emit(Inst::Set(i, Expr::Op(Operand::I64(0))));
                self.plain += 1;
                self.for_items_first(range.start, items);
                self.plain -= 1;
                let reached = self.out.pop().expect("the loop's start");
                self.emit(Inst::If {
                    cond: running,
                    then: reached,
                    otherwise: vec![],
                });
                self.out.push(Vec::new());
                let running = self.running();
                self.out.push(Vec::new());
                let done = self.set(
                    ValTy::I32,
                    Expr::Bin(
                        BinOp::GeS,
                        ValTy::I64,
                        Operand::Local(i),
                        Operand::I64(items.len() as i64),
                    ),
                );
                self.emit(Inst::BrIf(done, 2));
                self.plain += 1;
                self.for_item(range.start, *local, items, i);
                self.plain -= 1;
                let check = self.out.pop().expect("the check");
                self.emit(Inst::If {
                    cond: running,
                    then: check,
                    otherwise: vec![],
                });
                let b = self.block(body);
                for x in b {
                    self.emit(x);
                }
                self.emit(Inst::Set(
                    i,
                    Expr::Bin(BinOp::Add, ValTy::I64, Operand::Local(i), Operand::I64(1)),
                ));
                self.emit(Inst::Br(0));
                let l = self.out.pop().expect("the loop");
                self.emit(Inst::Block(vec![Inst::Loop(l)]));
            }
            Stmt::Defer { .. } | Stmt::Emit { .. } | Stmt::Fail { .. } => self.stmt_plain(s),
        }
    }

    /// An expression at a statement's top that holds sites: a wait, a call that
    /// waits, a `match` whose arms wait.
    fn site_expr(&mut self, e: &TE) -> Vec<Operand> {
        match &e.kind {
            TK::Wait(w) => match &w.kind {
                WaitKind::Time(x) => {
                    let k = self.site_at(e);
                    let is = self.rs_is(k);
                    self.out.push(Vec::new());
                    self.clear_rs();
                    self.cancel_check();
                    let resumed = self.out.pop().expect("the resume");
                    self.out.push(Vec::new());
                    self.plain += 1;
                    let secs = self.expr(x);
                    self.plain -= 1;
                    let due = self.due_in(secs[0].clone());
                    self.wake_set(due, Operand::I32(0));
                    self.suspend_at(k);
                    let pause = self.out.pop().expect("the pause");
                    self.emit(Inst::If {
                        cond: is,
                        then: resumed,
                        otherwise: pause,
                    });
                    vec![]
                }
                WaitKind::Until(x) => {
                    let k = self.site_at(e);
                    // block { loop { if rs == k { rs = 0; cancel? } else { if c leave; pause } again } }
                    self.out.push(Vec::new());
                    let is = self.rs_is(k);
                    self.out.push(Vec::new());
                    self.clear_rs();
                    self.cancel_check();
                    let resumed = self.out.pop().expect("the resume");
                    self.out.push(Vec::new());
                    self.plain += 1;
                    let c = self.expr(x);
                    self.plain -= 1;
                    self.emit(Inst::BrIf(c[0].clone(), 2));
                    self.wake_set(Operand::I64(-1), Operand::I32(1));
                    self.suspend_at(k);
                    let pause = self.out.pop().expect("the pause");
                    self.emit(Inst::If {
                        cond: is,
                        then: resumed,
                        otherwise: pause,
                    });
                    self.emit(Inst::Br(0));
                    let l = self.out.pop().expect("the loop");
                    self.emit(Inst::Block(vec![Inst::Loop(l)]));
                    vec![]
                }
                WaitKind::First(arms) => self.race(e, arms),
            },
            TK::Call {
                qualified,
                args,
                waits: Some(_),
                ..
            } => {
                let k = self.site_at(e);
                let mut flat_args = vec![
                    Operand::Local(CTX),
                    Operand::Local(SELF_HANDLE),
                    Operand::Local(SELF_ID),
                ];
                let mut arg_locals = Vec::new();
                for a in args {
                    for t in flat(a.ty) {
                        let l = self.temp(t);
                        self.emit(Inst::Set(l, Expr::Op(zero_of(t))));
                        arg_locals.push(l);
                    }
                }
                let m = self.temp(ValTy::I32);
                let is = self.rs_is(k);
                self.out.push(Vec::new());
                self.plain += 1;
                let mut vals = Vec::new();
                for a in args {
                    vals.extend(self.expr(a));
                }
                self.plain -= 1;
                for (l, v) in arg_locals.iter().zip(vals) {
                    self.emit(Inst::Set(*l, Expr::Op(v)));
                }
                self.emit(Inst::Set(m, Expr::Op(Operand::I32(0))));
                let fresh = self.out.pop().expect("the arguments");
                self.emit(Inst::If {
                    cond: is,
                    then: vec![Inst::Set(m, Expr::Op(Operand::I32(1)))],
                    otherwise: fresh,
                });
                flat_args.extend(arg_locals.iter().map(|l| Operand::Local(*l)));
                flat_args.push(Operand::Local(m));
                let mut results = vec![self.temp(ValTy::I32)];
                for t in flat(e.ty) {
                    results.push(self.temp(t));
                }
                self.emit(Inst::Call {
                    callee: Callee::Func(qualified.clone()),
                    args: flat_args,
                    results: results.clone(),
                });
                self.clear_rs();
                self.after_call(k, results[0]);
                results[1..].iter().map(|l| Operand::Local(*l)).collect()
            }
            TK::Match { scrutinee, arms } => {
                let outs: Vec<Local> = flat(e.ty).into_iter().map(|t| self.temp(t)).collect();
                let running = self.running();
                let sel = self.temp(ValTy::I32);
                self.out.push(Vec::new());
                self.plain += 1;
                let v = self.expr(scrutinee);
                self.plain -= 1;
                self.emit(Inst::Set(sel, Expr::Op(v[0].clone())));
                // The success arm's name takes the call's value now; after a
                // resume inside the arm the frame gives it back.
                for arm in arms {
                    if let Pat::Ok(Some(id)) = &arm.pat {
                        self.bind(*id, v[1..].to_vec());
                    }
                }
                let when_running = self.out.pop().expect("the scrutinee");
                // Resuming: the arm whose sites hold the one resumed.
                self.out.push(Vec::new());
                for arm in arms {
                    let (a, b) = self.sites_in_block(&arm.stmts, arm.value.as_ref());
                    let into = self.resuming_in(a, b);
                    // What `sel` would have been for this arm to run: its case, the
                    // status of a success, or what no case is (`else`).
                    let case = match arm.pat {
                        Pat::Case(c) => i32::from(c),
                        Pat::Ok(_) => -1,
                        Pat::Else => -2,
                    };
                    self.emit(Inst::If {
                        cond: into,
                        then: vec![Inst::Set(sel, Expr::Op(Operand::I32(case)))],
                        otherwise: vec![],
                    });
                }
                let when_resuming = self.out.pop().expect("the resume");
                self.emit(Inst::If {
                    cond: running,
                    then: when_running,
                    otherwise: when_resuming,
                });
                let mut chain: Vec<Inst> = Vec::new();
                // Lower the arms in order (their sites are numbered in order), then
                // chain them from the last.
                let mut bodies = Vec::new();
                for arm in arms {
                    self.out.push(Vec::new());
                    self.open_block();
                    for st in &arm.stmts {
                        self.stmt(st);
                    }
                    if let Some(val) = &arm.value {
                        let x = self.site_or_plain(val);
                        for (o, x) in outs.iter().zip(x) {
                            self.emit(Inst::Set(*o, Expr::Op(x)));
                        }
                    }
                    self.close_block();
                    bodies.push(self.out.pop().expect("the arm"));
                }
                for (arm, body) in arms.iter().zip(bodies).rev() {
                    let want = match arm.pat {
                        Pat::Case(c) => Some(i32::from(c)),
                        Pat::Ok(_) => Some(-1),
                        Pat::Else => None,
                    };
                    chain = match want {
                        Some(c) => {
                            let t = self.temp(ValTy::I32);
                            vec![
                                Inst::Set(
                                    t,
                                    Expr::Bin(
                                        BinOp::Eq,
                                        ValTy::I32,
                                        Operand::Local(sel),
                                        Operand::I32(c),
                                    ),
                                ),
                                Inst::If {
                                    cond: Operand::Local(t),
                                    then: body,
                                    otherwise: chain,
                                },
                            ]
                        }
                        None => body,
                    };
                }
                for i in chain {
                    self.emit(i);
                }
                outs.into_iter().map(Operand::Local).collect()
            }
            _ => self.expr(e),
        }
    }

    fn site_or_plain(&mut self, e: &TE) -> Vec<Operand> {
        let (a, b) = self.sites_in(e.range);
        if a != b {
            self.site_expr(e)
        } else {
            let running = self.running();
            let outs: Vec<Local> = flat(e.ty).into_iter().map(|t| self.temp(t)).collect();
            self.out.push(Vec::new());
            self.plain += 1;
            let v = self.expr(e);
            self.plain -= 1;
            for (o, x) in outs.iter().zip(v) {
                self.emit(Inst::Set(*o, Expr::Op(x)));
            }
            let then = self.out.pop().expect("the value");
            self.emit(Inst::If {
                cond: running,
                then,
                otherwise: vec![],
            });
            outs.into_iter().map(Operand::Local).collect()
        }
    }

    /// After a call that may have paused at site `k`: pause too (keeping this
    /// call's frame), or end with it when it was cancelled.
    fn after_call(&mut self, k: u32, status: Local) {
        let paused = self.set(
            ValTy::I32,
            Expr::Bin(
                BinOp::Eq,
                ValTy::I32,
                Operand::Local(status),
                Operand::I32(1),
            ),
        );
        self.out.push(Vec::new());
        self.suspend_at(k);
        let then = self.out.pop().expect("the pause");
        self.emit(Inst::If {
            cond: paused,
            then,
            otherwise: vec![],
        });
        let cancelled = self.set(
            ValTy::I32,
            Expr::Bin(
                BinOp::Eq,
                ValTy::I32,
                Operand::Local(status),
                Operand::I32(2),
            ),
        );
        self.out.push(Vec::new());
        self.run_all_defers();
        self.leave(2);
        let then = self.out.pop().expect("the cancel");
        self.emit(Inst::If {
            cond: cancelled,
            then,
            otherwise: vec![],
        });
    }

    /// Which arm of a race other than its call has happened, the first written one
    /// winning: a time arm whose tick has come, an `until` arm whose condition
    /// holds. Sets `win` when none has won yet.
    fn race_check(
        &mut self,
        arms: &[patina_sema::thir::RaceArm],
        key: u32,
        win: Local,
        now: Operand,
    ) {
        self.plain += 1;
        for (i, a) in arms.iter().enumerate() {
            let free = self.set(
                ValTy::I32,
                Expr::Bin(BinOp::LtS, ValTy::I32, Operand::Local(win), Operand::I32(0)),
            );
            self.out.push(Vec::new());
            match &a.trigger {
                Trigger::Time(_) => {
                    let due = self
                        .res
                        .as_ref()
                        .and_then(|r| r.hidden.get(&Hidden::RaceDue(key, i as u32)).copied());
                    if let Some(d) = due {
                        let due = self.set(
                            ValTy::I32,
                            Expr::Bin(BinOp::GeS, ValTy::I64, now.clone(), Operand::Local(d)),
                        );
                        self.emit(Inst::If {
                            cond: due,
                            then: vec![Inst::Set(win, Expr::Op(Operand::I32(i as i32)))],
                            otherwise: vec![],
                        });
                    }
                }
                Trigger::Until(c) => {
                    let x = self.expr(c);
                    self.emit(Inst::If {
                        cond: x[0].clone(),
                        then: vec![Inst::Set(win, Expr::Op(Operand::I32(i as i32)))],
                        otherwise: vec![],
                    });
                }
                Trigger::Call(_) => {}
            }
            let then = self.out.pop().expect("the arm check");
            self.emit(Inst::If {
                cond: free,
                then,
                otherwise: vec![],
            });
        }
        self.plain -= 1;
    }

    /// `wait first { … }`: the first arm to happen wins; a losing call is
    /// cancelled, so its `defer`s run [O4]. A call has happened only when it
    /// returns, so time and `until` arms are checked before the call, at the start
    /// as at each resume: an arm that already holds when the race starts wins
    /// before the call's first line runs, and costs no tick. Among arms that have
    /// happened, the first written wins.
    fn race(&mut self, e: &TE, arms: &[patina_sema::thir::RaceArm]) -> Vec<Operand> {
        let k = self.site_at(e);
        // The race's own values are named by the race, as the analysis names them.
        let key = e.range.start;
        let outs: Vec<Local> = flat(e.ty).into_iter().map(|t| self.temp(t)).collect();
        let win = self.temp(ValTy::I32);
        self.emit(Inst::Set(win, Expr::Op(Operand::I32(-1))));
        // The sites in each arm's body, and in all of them.
        let arm_sites: Vec<(u32, u32)> = arms
            .iter()
            .map(|a| self.sites_in_block(&a.stmts, a.value.as_ref()))
            .collect();
        let bodies_sites =
            arm_sites
                .iter()
                .filter(|(a, b)| a != b)
                .fold((0, 0), |all: (u32, u32), (a, b)| {
                    if all.0 == all.1 {
                        (*a, *b)
                    } else {
                        (all.0.min(*a), all.1.max(*b))
                    }
                });
        let hidden = |s: &Self, h: Hidden| s.res.as_ref().and_then(|r| r.hidden.get(&h).copied());
        let call_arm = arms
            .iter()
            .position(|a| matches!(a.trigger, Trigger::Call(_)));
        let (at, every) = (
            hidden(self, Hidden::RaceAt(key)),
            hidden(self, Hidden::RaceEvery(key)),
        );
        let call_results: Vec<Local> = match call_arm.map(|i| &arms[i].trigger) {
            Some(Trigger::Call(c)) => {
                let mut r = vec![self.temp(ValTy::I32)];
                for t in flat(c.ty) {
                    r.push(self.temp(t));
                }
                r
            }
            _ => vec![],
        };
        // Call the racing function: mode 0 with its arguments, or 1 to resume it.
        let call = |s: &mut Self, mode: i32, args: Vec<Operand>| {
            if let Some(Trigger::Call(c)) = call_arm.map(|i| &arms[i].trigger)
                && let TK::Call { qualified, .. } = &c.kind
            {
                let mut a = vec![
                    Operand::Local(CTX),
                    Operand::Local(SELF_HANDLE),
                    Operand::Local(SELF_ID),
                ];
                a.extend(args);
                a.push(Operand::I32(mode));
                s.emit(Inst::Call {
                    callee: Callee::Func(qualified.clone()),
                    args: a,
                    results: call_results.clone(),
                });
            }
        };
        let call_arg_tys: Vec<ValTy> = match call_arm.map(|i| &arms[i].trigger) {
            Some(Trigger::Call(c)) => match &c.kind {
                TK::Call { args, .. } => args.iter().flat_map(|a| flat(a.ty)).collect(),
                _ => vec![],
            },
            _ => vec![],
        };
        // The racing call's own wake, kept to know when it is due.
        let keep_wake = |s: &mut Self| {
            if let (Some(at), Some(every)) = (at, every) {
                let (a, ev) = (s.temp(ValTy::I64), s.temp(ValTy::I32));
                s.emit(Inst::Call {
                    callee: Callee::Func(task_rt::WAKE_GET.into()),
                    args: vec![],
                    results: vec![a, ev],
                });
                s.emit(Inst::Set(at, Expr::Op(Operand::Local(a))));
                s.emit(Inst::Set(every, Expr::Op(Operand::Local(ev))));
            }
        };
        // The wake for the whole race: the earliest time arm, the call's, and every
        // tick if an `until` arm is waiting.
        let set_wake = |s: &mut Self| {
            let w = s.temp(ValTy::I64);
            s.emit(Inst::Set(w, Expr::Op(Operand::I64(-1))));
            let ev = s.temp(ValTy::I32);
            let untils = arms.iter().any(|a| matches!(a.trigger, Trigger::Until(_)));
            s.emit(Inst::Set(ev, Expr::Op(Operand::I32(i32::from(untils)))));
            let mut candidates = Vec::new();
            for (i, a) in arms.iter().enumerate() {
                if let Trigger::Time(_) = a.trigger
                    && let Some(d) = hidden(s, Hidden::RaceDue(key, i as u32))
                {
                    candidates.push(d);
                }
            }
            if let Some(at) = at {
                candidates.push(at);
            }
            for c in candidates {
                // w = min over the ones that are set (>= 0)
                let set = s.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::GeS, ValTy::I64, Operand::Local(c), Operand::I64(0)),
                );
                let none = s.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::LtS, ValTy::I64, Operand::Local(w), Operand::I64(0)),
                );
                let less = s.set(
                    ValTy::I32,
                    Expr::Bin(BinOp::LtS, ValTy::I64, Operand::Local(c), Operand::Local(w)),
                );
                let better = s.set(ValTy::I32, Expr::Bin(BinOp::Or, ValTy::I32, none, less));
                let take = s.set(ValTy::I32, Expr::Bin(BinOp::And, ValTy::I32, set, better));
                s.emit(Inst::If {
                    cond: take,
                    then: vec![Inst::Set(w, Expr::Op(Operand::Local(c)))],
                    otherwise: vec![],
                });
            }
            if let Some(every) = every {
                s.emit(Inst::Set(
                    ev,
                    Expr::Bin(
                        BinOp::Or,
                        ValTy::I32,
                        Operand::Local(ev),
                        Operand::Local(every),
                    ),
                ));
            }
            s.wake_set(Operand::Local(w), Operand::Local(ev));
        };

        let in_body = self.resuming_in(bodies_sites.0, bodies_sites.1);
        // Resuming inside an arm's body: that arm won earlier.
        self.out.push(Vec::new());
        for (i, (a, b)) in arm_sites.iter().enumerate() {
            let into = self.resuming_in(*a, *b);
            self.emit(Inst::If {
                cond: into,
                then: vec![Inst::Set(win, Expr::Op(Operand::I32(i as i32)))],
                otherwise: vec![],
            });
        }
        let pick = self.out.pop().expect("the pick");

        // The race itself.
        self.out.push(Vec::new());
        let is = self.rs_is(k);
        // -- resumed at the race --
        self.out.push(Vec::new());
        self.clear_rs();
        {
            // Cancelled: a racing call unwinds first, then this call's defers.
            let c = self.temp(ValTy::I32);
            self.emit(Inst::Call {
                callee: Callee::Func(task_rt::CANCELLING.into()),
                args: vec![],
                results: vec![c],
            });
            self.out.push(Vec::new());
            if call_arm.is_some() {
                let zeros: Vec<Operand> = call_arg_tys.iter().map(|t| zero_of(*t)).collect();
                call(self, 1, zeros);
            }
            self.run_all_defers();
            self.leave(2);
            let then = self.out.pop().expect("the cancel");
            self.emit(Inst::If {
                cond: Operand::Local(c),
                then,
                otherwise: vec![],
            });
        }
        let now = self.now();
        self.race_check(arms, key, win, now.clone());
        if let (Some(ci), Some(at), Some(every)) = (call_arm, at, every) {
            let free = self.set(
                ValTy::I32,
                Expr::Bin(BinOp::LtS, ValTy::I32, Operand::Local(win), Operand::I32(0)),
            );
            // Another arm won: the call is cancelled where it waits.
            self.out.push(Vec::new());
            self.emit(Inst::Call {
                callee: Callee::Func(task_rt::SET_CANCELLING.into()),
                args: vec![Operand::I32(1)],
                results: vec![],
            });
            let zeros: Vec<Operand> = call_arg_tys.iter().map(|t| zero_of(*t)).collect();
            call(self, 1, zeros.clone());
            self.emit(Inst::Call {
                callee: Callee::Func(task_rt::SET_CANCELLING.into()),
                args: vec![Operand::I32(0)],
                results: vec![],
            });
            let lost = self.out.pop().expect("the loss");
            // Nothing else won: resume the call if its wait is due, else keep it.
            self.out.push(Vec::new());
            let due_set = self.set(
                ValTy::I32,
                Expr::Bin(BinOp::GeS, ValTy::I64, Operand::Local(at), Operand::I64(0)),
            );
            let due_now = self.set(
                ValTy::I32,
                Expr::Bin(BinOp::GeS, ValTy::I64, now.clone(), Operand::Local(at)),
            );
            let timed = self.set(
                ValTy::I32,
                Expr::Bin(BinOp::And, ValTy::I32, due_set, due_now),
            );
            let due = self.set(
                ValTy::I32,
                Expr::Bin(BinOp::Or, ValTy::I32, timed, Operand::Local(every)),
            );
            self.out.push(Vec::new());
            call(self, 1, zeros);
            let returned = self.set(
                ValTy::I32,
                Expr::Un(UnOp::Eqz, ValTy::I32, Operand::Local(call_results[0])),
            );
            let mut keep = Vec::new();
            for (o, r) in outs.iter().zip(&call_results[1..]) {
                keep.push(Inst::Set(*o, Expr::Op(Operand::Local(*r))));
            }
            keep.push(Inst::Set(win, Expr::Op(Operand::I32(ci as i32))));
            self.out.push(Vec::new());
            keep_wake(self);
            let rewait = self.out.pop().expect("the wake");
            self.emit(Inst::If {
                cond: returned,
                then: if arms[ci].value.is_some() {
                    vec![Inst::Set(win, Expr::Op(Operand::I32(ci as i32)))]
                } else {
                    keep
                },
                otherwise: rewait,
            });
            let resume_call = self.out.pop().expect("the resume");
            self.emit(Inst::If {
                cond: due,
                then: resume_call,
                otherwise: vec![Inst::Call {
                    callee: Callee::Func(task_rt::KEEP_INNER.into()),
                    args: vec![],
                    results: vec![],
                }],
            });
            let waiting = self.out.pop().expect("the call");
            self.emit(Inst::If {
                cond: free,
                then: waiting,
                otherwise: lost,
            });
        }
        // Still nobody: wait again.
        let none_won = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::LtS, ValTy::I32, Operand::Local(win), Operand::I32(0)),
        );
        self.out.push(Vec::new());
        set_wake(self);
        self.suspend_at(k);
        let again = self.out.pop().expect("the wait");
        self.emit(Inst::If {
            cond: none_won,
            then: again,
            otherwise: vec![],
        });
        let resumed = self.out.pop().expect("the resumed race");

        // -- a fresh race --
        self.out.push(Vec::new());
        self.plain += 1;
        for (i, a) in arms.iter().enumerate() {
            if let Trigger::Time(x) = &a.trigger
                && let Some(d) = hidden(self, Hidden::RaceDue(key, i as u32))
            {
                let secs = self.expr(x);
                let due = self.due_in(secs[0].clone());
                self.emit(Inst::Set(d, Expr::Op(due)));
            }
        }
        self.plain -= 1;
        // An arm that holds already wins now; the call is not started.
        let now = self.now();
        self.race_check(arms, key, win, now);
        if let Some(ci) = call_arm {
            let free = self.set(
                ValTy::I32,
                Expr::Bin(BinOp::LtS, ValTy::I32, Operand::Local(win), Operand::I32(0)),
            );
            self.out.push(Vec::new());
            self.plain += 1;
            let mut call_args = Vec::new();
            if let Some(Trigger::Call(c)) = call_arm.map(|i| &arms[i].trigger)
                && let TK::Call { args, .. } = &c.kind
            {
                for a in args {
                    call_args.extend(self.expr(a));
                }
            }
            self.plain -= 1;
            call(self, 0, call_args);
            let returned = self.set(
                ValTy::I32,
                Expr::Un(UnOp::Eqz, ValTy::I32, Operand::Local(call_results[0])),
            );
            let mut keep = Vec::new();
            for (o, r) in outs.iter().zip(&call_results[1..]) {
                keep.push(Inst::Set(*o, Expr::Op(Operand::Local(*r))));
            }
            keep.push(Inst::Set(win, Expr::Op(Operand::I32(ci as i32))));
            self.out.push(Vec::new());
            keep_wake(self);
            let rewait = self.out.pop().expect("the wake");
            self.emit(Inst::If {
                cond: returned,
                then: if arms[ci].value.is_some() {
                    vec![Inst::Set(win, Expr::Op(Operand::I32(ci as i32)))]
                } else {
                    keep
                },
                otherwise: rewait,
            });
            let started = self.out.pop().expect("the call");
            self.emit(Inst::If {
                cond: free,
                then: started,
                otherwise: vec![],
            });
        }
        let none_won = self.set(
            ValTy::I32,
            Expr::Bin(BinOp::LtS, ValTy::I32, Operand::Local(win), Operand::I32(0)),
        );
        self.out.push(Vec::new());
        set_wake(self);
        self.suspend_at(k);
        let wait = self.out.pop().expect("the wait");
        self.emit(Inst::If {
            cond: none_won,
            then: wait,
            otherwise: vec![],
        });
        let fresh = self.out.pop().expect("the fresh race");
        self.emit(Inst::If {
            cond: is,
            then: resumed,
            otherwise: fresh,
        });
        let race = self.out.pop().expect("the race");
        self.emit(Inst::If {
            cond: in_body,
            then: pick,
            otherwise: race,
        });

        // The winner's arm (its sites follow the race's).
        let mut bodies = Vec::new();
        for a in arms {
            self.out.push(Vec::new());
            self.open_block();
            for st in &a.stmts {
                self.stmt(st);
            }
            if let Some(v) = &a.value {
                let x = self.site_or_plain(v);
                for (o, x) in outs.iter().zip(x) {
                    self.emit(Inst::Set(*o, Expr::Op(x)));
                }
            }
            self.close_block();
            bodies.push(self.out.pop().expect("the arm"));
        }
        for (i, body) in bodies.into_iter().enumerate() {
            let is = self.set(
                ValTy::I32,
                Expr::Bin(
                    BinOp::Eq,
                    ValTy::I32,
                    Operand::Local(win),
                    Operand::I32(i as i32),
                ),
            );
            self.emit(Inst::If {
                cond: is,
                then: body,
                otherwise: vec![],
            });
        }
        outs.into_iter().map(Operand::Local).collect()
    }

    /// `"{n} left"`: the pieces, laid end to end in a new buffer.
    fn interp(&mut self, parts: &[InterpPart]) -> Vec<Operand> {
        let mut pieces: Vec<(Operand, Operand)> = Vec::new();
        for p in parts {
            match p {
                InterpPart::Lit(s) => {
                    let d = self.data(s.as_bytes().to_vec());
                    pieces.push((Operand::Data(d), Operand::I32(s.len() as i32)));
                }
                InterpPart::Value(x) => {
                    let v = self.expr(x);
                    match x.ty {
                        Ty::Int => {
                            let (ptr, len) = (self.temp(ValTy::I32), self.temp(ValTy::I32));
                            self.emit(Inst::Call {
                                callee: Callee::Func(crate::runtime::INT_TO_STR.into()),
                                args: vec![v[0].clone()],
                                results: vec![ptr, len],
                            });
                            pieces.push((Operand::Local(ptr), Operand::Local(len)));
                        }
                        _ if v.len() == 2 => pieces.push((v[0].clone(), v[1].clone())),
                        _ => {}
                    }
                }
            }
        }
        let total = self.temp(ValTy::I32);
        self.emit(Inst::Set(total, Expr::Op(Operand::I32(0))));
        for (_, len) in &pieces {
            self.emit(Inst::Set(
                total,
                Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(total), len.clone()),
            ));
        }
        let buf = self.temp(ValTy::I32);
        self.emit(Inst::Call {
            callee: Callee::Func(crate::runtime::ALLOC.into()),
            args: vec![Operand::Local(total), Operand::I32(1)],
            results: vec![buf],
        });
        let p = self.temp(ValTy::I32);
        self.emit(Inst::Set(p, Expr::Op(Operand::Local(buf))));
        for (ptr, len) in pieces {
            self.emit(Inst::Copy {
                dst: Operand::Local(p),
                src: ptr,
                len: len.clone(),
            });
            self.emit(Inst::Set(
                p,
                Expr::Bin(BinOp::Add, ValTy::I32, Operand::Local(p), len),
            ));
        }
        vec![Operand::Local(buf), Operand::Local(total)]
    }
}

/// How a value crosses a frame.
#[derive(Clone, Copy)]
enum Piece {
    /// A zigzag varint of an `i64`.
    Long,
    /// A zigzag varint of an `i32`.
    Int,
    Float,
    /// A length and the bytes.
    Str,
}

const VARINT_WRITE: &str = "patina.pc.varint_write";
const VARINT_READ: &str = "patina.pc.varint_read";

impl crate::Module {
    /// Take a lowered function, renumbering its data segments and fault sites into the
    /// module's, and recording its cost label.
    pub fn add_lowered(&mut self, lowered: &Lowered) -> u32 {
        let data: Vec<DataId> = lowered.data.iter().map(|d| self.data(d.clone())).collect();
        let sites: Vec<u32> = lowered.sites.iter().map(|p| self.site(*p)).collect();
        let mut f = lowered.function.clone();
        renumber(&mut f.body, &data, &sites);
        self.functions.push(f);
        self.label(lowered.label.0.clone(), lowered.label.1)
    }
}

fn renumber(body: &mut [Inst], data: &[DataId], sites: &[u32]) {
    let fix = |o: &mut Operand| {
        if let Operand::Data(d) = o {
            *d = data[d.0 as usize];
        }
    };
    let fix_expr = |e: &mut Expr| match e {
        Expr::Op(o) | Expr::Un(_, _, o) | Expr::MemoryGrow(o) => fix(o),
        Expr::Bin(_, _, a, b) => {
            fix(a);
            fix(b);
        }
        Expr::Load { addr, .. } => fix(addr),
        Expr::MemorySize => {}
    };
    for i in body {
        match i {
            Inst::Set(_, e) => fix_expr(e),
            Inst::SetGlobal(_, o) | Inst::BrIf(o, _) => fix(o),
            Inst::Store { addr, value, .. } => {
                fix(addr);
                fix(value);
            }
            Inst::Copy { dst, src, len } => {
                fix(dst);
                fix(src);
                fix(len);
            }
            Inst::Call { args, .. }
            | Inst::HostCall { args, .. }
            | Inst::Amount { args, .. }
            | Inst::Return(args) => args.iter_mut().for_each(fix),
            Inst::Emit { subject, .. } => fix(subject),
            Inst::RunEnd { ok } => fix(ok),
            Inst::RunBegin => {}
            Inst::Block(b) | Inst::Loop(b) => renumber(b, data, sites),
            Inst::If {
                cond,
                then,
                otherwise,
            } => {
                fix(cond);
                renumber(then, data, sites);
                renumber(otherwise, data, sites);
            }
            Inst::Fault { site, subject, .. } => {
                *site = sites[*site as usize];
                if let Some(s) = subject {
                    fix(s);
                }
            }
            Inst::Br(_) | Inst::Trap | Inst::Pos(_) => {}
        }
    }
}
