//! Proof of a decided rule of waits' ids (decision-proofs, unit r4/proofs-b): two
//! waits of one function that come out with one id stop the build (P0817). Ids are
//! hashes, so a real clash can't be written on purpose; the check the build runs
//! over each function's waits is driven directly.

use patina_db::site_clashes;
use patina_ir::lower::WaitSite;

fn site(site: u32, name: &str, line: u32) -> WaitSite {
    WaitSite {
        function: 7,
        site,
        layout: 0,
        name: name.to_string(),
        function_name: "Hill.count_down".to_string(),
        line,
    }
}

/// Two waits saying different things that got one id are a clash, named with both
/// lines; waits of different ids, and one wait seen twice, are not.
#[test]
fn two_waits_of_one_function_with_one_id_stop_the_build() {
    let clashed = site_clashes(
        "Hill.count_down",
        &[
            site(1, "wait 7s", 4),
            site(2, "wait 8s", 6),
            site(1, "wait until open", 9),
        ],
    );
    assert_eq!(
        clashed,
        ["`wait 7s` on line 4 and `wait until open` on line 9 of `Hill.count_down` got one id"]
    );
    assert!(
        site_clashes(
            "Hill.count_down",
            &[site(1, "wait 7s", 4), site(1, "wait 7s", 4)]
        )
        .is_empty(),
        "one wait is no clash with itself"
    );
}
