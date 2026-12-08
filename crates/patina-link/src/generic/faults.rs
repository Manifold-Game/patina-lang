//! A fault the code foresaw (`Inst::Fault`: an int that overflows, a split of more
//! than a value holds), said to the host before the run traps.
//!
//! A host that names `guest.fault` (`func(why: string)`) is told where the fault is and
//! why, in one line: the file and line of its site, then its reason, with the values it
//! names when the run worked them out (`scripts/bank.pta:9: split of 10 from a value
//! that holds 5`). The module then traps, as on a host that names none, which hears
//! only the trap. The line's fixed part is a data segment; a reason the run worked out
//! is joined to it by [`FAULT_TEXT`].
//!
//! A fault of the runtime's own ([`crate::entries::FAIL_HERE`]: calls that wait
//! nested too deep, a task's bytes that don't read) has no site: its reason alone is
//! said, then the run traps.

use std::collections::BTreeMap;

use patina_ir::build::{FnBuilder, i32c, l};
use patina_ir::{BinOp, Callee, DataId, Function, Inst, Module, Operand, ValTy, runtime};
use patina_wasm::abi::CoreSig;

use crate::scan;

/// `patina.fault_text(where, where_len, why, why_len)`: the fault's place and the
/// reason the run worked out, joined, said through the host's `guest.fault`.
pub(super) const FAULT_TEXT: &str = "patina.fault_text";

/// Each fault's line, made before the rewrite of host instructions.
#[derive(Default)]
pub(super) struct Faults {
    /// The host's `guest.fault`, if it names one.
    say: Option<CoreSig>,
    /// A fault's site and fixed reason: its whole line (`file:line: reason`).
    lines: BTreeMap<(u32, String), (DataId, i32)>,
    /// A fault's site: its place alone (`file:line: `), for a reason the run works out.
    places: BTreeMap<u32, (DataId, i32)>,
    /// Whether any fault's reason is worked out by the run.
    worked_out: bool,
    /// Whether the module's code fails the run with a reason of the runtime's own
    /// ([`crate::entries::FAIL_HERE`]).
    fail_here: bool,
}

impl Faults {
    /// The lines of every fault in `m`'s code, as data segments, for a host that
    /// names `guest.fault` (`say`); nothing for one that doesn't.
    pub(super) fn of(m: &mut Module, say: Option<&CoreSig>) -> Faults {
        let fail_here = scan::module_calls(m, crate::entries::FAIL_HERE);
        let Some(say) = say else {
            return Faults {
                fail_here,
                ..Faults::default()
            };
        };
        let mut found = Vec::new();
        for f in &m.functions {
            scan::each_inst(&f.body, &mut |i| {
                if let Inst::Fault {
                    site, reason, text, ..
                } = i
                {
                    found.push((*site, reason.clone(), text.is_some()));
                }
            });
        }
        let mut out = Faults {
            say: Some(say.clone()),
            fail_here,
            ..Faults::default()
        };
        for (site, reason, worked_out) in found {
            let place = place(m, site);
            if worked_out {
                let d = m.data(place.as_bytes());
                out.places.insert(site, (d, place.len() as i32));
                out.worked_out = true;
            } else {
                let line = format!("{place}{reason}");
                let d = m.data(line.as_bytes());
                out.lines.insert((site, reason), (d, line.len() as i32));
            }
        }
        out
    }

    /// The import of the host's `guest.fault`, when a fault says why through it.
    pub(super) fn import(&self) -> Option<patina_ir::Import> {
        let used = self.worked_out || self.fail_here || !self.lines.is_empty();
        self.say.as_ref().filter(|_| used).map(CoreSig::import)
    }

    /// A fault, rewritten onto `out`: its line said through the host's `guest.fault`,
    /// if it names one, then a trap.
    pub(super) fn rewrite(
        &self,
        site: u32,
        reason: &str,
        text: Option<[Operand; 2]>,
        out: &mut Vec<Inst>,
    ) {
        if let Some(say) = &self.say {
            match text {
                Some([p, n]) => {
                    if let Some((d, len)) = self.places.get(&site) {
                        out.push(Inst::Call {
                            callee: Callee::Func(FAULT_TEXT.into()),
                            args: vec![Operand::Data(*d), i32c(*len), p, n],
                            results: vec![],
                        });
                    }
                }
                None => {
                    if let Some((d, len)) = self.lines.get(&(site, reason.to_string())) {
                        out.push(Inst::Call {
                            callee: Callee::Import {
                                module: say.module.clone(),
                                name: say.name.clone(),
                            },
                            args: vec![Operand::Data(*d), i32c(*len)],
                            results: vec![],
                        });
                    }
                }
            }
        }
        out.push(Inst::Trap);
    }

    /// [`FAULT_TEXT`], when a fault's reason is worked out by the run, and
    /// [`crate::entries::FAIL_HERE`], when the code calls it.
    pub(super) fn functions(&self) -> Vec<Function> {
        let mut out = Vec::new();
        if self.fail_here {
            out.push(self.fail_here_fn());
        }
        out.extend(self.fault_text_fn());
        out
    }

    /// [`crate::entries::FAIL_HERE`]`(why, len)`: the run ends, failed, its reason
    /// said through the host's `guest.fault` first when it names one. The runtime's
    /// check has no site, so the line names no place.
    fn fail_here_fn(&self) -> Function {
        let mut b = FnBuilder::new(
            crate::entries::FAIL_HERE,
            vec![ValTy::I32, ValTy::I32],
            vec![],
        );
        if let Some(say) = &self.say {
            b.emit(Inst::Call {
                callee: Callee::Import {
                    module: say.module.clone(),
                    name: say.name.clone(),
                },
                args: vec![l(b.param(0)), l(b.param(1))],
                results: vec![],
            });
        }
        b.emit(Inst::Trap);
        b.finish()
    }

    /// [`FAULT_TEXT`], when a fault's reason is worked out by the run.
    fn fault_text_fn(&self) -> Option<Function> {
        let say = self.say.as_ref().filter(|_| self.worked_out)?;
        let mut b = FnBuilder::new(FAULT_TEXT, vec![ValTy::I32; 4], vec![]);
        let (at, at_len, why, why_len) = (b.param(0), b.param(1), b.param(2), b.param(3));
        let total = b.bin32(BinOp::Add, l(at_len), l(why_len));
        let line = b.call_fn(runtime::ALLOC, vec![l(total), i32c(1)], &[ValTy::I32])[0];
        b.emit(Inst::Copy {
            dst: l(line),
            src: l(at),
            len: l(at_len),
        });
        let rest = b.bin32(BinOp::Add, l(line), l(at_len));
        b.emit(Inst::Copy {
            dst: l(rest),
            src: l(why),
            len: l(why_len),
        });
        b.emit(Inst::Call {
            callee: Callee::Import {
                module: say.module.clone(),
                name: say.name.clone(),
            },
            args: vec![l(line), l(total)],
            results: vec![],
        });
        Some(b.finish())
    }
}

/// Where site `site` is, as a fault's line starts: `scripts/bank.pta:9: `.
fn place(m: &Module, site: u32) -> String {
    let Some(pos) = m.sites.get(site as usize).map(|s| s.pos) else {
        return String::new();
    };
    match m.files.get(pos.file as usize) {
        Some(f) => format!("{}:{}: ", f.path, pos.line),
        None => format!("line {}: ", pos.line),
    }
}
