//! Blocks found through a trait (decision-proofs, unit r7/proofs-4, part b):
//!
//! - `a_search_reaches_256_m_and_reads_only_chunks_holding_an_offering_block`: a
//!   search by a trait as wide as the region query takes (256 m) finds a lamp, one a
//!   metre wider fails the run in words; and the server's walk over that search's
//!   box reads the one chunk holding an offered block, none of the other resident
//!   chunks, and nothing once the lamp is gone.
//! - `a_kept_block_whose_cell_changed_fails_the_run_at_the_call`: a lamp found and
//!   kept across a wait is called by its cell; when the cell no longer holds the lamp
//!   the call fails the run at its line, and with the lamp there it answers.

mod proofs_r7_b_rig;
mod support;

use manifold_world::chunk::BlockPos;
use proofs_r7_b_rig::{Mod, Rig, archetype, rig};

const FINDER: &str = "patina-r7-proofs-4-b-finder";
const LAMPS: &str = "patina-r7-proofs-4-b-lamps";

const FINDER_SCRIPT: &str = "pub trait Shiny {
    fn shine() -> int
}

component Seeker {
    sync var found = 0
    sync var shone = 0

    on use(user: Entity) {
        found = 0
        for s in world.all(Shiny, within: 256m, of: entity.position) {
            found += 1
            shone = s.shine()
        }
    }
}

component Wide {
    var reach = 257m
    sync var found = 0

    on use(user: Entity) {
        found = world.all(Shiny, within: reach, of: entity.position).count
    }
}

component Keeper {
    sync var shone = 0

    on use(user: Entity) {
        start later()
    }

    fn later() {
        let t = world.all(Shiny, within: 8m, of: entity.position).first
        wait 1s
        shone = (t?.shine() ?? -1) + 100
    }
}
";

fn lamps() -> Mod<'static> {
    Mod {
        id: LAMPS,
        deps: &[FINDER],
        toml: "[assets]\ndir = \"assets\"\n",
        script: "block Lamp: Shiny {
    fn shine() -> int {
        return 7
    }
}
",
        files: &[
            (
                "assets/blocks/lamp.ron",
                "Block(
    name: \"patina-r7-proofs-4-b-lamps:lamp\",
    is_solid: true,
    render_pass: Opaque,
    textures: All(\"patina-r7-proofs-4-b-lamps:block/lamp\"),
)
",
            ),
            (
                "data/declarations/blocks.ron",
                "[\n    \"blocks/lamp.ron\",\n]\n",
            ),
        ],
    }
}

fn finder_rig() -> Rig {
    let finder = Mod {
        id: FINDER,
        deps: &[],
        toml: "",
        script: FINDER_SCRIPT,
        files: &[],
    };
    let parts = |c: &str| [format!("{FINDER}:{c}"), format!("{FINDER}:{c}--public")];
    let [s0, s1] = parts("seeker");
    let [w0, w1] = parts("wide");
    let [k0, k1] = parts("keeper");
    rig(
        &[finder, lamps()],
        &[],
        &[
            archetype("seeker", &[&s0, &s1]),
            archetype("wide", &[&w0, &w1]),
            archetype("keeper", &[&k0, &k1]),
        ],
    )
}

const LAMP: &str = "patina-r7-proofs-4-b-lamps:lamp";

/// The cell two east of the player, at its feet.
fn near(r: &Rig) -> [i32; 3] {
    [
        r.at.x.floor() as i32 + 2,
        r.at.y.floor() as i32,
        r.at.z.floor() as i32,
    ]
}

struct Count(u32);
impl manifold_world::CountedVisit for Count {
    fn go_on(&mut self, _: f64) -> bool {
        true
    }
    fn cell(&mut self, _: BlockPos, _: manifold_world::BlockId) {
        self.0 += 1
    }
}

/// The server's walk over the counted cells (cells of block types a loaded mod offers
/// a trait on) inside a 256 m search's box around `at`: what it read, the cells it
/// gave, and how many resident chunks the box holds.
fn walk(r: &mut Rig, at: glam::Vec3) -> (manifold_world::CountedWalk, u32, usize) {
    r.server
        .with_world(move |world| {
            let spaces = world.resource::<manifold_world::WorldSpaces>();
            let map = spaces
                .space(manifold_world::WorldSpaceId::DEFAULT)
                .unwrap()
                .map();
            let c = |v: f32| v.floor() as i32;
            let (min, max) = (
                BlockPos::new(c(at.x - 256.0), c(at.y - 256.0), c(at.z - 256.0)),
                BlockPos::new(c(at.x + 256.0), c(at.y + 256.0), c(at.z + 256.0)),
            );
            let (lo, hi) = (min.to_chunk_coord(), max.to_chunk_coord());
            let resident = map
                .loaded_coords()
                .filter(|k| {
                    (lo.x..=hi.x).contains(&k.x)
                        && (lo.y..=hi.y).contains(&k.y)
                        && (lo.z..=hi.z).contains(&k.z)
                })
                .count();
            let mut seen = Count(0);
            let read = map.walk_counted(min, max, at.as_dvec3(), &mut seen);
            (read, seen.0, resident)
        })
        .unwrap()
}

/// [decided under the owner's delegation, 2026-11-15/16] `world.all(Trait, within:,
/// of:)` reaches as far as the region query takes, 256 m; wider is refused in words.
/// The engine reads only the chunks that hold an offered block: around the search,
/// of every resident chunk only the lamp's is read, and with the lamp gone none.
#[test]
fn a_search_reaches_256_m_and_reads_only_chunks_holding_an_offering_block() {
    let mut r = finder_rig();
    let cell = near(&r);
    r.server.set_block(cell, LAMP).unwrap();
    let seeker = r.spawn("seeker", 0.0);
    let wide = r.spawn("wide", -1.0);
    r.ticks(2);
    r.use_on(seeker);
    let n = r.notices();
    assert!(n.is_empty(), "no problem: {n:#?}");
    assert_eq!(
        r.ints(seeker, &format!("{FINDER}:seeker--public")),
        [1, 7],
        "the 256 m search found the lamp, and called it"
    );
    let at = support::position(&mut r.server, seeker);
    let (read, cells, resident) = walk(&mut r, at);
    eprintln!("{read:?}, {cells} cells, of {resident} resident chunks");
    assert!(resident > 8, "many resident chunks in the box: {resident}");
    assert_eq!(read.chunks, 1, "only the lamp's chunk read: {read:?}");
    assert_eq!(cells, 1, "the lamp alone given");
    r.use_on(wide);
    let n = r.notices();
    eprintln!("{n:#?}");
    assert_eq!(r.ints(wide, &format!("{FINDER}:wide--public")), [0]);
    assert_eq!(n.len(), 1, "the 257 m search failed its run: {n:#?}");
    assert!(
        n[0].contains("256 m") || n[0].contains("too wide"),
        "{n:#?}"
    );
    // The lamp gone: the walk reads no chunk at all.
    r.server
        .set_block(cell, &format!("{}:floor", proofs_r7_b_rig::PACK))
        .unwrap();
    r.ticks(2);
    let (read, cells, _) = walk(&mut r, at);
    assert_eq!(
        (read, cells),
        (manifold_world::CountedWalk::default(), 0),
        "no offered block: nothing read"
    );
    r.server.shutdown().unwrap();
}

/// [decided by the owner, 2026-11-20] A kept block thing reads as kept; whether its
/// cell still holds the block is found at the call, which fails the run at the line.
#[test]
fn a_kept_block_whose_cell_changed_fails_the_run_at_the_call() {
    let mut r = finder_rig();
    let cell = near(&r);
    r.server.set_block(cell, LAMP).unwrap();
    let keeper = r.spawn("keeper", 0.0);
    r.ticks(2);
    let rate = support::tick_rate(&mut r.server);
    let key = format!("{FINDER}:keeper--public");
    // Kept, and still there at the call: it answers.
    r.use_on(keeper);
    r.ticks(rate + 10);
    let n = r.notices();
    assert!(n.is_empty(), "no problem: {n:#?}");
    assert_eq!(r.ints(keeper, &key), [107]);
    // Kept, then the cell changed under it: the call fails the run at its line.
    r.use_on(keeper);
    r.server
        .set_block(cell, &format!("{}:floor", proofs_r7_b_rig::PACK))
        .unwrap();
    r.ticks(rate + 10);
    let problems = r.problems();
    for p in &problems {
        eprintln!("{} [{}]", p.notice(), p.module);
    }
    assert_eq!(r.ints(keeper, &key), [107], "the run undone");
    assert_eq!(problems.len(), 1, "{problems:#?}");
    let at = problems[0].primary_position().expect("a place");
    assert_eq!(
        (at.path.as_str(), at.line),
        (
            "scripts/main.pta",
            support::line_of(FINDER_SCRIPT, "shone = (t?.shine() ?? -1) + 100")
        ),
        "at the call's line"
    );
    assert!(
        problems[0].reason.contains("gone") || problems[0].reason.contains("no longer"),
        "{}",
        problems[0].reason
    );
    r.server.shutdown().unwrap();
}
