//! The wasm backend (docs/compiler-architecture.md, "Code generation"): PIR to a core
//! module with `wasm-encoder`, the name and debug sections, the canonical
//! ABI helpers a host backend lowers its calls with, and the component wrapper
//! (`wit-component`).
//!
//! Only machine PIR reaches this crate: a host backend has rewritten every host
//! instruction first.

pub mod abi;
pub mod component;
pub mod debug;
pub mod sections;
pub mod ship;

use std::collections::BTreeMap;

use patina_ir::{BinOp, Callee, Expr, Inst, MemTy, Module, Operand, UnOp, ValTy, verify};
use wasm_encoder::{
    BlockType, CodeSection, ConstExpr, CustomSection, DataSection, EntityType, ExportKind,
    ExportSection, Function as WFunction, FunctionSection, GlobalSection, GlobalType,
    ImportSection, Instruction as I, MemArg, MemorySection, MemoryType, NameMap, NameSection,
    TypeSection, ValType,
};

pub use debug::LineRow;

/// Where data starts: the bytes below are the zero page, so a null pointer reads
/// nothing anyone wrote.
pub const DATA_BASE: u32 = 1024;

/// A core module and what the debug tools need to know about it.
#[derive(Clone, Debug)]
pub struct CoreModule {
    pub bytes: Vec<u8>,
    /// Each function's index in the module's function index space (imports first).
    pub function_index: BTreeMap<String, u32>,
    /// Where each data segment landed.
    pub data_addr: Vec<u32>,
    pub heap_base: u32,
}

fn vt(t: ValTy) -> ValType {
    match t {
        ValTy::I32 => ValType::I32,
        ValTy::I64 => ValType::I64,
        ValTy::F64 => ValType::F64,
        ValTy::F32 => ValType::F32,
    }
}

/// How [`assemble`] encodes a module: what names the compiler, and where the debug
/// records go. A host backend fills it from what its runtime reads.
#[derive(Clone, Copy, Debug)]
pub struct AssembleOptions<'a> {
    /// The compiler, as the module's name section and the debug section's header
    /// name it (`patina 0.0.0`).
    pub producer: &'a str,
    /// The custom section the debug records ([`debug`]) are written to. The host's
    /// runtime finds them by this name, so it is the host's to choose: Manifold's
    /// engine reads `manifold.debug`.
    pub debug_section: &'a str,
}

/// Lay `module` out and encode it, as `options` says.
pub fn assemble(module: &Module, options: &AssembleOptions<'_>) -> Result<CoreModule, String> {
    let producer = options.producer;
    verify::verify_module(module, true)?;

    // Data, from DATA_BASE, each 8-aligned; then the heap.
    let mut data_addr = Vec::with_capacity(module.data.len());
    let mut at = DATA_BASE;
    for d in &module.data {
        data_addr.push(at);
        at = (at + d.len() as u32 + 7) & !7;
    }
    let heap_base = (at + 15) & !15;
    let pages = u64::from(heap_base).div_ceil(65536).max(1) + 1;

    // Types: one per distinct signature.
    let mut types = TypeSection::new();
    let mut type_ids: Vec<(Vec<ValTy>, Vec<ValTy>)> = Vec::new();
    let mut type_of = |p: &[ValTy], r: &[ValTy], types: &mut TypeSection| -> u32 {
        if let Some(i) = type_ids.iter().position(|(a, b)| a == p && b == r) {
            return i as u32;
        }
        types
            .ty()
            .function(p.iter().map(|t| vt(*t)), r.iter().map(|t| vt(*t)));
        type_ids.push((p.to_vec(), r.to_vec()));
        type_ids.len() as u32 - 1
    };

    let mut imports = ImportSection::new();
    let mut index: BTreeMap<Callee, u32> = BTreeMap::new();
    let mut function_index = BTreeMap::new();
    for (i, im) in module.imports.iter().enumerate() {
        let ty = type_of(&im.params, &im.results, &mut types);
        imports.import(&im.module, &im.name, EntityType::Function(ty));
        index.insert(
            Callee::Import {
                module: im.module.clone(),
                name: im.name.clone(),
            },
            i as u32,
        );
    }
    let base = module.imports.len() as u32;
    let mut funcs = FunctionSection::new();
    for (i, f) in module.functions.iter().enumerate() {
        let ty = type_of(&f.params, &f.results, &mut types);
        funcs.function(ty);
        // Calls, exports and the debug section find a function by its name: two
        // of one name would be one silently standing in for the other.
        if function_index
            .insert(f.name.clone(), base + i as u32)
            .is_some()
        {
            return Err(format!(
                "the module defines `{}` twice (a compiler bug)",
                f.name
            ));
        }
        index.insert(Callee::Func(f.name.clone()), base + i as u32);
    }

    let mut memory = MemorySection::new();
    memory.memory(MemoryType {
        minimum: pages,
        maximum: None,
        memory64: false,
        shared: false,
        page_size_log2: None,
    });

    let mut globals = GlobalSection::new();
    for (i, init) in module.globals.iter().enumerate() {
        let v = if i < 2 { heap_base as i32 } else { *init };
        globals.global(
            GlobalType {
                val_type: ValType::I32,
                mutable: true,
                shared: false,
            },
            &ConstExpr::i32_const(v),
        );
    }

    let mut exports = ExportSection::new();
    let mut exported = std::collections::BTreeSet::new();
    for e in &module.exports {
        if !exported.insert(e.name.as_str()) {
            return Err(format!(
                "the module exports `{}` twice (a compiler bug)",
                e.name
            ));
        }
        let idx = index
            .get(&Callee::Func(e.func.clone()))
            .ok_or_else(|| format!("export {} names no function", e.name))?;
        exports.export(&e.name, ExportKind::Func, *idx);
    }
    exports.export("memory", ExportKind::Memory, 0);

    let mut code = CodeSection::new();
    let mut lines: Vec<(u32, Vec<LineRow>)> = Vec::new();
    for (i, f) in module.functions.iter().enumerate() {
        // Locals of one type that follow each other are declared as one run.
        let mut extra: Vec<(u32, ValType)> = Vec::new();
        for t in &f.locals[f.params.len()..] {
            let ty = vt(*t);
            match extra.last_mut() {
                Some((n, last)) if *last == ty => *n += 1,
                _ => extra.push((1, ty)),
            }
        }
        let mut w = WFunction::new(extra);
        let mut cx = Emit {
            index: &index,
            data_addr: &data_addr,
            rows: Vec::new(),
            once: used_once(f),
            held: Default::default(),
        };
        cx.list(&mut w, &f.body)?;
        if let Some((l, _)) = cx.held.borrow().first() {
            return Err(format!(
                "`{}`: the value of %{l} was held for an instruction that did not take it (a compiler bug)",
                f.name
            ));
        }
        // Falling off the end returns nothing; a function with results must return.
        if !f.results.is_empty() {
            w.instruction(&I::Unreachable);
        }
        w.instruction(&I::End);
        code.function(&w);
        if !cx.rows.is_empty() {
            lines.push((base + i as u32, cx.rows));
        }
    }

    let mut data = DataSection::new();
    for (d, addr) in module.data.iter().zip(&data_addr) {
        data.active(0, &ConstExpr::i32_const(*addr as i32), d.iter().copied());
    }

    let mut names = NameSection::new();
    names.module(producer);
    let mut fnames = NameMap::new();
    for (i, im) in module.imports.iter().enumerate() {
        fnames.append(i as u32, &format!("{}#{}", im.module, im.name));
    }
    for (i, f) in module.functions.iter().enumerate() {
        fnames.append(base + i as u32, &f.name);
    }
    names.functions(&fnames);

    let debug = debug::section(module, &function_index, &lines, producer);

    let mut out = wasm_encoder::Module::new();
    out.section(&types)
        .section(&imports)
        .section(&funcs)
        .section(&memory)
        .section(&globals)
        .section(&exports)
        .section(&code)
        .section(&data)
        .section(&CustomSection {
            name: options.debug_section.into(),
            data: debug.into(),
        })
        .section(&names);
    let bytes = out.finish();
    wasmparser::Validator::new()
        .validate_all(&bytes)
        .map_err(|e| format!("the generated module is invalid (a compiler bug): {e}"))?;
    Ok(CoreModule {
        bytes,
        function_index,
        data_addr,
        heap_base,
    })
}

struct Emit<'a> {
    index: &'a BTreeMap<Callee, u32>,
    data_addr: &'a [u32],
    rows: Vec<LineRow>,
    /// The locals set once and read once ([`used_once`]).
    once: Vec<bool>,
    /// The values worked out for the next instruction and left for it: the local
    /// each would have gone through, and what it is. More than one when the next
    /// instruction is itself a value held for the one after it: each is taken
    /// where its local is read.
    held: std::cell::RefCell<Vec<(u32, Expr)>>,
}

/// For each local of `f`, whether it is set exactly once (by a `Set`) and read
/// exactly once. Such a local, when it is read by the instruction right after the
/// one that sets it, need not exist: the value stays on the stack.
fn used_once(f: &patina_ir::Function) -> Vec<bool> {
    let mut sets = vec![0u32; f.locals.len()];
    let mut reads = vec![0u32; f.locals.len()];
    // A parameter arrives set.
    for s in sets.iter_mut().take(f.params.len()) {
        *s = 1;
    }
    let mut todo: Vec<&[Inst]> = vec![&f.body];
    while let Some(body) = todo.pop() {
        for i in body {
            match i {
                Inst::Set(l, _) => sets[l.0 as usize] += 1,
                Inst::Call { results, .. } => {
                    for r in results {
                        // Not a `Set`: its value comes off the stack another way.
                        sets[r.0 as usize] += 2;
                    }
                }
                Inst::Block(b) | Inst::Loop(b) => todo.push(b),
                Inst::If {
                    then, otherwise, ..
                } => {
                    todo.push(then);
                    todo.push(otherwise);
                }
                _ => {}
            }
            operands(i, &mut |o| {
                if let Operand::Local(l) = o {
                    reads[l.0 as usize] += 1;
                }
            });
        }
    }
    sets.iter()
        .zip(&reads)
        .enumerate()
        .map(|(i, (s, r))| i >= f.params.len() && *s == 1 && *r == 1)
        .collect()
}

/// Each operand an instruction reads itself (not those of instructions inside
/// it), in the order they are emitted.
fn operands<'i>(i: &'i Inst, each: &mut dyn FnMut(&'i Operand)) {
    match i {
        Inst::Set(_, e) => match e {
            Expr::Op(a) | Expr::Un(_, _, a) | Expr::MemoryGrow(a) => each(a),
            Expr::Bin(_, _, a, b) => {
                each(a);
                each(b);
            }
            Expr::Load { addr, .. } => each(addr),
            Expr::MemorySize => {}
        },
        Inst::SetGlobal(_, o) | Inst::BrIf(o, _) => each(o),
        Inst::Store { addr, value, .. } => {
            each(addr);
            each(value);
        }
        Inst::Copy { dst, src, len } => {
            each(dst);
            each(src);
            each(len);
        }
        Inst::Zero { dst, len } => {
            each(dst);
            each(len);
        }
        Inst::Call { args, .. } => args.iter().for_each(each),
        Inst::If { cond, .. } => each(cond),
        Inst::Return(vals) => vals.iter().for_each(each),
        Inst::Block(_) | Inst::Loop(_) | Inst::Br(_) | Inst::Trap | Inst::Pos(_) => {}
        // Host instructions are rewritten before the module reaches this backend;
        // counted as reading nothing, they stop no local being kept.
        Inst::HostCall { .. }
        | Inst::Fault { .. }
        | Inst::Conserved { .. }
        | Inst::HostOp { .. }
        | Inst::Emit { .. }
        | Inst::RunBegin
        | Inst::RunEnd { .. } => {}
    }
}

fn memarg(ty: MemTy, offset: u32) -> MemArg {
    MemArg {
        offset: u64::from(offset),
        align: match ty {
            MemTy::U8 => 0,
            MemTy::I32 => 2,
            MemTy::I64 | MemTy::F64 => 3,
        },
        memory_index: 0,
    }
}

impl Emit<'_> {
    fn op(&self, w: &mut WFunction, o: &Operand) {
        // The value the instruction before left for this one: worked out here,
        // where it is wanted, and never put in its local.
        if let Operand::Local(l) = o {
            let held = {
                let mut all = self.held.borrow_mut();
                all.iter()
                    .position(|(h, _)| *h == l.0)
                    .map(|i| all.swap_remove(i).1)
            };
            if let Some(e) = held {
                self.expr(w, &e);
                return;
            }
        }
        match o {
            Operand::Local(l) => w.instruction(&I::LocalGet(l.0)),
            Operand::I32(n) => w.instruction(&I::I32Const(*n)),
            Operand::I64(n) => w.instruction(&I::I64Const(*n)),
            Operand::F64(b) => w.instruction(&I::F64Const(f64::from_bits(*b).into())),
            Operand::F32(b) => w.instruction(&I::F32Const(f32::from_bits(*b).into())),
            Operand::Data(d) => w.instruction(&I::I32Const(self.data_addr[d.0 as usize] as i32)),
            Operand::Global(g) => w.instruction(&I::GlobalGet(g.0)),
        };
    }

    fn expr(&self, w: &mut WFunction, e: &Expr) {
        match e {
            Expr::Op(o) => self.op(w, o),
            Expr::Bin(op, t, a, b) => {
                self.op(w, a);
                self.op(w, b);
                w.instruction(&bin(*op, *t));
            }
            Expr::Un(op, t, a) => {
                self.op(w, a);
                if *op == UnOp::F64ToF32Bits {
                    w.instruction(&I::F32DemoteF64);
                    w.instruction(&I::I32ReinterpretF32);
                    return;
                }
                if *op == UnOp::F32BitsToF64 {
                    w.instruction(&I::F32ReinterpretI32);
                    w.instruction(&I::F64PromoteF32);
                    return;
                }
                w.instruction(&match (op, t) {
                    (UnOp::Eqz, ValTy::I32) => I::I32Eqz,
                    (UnOp::Eqz, ValTy::I64) => I::I64Eqz,
                    (UnOp::Wrap, _) => I::I32WrapI64,
                    (UnOp::ExtendU, _) => I::I64ExtendI32U,
                    (UnOp::ExtendS, _) => I::I64ExtendI32S,
                    (UnOp::FNeg, _) => I::F64Neg,
                    (UnOp::FAbs, _) => I::F64Abs,
                    (UnOp::FFloor, _) => I::F64Floor,
                    (UnOp::FCeil, _) => I::F64Ceil,
                    (UnOp::FSqrt, _) => I::F64Sqrt,
                    (UnOp::I64ToF64, _) => I::F64ConvertI64S,
                    (UnOp::F64ToI64, _) => I::I64TruncSatF64S,
                    (UnOp::F64Bits, _) => I::I64ReinterpretF64,
                    (UnOp::F64FromBits, _) => I::F64ReinterpretI64,
                    (UnOp::F64ToF32, _) => I::F32DemoteF64,
                    (UnOp::F32ToF64, _) => I::F64PromoteF32,
                    (UnOp::F64ToF32Bits | UnOp::F32BitsToF64, _) => unreachable!("handled above"),
                    (UnOp::Eqz, ValTy::F64 | ValTy::F32) => unreachable!("eqz of a float"),
                });
            }
            Expr::Load { ty, addr, offset } => {
                self.op(w, addr);
                w.instruction(&match ty {
                    MemTy::I32 => I::I32Load(memarg(*ty, *offset)),
                    MemTy::I64 => I::I64Load(memarg(*ty, *offset)),
                    MemTy::U8 => I::I32Load8U(memarg(*ty, *offset)),
                    MemTy::F64 => I::F64Load(memarg(*ty, *offset)),
                });
            }
            Expr::MemorySize => {
                w.instruction(&I::MemorySize(0));
            }
            Expr::MemoryGrow(o) => {
                self.op(w, o);
                w.instruction(&I::MemoryGrow(0));
            }
        }
    }

    /// A body. Generated code nests about three instructions a source level
    /// (about 770 deep at the parser's limit), so the walk keeps its place in a
    /// stack of its own, not the thread's: how deep code nests costs no stack
    /// here. Everything that does not nest is emitted by [`Self::flat`].
    fn list(&mut self, w: &mut WFunction, body: &[Inst]) -> Result<(), String> {
        /// Where the walk is in one nested body.
        enum At<'a> {
            /// Emitting these instructions.
            Body(std::slice::Iter<'a, Inst>),
            /// An `if`'s first branch is done: `else`, then this branch.
            Else(&'a [Inst]),
            /// The nested body is done: its `end`.
            End,
        }
        let mut stack = vec![At::Body(body.iter())];
        while let Some(top) = stack.last_mut() {
            match top {
                At::Body(rest) => match rest.next() {
                    None => {
                        stack.pop();
                    }
                    Some(Inst::Block(b)) => {
                        open(w, Nest::Block);
                        stack.push(At::End);
                        stack.push(At::Body(b.iter()));
                    }
                    Some(Inst::Loop(b)) => {
                        open(w, Nest::Loop);
                        stack.push(At::End);
                        stack.push(At::Body(b.iter()));
                    }
                    Some(Inst::If {
                        cond,
                        then,
                        otherwise,
                    }) => {
                        self.op(w, cond);
                        open(w, Nest::If);
                        stack.push(if otherwise.is_empty() {
                            At::End
                        } else {
                            At::Else(otherwise)
                        });
                        stack.push(At::Body(then.iter()));
                    }
                    // A value set here and read only by the next instruction is
                    // left for it. Everything that instruction pushes before it
                    // is a local, a global or a constant, which working the value
                    // out cannot change, so the order they are evaluated in is as
                    // good as before.
                    Some(Inst::Set(l, e))
                        if self.once[l.0 as usize]
                            && rest.as_slice().first().is_some_and(|next| {
                                let mut reads = 0;
                                operands(next, &mut |o| {
                                    if *o == Operand::Local(*l) {
                                        reads += 1;
                                    }
                                });
                                reads == 1
                            }) =>
                    {
                        self.held.borrow_mut().push((l.0, e.clone()));
                    }
                    Some(other) => self.flat(w, other)?,
                },
                At::Else(otherwise) => {
                    let otherwise: &[Inst] = otherwise;
                    open(w, Nest::Else);
                    *top = At::End;
                    stack.push(At::Body(otherwise.iter()));
                }
                At::End => {
                    close(w);
                    stack.pop();
                }
            }
        }
        Ok(())
    }

    /// One instruction that holds no others.
    #[inline(never)]
    fn flat(&mut self, w: &mut WFunction, i: &Inst) -> Result<(), String> {
        {
            match i {
                Inst::Set(l, e) => {
                    self.expr(w, e);
                    w.instruction(&I::LocalSet(l.0));
                }
                Inst::SetGlobal(g, o) => {
                    self.op(w, o);
                    w.instruction(&I::GlobalSet(g.0));
                }
                Inst::Store {
                    ty,
                    addr,
                    offset,
                    value,
                } => {
                    self.op(w, addr);
                    self.op(w, value);
                    w.instruction(&match ty {
                        MemTy::I32 => I::I32Store(memarg(*ty, *offset)),
                        MemTy::I64 => I::I64Store(memarg(*ty, *offset)),
                        MemTy::U8 => I::I32Store8(memarg(*ty, *offset)),
                        MemTy::F64 => I::F64Store(memarg(*ty, *offset)),
                    });
                }
                Inst::Copy { dst, src, len } => {
                    self.op(w, dst);
                    self.op(w, src);
                    self.op(w, len);
                    w.instruction(&I::MemoryCopy {
                        src_mem: 0,
                        dst_mem: 0,
                    });
                }
                Inst::Zero { dst, len } => {
                    self.op(w, dst);
                    w.instruction(&I::I32Const(0));
                    self.op(w, len);
                    w.instruction(&I::MemoryFill(0));
                }
                Inst::Call {
                    callee,
                    args,
                    results,
                } => {
                    for a in args {
                        self.op(w, a);
                    }
                    let idx = self
                        .index
                        .get(callee)
                        .ok_or_else(|| format!("no function {callee:?}"))?;
                    w.instruction(&I::Call(*idx));
                    for r in results.iter().rev() {
                        w.instruction(&I::LocalSet(r.0));
                    }
                }
                Inst::Block(_) | Inst::Loop(_) | Inst::If { .. } => {
                    unreachable!("`list` emits what nests")
                }
                Inst::Br(d) => {
                    w.instruction(&I::Br(*d));
                }
                Inst::BrIf(c, d) => {
                    self.op(w, c);
                    w.instruction(&I::BrIf(*d));
                }
                Inst::Return(vals) => {
                    for v in vals {
                        self.op(w, v);
                    }
                    w.instruction(&I::Return);
                }
                Inst::Trap => {
                    w.instruction(&I::Unreachable);
                }
                Inst::Pos(p) => {
                    let offset = w.byte_len() as u32;
                    // A statement that emits nothing shares its offset with the next:
                    // the later row wins.
                    match self.rows.last_mut() {
                        Some(last) if last.offset == offset => *last = LineRow { offset, pos: *p },
                        _ => self.rows.push(LineRow { offset, pos: *p }),
                    }
                }
                Inst::HostCall { .. }
                | Inst::Fault { .. }
                | Inst::Conserved { .. }
                | Inst::HostOp { .. }
                | Inst::Emit { .. }
                | Inst::RunBegin
                | Inst::RunEnd { .. } => {
                    return Err(format!(
                        "a host instruction reached the wasm backend: {i:?}"
                    ));
                }
            }
        }
        Ok(())
    }
}

/// What opens a nested run of instructions.
#[derive(Clone, Copy)]
enum Nest {
    Block,
    Loop,
    If,
    Else,
}

#[inline(never)]
fn open(w: &mut WFunction, nest: Nest) {
    w.instruction(&match nest {
        Nest::Block => I::Block(BlockType::Empty),
        Nest::Loop => I::Loop(BlockType::Empty),
        Nest::If => I::If(BlockType::Empty),
        Nest::Else => I::Else,
    });
}

#[inline(never)]
fn close(w: &mut WFunction) {
    w.instruction(&I::End);
}

fn bin(op: BinOp, t: ValTy) -> I<'static> {
    use BinOp::*;
    match (op, t) {
        (Add, ValTy::I32) => I::I32Add,
        (Sub, ValTy::I32) => I::I32Sub,
        (Mul, ValTy::I32) => I::I32Mul,
        (DivS, ValTy::I32) => I::I32DivS,
        (RemS, ValTy::I32) => I::I32RemS,
        (DivU, ValTy::I32) => I::I32DivU,
        (RemU, ValTy::I32) => I::I32RemU,
        (And, ValTy::I32) => I::I32And,
        (Or, ValTy::I32) => I::I32Or,
        (Xor, ValTy::I32) => I::I32Xor,
        (Shl, ValTy::I32) => I::I32Shl,
        (ShrS, ValTy::I32) => I::I32ShrS,
        (ShrU, ValTy::I32) => I::I32ShrU,
        (Eq, ValTy::I32) => I::I32Eq,
        (Ne, ValTy::I32) => I::I32Ne,
        (LtS, ValTy::I32) => I::I32LtS,
        (LeS, ValTy::I32) => I::I32LeS,
        (GtS, ValTy::I32) => I::I32GtS,
        (GeS, ValTy::I32) => I::I32GeS,
        (LtU, ValTy::I32) => I::I32LtU,
        (GeU, ValTy::I32) => I::I32GeU,
        (Add, ValTy::I64) => I::I64Add,
        (Sub, ValTy::I64) => I::I64Sub,
        (Mul, ValTy::I64) => I::I64Mul,
        (DivS, ValTy::I64) => I::I64DivS,
        (RemS, ValTy::I64) => I::I64RemS,
        (DivU, ValTy::I64) => I::I64DivU,
        (RemU, ValTy::I64) => I::I64RemU,
        (And, ValTy::I64) => I::I64And,
        (Or, ValTy::I64) => I::I64Or,
        (Xor, ValTy::I64) => I::I64Xor,
        (Shl, ValTy::I64) => I::I64Shl,
        (ShrS, ValTy::I64) => I::I64ShrS,
        (ShrU, ValTy::I64) => I::I64ShrU,
        (Eq, ValTy::I64) => I::I64Eq,
        (Ne, ValTy::I64) => I::I64Ne,
        (LtS, ValTy::I64) => I::I64LtS,
        (LeS, ValTy::I64) => I::I64LeS,
        (GtS, ValTy::I64) => I::I64GtS,
        (GeS, ValTy::I64) => I::I64GeS,
        (LtU, ValTy::I64) => I::I64LtU,
        (GeU, ValTy::I64) => I::I64GeU,
        (Add, ValTy::F64) => I::F64Add,
        (Sub, ValTy::F64) => I::F64Sub,
        (Mul, ValTy::F64) => I::F64Mul,
        (DivS, ValTy::F64) => I::F64Div,
        (Eq, ValTy::F64) => I::F64Eq,
        (Ne, ValTy::F64) => I::F64Ne,
        (LtS, ValTy::F64) => I::F64Lt,
        (LeS, ValTy::F64) => I::F64Le,
        (GtS, ValTy::F64) => I::F64Gt,
        (GeS, ValTy::F64) => I::F64Ge,
        (op, ValTy::F64 | ValTy::F32) => unreachable!("{op:?} on a float"),
    }
}
