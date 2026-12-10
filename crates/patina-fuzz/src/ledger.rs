//! Programs that move a conserved amount, and the law they keep.
//!
//! [`program`] writes one to three mods on the toy host. The first declares `pub stock
//! Coins`; every mod uses it, and some use the mods before them. Each mod's actor
//! (`B0`, `B1`, …) keeps coins in a `vault` and in `boxes` (a map, a cell an entry),
//! and counts what it makes and ends in two plain vars, `minted` and `burned`. Its
//! bodies make coins (`Coins.mint`), merge and split them, burn them, hand them to a
//! dependency (`deposit`) and take them from one (`withdraw`, which fails when the
//! vault holds too little), call a dependency's `risky`, which mints and may fail
//! after, and call functions of their own that move coins and fail half way
//! (`mv<i>() ?? …`), so a transfer is undone in every mod it reached. A split of a held
//! value that asks for more than it holds faults the run, which keeps nothing.
//!
//! The law: what the ledger's cells hold, all mods together, is what was minted less
//! what was burned. The counters are vars, undone with the run or the call that changed
//! them as the ledger's cells are, so after every run the cells' sum must be the sum of
//! every mod's `audit()` (`minted - burned`); and a run that faults changes no cell.

use std::fmt::Write as _;

use crate::rng::Rng;

/// A statement of a body.
#[derive(Clone, Debug)]
pub enum Op {
    /// `count` minted into the vault.
    Mint(i64),
    /// `count` split off the vault and burned, when it holds that much.
    Burn(i64),
    /// `count` split off the vault and handed to dependency `j`'s `deposit`.
    Give(usize, i64),
    /// `count` withdrawn from dependency `j`, when it holds that much, into the vault.
    Take(usize, i64),
    /// `a` split off the vault, then `b` split off that (a fault when `b > a`), both
    /// merged back.
    Chain(i64, i64),
    /// `count` split off the vault into box `key`, what the box held merged in first.
    Box(i64, i64),
    /// Box `key` emptied into the vault.
    Unbox(i64),
    /// Dependency `j`'s `risky(count)`, handled with `?? 0`.
    Risky(usize, i64),
    /// The mod's own `mv<i>()`, handled.
    Move(usize),
    /// `count` minted and burned while held.
    Spend(i64),
    /// `print` of the vault's count.
    Show,
}

/// A function `mv<i>() fails No`: its moves, then `fail .no` when the vault holds more
/// than `over`, then more moves.
#[derive(Clone, Debug)]
pub struct Mv {
    pub before: Vec<Op>,
    pub over: i64,
    pub after: Vec<Op>,
}

/// One mod.
#[derive(Clone, Debug)]
pub struct Mod {
    /// The mods before it it uses (always the first, which declares the stock).
    pub deps: Vec<usize>,
    pub mvs: Vec<Mv>,
    pub start: Vec<Op>,
    pub tick: Option<Vec<Op>>,
}

/// A program, and how many ticks it runs.
#[derive(Clone, Debug)]
pub struct Program {
    pub mods: Vec<Mod>,
    pub ticks: u32,
    /// Whether the last run asks the last mod's `grab`, which ends holding coins: the
    /// toy refuses the run, which faults and keeps nothing.
    pub grab: bool,
}

// ---- writing ----------------------------------------------------------------------

fn ops(out: &mut String, k: usize, body: &[Op], d: usize, id: &mut usize) {
    for op in body {
        *id += 1;
        let i = *id;
        let pad = "    ".repeat(d);
        let lines = match op {
            Op::Mint(c) => format!("vault.merge(Coins.mint({c}, reason: \"made\"))\nminted += {c}"),
            Op::Burn(c) => format!(
                "if let x{i}: Coins = vault.split({c}) {{\n    x{i}.burn(\"ended\")\n    burned += {c}\n}}"
            ),
            Op::Give(j, c) => {
                format!("if let x{i}: Coins = vault.split({c}) {{\n    b{j}.deposit(x{i})\n}}")
            }
            Op::Take(j, c) => {
                format!("if let x{i}: Coins = b{j}.withdraw({c}) {{\n    vault.merge(x{i})\n}}")
            }
            Op::Chain(a, b) => format!(
                "if let x{i}: Coins = vault.split({a}) {{\n    let y{i} = x{i}.split({b})\n    vault.merge(x{i})\n    vault.merge(y{i})\n}}"
            ),
            Op::Box(key, c) => format!(
                "if let x{i}: Coins = vault.split({c}) {{\n    if let o{i}: Coins = boxes.remove({key}) {{\n        vault.merge(o{i})\n    }}\n    boxes[{key}] = x{i}\n}}"
            ),
            Op::Unbox(key) => {
                format!("if let x{i}: Coins = boxes.remove({key}) {{\n    vault.merge(x{i})\n}}")
            }
            Op::Risky(j, c) => format!("let r{i} = b{j}.risky({c}) ?? 0"),
            Op::Move(m) => format!("mv{m}() ?? print(\"b{k} mv{m} refused\")"),
            Op::Spend(c) => format!(
                "let z{i} = Coins.mint({c}, reason: \"spent\")\nminted += {c}\nz{i}.burn(\"spent\")\nburned += {c}"
            ),
            Op::Show => format!("print(\"b{k} {i} holds {{vault.value}}\")"),
        };
        for l in lines.lines() {
            let _ = writeln!(out, "{pad}{l}");
        }
    }
}

impl Program {
    /// The entry that reads mod `k`'s count of what it made less what it ended.
    pub fn audit(k: usize) -> String {
        format!("m{k}::B{k}.audit")
    }

    /// The last mod's `grab`.
    pub fn grab_entry(&self) -> String {
        let k = self.mods.len() - 1;
        format!("m{k}::B{k}.grab")
    }

    /// The program in the toy's format of several mods (with no plan: the test runs
    /// it a run at a time).
    pub fn source(&self) -> String {
        let mut out = String::new();
        let mut id = 0;
        for (k, m) in self.mods.iter().enumerate() {
            let mut head = format!("// mod m{k}");
            if !m.deps.is_empty() {
                let uses: Vec<String> = m.deps.iter().map(|d| format!("m{d}")).collect();
                head += &format!(" uses {}", uses.join(", "));
            }
            let _ = writeln!(out, "{head}");
            if k == 0 {
                let _ = writeln!(out, "pub stock Coins\n");
            }
            let _ = writeln!(out, "pub enum No{k} {{ no }}\n");
            let _ = writeln!(out, "pub actor B{k} {{");
            for d in &m.deps {
                let _ = writeln!(out, "    needs b{d}: B{d}");
            }
            out += "    var vault: Coins = Coins.zero\n";
            out += "    var boxes: [int: Coins] = [:]\n";
            out += "    pub var minted = 0\n    pub var burned = 0\n";
            out += "\n    pub fn deposit(c: Coins) {\n        vault.merge(c)\n    }\n";
            out += "\n    pub fn withdraw(n: int) -> Coins fails StockError {\n        let c = try vault.split(n)\n        return c\n    }\n";
            let _ = writeln!(
                out,
                "\n    pub fn risky(n: int) -> int fails No{k} {{\n        vault.merge(Coins.mint(n, reason: \"risked\"))\n        minted += n\n        if vault.value % 2 == 0 {{\n            fail .no\n        }}\n        return n\n    }}"
            );
            for (i, mv) in m.mvs.iter().enumerate() {
                let _ = writeln!(out, "\n    fn mv{i}() fails No{k} {{");
                ops(&mut out, k, &mv.before, 2, &mut id);
                let _ = writeln!(
                    out,
                    "        if vault.value > {} {{\n            fail .no\n        }}",
                    mv.over
                );
                ops(&mut out, k, &mv.after, 2, &mut id);
                out += "    }\n";
            }
            out += "\n    on start {\n";
            ops(&mut out, k, &m.start, 2, &mut id);
            out += "    }\n";
            if let Some(t) = &m.tick {
                out += "\n    on tick {\n";
                ops(&mut out, k, t, 2, &mut id);
                out += "    }\n";
            }
            out += "\n    fn audit() -> int => minted - burned\n";
            out += "\n    fn grab() -> Coins {\n        let c = vault.split(1) ?? return Coins.mint(0, reason: \"none\")\n        return c\n    }\n";
            out += "}\n";
        }
        out
    }
}

// ---- generating -------------------------------------------------------------------

fn op(rng: &mut Rng, deps: &[usize], mvs: usize) -> Op {
    let c = rng.range(0, 8);
    let dep = |rng: &mut Rng| (!deps.is_empty()).then(|| *rng.pick(deps));
    match rng.below(13) {
        0 | 1 => Op::Mint(1 + rng.range(0, 9)),
        2 => Op::Burn(c),
        3 => dep(rng).map_or(Op::Show, |j| Op::Give(j, c)),
        4 => dep(rng).map_or(Op::Show, |j| Op::Take(j, c)),
        5 => {
            // Now and then more than the part holds: a fault.
            let over = if rng.chance(1, 8) { 3 } else { 0 };
            let b = rng.range(0, c + over);
            Op::Chain(c, b)
        }
        6 => Op::Box(rng.range(0, 3), c),
        7 => Op::Unbox(rng.range(0, 3)),
        8 => dep(rng).map_or(Op::Spend(c), |j| Op::Risky(j, 1 + c)),
        9 if mvs > 0 => Op::Move(rng.index(mvs)),
        10 => Op::Spend(c),
        _ => Op::Show,
    }
}

fn body(rng: &mut Rng, deps: &[usize], mvs: usize, n: u64) -> Vec<Op> {
    (0..n).map(|_| op(rng, deps, mvs)).collect()
}

/// A program of one to three mods.
pub fn program(rng: &mut Rng) -> Program {
    let count = 1 + rng.below(3) as usize;
    let mut mods = Vec::new();
    for k in 0..count {
        let mut deps: Vec<usize> = (1..k).filter(|_| rng.chance(1, 2)).collect();
        if k > 0 {
            deps.insert(0, 0);
        }
        // A mod's own moves call no other move: no recursion.
        let mvs = (0..rng.below(3))
            .map(|_| {
                let n = rng.below(4);
                let before = body(rng, &deps, 0, n);
                let n = rng.below(3);
                let after = body(rng, &deps, 0, n);
                Mv {
                    before,
                    over: rng.range(0, 20),
                    after,
                }
            })
            .collect::<Vec<_>>();
        let n = 3 + rng.below(6);
        let start = body(rng, &deps, mvs.len(), n);
        let tick = rng.chance(2, 3).then(|| {
            let n = 1 + rng.below(4);
            body(rng, &deps, mvs.len(), n)
        });
        mods.push(Mod {
            deps,
            mvs,
            start,
            tick,
        });
    }
    Program {
        mods,
        ticks: rng.below(4) as u32,
        grab: rng.chance(1, 4),
    }
}

// ---- shrinking --------------------------------------------------------------------

impl Program {
    /// The program with one op dropped, every way, or its ticks or its grab cut.
    pub fn smaller(&self) -> Vec<Program> {
        let mut out = Vec::new();
        if self.ticks > 0 {
            out.push(Program {
                ticks: self.ticks - 1,
                ..self.clone()
            });
        }
        if self.grab {
            out.push(Program {
                grab: false,
                ..self.clone()
            });
        }
        for k in 0..self.mods.len() {
            let mut bodies = vec![self.mods[k].start.len()];
            bodies.push(self.mods[k].tick.as_ref().map_or(0, Vec::len));
            for mv in &self.mods[k].mvs {
                bodies.push(mv.before.len());
                bodies.push(mv.after.len());
            }
            for (b, len) in bodies.into_iter().enumerate() {
                for i in 0..len {
                    let mut p = self.clone();
                    let m = &mut p.mods[k];
                    let list = match b {
                        0 => &mut m.start,
                        1 => m.tick.as_mut().expect("a tick"),
                        b => {
                            let mv = &mut m.mvs[(b - 2) / 2];
                            if b % 2 == 0 {
                                &mut mv.before
                            } else {
                                &mut mv.after
                            }
                        }
                    };
                    list.remove(i);
                    out.push(p);
                }
            }
        }
        out
    }
}
