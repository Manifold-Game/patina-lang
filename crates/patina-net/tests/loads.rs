//! The net host's bundle loads: the generic backend reads its WIT, `host.json` and
//! prelude, and says what it lacks.

use patina_net::NetHost;
use patina_sema::limits::Lack;

#[test]
fn the_net_host_loads_and_lacks_what_the_toy_has() {
    let backend = NetHost.backend();
    assert!(backend.keeps_instances());
    let lacks = &backend.limits().lacks;
    for lack in [
        Lack::Random,
        Lack::Printing,
        Lack::Conserved,
        Lack::KeptUnique,
    ] {
        assert!(lacks.contains(&lack), "the net host lacks {lack:?}");
    }
    for carried in [Lack::OtherCarriers, Lack::ModCalls, Lack::Pausing] {
        assert!(
            !lacks.contains(&carried),
            "the net host carries {carried:?}"
        );
    }
}
