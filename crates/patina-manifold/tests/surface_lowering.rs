//! Manifold's surface profile says what lowering does for its members beyond a call
//! (`lowering`) and which host entries its context blocks call: each names what the
//! prelude and this backend have.

use patina_manifold::bindings;

/// Every member the profile's `lowering` names is a target of the prelude's, so a
/// misspelt target can't leave a member lowered as a plain call.
#[test]
fn each_lowered_member_is_a_prelude_target() {
    let surface = bindings::surface();
    let prelude = bindings::prelude(&["other".into()], &surface);
    let targets: std::collections::BTreeSet<&str> = prelude
        .all_members()
        .filter_map(|m| m.target.as_deref())
        .collect();
    for target in surface.lowering.members.keys() {
        assert!(
            targets.contains(target.as_str()),
            "`lowering` names `{target}`, which no prelude member is bound to"
        );
    }
    for ty in [&surface.lowering.tool.value, &surface.lowering.tool.index] {
        let name = ty.as_deref().expect("Manifold's brushes read both");
        assert!(prelude.host_ty(name).is_some(), "no host type `{name}`");
    }
}

/// The jobs the profile names are the glue this backend makes for them.
#[test]
fn the_jobs_are_this_backends_glue() {
    let surface = bindings::surface();
    let job = |target: &str| {
        let m = surface.lowering.member(target).expect("a job");
        (m.job.clone().expect("its glue"), m.job_receiver)
    };
    use patina_manifold::fill::{FILL, REPLACE, REVERT};
    assert_eq!(job("guest:world.fill"), (FILL.to_string(), false));
    assert_eq!(job("guest:world.replace"), (REPLACE.to_string(), false));
    assert_eq!(job("guest:edit.revert"), (REVERT.to_string(), true));
}

/// `server { }` runs between the entries this backend makes for it.
#[test]
fn the_server_context_calls_this_backends_entries() {
    let surface = bindings::surface();
    let entries = surface.contexts["server"]
        .entries
        .clone()
        .expect("`server { }` runs between two entries");
    assert_eq!(entries.begin, patina_manifold::predicted::SERVER_BEGIN);
    assert_eq!(entries.end, patina_manifold::predicted::SERVER_END);
}
