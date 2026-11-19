//! The speed benchmark's five compute kernels, in plain Rust as a Rust mod author
//! writes them (`docs/performance.md`). One source for both of Rust's rows: the
//! native bench (`bench/native`) and the Rust wasm guest (`bench/rust-guest`), so the
//! two run the same code. Each returns an int checksum every language must agree on.
//!
//! The kernels never overflow an `i64`, so Rust's release arithmetic (which wraps)
//! and Patina's (which fails the run) give the same answers.

use std::collections::HashMap;
use std::hint::black_box;

/// The sizes every language runs, and what the kernels give at them.
pub mod sizes {
    /// `ints`: Collatz starts 1..=N.
    pub const INTS_N: i64 = 100_000;
    /// `floats`: the grid's side and the iterations a point gets.
    pub const FLOATS_SIDE: i64 = 400;
    pub const FLOATS_ITERS: i64 = 100;
    /// `structs`: the spring's steps.
    pub const STRUCTS_STEPS: i64 = 300_000;
    /// `maps`: the draws and the buckets they fall in.
    pub const MAPS_DRAWS: i64 = 100_000;
    pub const MAPS_BUCKETS: i64 = 256;
    /// `strings`: the keys built.
    pub const STRINGS_KEYS: i64 = 100_000;
}

/// The kernels by name, at their benchmark sizes. The sizes pass through
/// [`black_box`], as a setting read at run time would: the optimiser may not fold a
/// kernel into a constant.
pub const KERNELS: [(&str, fn() -> i64); 5] = [
    ("ints", || ints(black_box(sizes::INTS_N))),
    ("floats", || {
        floats(
            black_box(sizes::FLOATS_SIDE),
            black_box(sizes::FLOATS_ITERS),
        )
    }),
    ("structs", || structs(black_box(sizes::STRUCTS_STEPS))),
    ("maps", || {
        maps(black_box(sizes::MAPS_DRAWS), black_box(sizes::MAPS_BUCKETS))
    }),
    ("strings", || strings(black_box(sizes::STRINGS_KEYS))),
];

/// Integer loops: the total of the Collatz steps of every start from 1 to `top`.
pub fn ints(top: i64) -> i64 {
    let mut total = 0;
    for start in 1..=top {
        let mut n = start;
        while n != 1 {
            if n % 2 == 0 {
                n /= 2;
            } else {
                n = 3 * n + 1;
            }
            total += 1;
        }
    }
    total
}

/// A diagnostic, not a kernel of the benchmark: `ints` with Patina's integer
/// semantics, written as Rust says them: `+` and `*` that fail on overflow, and `div`
/// and `%` that round down (`div_euclid`, `rem_euclid`: the same for a positive
/// divisor). What LLVM makes of the checks Patina's compiler emits.
pub fn ints_checked(top: i64) -> i64 {
    let mut total: i64 = 0;
    let mut start: i64 = 1;
    while start <= top {
        let mut n = start;
        while n != 1 {
            if n.rem_euclid(2) == 0 {
                n = n.div_euclid(2);
            } else {
                n = 3i64.checked_mul(n).unwrap().checked_add(1).unwrap();
            }
            total = total.checked_add(1).unwrap();
        }
        start = start.checked_add(1).unwrap();
    }
    total
}

/// The diagnostics by name, at the benchmark's sizes (not in the tables' kernels).
pub const DIAGNOSTICS: [(&str, fn() -> i64); 1] =
    [("ints-checked", || ints_checked(black_box(sizes::INTS_N)))];

/// Float loops: the points of a `side` x `side` grid over [-2, 1] x [-1, 1] still
/// bounded after `most` iterations of the Mandelbrot map.
pub fn floats(side: i64, most: i64) -> i64 {
    let mut inside = 0;
    for py in 0..side {
        let ci = py as f64 * 2.0 / side as f64 - 1.0;
        for px in 0..side {
            let cr = px as f64 * 3.0 / side as f64 - 2.0;
            let mut zr = 0.0;
            let mut zi = 0.0;
            let mut i = 0;
            while i < most && zr * zr + zi * zi <= 4.0 {
                let t = zr * zr - zi * zi + cr;
                zi = 2.0 * zr * zi + ci;
                zr = t;
                i += 1;
            }
            if i == most {
                inside += 1;
            }
        }
    }
    inside
}

/// A small vector, as gameplay maths writes one.
#[derive(Clone, Copy, Debug)]
pub struct V {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl V {
    pub fn plus(self, other: V) -> V {
        V {
            x: self.x + other.x,
            y: self.y + other.y,
            z: self.z + other.z,
        }
    }

    pub fn times(self, k: f64) -> V {
        V {
            x: self.x * k,
            y: self.y * k,
            z: self.z * k,
        }
    }

    pub fn dot(self, other: V) -> f64 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }
}

/// Structs: a damped spring integrated `count` steps with [`V`]; the energy summed
/// over the steps, times 1,000, rounded down.
pub fn structs(count: i64) -> i64 {
    let mut pos = V {
        x: 1.0,
        y: 0.5,
        z: -0.25,
    };
    let mut vel = V {
        x: 0.0,
        y: 1.0,
        z: 0.0,
    };
    let dt = 0.001;
    let mut energy = 0.0;
    for _ in 1..=count {
        let acc = pos.times(-4.0).plus(vel.times(-0.1));
        vel = vel.plus(acc.times(dt));
        pos = pos.plus(vel.times(dt));
        energy += vel.dot(vel) + 4.0 * pos.dot(pos);
    }
    (energy * 1000.0).floor() as i64
}

/// A map: `draws` pseudo-random keys (Park and Miller's generator, which stays exact
/// in a double, for LuaJIT) counted into `buckets` buckets; then the sum of key x
/// count.
pub fn maps(draws: i64, buckets: i64) -> i64 {
    let mut counts: HashMap<i64, i64> = HashMap::new();
    let mut seed: i64 = 12345;
    for _ in 1..=draws {
        seed = seed * 16807 % 2147483647;
        let key = seed % buckets;
        *counts.entry(key).or_insert(0) += 1;
    }
    let mut check = 0;
    for (key, count) in &counts {
        check += key * count;
    }
    check
}

/// Strings: build `count` keys the way a questbook does, and test them.
pub fn strings(count: i64) -> i64 {
    let mut hits = 0;
    for i in 1..=count {
        let key = format!("quest{}/task{}", i % 97, i % 13);
        if key.starts_with("quest1") {
            hits += 1;
        }
        if let Some(rest) = key.strip_prefix("quest42/") {
            if rest == "task7" {
                hits += 1000;
            }
        }
    }
    hits
}
