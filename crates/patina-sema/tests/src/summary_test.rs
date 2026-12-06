use super::{Call, Lattice, summarize};

#[test]
fn a_flag_reaches_every_caller_and_round_a_circle_of_calls() {
    // 0 -> 1 -> 2 -> 1, and 3 alone; only 2 does it itself.
    let own = vec![false, false, true, false];
    let calls = vec![
        vec![Call::to(1)],
        vec![Call::to(2)],
        vec![Call::to(1)],
        vec![],
    ];
    assert_eq!(summarize(own, &calls), vec![true, true, true, false]);
}

#[test]
fn a_call_with_no_summary_folds_nothing_into_a_flag() {
    let calls = vec![vec![Call {
        callee: None,
        edge: (),
    }]];
    assert_eq!(summarize(vec![false], &calls), vec![false]);
}

/// The first reason a function is given, with the calls that led to it: a summary
/// that keeps the first thing it is told.
#[derive(Clone, Debug, PartialEq)]
struct First(Option<String>);

impl Lattice for First {
    type Edge = &'static str;

    fn absorb(&mut self, callee: Option<&First>, name: &&'static str) -> bool {
        match (&self.0, callee.and_then(|c| c.0.as_ref())) {
            (None, Some(why)) => {
                self.0 = Some(format!("calls `{name}`, which {why}"));
                true
            }
            _ => false,
        }
    }
}

#[test]
fn folds_run_in_the_order_given_so_the_first_reason_is_the_same_each_time() {
    // 0 calls 1 then 2; both do something of their own.
    let own = vec![
        First(None),
        First(Some("waits".into())),
        First(Some("emits".into())),
    ];
    let calls = vec![
        vec![
            Call {
                callee: Some(1),
                edge: "b",
            },
            Call {
                callee: Some(2),
                edge: "c",
            },
        ],
        vec![],
        vec![],
    ];
    let sums = summarize(own, &calls);
    assert_eq!(sums[0], First(Some("calls `b`, which waits".into())));
}
