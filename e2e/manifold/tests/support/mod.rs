//! Shared by every end-to-end test: a test mod's sources copied to a temp folder,
//! built there by the real driver (`patina::driver`, what `patina build` and `watch`
//! run), and what a test reads of the engine from outside: a part's bytes on the
//! server, what a client was sent, the script problems, and whether this server
//! reloaded a save ([`reload`]).
//!
//! The suite never touches the player's own Manifold folder: [`home`] fails the test
//! unless `MANIFOLD_HOME` names a folder that is not the real one.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use manifold_ecs::Entity;
use manifold_mod_test::{Client, Presser, Server};
use manifold_wasm_host_core::diagnostics::ScriptProblem;
use patina::disk::RealDisk;
use patina::driver::EngineCheckout;
use patina_syntax::LineIndex;

#[path = "../../../../crates/patina-db/tests/review_driver_support/sources.rs"]
mod sources;

pub mod reload;

pub fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The base library checkout the suite loads base packs from: `PATINA_MANIFOLD_BASE`,
/// else the `base/` link at the top of this repository (as `engine/` links the engine;
/// `ln -s <manifold-base checkout> base`). The examples build on the base library, so a
/// test of what they do loads its packs, never stand-ins for them [K10a].
pub fn base_checkout() -> PathBuf {
    let dir = std::env::var_os("PATINA_MANIFOLD_BASE")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| repo().join("base"));
    assert!(
        dir.join("base-logic/mod.toml").is_file(),
        "no base library at {}: link a manifold-base checkout there (`ln -s <checkout> base` \
         at the top of this repository) or set PATINA_MANIFOLD_BASE",
        dir.display()
    );
    dir
}

/// The base packs `names` and every pack they need (their `[deps]`, not the optional
/// ones), each once, a pack after what it needs: the folders to load as dev mods, or to
/// build a Patina mod `--with`.
pub fn base_packs(names: &[&str]) -> Vec<PathBuf> {
    fn visit(base: &Path, name: &str, out: &mut Vec<PathBuf>) {
        let dir = base.join(name);
        if out.contains(&dir) {
            return;
        }
        let toml = std::fs::read_to_string(dir.join("mod.toml"))
            .unwrap_or_else(|e| panic!("no base pack `{name}` in {}: {e}", base.display()));
        for dep in required_deps(&toml) {
            visit(base, &dep, out);
        }
        out.push(dir);
    }
    let base = base_checkout();
    let mut out = Vec::new();
    for name in names {
        visit(&base, name, &mut out);
    }
    out
}

/// Every file under `from` copied to `to`, folders and all.
pub fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let dest = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_tree(&e.path(), &dest);
        } else {
            std::fs::copy(e.path(), dest).unwrap();
        }
    }
}

/// The players' pack `dir` ([`player_pack`]) built on base-player: base-player
/// designates the player's body, so a pack that gives the body its own must depend on
/// it (the engine's rule: one of the two depends on the other).
pub fn players_on_base_player(dir: &Path) {
    players_on_base(dir, &[]);
}

/// [`players_on_base_player`], the pack depending on the base packs `more` too (whose
/// keys its data names).
pub fn players_on_base(dir: &Path, more: &[&str]) {
    let toml = std::fs::read_to_string(dir.join("mod.toml")).unwrap();
    assert!(
        !toml.contains("[deps]"),
        "{} has no [deps] yet",
        dir.display()
    );
    let mut deps = "[deps]\n".to_string();
    for pack in std::iter::once(&"base-player").chain(more) {
        deps.push_str(&format!("{pack} = \"{}\"\n", base_pack_req(pack)));
    }
    let toml = toml.replacen(
        "data_format = 1\n",
        &format!("data_format = 1\n\n{deps}"),
        1,
    );
    assert!(
        toml.contains("base-player"),
        "{} names its data format",
        dir.display()
    );
    std::fs::write(dir.join("mod.toml"), toml).unwrap();
}

/// What a pack built on base pack `name` asks of it: the checkout's release, at its
/// minor (`^0.2` of 0.2.1), so a base release's new minor needs no edit here.
pub fn base_pack_req(name: &str) -> String {
    let toml = std::fs::read_to_string(base_checkout().join(name).join("mod.toml"))
        .unwrap_or_else(|e| panic!("no base pack `{name}`: {e}"));
    let version = toml
        .lines()
        .find_map(|l| {
            let (key, value) = l.split_once('=')?;
            (key.trim() == "version").then(|| value.trim().trim_matches('"').to_string())
        })
        .unwrap_or_else(|| panic!("base pack `{name}` names no version"));
    let mut parts = version.split('.');
    let (major, minor) = (parts.next().unwrap(), parts.next().unwrap_or("0"));
    format!("^{major}.{minor}")
}

/// What a test mod on the base library is built with and loaded beside: the
/// stand-ins' data pack (`tests/mods/base-standins`: the two sounds the base library
/// doesn't ship, and their bus) and the base packs `names` with every pack they need
/// (ladder-on-base). The stand-ins repeat nothing of a base pack's, so any base packs
/// load beside them.
pub fn standins_and_base(names: &[&str]) -> Vec<PathBuf> {
    std::iter::once(repo().join("tests/mods/base-standins"))
        .chain(base_packs(names))
        .collect()
}

/// The mods a `mod.toml`'s `[deps]` requires: each key whose value is a version, or a
/// table without `optional = true`.
fn required_deps(toml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_deps = false;
    for line in toml.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.starts_with('[') {
            in_deps = line == "[deps]";
            continue;
        }
        let Some((key, value)) = line.split_once('=').filter(|_| in_deps) else {
            continue;
        };
        let optional = value.contains("optional") && value.contains("true");
        if !optional {
            out.push(key.trim().trim_matches('"').to_string());
        }
    }
    out
}

/// A path without `.`, `..` or a difference in case or separators, compared as text:
/// the real home is never opened to compare with it.
fn plain(p: &Path) -> String {
    let p = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    let mut out: Vec<String> = Vec::new();
    for part in p.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str().to_string_lossy().to_lowercase()),
        }
    }
    out.join("/").replace('\\', "/")
}

/// The Manifold home this run uses: `MANIFOLD_HOME`. A server reads its pack's
/// `config/` there and makes the pack's folders, so the suite must be given a
/// throwaway one. Unset, or the player's real home (or a folder in it, or one it is
/// in), fails the test before anything is booted.
pub fn home() -> PathBuf {
    static HOME: OnceLock<PathBuf> = OnceLock::new();
    HOME.get_or_init(|| {
        let Some(home) = std::env::var_os("MANIFOLD_HOME").filter(|h| !h.is_empty()) else {
            panic!(
                "MANIFOLD_HOME is not set: the engine would use the player's real Manifold \
                 folder. Run the suite with MANIFOLD_HOME=<a fresh temp folder>"
            );
        };
        let home = PathBuf::from(home);
        // What `manifold_paths` uses when the variable is absent: the system's data
        // folder and `manifold` (`manifold_paths::default_platform_root`).
        if let Some(real) = directories::BaseDirs::new().map(|b| b.data_dir().join("manifold")) {
            let (h, r) = (plain(&home), plain(&real));
            let within = |a: &str, b: &str| a == b || a.starts_with(&format!("{b}/"));
            assert!(
                !within(&h, &r) && !within(&r, &h),
                "MANIFOLD_HOME is the player's real Manifold folder ({}): give the suite a \
                 fresh temp folder",
                home.display()
            );
        }
        // The engine resolves it the same way.
        assert_eq!(
            plain(manifold_paths::Paths::from_env().unwrap().platform_root()),
            plain(&home)
        );
        home
    })
    .clone()
}

pub fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

/// The key mod `id`, built in `dir`, tells the text of `words` by: the message of its
/// catalog (`locales/en/patina-text.ftl`, written by its build) whose words are
/// `words`, as the catalog writes them (`{ $n } left`). A harness's client records a
/// told message by its key, and its words only when it is shown as written
/// [C11; screens-text-1].
#[allow(dead_code)]
pub fn text_key(dir: &Path, id: &str, words: &str) -> String {
    let path = dir.join("locales/en/patina-text.ftl");
    let catalog =
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let message = catalog
        .lines()
        .find_map(|l| l.strip_suffix(words)?.strip_suffix(" = "))
        .unwrap_or_else(|| panic!("no message `{words}` in {}:\n{catalog}", path.display()));
    format!("{id}.{}", message.replace('-', "."))
}

/// The hash a mod's text is keyed by (`patina_ir::text`): 32-bit FNV-1a.
fn text_hash(bytes: &[u8]) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in bytes {
        h ^= u32::from(*b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// Whether a told message, as a harness's client records it (`MessageFrame.text`: its
/// words when it is shown as written, else its key), is the text `words` a script
/// wrote with no value in it: the mod's message keyed by those words [C11;
/// screens-text-1].
#[allow(dead_code)]
pub fn is_text(told: &str, words: &str) -> bool {
    told == words || told.ends_with(&format!(".text.t{:08x}", text_hash(words.as_bytes())))
}

/// [`is_text`] for a text with values in it, given as its pieces: words, and each
/// value by the name the catalog gives it, written `$name` (`["You bought ", "$name",
/// "."]`). Its arguments travel apart and the harness records none (screens-text-1
/// ask E7), so only which message it is can be checked.
#[allow(dead_code)]
pub fn is_template(told: &str, pieces: &[&str]) -> bool {
    let mut hashed = Vec::new();
    for (i, p) in pieces.iter().enumerate() {
        if i > 0 {
            hashed.push(0);
        }
        match p.strip_prefix('$') {
            Some(name) => {
                hashed.push(b'V');
                hashed.extend_from_slice(name.as_bytes());
            }
            None => {
                hashed.push(b'L');
                hashed.extend_from_slice(p.as_bytes());
            }
        }
    }
    told.ends_with(&format!(".text.t{:08x}", text_hash(&hashed)))
}

/// Copy the sources of `tests/mods/<name>` to `to`: what a fresh clone holds (the
/// committed shape ledger with them), never what a build left in the checkout.
pub fn copy_sources(name: &str, to: &Path) {
    let from = repo().join("tests/mods").join(name);
    let files = sources::sources(&repo(), &from);
    assert!(!files.is_empty(), "no test mod `{name}`");
    for p in files {
        let dest = to.join(sources::rel(&from, &p));
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        std::fs::copy(&p, dest).unwrap();
    }
}

/// A data pack `id` in `dir` that gives the test's players a body: the engine's own
/// parts, then `parts` (a bare key for a part at its declared values, or a whole
/// `"key": (…)` entry as an archetype writes one). With `floor`, a solid block `<id>:floor` to fill the world
/// with, so a body stands and an aim meets something.
pub fn player_pack(dir: &Path, id: &str, parts: &[&str], floor: bool) {
    write(
        dir,
        "mod.toml",
        &format!(
            "[package]
id = \"{id}\"
name = \"{id}\"
display_name = \"{id}\"
version = \"0.1.0\"
sdk = \"0.2\"
side = \"both\"
kind = \"data-pack\"
data_format = 1
{}",
            if floor {
                "\n[assets]\ndir = \"assets\"\n"
            } else {
                ""
            }
        ),
    );
    write(
        dir,
        "data/player/designate.ron",
        &format!("(archetype: \"{id}:body\")\n"),
    );
    let mut extra = String::new();
    for p in parts {
        if p.starts_with('"') {
            extra.push_str(&format!("        {p},\n"));
        } else {
            extra.push_str(&format!("        \"{p}\": (),\n"));
        }
    }
    write(
        dir,
        "data/archetypes/body.ron",
        &format!(
            r#"Archetype(id: "{id}:body", persistence: External,
    components: {{
        "manifold-sim:position": (), "manifold-sim:velocity": (), "manifold-sim:yaw": (),
        "manifold-sim:pitch": (), "manifold-sim:motion-mode": (), "manifold-sim:display-name": (),
        "manifold-sim:camera": (eye_offset: (x: 0.0, y: 1.6, z: 0.0), fov_radians: 1.5707964),
        "manifold-sim:body-ref": (body: "{id}:frame"),
{extra}    }})
"#
        ),
    );
    write(
        dir,
        "data/player_bodies/frame.ron",
        &format!(
            r#"PlayerBody(id: "{id}:frame", half_width: 0.3, height: 1.8, step_height: 0.5,
    jump_velocity: 6.0, terminal_velocity: 30.0, gravity_scale: 1.0, reference_speed: 4.0,
    sprint_mul: 1.0, sneak_mul: 1.0, fly_speed: 8.0, fly_vertical_speed: 6.0, fly_sprint_mul: 1.0,
    climb_speed: 0.0, max_drop: 3.0, debug_speed_mul: 1.0, carry_decay_ground: 12.0,
    carry_decay_air: 0.5, carry_max: 40.0, mass_kg: 75.0, impact: (landing: 10.0, wall: 10.0, struck: 4.0),
    footstep: (stride: 1.8, land_min_drop: 0.5), sneak_eye_factor: 1.0, sneak_eye_lerp_ms: 150,
    held_light_height: 1.2,
    controls: (jump: None, sneak: None, sprint: None, toggle_flight: None, debug_speed: None))
"#
        ),
    );
    if floor {
        write(
            dir,
            "assets/blocks/floor.ron",
            &format!(
                r#"Block(name: "{id}:floor", is_solid: true, render_pass: Opaque,
    textures: All("{id}:block/floor"))
"#
            ),
        );
        write(
            dir,
            "data/declarations/blocks.ron",
            "[\"blocks/floor.ron\"]\n",
        );
    }
}

/// The body of [`player_pack`] `id` in `dir` given jump, sprint and sneak keys of the
/// pack's own: three Simulation buttons `<id>:jump`, `<id>:sprint` and `<id>:sneak`
/// (a presser holds them by those keys), the roles of the same keys bound to them, and
/// the body's controls reading those roles, as base-player's body reads its own.
pub fn body_keys(dir: &Path, id: &str) {
    let button = |name: &str, key: &str, order: u32| {
        format!(
            "    (
        key: \"{id}:{name}\",
        kind: Button,
        scope: Simulation,
        contexts: [],
        defaults: [(slot: KBM0, binding_ron: \"Key({key})\", host: Any)],
        category: Some(\"movement\"),
        order: {order},
        sampling: State,
        accumulation: None,
        consume: true,
        a11y: (toggle: false, repeat_to_hold: None),
        remappable: true,
        shares_with: [],
        command: None,
        processors_ron: [],
    ),
"
        )
    };
    write(
        dir,
        "data/declarations/actions.ron",
        &format!(
            "// The body's jump, sprint and sneak keys (support::body_keys).\n[\n{}{}{}]\n",
            button("jump", "Space", 30),
            button("sprint", "ShiftLeft", 50),
            button("sneak", "KeyC", 60)
        ),
    );
    write(
        dir,
        "data/declarations/roles.ron",
        &format!(
            "// The roles the body's controls read.\n[\n    (key: \"{id}:jump\", kind: Button, scope: Simulation),\n    (key: \"{id}:sprint\", kind: Button, scope: Simulation),\n    (key: \"{id}:sneak\", kind: Button, scope: Simulation),\n]\n"
        ),
    );
    write(
        dir,
        "data/declarations/role_bindings.ron",
        &format!(
            "// Each role filled by the action of its key.\n[\n    (role: \"{id}:jump\", action: \"{id}:jump\"),\n    (role: \"{id}:sprint\", action: \"{id}:sprint\"),\n    (role: \"{id}:sneak\", action: \"{id}:sneak\"),\n]\n"
        ),
    );
    let frame = dir.join("data/player_bodies/frame.ron");
    let text = std::fs::read_to_string(&frame).expect("a player pack's frame");
    let keyed = text.replace(
        "controls: (jump: None, sneak: None, sprint: None,",
        &format!(
            "controls: (jump: Some(\"{id}:jump\"), sneak: Some(\"{id}:sneak\"), sprint: Some(\"{id}:sprint\"),"
        ),
    );
    assert_ne!(keyed, text, "the frame's controls were the player pack's");
    std::fs::write(frame, keyed).unwrap();
}

/// What one build gave: its time, the component's size, its warnings as
/// `file:line:col code message`, what the driver itself said, and whether the
/// component file on disk changed.
#[derive(Debug)]
pub struct Saved {
    pub took: Duration,
    pub size: usize,
    pub warnings: Vec<String>,
    pub notes: Vec<String>,
    pub wrote: bool,
}

/// A mod folder and the driver's session over it, as `patina watch` holds one: every
/// save reads every input again from the disk (`mod.toml`, the scripts and screens,
/// the data, the shape ledger), writes the package in the driver's order, and
/// recomputes every reused result (`set_verify`), so a stale one fails the build.
pub struct Session {
    pub dir: PathBuf,
    pub driver: patina::driver::Session,
}

impl Session {
    /// Open the mod in `dir`; `with` are the mods whose assets its scripts may name.
    pub fn open(dir: &Path, with: &[PathBuf]) -> Self {
        home();
        let mut driver = patina::driver::Session::open(
            Rc::new(RealDisk),
            Rc::new(EngineCheckout(repo().join("engine"))),
            dir,
            with,
        )
        .expect("the mod folder opens");
        driver.db.set_verify(true);
        Session {
            dir: dir.to_path_buf(),
            driver,
        }
    }

    /// Write `text` as `rel`, a path in the mod folder (its `mod.toml`, say),
    /// without building: the next [`Self::save`] builds with it.
    pub fn write_raw(&self, rel: &str, text: &str) {
        std::fs::write(self.dir.join(rel), text).unwrap();
    }

    /// The text of `rel`, a path in the mod folder.
    pub fn read_raw(&self, rel: &str) -> String {
        std::fs::read_to_string(self.dir.join(rel)).unwrap()
    }

    pub fn file(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir.join("scripts").join(name)).unwrap()
    }

    pub fn component(&self) -> PathBuf {
        self.driver.component_path()
    }

    fn stamp(&self) -> Option<(std::time::SystemTime, u64)> {
        let m = std::fs::metadata(self.component()).ok()?;
        Some((m.modified().ok()?, m.len()))
    }

    fn render(&self, d: &patina_sema::Diagnostic) -> String {
        let text = self
            .driver
            .db
            .file(&d.file)
            .or_else(|| self.driver.db.screen(&d.file))
            .unwrap_or("");
        let at = LineIndex::new(text).line_col(d.range.start);
        format!("{}:{}:{} {} {}", d.file, at.line, at.col, d.code, d.message)
    }

    /// Build the folder as it is. A build that does not compile writes nothing and
    /// gives its errors, each `file:line:col code message`.
    pub fn build(&mut self) -> Result<Saved, Vec<String>> {
        let before = self.stamp();
        let started = Instant::now();
        let out = self
            .driver
            .build(true, false)
            .unwrap_or_else(|e| panic!("the build could not read or write: {e}"));
        let took = started.elapsed();
        if !out.built {
            assert_eq!(
                self.stamp(),
                before,
                "a build with errors left the component alone"
            );
            return Err(out
                .raw
                .iter()
                .filter(|d| d.is_error())
                .map(|d| self.render(d))
                .collect());
        }
        Ok(Saved {
            took,
            size: out.component.as_ref().map_or(0, Vec::len),
            warnings: out
                .raw
                .iter()
                .filter(|d| !d.is_error())
                .map(|d| self.render(d))
                .collect(),
            notes: out.notes,
            wrote: self.stamp() != before,
        })
    }

    /// Save `src` as `scripts/<name>` and build.
    pub fn save(&mut self, name: &str, src: &str) -> Result<Saved, Vec<String>> {
        std::fs::write(self.dir.join("scripts").join(name), src).unwrap();
        self.build()
    }

    /// Publish the folder as it is: a release (D09). Its build declares no drafts,
    /// and the shape ledger records it, so a later build's `upgrade(old)` reads it
    /// and its copies are upgraded. The engine's packer is stood in for: the archive
    /// is the component, copied (`publish.rs` runs the real one).
    pub fn release(&mut self) -> Result<Saved, Vec<String>> {
        let before = self.stamp();
        let started = Instant::now();
        let packer = InPlace {
            sdk: patina::publish::track_of(&self.driver.db.backend.resolved.version)
                .expect("the host bundle names an SDK track"),
            archive: self.dir.join(format!("{}.mod", self.driver.m.id)),
        };
        let p = self
            .driver
            .publish(&packer)
            .unwrap_or_else(|e| panic!("the release could not be made: {e}"));
        let took = started.elapsed();
        if !p.build.built {
            return Err(p
                .build
                .raw
                .iter()
                .filter(|d| d.is_error())
                .map(|d| self.render(d))
                .collect());
        }
        assert!(p.archive.is_some(), "{}", p.summary);
        Ok(Saved {
            took,
            size: p.build.component.as_ref().map_or(0, Vec::len),
            warnings: p
                .build
                .raw
                .iter()
                .filter(|d| !d.is_error())
                .map(|d| self.render(d))
                .collect(),
            notes: p.build.notes,
            wrote: self.stamp() != before,
        })
    }
}

/// A packer that packs in place, for [`Session::release`]: the archive is the
/// component it is handed, copied.
struct InPlace {
    sdk: String,
    archive: PathBuf,
}

impl patina::publish::Packer for InPlace {
    fn sdk(&self) -> Result<String, String> {
        Ok(self.sdk.clone())
    }

    fn publish(
        &self,
        _manifest: &Path,
        component: &Path,
        _deps: &[PathBuf],
    ) -> Result<Vec<String>, Vec<String>> {
        std::fs::copy(component, &self.archive).map_err(|e| vec![e.to_string()])?;
        Ok(Vec::new())
    }

    fn name(&self) -> String {
        "in-place".to_string()
    }
}

/// How many independent windows a timed release-gate row is measured over (ENG-363):
/// each window as long as the row's one window was, and the row gated on the median
/// of the windows' means. One disruption (a preemption, an interrupt burst on a pinned
/// CPU) moves one window and can't fail the row; a regression moves every window.
pub const WINDOWS: usize = 3;

/// The median of `of`: its middle value once sorted (of an even count, the upper
/// middle one).
pub fn median_of(of: &[f64]) -> f64 {
    let mut sorted = of.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted.get(sorted.len() / 2).copied().unwrap_or(0.0)
}

/// `of` as a timed row prints its windows: `a / b / c`, `places` decimals each.
pub fn spread(of: &[f64], places: usize) -> String {
    of.iter()
        .map(|x| format!("{x:.places$}"))
        .collect::<Vec<_>>()
        .join(" / ")
}

pub fn varint(b: &[u8], at: &mut usize) -> u64 {
    let (mut v, mut shift) = (0u64, 0);
    loop {
        let x = b[*at];
        *at += 1;
        v |= u64::from(x & 0x7f) << shift;
        shift += 7;
        if x & 0x80 == 0 {
            return v;
        }
    }
}

pub fn zigzag(u: u64) -> i64 {
    ((u >> 1) as i64) ^ -((u & 1) as i64)
}

/// A postcard `i64` at `at`.
pub fn int_at(b: &[u8], at: &mut usize) -> i64 {
    zigzag(varint(b, at))
}

pub fn f64_at(b: &[u8], at: &mut usize) -> f64 {
    let v = f64::from_le_bytes(b[*at..*at + 8].try_into().unwrap());
    *at += 8;
    v
}

/// The bytes of part `key` on `entity` in the server's world, or `None` when the
/// entity does not carry it (or is gone).
pub fn part_or_none(server: &mut Server, entity: u64, key: &str) -> Option<Vec<u8>> {
    let id = patina_manifold::decls::type_id(key);
    server
        .with_world(move |world| {
            let e = Entity::from_bits(entity)?;
            world
                .hecs_ref()
                .get::<&manifold_engine::DynComponents>(e.0)
                .ok()
                .and_then(|c| c.get_bytes(id).map(<[u8]>::to_vec))
        })
        .unwrap()
}

/// The bytes of part `key` on `entity` in the server's world. The entity carries it.
pub fn part(server: &mut Server, entity: u64, key: &str) -> Vec<u8> {
    part_or_none(server, entity, key)
        .unwrap_or_else(|| panic!("the entity carries no `{key}` on the server"))
}

/// How many effects were applied to `entity` on the server, as far as this test has
/// looked: every engine effect instance it holds now, and every one an earlier call saw
/// (by its id and the tick it was applied), so an effect that ran out since still
/// counts. Asked right after a cast, it counts what each cast applied: the base
/// library's `Effects` puts the engine's effects on a thing (base-vitals).
pub fn effects_applied(server: &mut manifold_mod_test::Server, entity: u64) -> i64 {
    use std::cell::RefCell;
    use std::collections::{BTreeMap, BTreeSet};
    thread_local! {
        static SEEN: RefCell<BTreeMap<u64, BTreeSet<(u64, String)>>> = RefCell::default();
    }
    let now: Vec<(u64, String)> = server
        .with_world(move |world| {
            world
                .hecs_ref()
                .get::<&manifold_gameplay::effects::ActiveEffects>(
                    manifold_ecs::Entity::from_bits(entity).unwrap().0,
                )
                .map(|a| {
                    a.instances()
                        .iter()
                        .map(|i| (i.applied_tick, format!("{:?}", i.id)))
                        .collect()
                })
                .unwrap_or_default()
        })
        .unwrap();
    SEEN.with(|seen| {
        let mut seen = seen.borrow_mut();
        let mine = seen.entry(entity).or_default();
        mine.extend(now);
        mine.len() as i64
    })
}

/// The first `i64` of part `key` on `entity`.
pub fn first_int(server: &mut Server, entity: u64, key: &str) -> i64 {
    int_at(&part(server, entity, key), &mut 0)
}

/// The body the server gives `player`.
pub fn body_of(server: &mut Server, player: u64) -> Option<u64> {
    server
        .with_world(move |world| {
            world
                .resource::<manifold_server_state::connection_set::ConnectionSet>()
                .player_entity(player)
                .filter(|e| world.hecs_ref().contains(*e))
                .map(|e| Entity(e).to_bits())
        })
        .unwrap()
}

pub fn alive(server: &mut Server, entity: u64) -> bool {
    server
        .with_world(move |world| {
            Entity::from_bits(entity).is_some_and(|e| world.hecs_ref().contains(e.0))
        })
        .unwrap()
}

pub fn position(server: &mut Server, entity: u64) -> glam::Vec3 {
    server
        .with_world(move |world| {
            world
                .hecs_ref()
                .get::<&manifold_ecs::Tracked<manifold_player::components::Position>>(
                    Entity::from_bits(entity).unwrap().0,
                )
                .unwrap()
                .get()
                .0
        })
        .unwrap()
}

/// Put `entity` at `at`, as a change the server's own systems and the clients see.
pub fn place(server: &mut Server, entity: u64, at: glam::Vec3) {
    server
        .with_world(move |world| {
            let mut p = world
                .hecs_ref()
                .get::<&mut manifold_ecs::Tracked<manifold_player::components::Position>>(
                    Entity::from_bits(entity).unwrap().0,
                )
                .unwrap();
            let tick = p.changed_tick();
            *p.get_mut(tick + 1) = manifold_player::components::Position(at);
        })
        .unwrap();
}

/// Spawn `archetype` at `at`.
pub fn spawn(server: &mut Server, archetype: &str, at: glam::Vec3) -> u64 {
    let archetype = archetype.to_string();
    server
        .with_world(move |world| {
            let templates = std::sync::Arc::clone(
                &world.resource::<std::sync::Arc<manifold_engine::archetype::ArchetypeTemplates>>(),
            );
            let id = templates
                .id(&archetype)
                .unwrap_or_else(|| panic!("no archetype `{archetype}`"));
            let params = manifold_engine::archetype::SpawnParams {
                position: at,
                ..Default::default()
            };
            manifold_engine::archetype::spawn_archetype(world, id, params)
                .expect("it spawns")
                .to_bits()
        })
        .unwrap()
}

/// `user` uses `target`, as the interaction system decides a use. Not stepped.
pub fn use_entity(server: &mut Server, user: u64, target: u64) {
    server
        .with_world(move |world| {
            manifold_server_state::interaction::use_entity(
                world,
                Entity::from_bits(user).unwrap(),
                Entity::from_bits(target).unwrap(),
                0,
                manifold_ai::api::entity::InteractKind::Used,
                None,
                0,
            );
        })
        .unwrap();
}

/// What `client` was sent of part `key`: each entity's newest bytes, by net id.
pub fn sent(server: &mut Server, client: &Client, key: &str) -> Vec<(u32, Vec<u8>)> {
    let handle = server
        .component_handle(key)
        .unwrap()
        .unwrap_or_else(|| panic!("`{key}` is not replicated"));
    client.component_values(handle)
}

/// The server's script problems, oldest first.
pub fn problems(server: &mut Server) -> Vec<ScriptProblem> {
    server
        .with_world(|world| {
            world
                .resource::<manifold_wasm_host_core::diagnostics::ScriptFeedLog>()
                .problems()
                .cloned()
                .collect()
        })
        .unwrap()
}

/// The server's script problems as the feed words them.
pub fn notices(server: &mut Server) -> Vec<String> {
    problems(server).iter().map(|p| p.notice()).collect()
}

/// The lasting id the engine gives `entity`.
pub fn durable(server: &mut Server, entity: u64) -> u64 {
    server
        .with_world(move |world| {
            manifold_engine::entity_identity::durable_id(world, Entity::from_bits(entity).unwrap())
        })
        .unwrap()
}

/// The mod's paused calls: each one's owner (its lasting id) and its record.
pub fn tasks(
    server: &mut Server,
    module: &'static str,
) -> Vec<(u64, manifold_server_state::guest_tasks::TaskRecord)> {
    server
        .with_world(move |world| {
            manifold_server_state::guest_tasks::records(world)
                .into_iter()
                .filter(|(_, r)| r.module == module)
                .collect()
        })
        .unwrap()
}

/// Have `presser` compare its predictions with the server's journals from here on,
/// so [`quiet`] means something: without it no divergence is ever recorded.
pub fn watch(server: &mut Server, presser: &mut Presser, others: &mut [&mut Client]) {
    server.watch_scripts(presser).unwrap();
    server
        .step_with_pressers(others, &mut [presser], 20)
        .unwrap();
    assert!(
        presser.compares_predictions(),
        "the presser compares its predictions with the server's journals"
    );
}

/// Nothing predicted was taken back, no prediction differed from the server's run,
/// and no run failed on the presser's machine, since the last call. Fails if the
/// presser is not comparing (then "no divergence" would say nothing).
pub fn quiet(presser: &mut Presser) {
    quiet_but(presser, "");
}

/// [`quiet`], letting through a problem on the presser whose reason holds `known`
/// (none when it is empty): one a test names, with why, until it is fixed.
#[allow(dead_code)]
pub fn quiet_but(presser: &mut Presser, known: &str) {
    assert!(
        presser.compares_predictions(),
        "the presser is not comparing its predictions: call `watch` first"
    );
    let undone = presser.take_undone();
    assert!(undone.is_empty(), "nothing undone: {undone:?}");
    let diverged = presser.divergences();
    assert!(diverged.is_empty(), "nothing diverged: {diverged:#?}");
    let local: Vec<_> = presser
        .local_problems()
        .into_iter()
        .filter(|p| known.is_empty() || !p.reason.contains(known))
        .collect();
    assert!(local.is_empty(), "no problem on the presser: {local:#?}");
}

/// The line of the first line of `text` holding `needle`.
pub fn line_of(text: &str, needle: &str) -> u32 {
    text.lines()
        .position(|l| l.contains(needle))
        .unwrap_or_else(|| panic!("no `{needle}`")) as u32
        + 1
}

/// The bytes of part `key` on the presser's own body, on the presser's machine: what
/// it shows (the server's value under its pending predictions) for a part its
/// predicted code may change, else what the server last sent it. `None` when this
/// machine holds no such part for the body.
pub fn presser_part(presser: &Presser, key: &str) -> Option<Vec<u8>> {
    if let Some(shown) = presser.shown(key) {
        return Some(shown);
    }
    let id = patina_manifold::decls::type_id(key);
    presser
        .world()
        .hecs_ref()
        .query::<(
            &manifold_client_state::components::PredictionTarget,
            &manifold_engine::DynComponents,
        )>()
        .iter()
        .find_map(|(_, (_, parts))| parts.get_bytes(id).map(<[u8]>::to_vec))
}

/// The first `i64` of part `key` on the presser's own body, on its machine.
pub fn presser_int(presser: &Presser, key: &str) -> i64 {
    let bytes = presser_part(presser, key)
        .unwrap_or_else(|| panic!("the presser's machine holds no `{key}` for its body"));
    int_at(&bytes, &mut 0)
}

/// The first `i64` of part `key` for every entity `client` was sent it for, sorted.
pub fn sent_ints(server: &mut Server, client: &Client, key: &str) -> Vec<i64> {
    let mut all: Vec<i64> = sent(server, client, key)
        .iter()
        .map(|(_, bytes)| int_at(bytes, &mut 0))
        .collect();
    all.sort();
    all
}

/// Every postcard `i64` of `bytes`, to its end: a part whose vars are all ints.
pub fn ints(bytes: &[u8]) -> Vec<i64> {
    let (mut at, mut out) = (0, Vec::new());
    while at < bytes.len() {
        out.push(int_at(bytes, &mut at));
    }
    out
}

/// Step until `presser` has no reaction waiting for its answer; the steps it took.
/// `others` are the plain clients stepped with it.
pub fn until_answered(
    server: &mut Server,
    presser: &mut Presser,
    others: &mut [&mut Client],
) -> u32 {
    for n in 1..400 {
        server
            .step_with_pressers(others, &mut [presser], 1)
            .unwrap();
        if presser.ledger_len() == 0 {
            return n;
        }
    }
    panic!("no answer from the server: {:#?}", notices(server));
}

/// The world's ticks a second.
pub fn tick_rate(server: &mut Server) -> u32 {
    server
        .read_world(|world| manifold_engine::TickRate::of(world).hz)
        .unwrap()
}

/// Set field `field` of the settings part `component` on `entity`, as an editor
/// does. The engine applies it. A setting pointing at a placed thing is given the
/// thing's lasting id (`DynScalar::I64`): the thing is placed, as an editor places
/// it in the viewport, and the setting names it by the engine's entity reference.
pub fn set_setting(
    server: &mut Server,
    entity: u64,
    component: &str,
    field: u16,
    value: manifold_engine::dyn_value::DynScalar,
) {
    let component = component.to_string();
    let result = server
        .with_world(move |world| {
            let id = manifold_engine::entity_identity::durable_id(
                world,
                Entity::from_bits(entity).unwrap(),
            );
            let value = placed_reference(world, &component, field, value);
            let batch = manifold_server_state::settings::SettingsBatch {
                editor: manifold_server_state::settings::Editor::Host,
                edits: vec![manifold_server_state::settings::SettingEdit {
                    entity: id,
                    component,
                    field,
                    change: manifold_server_state::settings::SettingChange::Set(value),
                    expect: None,
                }],
            };
            format!(
                "{:?}",
                manifold_server_state::settings::apply(world, &batch)
            )
        })
        .unwrap();
    assert!(
        result.starts_with("Applied"),
        "the setting is applied: {result}"
    );
}

/// `value` for field `field` of the settings part `component`: when the field is an
/// entity reference (a placed thing) and `value` a lasting id, the thing it names,
/// placed, by reference. Any other value as it is.
pub fn placed_reference(
    world: &mut manifold_ecs::VoxelWorld,
    component: &str,
    field: u16,
    value: manifold_engine::dyn_value::DynScalar,
) -> manifold_engine::dyn_value::DynScalar {
    use manifold_engine::dyn_value::DynScalar;
    let DynScalar::I64(id) = value else {
        return value;
    };
    let reference = world
        .resource::<manifold_engine::ComponentMetaRegistry>()
        .get_str(component)
        .and_then(|meta| meta.schema.fields.get(field as usize))
        .is_some_and(|f| matches!(f.kind, manifold_engine::FieldKind::EntityRef));
    if !reference || id == 0 {
        return if reference {
            DynScalar::EntityRef { entity: 0, id: 0 }
        } else {
            value
        };
    }
    let thing = manifold_engine::entity_identity::resolve(world, id as u64)
        .expect("the placed thing is loaded");
    manifold_server_state::settings::place(world, thing).expect("the thing is placed");
    DynScalar::EntityRef {
        entity: thing.to_bits(),
        id: id as u64,
    }
}

/// The default realm's carrier.
pub fn realm_carrier(server: &mut manifold_mod_test::Server) -> u64 {
    server
        .with_world(|world| {
            world
                .hecs_ref()
                .query::<&manifold_ecs::Tracked<manifold_engine::scope_carrier::ScopeCarrier>>()
                .iter()
                .find(|(_, c)| {
                    c.get().0
                        == manifold_engine::scope_carrier::Scope::Realm("manifold:default".into())
                })
                .map(|(e, _)| manifold_ecs::Entity(e).to_bits())
        })
        .unwrap()
        .expect("the default realm has a carrier")
}
