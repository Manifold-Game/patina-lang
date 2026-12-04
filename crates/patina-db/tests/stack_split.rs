//! An `ItemStack` splits and merges as an amount does, keeping its count [A6;
//! decisions "Stacks `split` and `merge` and keep their counts"]: `split(n)` of a
//! stack the run holds gives a new stack of `n` of its kind, and the stack it came
//! from holds `n` fewer; `merge(other)` hands `other` over into it. Both are the
//! engine's amount ops on the held value.

mod review_sema_support;
use review_sema_support::alone;

const SHARE: &str = "component Share {
    var told = 0

    pub fn share(player: Player, slot: int, with other: Player) fails BagFull {
        let item = player.inventory.take(slot) ?? return
        let three = item.split(3)
        told = item.count + three.count * 100
        try other.inventory.give(three)
        try player.inventory.give(item)
    }

    pub fn join(player: Player, first: ItemStack, second: ItemStack) fails BagFull {
        first.merge(second)
        told = first.count
        try player.inventory.give(first)
    }
}
";

/// Both check and link, and each is the engine's op on the held value.
#[test]
fn a_stack_splits_and_merges_as_an_amount_does() {
    let Some(o) = alone(SHARE) else { return };
    o.clean();
    let share = o.pir("Share.share");
    assert!(share.contains("patina.amount.split"), "{share}");
    let join = o.pir("Share.join");
    assert!(join.contains("patina.amount.merge"), "{join}");
}

/// The stack split from keeps its count less the count split off; the one merged
/// into, both counts.
#[test]
fn a_split_and_a_merge_keep_the_counts() {
    let Some(o) = alone(SHARE) else { return };
    let share = o.pir("Share.share");
    assert!(
        share.contains("Sub.I64"),
        "the count split off is taken from it: {share}"
    );
    let join = o.pir("Share.join");
    assert!(join.contains("Add.I64"), "the counts are added: {join}");
}

/// The other stack is handed over by a merge: using it after is the use-after-move
/// error, and a split stack still has to go somewhere.
#[test]
fn a_merged_stack_is_handed_over() {
    let Some(o) = alone(
        "component Share {
    pub fn join(player: Player, first: ItemStack, second: ItemStack) fails BagFull {
        first.merge(second)
        try player.inventory.give(second)
        try player.inventory.give(first)
    }
}
",
    ) else {
        return;
    };
    let e = o.only();
    assert_eq!(e.token, "second", "{e:#?}");
    let Some(o) = alone(
        "component Share {
    pub fn cut(player: Player, a: int) fails BagFull {
        let first = player.inventory.take(a) ?? return
        let part = first.split(2)
        try player.inventory.give(first)
    }
}
",
    ) else {
        return;
    };
    let e = o.only();
    assert!(
        e.message.contains("`part` would vanish"),
        "a split-off stack can't vanish: {e:#?}"
    );
}

/// Only `split` and `merge`: a stack has no `value` (its `count` says how many), and
/// a stack kept in a var is taken out before it splits.
#[test]
fn a_stack_has_only_split_and_merge() {
    let Some(o) = alone(
        "component Share {
    var kept: ItemStack? = none

    pub fn cut(player: Player, a: int) fails BagFull {
        let first = player.inventory.take(a) ?? return
        let n = first.value
        try player.inventory.give(first)
    }
}
",
    ) else {
        return;
    };
    let e = o.errors();
    assert!(e.iter().any(|e| e.token == "value"), "{e:#?}");
}
