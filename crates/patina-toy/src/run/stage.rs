//! What the toy host is besides its members' plain answers: its seeded draw, which
//! `random(…)` takes its numbers from (`guest.random`), its one spot, which every
//! actor stands on (`guest.find`), and the member it may refuse (`Store.spend`).
//! Each runner answers the host's imports from these, so the three draw, find and
//! refuse alike.

/// The toy's seed: every run of the toy draws from it.
const SEED: u64 = 0x5e_ed0f_7a7a;

/// The toy's one spot: its handle. Every actor stands on it, at the origin.
pub const SPOT: u64 = 0;

/// The toy's seeded draw: a run gets the same numbers each time it runs, as long as
/// its draws come in the same order. A draw depends on the seed, the call's site
/// and how many draws came before it; every run of the toy is about its one spot,
/// so the run's subject adds nothing.
#[derive(Clone, Debug, Default)]
pub struct Dice {
    drawn: u64,
}

impl Dice {
    /// A whole number from `low` to `high`, both in, for the call at `site`
    /// (`guest.random`'s `draw`). The checker and lowering make sure `low <= high`;
    /// a range the other way round gives `low`.
    pub fn draw(&mut self, site: u64, low: i64, high: i64) -> i64 {
        self.drawn += 1;
        let x = mix(SEED ^ site ^ self.drawn.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        if high < low {
            return low;
        }
        let span = (high as i128 - low as i128 + 1) as u128;
        (low as i128 + (u128::from(x) % span) as i128) as i64
    }
}

/// SplitMix64's finish: every bit of `x` moves every bit of the answer.
fn mix(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

/// The spots an actor of a unit stands on (`guest.find.all`): the toy's one.
pub fn all() -> Vec<u64> {
    vec![SPOT]
}

/// The spots an actor of a unit stands on within `within` metres of `place`,
/// nearest first (`guest.find.near`): the toy's one, when the origin is that near.
pub fn near(place: [f64; 3], within: f64) -> Vec<u64> {
    let d = place.iter().map(|a| a * a).sum::<f64>().sqrt();
    if d <= within { vec![SPOT] } else { Vec::new() }
}

/// `store.spend(key, count)`: `count` taken from the number kept under `key`,
/// giving what is left; refused, with the toy's reason, when it keeps less (a key
/// kept nowhere keeps 0). The toy's member that `refuses` (`host.json`).
pub fn spend(
    store: &mut std::collections::BTreeMap<String, i64>,
    key: &str,
    count: i64,
) -> Result<i64, String> {
    let have = store.get(key).copied().unwrap_or(0);
    if have < count {
        return Err(format!("`{key}` keeps {have}, less than {count}"));
    }
    store.insert(key.to_string(), have - count);
    Ok(have - count)
}
