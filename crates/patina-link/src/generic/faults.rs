//! How a run that faults says where and why, through the host's `guest.fault`
//! (`func(site: option<u32>, why: string)`), before it traps.
//!
//! **Where** is a site: an entry of the module's site table, which the backend writes
//! beside the code in the debug section ([`super::DEBUG_SECTION`]: each site's file,
//! line and column) and a host reads with [`super::sites::SiteTable`]. Lines never
//! ride in the code: a fault passes the number of its site, and the host turns it into
//! `scripts/bank.pta:9`. Which site a fault names:
//!
//! - **its own**, for a fault the code foresaw (`Inst::Fault`: an int that overflows,
//!   a split of more than a value holds): the expression it stands at;
//! - **the statement that called into the check**, for a fault of the runtime's own
//!   ([`crate::entries::FAIL_HERE`]: calls that wait nested too deep, a pause that
//!   waits for too much, a host call the host refused, an answer the host gave wrong).
//!   The module keeps one global, the *site register*: a statement sets it, from a
//!   constant, just before it calls a function that can fail the run so, and each
//!   export clears it. Only those calls carry anything; every other statement costs
//!   nothing at run time;
//! - **none**, for a check at a run's end ([`FAIL_RUN`]: the run still holds a
//!   conserved value), which no statement makes: the host names the run.
//!
//! **Why** is the reason's text: a foreseen fault's fixed words are a data segment, a
//! reason the run worked out (with the values it names) is its own text. A host that
//! names no `guest.fault` hears only the trap.
//!
//! The interpreter tier keeps the same rule: a fault of the runtime's own is at the
//! statement in progress in the frame that made the call.

use std::collections::{BTreeMap, BTreeSet};

use patina_ir::build::{FnBuilder, i32c, l};
use patina_ir::{
    BinOp, Callee, DataId, Expr, Function, GlobalId, Inst, Module, Operand, Site, SrcPos, ValTy,
    runtime,
};
use patina_wasm::abi::CoreSig;

use crate::entries::{FAIL_HERE, FAIL_JOINED};
use crate::scan;

/// `patina.generic.fail_run(why, len)`: the run fails at no statement, its reason
/// said with no site: a check at the run's end, which no statement made.
pub(super) const FAIL_RUN: &str = "patina.generic.fail_run";

/// The site register's value when no statement has set it since the export began.
const NO_SITE: i32 = -1;

/// What the module's faults say, and where.
#[derive(Default)]
pub(super) struct Faults {
    /// The host's `guest.fault`, if it names one.
    say: Option<CoreSig>,
    /// The site register: the statement that last called into code that can fail
    /// the run, when the host names `guest.fault`.
    at: Option<GlobalId>,
    /// Each foreseen fault's fixed reason, as a data segment.
    reasons: BTreeMap<String, (DataId, i32)>,
}

impl Faults {
    /// The reasons of every foreseen fault in `m`'s code, and the site register,
    /// for a host that names `guest.fault` (`say`); nothing for one that doesn't.
    pub(super) fn of(m: &mut Module, say: Option<&CoreSig>) -> Faults {
        let Some(say) = say else {
            return Faults::default();
        };
        let mut found = BTreeSet::new();
        for f in &m.functions {
            scan::each_inst(&f.body, &mut |i| {
                if let Inst::Fault {
                    reason, text: None, ..
                } = i
                {
                    found.insert(reason.clone());
                }
            });
        }
        let reasons = found
            .into_iter()
            .map(|r| {
                let d = m.data(r.as_bytes());
                let len = r.len() as i32;
                (r, (d, len))
            })
            .collect();
        Faults {
            say: Some(say.clone()),
            at: Some(m.global(NO_SITE)),
            reasons,
        }
    }

    /// A foreseen fault, rewritten onto `out`: its site and reason said through the
    /// host's `guest.fault`, if it names one, then a trap.
    pub(super) fn rewrite(
        &self,
        site: u32,
        reason: &str,
        text: Option<[Operand; 2]>,
        out: &mut Vec<Inst>,
    ) {
        if let Some(say) = &self.say {
            let why = match text {
                Some(worked_out) => Some(worked_out),
                None => self
                    .reasons
                    .get(reason)
                    .map(|(d, len)| [Operand::Data(*d), i32c(*len)]),
            };
            if let Some([p, n]) = why {
                out.push(Inst::Call {
                    callee: say_callee(say),
                    args: vec![i32c(1), i32c(site as i32), p, n],
                    results: vec![],
                });
            }
        }
        out.push(Inst::Trap);
    }

    /// What every fault needs once the module's code is all made: the functions that
    /// fail a run ([`FAIL_HERE`], [`FAIL_JOINED`], [`FAIL_RUN`]) where the code calls
    /// them, the host's `guest.fault` import, and the site register, set before each
    /// call a statement makes that can fail the run, and cleared where each export
    /// begins.
    pub(super) fn finish(&self, m: &mut Module) {
        if scan::module_calls(m, FAIL_JOINED) {
            m.functions.push(fail_joined_fn());
        }
        let here = scan::module_calls(m, FAIL_HERE);
        if here {
            m.functions.push(self.fail_fn(FAIL_HERE, self.at));
        }
        let run = scan::module_calls(m, FAIL_RUN);
        if run {
            m.functions.push(self.fail_fn(FAIL_RUN, None));
        }
        let Some(say) = &self.say else {
            return;
        };
        if calls_say(m, say) {
            m.imports.push(say.import());
        }
        if let (Some(at), true) = (self.at, here) {
            mark_statements(m, at);
            clear_at_exports(m, at);
        }
    }

    /// `name(why, len)`: the run ends, failed, its reason said through the host's
    /// `guest.fault` first when it names one: at the site register's statement
    /// (`at`), or at none.
    fn fail_fn(&self, name: &str, at: Option<GlobalId>) -> Function {
        let mut b = FnBuilder::new(name, vec![ValTy::I32, ValTy::I32], vec![]);
        if let Some(say) = &self.say {
            let (known, site) = match at {
                Some(g) => {
                    let site = b.set(ValTy::I32, Expr::Op(Operand::Global(g)));
                    let known = b.bin32(BinOp::Ne, l(site), i32c(NO_SITE));
                    (l(known), l(site))
                }
                None => (i32c(0), i32c(0)),
            };
            b.emit(Inst::Call {
                callee: say_callee(say),
                args: vec![known, site, l(b.param(0)), l(b.param(1))],
                results: vec![],
            });
        }
        b.emit(Inst::Trap);
        b.finish()
    }
}

fn say_callee(say: &CoreSig) -> Callee {
    Callee::Import {
        module: say.module.clone(),
        name: say.name.clone(),
    }
}

/// Whether `m`'s code calls the host's `guest.fault`.
fn calls_say(m: &Module, say: &CoreSig) -> bool {
    let mut found = false;
    for f in &m.functions {
        scan::each_inst(&f.body, &mut |i| {
            if let Inst::Call {
                callee: Callee::Import { module, name },
                ..
            } = i
            {
                found |= *module == say.module && *name == say.name;
            }
        });
    }
    found
}

/// [`FAIL_JOINED`]`(a, a_len, b, b_len, c, c_len)`: the three texts joined, then
/// [`FAIL_HERE`] with them as one reason: what was refused, and the host's words.
fn fail_joined_fn() -> Function {
    let mut b = FnBuilder::new(FAIL_JOINED, vec![ValTy::I32; 6], vec![]);
    let parts: Vec<_> = (0..3)
        .map(|i| (b.param(2 * i), b.param(2 * i + 1)))
        .collect();
    let ab = b.bin32(BinOp::Add, l(parts[0].1), l(parts[1].1));
    let total = b.bin32(BinOp::Add, l(ab), l(parts[2].1));
    let text = b.call_fn(runtime::ALLOC, vec![l(total), i32c(1)], &[ValTy::I32])[0];
    let at = b.set(ValTy::I32, Expr::Op(l(text)));
    for (p, n) in parts {
        b.emit(Inst::Copy {
            dst: l(at),
            src: l(p),
            len: l(n),
        });
        b.assign(at, Expr::Bin(BinOp::Add, ValTy::I32, l(at), l(n)));
    }
    b.call_fn(FAIL_HERE, vec![l(text), l(total)], &[]);
    b.emit(Inst::Trap);
    b.finish()
}

/// Every function that can fail the run through [`FAIL_HERE`] and holds no
/// statement of its own: the runtime's checks, and the glue that calls them, which
/// a statement calls into.
fn can_fail(m: &Module, statements: &BTreeSet<String>) -> BTreeSet<String> {
    let mut out = BTreeSet::from([FAIL_HERE.to_string(), FAIL_JOINED.to_string()]);
    loop {
        let before = out.len();
        for f in &m.functions {
            if statements.contains(&f.name) || out.contains(&f.name) {
                continue;
            }
            let mut reaches = false;
            scan::each_inst(&f.body, &mut |i| {
                if let Inst::Call {
                    callee: Callee::Func(n),
                    ..
                } = i
                {
                    reaches |= out.contains(n);
                }
            });
            if reaches {
                out.insert(f.name.clone());
            }
        }
        if out.len() == before {
            return out;
        }
    }
}

/// The site register `at` set before each call a statement makes into code that
/// can fail the run, to the site of the statement in progress (a site of the
/// module's table, added where none is yet).
fn mark_statements(m: &mut Module, at: GlobalId) {
    let statements: BTreeSet<String> = m
        .functions
        .iter()
        .filter(|f| scan::first_pos(&f.body).is_some())
        .map(|f| f.name.clone())
        .collect();
    let fails = can_fail(m, &statements);
    let mut sites: BTreeMap<SrcPos, u32> = BTreeMap::new();
    for (i, s) in m.sites.iter().enumerate() {
        sites.entry(s.pos).or_insert(i as u32);
    }
    let mut table = std::mem::take(&mut m.sites);
    for f in m.functions.iter_mut() {
        if !statements.contains(&f.name) {
            continue;
        }
        let mut current: Option<SrcPos> = None;
        let body = std::mem::take(&mut f.body);
        let marked = crate::rewrite::rewrite(body, |inst, out| {
            match &inst {
                Inst::Pos(p) => current = Some(*p),
                Inst::Call {
                    callee: Callee::Func(n),
                    ..
                } if fails.contains(n) => {
                    if let Some(p) = current {
                        let site = *sites.entry(p).or_insert_with(|| {
                            table.push(Site { pos: p });
                            table.len() as u32 - 1
                        });
                        out.push(Inst::SetGlobal(at, i32c(site as i32)));
                    }
                }
                _ => {}
            }
            out.push(inst);
            Ok::<(), std::convert::Infallible>(())
        });
        f.body = match marked {
            Ok(body) => body,
            Err(never) => match never {},
        };
    }
    m.sites = table;
}

/// Each export's function begins with the site register cleared: a run, a resume
/// or a served call starts at no statement. The allocator the host calls inside a
/// call it answers (`cabi_realloc`, to hand back a string) is no run, so it leaves
/// the register as the statement making that call set it.
fn clear_at_exports(m: &mut Module, at: GlobalId) {
    let exported: BTreeSet<String> = (m.exports.iter())
        .map(|e| e.func.clone())
        .filter(|f| f != runtime::REALLOC)
        .collect();
    for f in m
        .functions
        .iter_mut()
        .filter(|f| exported.contains(&f.name))
    {
        f.body.insert(0, Inst::SetGlobal(at, i32c(NO_SITE)));
    }
}
