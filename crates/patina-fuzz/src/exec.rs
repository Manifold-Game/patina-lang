//! A compiled program run two ways: in the PIR interpreter (`patina-interp`'s
//! [`World`]), and as the wasm the backend makes (`patina_wasm::assemble`) in
//! `wasmi`, a wasm interpreter that shares no code with either.
//!
//! The wasm path stands in for the engine's host where the front end's PIR still
//! asks it something, as the interpreter's world does: the heap (`patina.rt.alloc`),
//! the frames a failed call puts back (`patina.frames.save` and `.restore`), and a
//! fault (`Inst::Fault`, which a backend turns into its host's call and a trap).

use std::collections::BTreeMap;

use patina_interp::Val;
use patina_interp::front::Compiled;
use patina_interp::world::{ENTITY_ID, HANDLE, World};
use patina_ir::{Callee, Export, Import, Inst, Module, Operand, ValTy};

use crate::programs::{COMPONENT, Outcome};

/// How the wasm path assembles: no host reads its debug section, so it goes where a
/// host-neutral module keeps it.
const FUZZ_ASSEMBLY: patina_wasm::AssembleOptions<'static> = patina_wasm::AssembleOptions {
    producer: "patina-fuzz",
    debug_section: "patina.debug",
};

/// The bits of each answer, as [`Outcome`] has them.
fn bits(v: &[Val]) -> u64 {
    match v.first() {
        Some(Val::I64(n)) => *n as u64,
        Some(Val::I32(n)) => *n as u32 as u64,
        Some(Val::F64(x)) => x.to_bits(),
        Some(Val::F32(x)) => u64::from(x.to_bits()),
        None => 0,
    }
}

/// `go` run in the interpreter, then each of `names` read back.
pub fn interp(c: &Compiled, names: &[String]) -> Result<Outcome, String> {
    let mut w = World::new(c);
    match w.call(&format!("{COMPONENT}.go"), &[]) {
        Ok(_) => Ok(Outcome::Done(
            names
                .iter()
                .map(|n| (n.clone(), bits(&w.var(COMPONENT, n))))
                .collect(),
        )),
        Err(patina_interp::Trap::Fault { reason, .. }) => Ok(Outcome::Fault(reason)),
        Err(other) => Err(format!("the interpreter stopped: {other:?}")),
    }
}

/// The import a fault becomes: `(site, text pointer, text length)`, the length -1
/// when the reason is the fault's own words.
const FAULT: &str = "fault";

fn operand_ty(f: &patina_ir::Function, o: &Operand) -> ValTy {
    match o {
        Operand::Local(l) => f.locals[l.0 as usize],
        Operand::I32(_) | Operand::Data(_) | Operand::Global(_) => ValTy::I32,
        Operand::I64(_) => ValTy::I64,
        Operand::F64(_) => ValTy::F64,
        Operand::F32(_) => ValTy::F32,
    }
}

/// What a module's PIR asks of a host, made wasm: each call of a function the module
/// does not define becomes an import (module `host`), each fault a call of the
/// `fault` import and a trap, and a run's marks nothing. Every function is exported
/// by its name. The faults' words, by their number.
fn machine(mut m: Module) -> Result<(Module, Vec<String>), String> {
    let defined: std::collections::BTreeSet<String> =
        m.functions.iter().map(|f| f.name.clone()).collect();
    let mut imports: BTreeMap<String, (Vec<ValTy>, Vec<ValTy>)> = BTreeMap::new();
    let mut reasons = Vec::new();
    fn walk(
        f: &patina_ir::Function,
        body: Vec<Inst>,
        defined: &std::collections::BTreeSet<String>,
        imports: &mut BTreeMap<String, (Vec<ValTy>, Vec<ValTy>)>,
        reasons: &mut Vec<String>,
    ) -> Result<Vec<Inst>, String> {
        let mut out = Vec::with_capacity(body.len());
        for i in body {
            match i {
                Inst::Call {
                    callee: Callee::Func(name),
                    args,
                    results,
                } if !defined.contains(&name) => {
                    let params = args.iter().map(|a| operand_ty(f, a)).collect();
                    let res = results.iter().map(|l| f.locals[l.0 as usize]).collect();
                    imports.entry(name.clone()).or_insert((params, res));
                    out.push(Inst::Call {
                        callee: Callee::Import {
                            module: "host".into(),
                            name,
                        },
                        args,
                        results,
                    });
                }
                Inst::Fault {
                    site, reason, text, ..
                } => {
                    let n = reasons.len() as i32;
                    reasons.push(reason);
                    let [p, len] = text.unwrap_or([Operand::I32(0), Operand::I32(-1)]);
                    out.push(Inst::Call {
                        callee: Callee::Import {
                            module: "host".into(),
                            name: FAULT.into(),
                        },
                        args: vec![Operand::I32(n), Operand::I32(site as i32), p, len],
                        results: vec![],
                    });
                    out.push(Inst::Trap);
                }
                Inst::RunBegin | Inst::RunEnd { .. } => {}
                Inst::Block(b) => out.push(Inst::Block(walk(f, b, defined, imports, reasons)?)),
                Inst::Loop(b) => out.push(Inst::Loop(walk(f, b, defined, imports, reasons)?)),
                Inst::If {
                    cond,
                    then,
                    otherwise,
                } => out.push(Inst::If {
                    cond,
                    then: walk(f, then, defined, imports, reasons)?,
                    otherwise: walk(f, otherwise, defined, imports, reasons)?,
                }),
                i @ (Inst::HostCall { .. }
                | Inst::Conserved { .. }
                | Inst::HostOp { .. }
                | Inst::Emit { .. }) => {
                    return Err(format!(
                        "a host instruction the fuzz host has no answer for: {i:?}"
                    ));
                }
                other => out.push(other),
            }
        }
        Ok(out)
    }
    let mut functions = std::mem::take(&mut m.functions);
    for f in &mut functions {
        let body = std::mem::take(&mut f.body);
        f.body = walk(f, body, &defined, &mut imports, &mut reasons)?;
    }
    m.functions = functions;
    imports.insert(
        FAULT.into(),
        (vec![ValTy::I32, ValTy::I32, ValTy::I32, ValTy::I32], vec![]),
    );
    for (name, (params, results)) in imports {
        m.imports.push(Import {
            module: "host".into(),
            name,
            params,
            results,
        });
    }
    m.exports = m
        .functions
        .iter()
        .map(|f| Export {
            name: f.name.clone(),
            func: f.name.clone(),
        })
        .collect();
    Ok((m, reasons))
}

/// The host a wasm run sees.
struct Host {
    heap: u32,
    frames: Vec<(u32, u32)>,
    saved: Vec<Vec<Vec<u8>>>,
    /// The fault that ended the run: its words.
    fault: Option<String>,
    reasons: Vec<String>,
    memory: Option<wasmi::Memory>,
}

fn wt(t: ValTy) -> wasmi::ValType {
    match t {
        ValTy::I32 => wasmi::ValType::I32,
        ValTy::I64 => wasmi::ValType::I64,
        ValTy::F64 => wasmi::ValType::F64,
        ValTy::F32 => wasmi::ValType::F32,
    }
}

fn alloc(caller: &mut wasmi::Caller<'_, Host>, size: u32, align: u32) -> Result<u32, wasmi::Error> {
    let mem = caller.data().memory.expect("the memory");
    let align = align.max(1);
    let at = (caller.data().heap + align - 1) & !(align - 1);
    let end = at + size;
    let have = mem.data_size(&*caller) as u32;
    if end > have {
        let pages = u64::from((end - have).div_ceil(65536));
        mem.grow(&mut *caller, pages)
            .map_err(|e| wasmi::Error::new(format!("memory: {e}")))?;
    }
    caller.data_mut().heap = end;
    Ok(at)
}

/// A compiled module instantiated in `wasmi`, its frames laid out as the
/// interpreter's world lays them out (every var at zero).
pub struct Instance {
    store: wasmi::Store<Host>,
    instance: wasmi::Instance,
    memory: wasmi::Memory,
    ctx: u32,
}

/// What a call of the module gave.
#[derive(Clone, Debug, PartialEq)]
pub enum Called {
    /// Its results, as bits.
    Done(Vec<u64>),
    /// A fault, with its words.
    Fault(String),
}

impl Instance {
    pub fn new(c: &Compiled) -> Result<Instance, String> {
        use wasmi::{Caller, Engine, Linker, Store, Val as W};

        let (module, reasons) = machine(c.module.clone())?;
        let core = patina_wasm::assemble(&module, &FUZZ_ASSEMBLY)?;
        let engine = Engine::default();
        let wmod = wasmi::Module::new(&engine, &core.bytes[..])
            .map_err(|e| format!("wasmi refuses the module: {e}"))?;
        let mut store = Store::new(
            &engine,
            Host {
                heap: core.heap_base,
                frames: Vec::new(),
                saved: Vec::new(),
                fault: None,
                reasons,
                memory: None,
            },
        );
        let mut linker = <Linker<Host>>::new(&engine);
        for im in &module.imports {
            let ty = wasmi::FuncType::new(
                im.params.iter().map(|t| wt(*t)),
                im.results.iter().map(|t| wt(*t)),
            );
            let name = im.name.clone();
            linker
                .func_new(
                    "host",
                    &im.name,
                    ty,
                    move |mut caller: Caller<'_, Host>, args: &[W], out: &mut [W]| {
                        host_call(&name, &mut caller, args, out)
                    },
                )
                .map_err(|e| format!("linking: {e}"))?;
        }
        let instance = linker
            .instantiate_and_start(&mut store, &wmod)
            .map_err(|e| format!("instantiating: {e}"))?;
        let memory = instance
            .get_memory(&store, "memory")
            .ok_or("the module exports no memory")?;
        store.data_mut().memory = Some(memory);
        let mut me = Instance {
            store,
            instance,
            memory,
            ctx: 0,
        };
        // A table of each component's frame, and each frame zeroed.
        me.ctx = me.setup((c.components.len() as u32 * 4).max(4), 8)?;
        for (ci, layout) in c.layouts.iter().enumerate() {
            let size = layout.size.max(8);
            let at = me.setup(size, 8)?;
            me.store.data_mut().frames.push((at, size));
            let ctx = me.ctx;
            me.memory
                .write(
                    &mut me.store,
                    (ctx + patina_ir::lower::ctx_offset(ci as u16)) as usize,
                    &(at as i32).to_le_bytes(),
                )
                .map_err(|e| format!("the frame table: {e}"))?;
        }
        Ok(me)
    }

    fn setup(&mut self, size: u32, align: u32) -> Result<u32, String> {
        let h = self.store.data_mut();
        let at = (h.heap + align - 1) & !(align - 1);
        h.heap = at + size;
        let end = h.heap;
        let have = self.memory.data_size(&self.store) as u32;
        if end > have {
            self.memory
                .grow(&mut self.store, u64::from((end - have).div_ceil(65536)))
                .map_err(|e| format!("memory: {e}"))?;
        }
        Ok(at)
    }

    /// Call `qualified` (`L.go`) on the entity, with its own arguments after the
    /// handler's prefix, as the interpreter's world calls it.
    pub fn call(&mut self, qualified: &str, args: &[Val]) -> Result<Called, String> {
        use wasmi::Val as W;
        let f = self
            .instance
            .get_func(&self.store, qualified)
            .ok_or_else(|| format!("no `{qualified}` exported"))?;
        let mut all = vec![W::I32(self.ctx as i32), W::I64(HANDLE), W::I64(ENTITY_ID)];
        all.extend(args.iter().map(|a| match a {
            Val::I32(n) => W::I32(*n),
            Val::I64(n) => W::I64(*n),
            Val::F64(x) => W::F64((*x).into()),
            Val::F32(x) => W::F32((*x).into()),
        }));
        let ty = f.ty(&self.store);
        let mut out: Vec<W> = ty.results().iter().map(|t| W::default_for_ty(*t)).collect();
        match f.call(&mut self.store, &all, &mut out) {
            Ok(()) => Ok(Called::Done(
                out.iter()
                    .map(|v| match v {
                        W::I32(n) => *n as u32 as u64,
                        W::I64(n) => *n as u64,
                        W::F64(x) => f64::from(*x).to_bits(),
                        W::F32(x) => u64::from(f32::from(*x).to_bits()),
                        _ => 0,
                    })
                    .collect(),
            )),
            Err(e) => match self.store.data_mut().fault.take() {
                Some(words) => Ok(Called::Fault(words)),
                None => Err(format!("the wasm trapped: {e}")),
            },
        }
    }

    /// The bits of var `name` of `component`'s frame.
    pub fn var(&self, c: &Compiled, component: &str, name: &str) -> Result<u64, String> {
        let ci = c.component(component);
        let i = c.components[ci]
            .vars
            .iter()
            .position(|v| v.name == name)
            .ok_or_else(|| format!("no var `{name}`"))?;
        let slot = c.layouts[ci].slots[i];
        let tys = patina_ir::lower::flat(slot.ty);
        let width = if tys.first() == Some(&ValTy::I32) {
            4
        } else {
            8
        };
        let mut buf = [0u8; 8];
        let frame = self.store.data().frames[ci].0;
        self.memory
            .read(
                &self.store,
                (frame + slot.offset) as usize,
                &mut buf[..width],
            )
            .map_err(|e| format!("reading `{name}`: {e}"))?;
        Ok(u64::from_le_bytes(buf))
    }
}

fn host_call(
    name: &str,
    caller: &mut wasmi::Caller<'_, Host>,
    args: &[wasmi::Val],
    out: &mut [wasmi::Val],
) -> Result<(), wasmi::Error> {
    use wasmi::Val as W;
    let i32_of = |v: &W| v.i32().unwrap_or(0);
    match name {
        FAULT => {
            let n = i32_of(&args[0]) as usize;
            let (p, len) = (i32_of(&args[2]), i32_of(&args[3]));
            let words = if len < 0 {
                caller.data().reasons[n].clone()
            } else {
                let mem = caller.data().memory.expect("the memory");
                let mut buf = vec![0u8; len as usize];
                mem.read(&*caller, p as usize, &mut buf)
                    .map_err(|e| wasmi::Error::new(format!("fault text: {e}")))?;
                String::from_utf8_lossy(&buf).into_owned()
            };
            caller.data_mut().fault = Some(words);
        }
        patina_ir::runtime::ALLOC | patina_ir::runtime::ALLOC_BARE => {
            let at = alloc(caller, i32_of(&args[0]) as u32, i32_of(&args[1]) as u32)?;
            out[0] = W::I32(at as i32);
        }
        patina_ir::SAVE_FRAMES => {
            let mem = caller.data().memory.expect("the memory");
            let mut snap = Vec::new();
            for (at, size) in caller.data().frames.clone() {
                let mut buf = vec![0u8; size as usize];
                mem.read(&*caller, at as usize, &mut buf)
                    .map_err(|e| wasmi::Error::new(format!("save: {e}")))?;
                snap.push(buf);
            }
            caller.data_mut().saved.push(snap);
            out[0] = W::I32(caller.data().saved.len() as i32 - 1);
        }
        patina_ir::RESTORE_FRAMES => {
            let mem = caller.data().memory.expect("the memory");
            let snap = caller.data().saved[i32_of(&args[1]) as usize].clone();
            for ((at, _), bytes) in caller.data().frames.clone().into_iter().zip(snap) {
                mem.write(&mut *caller, at as usize, &bytes)
                    .map_err(|e| wasmi::Error::new(format!("restore: {e}")))?;
            }
        }
        patina_ir::FLUSH_FRAMES | patina_ir::RELOAD_FRAMES => {}
        n if n.starts_with("patina.guard.") => out[0] = W::I32(1),
        other => {
            return Err(wasmi::Error::new(format!("no stub for `{other}`")));
        }
    }
    Ok(())
}

/// `go` run as wasm, then each of `names` read back from its frame.
pub fn wasm(c: &Compiled, names: &[String]) -> Result<Outcome, String> {
    let mut inst = Instance::new(c)?;
    match inst.call(&format!("{COMPONENT}.go"), &[])? {
        Called::Fault(words) => Ok(Outcome::Fault(words)),
        Called::Done(_) => Ok(Outcome::Done(
            names
                .iter()
                .map(|n| Ok((n.clone(), inst.var(c, COMPONENT, n)?)))
                .collect::<Result<_, String>>()?,
        )),
    }
}
