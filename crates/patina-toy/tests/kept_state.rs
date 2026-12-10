//! Decided rules of state a host keeps across versions (`docs/decisions.md`, "Lists"
//! and "Saved state across versions"), which the toy can't show: it keeps its
//! `saved` vars in its store, not in parts the shape ledger versions, and its
//! backend refuses `upgrade` (P0986). Here a host that does keep them is the toy's
//! backend with each unit's vars declared as one saved part ([`Keeper`]), as a host
//! that versions kept state declares them, and checked without the generic
//! backend's limits.

use std::any::Any;
use std::sync::Arc;

use patina_backend::{
    HostBackend, LinkInput, Linked, PartKinds, PreludeSource, SavedPart, ShapeLedger,
};
use patina_db::{Build, Db};
use patina_host::HostBundle;
use patina_sema::dialect::Dialect;
use patina_sema::items::snake;
use patina_sema::{HostPrelude, Ty, UnitSig};
use patina_toy::ToyHost;

/// The toy's backend, keeping each unit's vars as one saved part keyed by the unit.
struct Keeper {
    inner: Arc<dyn HostBackend>,
    prelude: HostPrelude,
}

impl Keeper {
    fn backend() -> Arc<dyn HostBackend> {
        let inner = ToyHost.backend() as Arc<dyn HostBackend>;
        let mut prelude = inner.prelude();
        prelude.limits = Default::default();
        Arc::new(Keeper { inner, prelude })
    }
}

/// A var's kind, as such a host's runtime is told it.
fn kind(prelude: &HostPrelude, ty: Ty) -> String {
    match ty {
        Ty::Int => "I64".into(),
        Ty::Float => "F64".into(),
        Ty::Bool => "Bool".into(),
        Ty::Str => "String".into(),
        Ty::Enum(e) => format!("Enum({})", prelude.enums[e as usize].cases.join("|")),
        Ty::List(of) => format!("List({})", kind(prelude, *of)),
        Ty::Opt(of) => format!("Option({})", kind(prelude, *of)),
        other => format!("{other:?}").replace([' ', ';'], ""),
    }
}

impl HostBackend for Keeper {
    fn id(&self) -> &str {
        self.inner.id()
    }
    fn bundle(&self) -> &HostBundle {
        self.inner.bundle()
    }
    fn prelude(&self) -> HostPrelude {
        self.prelude.clone()
    }
    fn prelude_source(&self) -> PreludeSource {
        self.inner.prelude_source()
    }
    fn debug_section(&self) -> &str {
        self.inner.debug_section()
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn dialect(&self) -> &dyn Dialect {
        self.inner.dialect()
    }
    fn saved_parts(&self, holder: &UnitSig) -> Vec<SavedPart> {
        vec![SavedPart {
            local_id: snake(&holder.name),
            settings: false,
            members: (0..holder.vars.len()).collect(),
        }]
    }
    fn part_kinds(&self, holder: &UnitSig, part: &SavedPart, prelude: &HostPrelude) -> PartKinds {
        PartKinds {
            kinds: part
                .members
                .iter()
                .map(|i| kind(prelude, holder.vars[*i].ty))
                .collect(),
        }
    }
    fn link(&self, input: &LinkInput<'_>) -> Result<Linked, String> {
        self.inner.link(input)
    }
}

fn db(text: &str) -> Db {
    let mut db = Db::new(Keeper::backend());
    db.set_file("scripts/keeper.pta", text.to_string());
    db
}

/// Each diagnostic as `CODE message`, warnings and errors alike.
fn said(b: &Build) -> Vec<String> {
    b.diagnostics
        .iter()
        .map(|d| format!("{} {}", d.code, d.message))
        .collect()
}

/// An older release's ledger: the part `keeper` saved `shape` with `kinds`.
fn released(shape: &str, kinds: &str) -> ShapeLedger {
    let mut ledger = ShapeLedger::default();
    ledger.record("keeper", shape, kinds).expect("the row");
    ledger
}

/// `upgrade(old)` reads an older copy's plain vars; an older list, map or handle var
/// it can't read, and says so in words.
#[test]
fn an_upgrade_cant_read_an_older_list_or_map_and_says_so() {
    let ledger = released(
        "count:int,items:[int],ages:[string: int]",
        "I64;List(I64);List(Record(String,I64))",
    );
    let reads = |line: &str| {
        let text = format!(
            "actor Keeper {{
    var total = 0

    upgrade(old) {{
        {line}
    }}
}}
"
        );
        said(&db(&text).check("game", &ledger))
    };
    assert_eq!(
        reads("total = old.count ?? 0"),
        Vec::<String>::new(),
        "a plain var it reads"
    );
    for (read, words) in [
        (
            "total = (old.items ?? []).count",
            "saved its var `items` as `[int]`, which an upgrade can't read",
        ),
        (
            "total = (old.ages ?? [:]).count",
            "saved its var `ages` as `[string: int]`, which an upgrade can't read",
        ),
    ] {
        let refused = reads(read);
        assert_eq!(refused.len(), 1, "{refused:?}");
        assert!(
            refused[0].starts_with("P0963 ") && refused[0].contains(words),
            "an error saying the release saved the var, as a type an upgrade can't read: {refused:?}"
        );
    }
    let never = reads("total = old.weight ?? 0");
    assert!(
        never.len() == 1
            && never[0].contains("no earlier version of `Keeper` saved a var `weight`"),
        "a var no release saved: {never:?}"
    );
}

/// An old enum var in `upgrade(old)` reads as the case its release saved: today's
/// enum when the cases are the release's, else the released enum, a type of its own
/// named `Weather as saved`, whose cases are compared with `==`.
#[test]
fn an_old_enum_var_reads_as_the_case_its_release_saved() {
    let with_cases = |cases: &str, body: &str| {
        let text = format!(
            "enum Weather {{ sun, rain }}

actor Keeper {{
    var weather: Weather = .sun
    var mood = 0

    upgrade(old) {{
        {body}
    }}
}}
"
        );
        // The release saved `weather` alone: this version, which adds `mood`, is
        // the part's next.
        let ledger = released("weather:Weather", &format!("Enum({cases})"));
        said(&db(&text).check("game", &ledger))
    };
    // The release's cases are today's: the old value is today's enum.
    assert_eq!(
        with_cases("sun|rain", "weather = old.weather ?? .sun"),
        Vec::<String>::new()
    );
    // The release had a case today's enum doesn't: the old value is the released
    // enum, compared by its cases, the removed one among them.
    let kept = "if let w = old.weather {
            if w == .hail {
                weather = .rain
            } else if w == .rain {
                weather = .rain
            }
        }";
    assert_eq!(with_cases("sun|rain|hail", kept), Vec::<String>::new());
    let as_today = with_cases("sun|rain|hail", "weather = old.weather ?? .sun");
    assert!(
        as_today.iter().any(|d| d.contains("Weather as saved")),
        "a released enum is no case of today's: {as_today:?}"
    );
}

const V1: &str = "actor Keeper {
    var count = 0
    var name = \"\"

    on start {
        count += 1
    }
}
";

/// A save a running program can't take live still compiles and is written: the
/// compiler says so at the line as a warning, comparing with the session's last
/// build, else with the shape ledger.
#[test]
fn a_save_that_cant_be_taken_live_is_written_with_a_warning() {
    // In a session: the last build is what runs. Taking `name` away drops its value.
    let mut session = db(V1);
    let first = session.build("game", &ShapeLedger::default());
    assert!(
        first.linked.is_some() && first.diagnostics.is_empty(),
        "{:?}",
        said(&first)
    );
    session.set_file(
        "scripts/keeper.pta",
        V1.replace("    var name = \"\"\n", ""),
    );
    let second = session.build("game", &ShapeLedger::default());
    let warned = said(&second);
    assert!(
        second.linked.is_some(),
        "the save is still written: {warned:?}"
    );
    assert!(
        second.diagnostics.iter().all(|d| !d.is_error())
            && warned.iter().any(|d| d.starts_with("P0972 ")),
        "{warned:?}"
    );
    // A new session compares with the ledger: `count` changed to a kind its values
    // don't convert to.
    let changed = V1
        .replace("var count = 0", "var count = \"none\"")
        .replace("count += 1", "count = \"one\"");
    let mut fresh = db(&changed);
    let third = fresh.build("game", &first.ledger);
    let warned = said(&third);
    assert!(
        third.linked.is_some(),
        "the save is still written: {warned:?}"
    );
    let at = third
        .diagnostics
        .iter()
        .find(|d| d.code == "P0971")
        .unwrap_or_else(|| panic!("a warning at the var: {warned:?}"));
    assert!(!at.is_error(), "a warning, not an error");
    assert!(
        changed[at.range.start as usize..].starts_with("count"),
        "at the var's line: {warned:?}"
    );
}
