//! A PIR interpreter, for tests.
//!
//! [`Machine`] runs a [`patina_ir::Module`] with WebAssembly's semantics: wrapping
//! integer arithmetic, the traps wasm has (a zero divisor, the one quotient past the
//! end, memory out of bounds), IEEE floats, saturating float-to-int. Whatever the
//! module does not hold goes to a [`Host`] the test supplies: a call to a function that
//! is not in the module (the task runtime, the host backend's glue, an import), and the
//! host instructions lowering leaves for a backend (`HostCall`, `HostOp`, `Conserved`,
//! `Emit`, `RunBegin`, `RunEnd`). A `Fault` ends the run as [`Trap::Fault`], with its reason
//! and the line of the statement it stands in.
//!
//! [`world`] is a host for lowered Patina code with no backend: the task runtime
//! (`patina.task.*`) and a task system that resumes paused calls as
//! a host's runtime does, with a clock a test moves. [`front`] takes source text to
//! lowered functions through the real parser, checker and lowering.
//!
//! This crate is a second reading of what PIR means. The engine's end-to-end tests are
//! the first; where the two disagree, this one is wrong.

pub mod front;
pub mod swap;
pub mod waits;
pub mod world;

use std::collections::HashMap;

use patina_ir::{
    BinOp, Callee, Expr, Function, HEAP, HEAP_BASE, Inst, MemTy, Module, Operand, UnOp, ValTy,
};

/// A machine value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Val {
    I32(i32),
    I64(i64),
    F64(f64),
    F32(f32),
}

impl Val {
    pub fn zero(ty: ValTy) -> Val {
        match ty {
            ValTy::I32 => Val::I32(0),
            ValTy::I64 => Val::I64(0),
            ValTy::F64 => Val::F64(0.0),
            ValTy::F32 => Val::F32(0.0),
        }
    }

    pub fn ty(self) -> ValTy {
        match self {
            Val::I32(_) => ValTy::I32,
            Val::I64(_) => ValTy::I64,
            Val::F64(_) => ValTy::F64,
            Val::F32(_) => ValTy::F32,
        }
    }

    /// The value as an `i32`; a test's mistake if it is not one.
    pub fn i32(self) -> i32 {
        match self {
            Val::I32(n) => n,
            other => panic!("wanted an i32, found {other:?}"),
        }
    }

    pub fn i64(self) -> i64 {
        match self {
            Val::I64(n) => n,
            other => panic!("wanted an i64, found {other:?}"),
        }
    }

    pub fn f64(self) -> f64 {
        match self {
            Val::F64(x) => x,
            other => panic!("wanted an f64, found {other:?}"),
        }
    }
}

/// Why a run ended without returning.
#[derive(Clone, Debug, PartialEq)]
pub enum Trap {
    /// A fault the code foresaw (`Inst::Fault`): its reason, and the file (an index
    /// of the module's `files`) and line its site names. A fault of the runtime's own
    /// (calls that wait nested too deep, a call the host refused), which a host gives
    /// with line 0, is placed at the statement in progress; line 0 is left for one
    /// that no statement made.
    Fault {
        reason: String,
        file: u32,
        line: u32,
    },
    /// `Inst::Trap`: code the compiler says is never reached.
    Unreachable { line: u32 },
    /// One of wasm's own traps.
    Wasm(String),
    /// The run took more steps than the machine's fuel: an endless loop.
    OutOfFuel,
    /// The host refused, or has nothing for what was asked.
    Host(String),
}

/// Linear memory.
#[derive(Clone, Debug, Default)]
pub struct Memory {
    pub bytes: Vec<u8>,
}

const PAGE: usize = 65536;

impl Memory {
    fn range(&self, at: i64, len: usize) -> Result<std::ops::Range<usize>, Trap> {
        let start = usize::try_from(at as u32).unwrap_or(usize::MAX);
        match start.checked_add(len) {
            Some(end) if end <= self.bytes.len() => Ok(start..end),
            _ => Err(Trap::Wasm(format!(
                "memory access out of bounds: {len} bytes at {start} of {}",
                self.bytes.len()
            ))),
        }
    }

    pub fn read(&self, at: u32, len: u32) -> Result<&[u8], Trap> {
        let r = self.range(i64::from(at), len as usize)?;
        Ok(&self.bytes[r])
    }

    pub fn write(&mut self, at: u32, bytes: &[u8]) -> Result<(), Trap> {
        let r = self.range(i64::from(at), bytes.len())?;
        self.bytes[r].copy_from_slice(bytes);
        Ok(())
    }

    pub fn load(&self, ty: MemTy, at: u32) -> Result<Val, Trap> {
        Ok(match ty {
            MemTy::I32 => Val::I32(i32::from_le_bytes(self.read(at, 4)?.try_into().unwrap())),
            MemTy::I64 => Val::I64(i64::from_le_bytes(self.read(at, 8)?.try_into().unwrap())),
            MemTy::U8 => Val::I32(i32::from(self.read(at, 1)?[0])),
            MemTy::F64 => Val::F64(f64::from_le_bytes(self.read(at, 8)?.try_into().unwrap())),
        })
    }

    pub fn store(&mut self, ty: MemTy, at: u32, v: Val) -> Result<(), Trap> {
        match (ty, v) {
            (MemTy::I32, Val::I32(n)) => self.write(at, &n.to_le_bytes()),
            (MemTy::I64, Val::I64(n)) => self.write(at, &n.to_le_bytes()),
            (MemTy::U8, Val::I32(n)) => self.write(at, &[n as u8]),
            (MemTy::F64, Val::F64(x)) => self.write(at, &x.to_le_bytes()),
            (ty, v) => Err(Trap::Wasm(format!("a {ty:?} store of {v:?}"))),
        }
    }

    /// Grow so that `end` is inside (whole pages, as wasm grows).
    pub fn ensure(&mut self, end: u32) {
        let end = end as usize;
        if end > self.bytes.len() {
            self.bytes.resize(end.div_ceil(PAGE) * PAGE, 0);
        }
    }
}

/// What a host answers a call with.
pub enum Reply {
    /// The call's results.
    Values(Vec<Val>),
    /// Run this function of the module with these arguments and give its results
    /// (how a stub routes `patina.remote.C.f` to `C.f`).
    Call(String, Vec<Val>),
}

/// Everything the module itself does not hold.
pub trait Host {
    /// A call to a function the module does not define, or to an import. `results`
    /// are the types the caller's result slots have.
    fn call(
        &mut self,
        mem: &mut Memory,
        callee: &Callee,
        args: &[Val],
        results: &[ValTy],
    ) -> Result<Reply, Trap>;

    /// A host instruction lowering left for a backend: `HostCall`, `HostOp`,
    /// `Conserved`, `Emit` (its one argument is the subject), `RunBegin`, `RunEnd` (its
    /// argument is `ok`).
    /// `args` are the instruction's operands, evaluated.
    fn inst(
        &mut self,
        _mem: &mut Memory,
        inst: &Inst,
        _args: &[Val],
        _results: &[ValTy],
    ) -> Result<Vec<Val>, Trap> {
        Err(Trap::Host(format!("no host for {inst:?}")))
    }

    /// The heap's next free byte, when the host is the module's allocator: what the
    /// module's heap global then reads, as it does where the module bumps the heap
    /// itself, so a list's push sees whether its rows end the heap. Not read when the
    /// module holds the runtime's allocator: that one moves the global itself, and
    /// reading the host's instead would hand every allocation the same address.
    fn heap_top(&self) -> Option<u32> {
        None
    }
}

/// A host with nothing: for a module that holds everything it calls.
pub struct NoHost;

impl Host for NoHost {
    fn call(
        &mut self,
        _mem: &mut Memory,
        callee: &Callee,
        _args: &[Val],
        _results: &[ValTy],
    ) -> Result<Reply, Trap> {
        Err(Trap::Host(format!("no host for {callee:?}")))
    }
}

enum Flow {
    Normal,
    Br(u32),
    Return(Vec<Val>),
}

/// A module being run.
pub struct Machine<'m, H> {
    pub module: &'m Module,
    pub mem: Memory,
    pub globals: Vec<i32>,
    /// Where each data segment lies.
    pub data_at: Vec<u32>,
    pub host: H,
    /// Steps left before [`Trap::OutOfFuel`]; a step is one instruction.
    pub fuel: u64,
    /// The line of the last statement begun.
    pub line: u32,
    /// The file (an index of the module's `files`) of the last statement begun.
    pub file: u32,
    /// When set, the steps taken in each function's own body, by its name: what a
    /// cost test reads to say where a call's steps go.
    pub profile: Option<std::collections::BTreeMap<&'m str, u64>>,
    by_name: HashMap<&'m str, &'m Function>,
    /// The module holds the runtime's allocator ([`patina_ir::runtime::ALLOC`]): it
    /// bumps the heap global itself, so the global is its own and never the host's.
    own_alloc: bool,
}

/// Where the first data segment lies: low memory stays unmapped in spirit, so a
/// null pointer is never a string.
const DATA_BASE: u32 = 1024;

impl<'m, H: Host> Machine<'m, H> {
    /// Lay the module out as the wasm backend does: its data segments, then the heap.
    pub fn new(module: &'m Module, host: H) -> Self {
        let mut mem = Memory::default();
        let mut at = DATA_BASE;
        let mut data_at = Vec::new();
        for d in &module.data {
            data_at.push(at);
            mem.ensure(at + d.len() as u32 + 8);
            mem.bytes[at as usize..at as usize + d.len()].copy_from_slice(d);
            at = (at + d.len() as u32 + 7) & !7;
        }
        mem.ensure(at + PAGE as u32);
        let mut globals = module.globals.clone();
        for g in [HEAP, HEAP_BASE] {
            if let Some(slot) = globals.get_mut(g.0 as usize) {
                *slot = at as i32;
            }
        }
        let own_alloc = module
            .functions
            .iter()
            .any(|f| f.name == patina_ir::runtime::ALLOC);
        Machine {
            own_alloc,
            module,
            mem,
            globals,
            data_at,
            host,
            fuel: 10_000_000,
            line: 0,
            file: 0,
            profile: None,
            by_name: module
                .functions
                .iter()
                .map(|f| (f.name.as_str(), f))
                .collect(),
        }
    }

    /// The first address past the data segments: where a heap may start.
    pub fn heap_base(&self) -> u32 {
        self.globals
            .get(HEAP_BASE.0 as usize)
            .map_or(DATA_BASE, |g| *g as u32)
    }

    /// Call function `name` of the module.
    pub fn call(&mut self, name: &str, args: &[Val]) -> Result<Vec<Val>, Trap> {
        let Some(f) = self.by_name.get(name).copied() else {
            return Err(Trap::Host(format!("the module has no function `{name}`")));
        };
        if f.params.len() != args.len() || f.params.iter().zip(args).any(|(t, v)| *t != v.ty()) {
            return Err(Trap::Wasm(format!(
                "`{name}` takes {:?}, given {args:?}",
                f.params
            )));
        }
        let mut locals: Vec<Val> = f.locals.iter().map(|t| Val::zero(*t)).collect();
        locals[..args.len()].copy_from_slice(args);
        let (line, file) = (self.line, self.file);
        let flow = self.run(f, &mut locals, &f.body)?;
        (self.line, self.file) = (line, file);
        let out = match flow {
            Flow::Return(v) => v,
            Flow::Normal if f.results.is_empty() => Vec::new(),
            Flow::Normal => {
                return Err(Trap::Wasm(format!(
                    "`{name}` fell off its end with no result"
                )));
            }
            Flow::Br(_) => return Err(Trap::Wasm(format!("`{name}`: a branch out of the body"))),
        };
        if out.len() != f.results.len() || f.results.iter().zip(&out).any(|(t, v)| *t != v.ty()) {
            return Err(Trap::Wasm(format!(
                "`{name}` gives {:?}, returned {out:?}",
                f.results
            )));
        }
        Ok(out)
    }

    fn op(&self, locals: &[Val], o: &Operand) -> Val {
        match o {
            Operand::Local(l) => locals[l.0 as usize],
            Operand::I32(n) => Val::I32(*n),
            Operand::I64(n) => Val::I64(*n),
            Operand::F64(b) => Val::F64(f64::from_bits(*b)),
            Operand::F32(b) => Val::F32(f32::from_bits(*b)),
            Operand::Data(d) => Val::I32(self.data_at[d.0 as usize] as i32),
            Operand::Global(g) => match self.host.heap_top() {
                Some(top) if *g == HEAP && !self.own_alloc => Val::I32(top as i32),
                _ => Val::I32(self.globals[g.0 as usize]),
            },
        }
    }

    /// A trap the host gave, placed: a fault of the runtime's own with no site of
    /// its own (line 0: calls that wait nested too deep, a call the host refused) is
    /// at the statement in progress, as the generic backend's site register puts it.
    fn placed(&self, t: Trap) -> Trap {
        match t {
            Trap::Fault {
                reason, line: 0, ..
            } if self.line > 0 => Trap::Fault {
                reason,
                file: self.file,
                line: self.line,
            },
            t => t,
        }
    }

    fn addr(&self, locals: &[Val], o: &Operand, offset: u32) -> Result<u32, Trap> {
        match self.op(locals, o) {
            Val::I32(a) => (a as u32)
                .checked_add(offset)
                .ok_or_else(|| Trap::Wasm("memory access out of bounds".into())),
            other => Err(Trap::Wasm(format!("an address that is {other:?}"))),
        }
    }

    fn expr(&mut self, locals: &[Val], e: &Expr) -> Result<Val, Trap> {
        Ok(match e {
            Expr::Op(o) => self.op(locals, o),
            Expr::Bin(op, ty, a, b) => bin(*op, *ty, self.op(locals, a), self.op(locals, b))?,
            Expr::Un(op, ty, a) => un(*op, *ty, self.op(locals, a))?,
            Expr::Load { ty, addr, offset } => {
                let at = self.addr(locals, addr, *offset)?;
                self.mem.load(*ty, at)?
            }
            Expr::MemorySize => Val::I32((self.mem.bytes.len() / PAGE) as i32),
            Expr::MemoryGrow(o) => {
                let old = self.mem.bytes.len() / PAGE;
                let by = self.op(locals, o).i32();
                // 256 MiB is more than any test needs.
                if by < 0 || old + by as usize > 4096 {
                    Val::I32(-1)
                } else {
                    self.mem.bytes.resize((old + by as usize) * PAGE, 0);
                    Val::I32(old as i32)
                }
            }
        })
    }

    fn set_results(
        f: &Function,
        locals: &mut [Val],
        results: &[patina_ir::Local],
        vals: Vec<Val>,
        what: &dyn Fn() -> String,
    ) -> Result<(), Trap> {
        if vals.len() != results.len()
            || results
                .iter()
                .zip(&vals)
                .any(|(l, v)| f.locals[l.0 as usize] != v.ty())
        {
            return Err(Trap::Wasm(format!(
                "{} gave {vals:?} for {} result slots",
                what(),
                results.len()
            )));
        }
        for (l, v) in results.iter().zip(vals) {
            locals[l.0 as usize] = v;
        }
        Ok(())
    }

    fn run(
        &mut self,
        f: &'m Function,
        locals: &mut Vec<Val>,
        body: &'m [Inst],
    ) -> Result<Flow, Trap> {
        for i in body {
            if self.fuel == 0 {
                return Err(Trap::OutOfFuel);
            }
            self.fuel -= 1;
            if let Some(profile) = &mut self.profile {
                *profile.entry(f.name.as_str()).or_default() += 1;
            }
            match i {
                Inst::Set(l, e) => {
                    let v = self.expr(locals, e)?;
                    if v.ty() != f.locals[l.0 as usize] {
                        return Err(Trap::Wasm(format!(
                            "`{}`: %{} is {:?}, set to {v:?}",
                            f.name, l.0, f.locals[l.0 as usize]
                        )));
                    }
                    locals[l.0 as usize] = v;
                }
                Inst::SetGlobal(g, o) => self.globals[g.0 as usize] = self.op(locals, o).i32(),
                Inst::Store {
                    ty,
                    addr,
                    offset,
                    value,
                } => {
                    let at = self.addr(locals, addr, *offset)?;
                    let v = self.op(locals, value);
                    self.mem.store(*ty, at, v)?;
                }
                Inst::Copy { dst, src, len } => {
                    let (d, s, n) = (
                        self.op(locals, dst).i32() as u32,
                        self.op(locals, src).i32() as u32,
                        self.op(locals, len).i32() as u32,
                    );
                    let bytes = self.mem.read(s, n)?.to_vec();
                    self.mem.write(d, &bytes)?;
                }
                Inst::Zero { dst, len } => {
                    let (d, n) = (
                        self.op(locals, dst).i32() as u32,
                        self.op(locals, len).i32() as u32,
                    );
                    self.mem.write(d, &vec![0u8; n as usize])?;
                }
                Inst::Call {
                    callee,
                    args,
                    results,
                } => {
                    let vals: Vec<Val> = args.iter().map(|a| self.op(locals, a)).collect();
                    let own = match callee {
                        Callee::Func(name) => self.by_name.contains_key(name.as_str()),
                        Callee::Import { .. } => false,
                    };
                    let out = if let (true, Callee::Func(name)) = (own, callee) {
                        self.call(name, &vals)?
                    } else {
                        let tys: Vec<ValTy> =
                            results.iter().map(|l| f.locals[l.0 as usize]).collect();
                        let reply = self.host.call(&mut self.mem, callee, &vals, &tys);
                        match reply.map_err(|t| self.placed(t))? {
                            Reply::Values(v) => v,
                            Reply::Call(name, args) => self.call(&name, &args)?,
                        }
                    };
                    Self::set_results(f, locals, results, out, &|| format!("{callee:?}"))?;
                }
                Inst::Block(b) => match self.run(f, locals, b)? {
                    Flow::Normal | Flow::Br(0) => {}
                    Flow::Br(n) => return Ok(Flow::Br(n - 1)),
                    ret => return Ok(ret),
                },
                Inst::If {
                    cond,
                    then,
                    otherwise,
                } => {
                    let b = if self.op(locals, cond).i32() != 0 {
                        then
                    } else {
                        otherwise
                    };
                    match self.run(f, locals, b)? {
                        Flow::Normal | Flow::Br(0) => {}
                        Flow::Br(n) => return Ok(Flow::Br(n - 1)),
                        ret => return Ok(ret),
                    }
                }
                Inst::Loop(b) => loop {
                    match self.run(f, locals, b)? {
                        Flow::Br(0) => continue,
                        Flow::Normal => break,
                        Flow::Br(n) => return Ok(Flow::Br(n - 1)),
                        ret => return Ok(ret),
                    }
                },
                Inst::Br(n) => return Ok(Flow::Br(*n)),
                Inst::BrIf(c, n) => {
                    if self.op(locals, c).i32() != 0 {
                        return Ok(Flow::Br(*n));
                    }
                }
                Inst::Return(vals) => {
                    return Ok(Flow::Return(
                        vals.iter().map(|v| self.op(locals, v)).collect(),
                    ));
                }
                Inst::Trap => return Err(Trap::Unreachable { line: self.line }),
                Inst::Pos(p) => (self.line, self.file) = (p.line, p.file),
                Inst::Fault {
                    reason, site, text, ..
                } => {
                    // The fault's own place, as the engine reports it.
                    let (file, line) = self
                        .module
                        .sites
                        .get(*site as usize)
                        .map_or((0, self.line), |s| (s.pos.file, s.pos.line));
                    // A reason the run worked out, with its values in it.
                    let reason = match text {
                        Some([p, n]) => {
                            let (p, n) = (self.op(locals, p).i32(), self.op(locals, n).i32());
                            String::from_utf8_lossy(self.mem.read(p as u32, n as u32)?).into_owned()
                        }
                        None => reason.clone(),
                    };
                    return Err(Trap::Fault { reason, file, line });
                }
                Inst::HostCall { args, results, .. }
                | Inst::Conserved { args, results, .. }
                | Inst::HostOp { args, results, .. } => {
                    let vals: Vec<Val> = args.iter().map(|a| self.op(locals, a)).collect();
                    let tys: Vec<ValTy> = results.iter().map(|l| f.locals[l.0 as usize]).collect();
                    let out = self
                        .host
                        .inst(&mut self.mem, i, &vals, &tys)
                        .map_err(|t| self.placed(t))?;
                    Self::set_results(f, locals, results, out, &|| format!("{i:?}"))?;
                }
                // The subject, then the values the event carries, flat.
                Inst::Emit { subject, args, .. } => {
                    let mut vals = vec![self.op(locals, subject)];
                    vals.extend(args.iter().map(|a| self.op(locals, a)));
                    self.host.inst(&mut self.mem, i, &vals, &[])?;
                }
                Inst::RunBegin => {
                    self.host.inst(&mut self.mem, i, &[], &[])?;
                }
                Inst::RunEnd { ok } => {
                    let v = self.op(locals, ok);
                    self.host.inst(&mut self.mem, i, &[v], &[])?;
                }
            }
        }
        Ok(Flow::Normal)
    }
}

fn b32(x: bool) -> Val {
    Val::I32(i32::from(x))
}

fn bin(op: BinOp, ty: ValTy, a: Val, b: Val) -> Result<Val, Trap> {
    let bad = || Trap::Wasm(format!("{op:?}.{ty:?} of {a:?} and {b:?}"));
    Ok(match (ty, a, b) {
        (ValTy::I64, Val::I64(a), Val::I64(b)) => match op {
            BinOp::Add => Val::I64(a.wrapping_add(b)),
            BinOp::Sub => Val::I64(a.wrapping_sub(b)),
            BinOp::Mul => Val::I64(a.wrapping_mul(b)),
            BinOp::DivS => {
                if b == 0 {
                    return Err(Trap::Wasm("integer divide by zero".into()));
                }
                if a == i64::MIN && b == -1 {
                    return Err(Trap::Wasm("integer overflow".into()));
                }
                Val::I64(a / b)
            }
            BinOp::RemS => {
                if b == 0 {
                    return Err(Trap::Wasm("integer divide by zero".into()));
                }
                Val::I64(a.wrapping_rem(b))
            }
            BinOp::DivU => {
                if b == 0 {
                    return Err(Trap::Wasm("integer divide by zero".into()));
                }
                Val::I64(((a as u64) / (b as u64)) as i64)
            }
            BinOp::RemU => {
                if b == 0 {
                    return Err(Trap::Wasm("integer divide by zero".into()));
                }
                Val::I64(((a as u64) % (b as u64)) as i64)
            }
            BinOp::And => Val::I64(a & b),
            BinOp::Or => Val::I64(a | b),
            BinOp::Xor => Val::I64(a ^ b),
            BinOp::Shl => Val::I64(a.wrapping_shl(b as u32)),
            BinOp::ShrS => Val::I64(a.wrapping_shr(b as u32)),
            BinOp::ShrU => Val::I64((a as u64).wrapping_shr(b as u32) as i64),
            BinOp::Eq => b32(a == b),
            BinOp::Ne => b32(a != b),
            BinOp::LtS => b32(a < b),
            BinOp::LeS => b32(a <= b),
            BinOp::GtS => b32(a > b),
            BinOp::GeS => b32(a >= b),
            BinOp::LtU => b32((a as u64) < (b as u64)),
            BinOp::GeU => b32((a as u64) >= (b as u64)),
        },
        (ValTy::I32, Val::I32(a), Val::I32(b)) => match op {
            BinOp::Add => Val::I32(a.wrapping_add(b)),
            BinOp::Sub => Val::I32(a.wrapping_sub(b)),
            BinOp::Mul => Val::I32(a.wrapping_mul(b)),
            BinOp::DivS => {
                if b == 0 {
                    return Err(Trap::Wasm("integer divide by zero".into()));
                }
                if a == i32::MIN && b == -1 {
                    return Err(Trap::Wasm("integer overflow".into()));
                }
                Val::I32(a / b)
            }
            BinOp::RemS => {
                if b == 0 {
                    return Err(Trap::Wasm("integer divide by zero".into()));
                }
                Val::I32(a.wrapping_rem(b))
            }
            BinOp::DivU => {
                if b == 0 {
                    return Err(Trap::Wasm("integer divide by zero".into()));
                }
                Val::I32(((a as u32) / (b as u32)) as i32)
            }
            BinOp::RemU => {
                if b == 0 {
                    return Err(Trap::Wasm("integer divide by zero".into()));
                }
                Val::I32(((a as u32) % (b as u32)) as i32)
            }
            BinOp::And => Val::I32(a & b),
            BinOp::Or => Val::I32(a | b),
            BinOp::Xor => Val::I32(a ^ b),
            BinOp::Shl => Val::I32(a.wrapping_shl(b as u32)),
            BinOp::ShrS => Val::I32(a.wrapping_shr(b as u32)),
            BinOp::ShrU => Val::I32((a as u32).wrapping_shr(b as u32) as i32),
            BinOp::Eq => b32(a == b),
            BinOp::Ne => b32(a != b),
            BinOp::LtS => b32(a < b),
            BinOp::LeS => b32(a <= b),
            BinOp::GtS => b32(a > b),
            BinOp::GeS => b32(a >= b),
            BinOp::LtU => b32((a as u32) < (b as u32)),
            BinOp::GeU => b32((a as u32) >= (b as u32)),
        },
        (ValTy::F64, Val::F64(a), Val::F64(b)) => match op {
            BinOp::Add => Val::F64(a + b),
            BinOp::Sub => Val::F64(a - b),
            BinOp::Mul => Val::F64(a * b),
            // On floats `DivS` is wasm's `f64.div`.
            BinOp::DivS => Val::F64(a / b),
            BinOp::Eq => b32(a == b),
            BinOp::Ne => b32(a != b),
            BinOp::LtS => b32(a < b),
            BinOp::LeS => b32(a <= b),
            BinOp::GtS => b32(a > b),
            BinOp::GeS => b32(a >= b),
            _ => return Err(bad()),
        },
        _ => return Err(bad()),
    })
}

fn un(op: UnOp, ty: ValTy, a: Val) -> Result<Val, Trap> {
    Ok(match (op, ty, a) {
        (UnOp::Eqz, ValTy::I64, Val::I64(a)) => b32(a == 0),
        (UnOp::Eqz, ValTy::I32, Val::I32(a)) => b32(a == 0),
        (UnOp::Wrap, _, Val::I64(a)) => Val::I32(a as i32),
        (UnOp::ExtendU, _, Val::I32(a)) => Val::I64(i64::from(a as u32)),
        (UnOp::ExtendS, _, Val::I32(a)) => Val::I64(i64::from(a)),
        (UnOp::FNeg, _, Val::F64(a)) => Val::F64(-a),
        (UnOp::FAbs, _, Val::F64(a)) => Val::F64(a.abs()),
        (UnOp::FFloor, _, Val::F64(a)) => Val::F64(a.floor()),
        (UnOp::FCeil, _, Val::F64(a)) => Val::F64(a.ceil()),
        (UnOp::FSqrt, _, Val::F64(a)) => Val::F64(a.sqrt()),
        (UnOp::I64ToF64, _, Val::I64(a)) => Val::F64(a as f64),
        // Rust's `as` saturates and makes NaN 0, as `i64.trunc_sat_f64_s` does.
        (UnOp::F64ToI64, _, Val::F64(a)) => Val::I64(a as i64),
        (UnOp::F64ToF32Bits, _, Val::F64(a)) => Val::I32((a as f32).to_bits() as i32),
        (UnOp::F32BitsToF64, _, Val::I32(a)) => Val::F64(f64::from(f32::from_bits(a as u32))),
        (UnOp::F64Bits, _, Val::F64(a)) => Val::I64(a.to_bits() as i64),
        (UnOp::F64FromBits, _, Val::I64(a)) => Val::F64(f64::from_bits(a as u64)),
        (UnOp::F64ToF32, _, Val::F64(a)) => Val::F32(a as f32),
        (UnOp::F32ToF64, _, Val::F32(a)) => Val::F64(f64::from(a)),
        _ => return Err(Trap::Wasm(format!("{op:?}.{ty:?} of {a:?}"))),
    })
}
