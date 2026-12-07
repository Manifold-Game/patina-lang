use super::*;
use patina_sema::{Const, Ty, VarSig};

fn counter(audience: Audience) -> UnitSig {
    UnitSig {
        name: "Counter".into(),
        name_range: TextRange::default(),
        file: "scripts/counter.pta".into(),
        vars: vec![VarSig {
            name: "clicks".into(),
            name_range: TextRange::default(),
            ty: Ty::Int,
            audience,
            init: Const::Int(0),
            was: vec![],
            public: false,
            held: None,
            persist: false,
        }],
        settings: vec![],
        needs: vec![],
        events: vec![],
        fns: vec![],
        handlers: vec![],
        upgrade: None,
        holder: patina_sema::Holder::Kind(
            patina_sema::KindId::of(&crate::bindings::surface(), "component").expect("a kind"),
        ),
        client: None,
        side: patina_sema::surface::SideRole::Authority,
        offers: vec![],
        unknown_offers: false,
        ext: patina_sema::UnitExt::default(),
        brains: vec![],
        hooks: vec![],
        brain_events: vec![],
        public: false,
        foreign: None,
        internal_fns: Vec::new(),
        for_type: None,
        glue_for: None,
        consts: Vec::new(),
    }
}

const HUD: &str = r#"ForEach(binding: "all(patina-counter:counter, first: 1)", item_var: "e",
        template: Label(text: Bind("e/patina-counter:counter.clicks")))"#;

/// screens-text-1 E4: a countdown (`Until`) names a `Moment` or a `Moment?`; any
/// other var is P0605, at the path.
#[test]
fn a_countdown_counts_down_to_a_moment() {
    const UNTIL: &str = r#"Label(text: Localized(key: "engine.screen.moment",
            args: {"at": Until("e/patina-counter:counter.clicks")}))"#;
    let with = |ty: Ty| {
        let mut c = counter(Audience::Public);
        c.vars[0].ty = ty;
        check("ui.ron", UNTIL, "patina-counter", &[c], &|_| None)
    };
    assert!(with(Ty::Moment).is_empty());
    assert!(with(Ty::opt(Ty::Moment)).is_empty());
    let d = with(Ty::Int);
    assert_eq!(d.len(), 1, "{d:#?}");
    assert_eq!(d[0].code, "P0605");
    assert_eq!(
        d[0].message,
        "`Until` shows the time left until a `Moment`; `Counter.clicks` is an int"
    );
    assert_eq!(
        &UNTIL[d[0].range.start as usize..d[0].range.end as usize],
        "e/patina-counter:counter.clicks"
    );
    // A `Bind` of the same var is not a countdown.
    assert!(
        check(
            "ui.ron",
            HUD,
            "patina-counter",
            &[counter(Audience::Public)],
            &|_| None
        )
        .is_empty()
    );
}

#[test]
fn a_synced_var_binds() {
    assert!(
        check(
            "ui.ron",
            HUD,
            "patina-counter",
            &[counter(Audience::Public)],
            &|_| None
        )
        .is_empty()
    );
}

#[test]
fn an_unsynced_var_cannot_be_shown() {
    const SCRIPT: &str = "component Counter {\n    var clicks: int = 0\n}\n";
    let mut c = counter(Audience::Server);
    c.vars[0].name_range = TextRange::new(28, 34);
    let d = check("ui.ron", HUD, "patina-counter", &[c], &|f| {
        (f == "scripts/counter.pta").then_some(SCRIPT)
    });
    assert_eq!(d.len(), 1);
    assert_eq!(d[0].code, "P0603");
    assert_eq!(
        &HUD[d[0].range.start as usize..d[0].range.end as usize],
        "e/patina-counter:counter.clicks"
    );
    // Its fix adds `sync` to the var, in the script [C5].
    let edit = &d[0].fixes[0].edits[0];
    assert_eq!(edit.file.as_deref(), Some("scripts/counter.pta"));
    let mut fixed = SCRIPT.to_string();
    fixed.insert_str(edit.range.start as usize, &edit.insert);
    assert!(fixed.contains("    sync var clicks: int = 0\n"), "{fixed}");
}

/// A client component's var is this machine's own: a HUD layer here binds it
/// [P6; client-team, E1].
#[test]
fn a_client_var_binds_on_its_machine() {
    let mut c = counter(Audience::Server);
    c.client = Some(TextRange::default());
    let hud = HUD.replace("e/patina-counter", "me/patina-counter");
    assert!(check("ui.ron", &hud, "patina-counter", &[c], &|_| None).is_empty());
}

#[test]
fn a_misnamed_var_is_an_error_in_the_screen() {
    let d = check(
        "ui.ron",
        &HUD.replace(".clicks", ".clocks"),
        "patina-counter",
        &[counter(Audience::Public)],
        &|_| None,
    );
    assert_eq!(d[0].code, "P0602");
}

/// C5: "binding a `sync(owner)` var under a subject other than `me` is a warning
/// ("only its owner sees this")". A team's member is its owner [Q4], and a path
/// with no subject reads `me`; any other choice of the subject is P0626, at the
/// path.
#[test]
fn an_owners_var_under_another_subject_is_a_warning() {
    let bound = |path: &str| {
        let screen = format!(r#"Label(text: Bind("{path}"))"#);
        let d = check(
            "ui.ron",
            &screen,
            "patina-counter",
            &[counter(Audience::Owner)],
            &|_| None,
        );
        let at = d
            .iter()
            .map(|d| screen[d.range.start as usize..d.range.end as usize].to_string())
            .collect::<Vec<_>>();
        (d, at)
    };
    for fine in [
        "me/patina-counter:counter.clicks",
        "patina-counter:counter.clicks",
        "team(base:party)/patina-counter:counter.clicks",
        "team(base:party)|me/patina-counter:counter.clicks",
    ] {
        let (d, _) = bound(fine);
        assert!(d.is_empty(), "{fine}: {d:#?}");
    }
    for (path, subject) in [
        ("subject/patina-counter:counter.clicks", "subject"),
        ("world/patina-counter:counter.clicks", "world"),
        ("realm/patina-counter:counter.clicks", "realm"),
        ("experience/patina-counter:counter.clicks", "experience"),
        ("e/patina-counter:counter.clicks", "e"),
        (
            "team(base:party)|world/patina-counter:counter.clicks",
            "world",
        ),
    ] {
        let (d, at) = bound(path);
        assert_eq!(d.len(), 1, "{path}: {d:#?}");
        assert_eq!(d[0].code, "P0626");
        assert_eq!(d[0].severity, patina_sema::Severity::Warning);
        assert_eq!(at, [path]);
        assert_eq!(
            d[0].message,
            format!(
                "`Counter.clicks` is `sync(owner)`, so only its owner sees this: under `{subject}`, a player who doesn't own it sees nothing"
            )
        );
        assert_eq!(
            d[0].help.as_deref(),
            Some("bind it under `me`, or make it `sync` for everyone who can see its entity")
        );
    }
    // A var for everyone binds under any subject.
    let screen = r#"Label(text: Bind("world/patina-counter:counter.clicks"))"#;
    assert!(
        check(
            "ui.ron",
            screen,
            "patina-counter",
            &[counter(Audience::Public)],
            &|_| None
        )
        .is_empty()
    );
}
