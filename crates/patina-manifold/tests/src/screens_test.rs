use super::*;
use patina_sema::{Const, Ty, VarSig};

fn counter(audience: Audience) -> ComponentSig {
    ComponentSig {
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
        }],
        settings: vec![],
        needs: vec![],
        events: vec![],
        fns: vec![],
        handlers: vec![],
        upgrade: None,
        holder: Default::default(),
        client: None,
        offers: vec![],
        unknown_offers: false,
        block: None,
        item: None,
        brains: vec![],
        hooks: vec![],
        brain_events: vec![],
        public: false,
        foreign: None,
        internal_fns: Vec::new(),
        gizmo_for: None,
        glue_for: None,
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
