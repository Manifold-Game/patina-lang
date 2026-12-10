//! Pinned signature hashes (`docs/reference/signatures.md`): the same text hashes to
//! the same number on every producer, and a change to the grammar breaks every call.

use patina_wire::signature::{FNV_OFFSET, FNV_PRIME, Signature, TraitShape, fnv1a, fnv1a_from};
use patina_wire_derive::{Spell, Wire};

#[derive(Wire, Spell)]
struct Order {
    item: String,
    count: i64,
}

#[derive(Wire, Spell)]
enum BuyError {
    SoldOut,
    TooPoor { need: i64 },
}

#[derive(Wire, Spell)]
#[allow(dead_code)]
enum Weather {
    Sun,
    Rain,
}

#[test]
fn constants() {
    assert_eq!(FNV_OFFSET, 0xcbf2_9ce4_8422_2325);
    assert_eq!(FNV_PRIME, 0x100_0000_01b3);
    assert_eq!(fnv1a(b""), FNV_OFFSET);
    assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
    // A running hash continued is the hash of the whole.
    assert_eq!(fnv1a_from(b"fn add", fnv1a(b"")), fnv1a(b"fn add"));
}

#[test]
fn examples() {
    let rows: [(Signature, &str, u64); 5] = [
        (
            Signature::new("add")
                .param_of::<i64>()
                .param_of::<i64>()
                .returns_of::<i64>(),
            "fn add(int,int)->int",
            0x4ce9_4bb8_fe97_283f,
        ),
        (
            Signature::new("deposit").param("amount cash:gold"),
            "fn deposit(amount cash:gold)->nothing",
            0x4573_661e_1b48_3839,
        ),
        (
            Signature::new("buy")
                .param_of::<Order>()
                .returns_of::<i64>()
                .fails_of::<BuyError>(),
            "fn buy(struct Order{item:string,count:int})->int fails \
             enum BuyError{sold_out(),too_poor(need:int)}",
            0xee96_b649_f823_6eda,
        ),
        (
            Signature::new("weather").returns_of::<Option<Weather>>(),
            "fn weather()->enum Weather{sun,rain}?",
            0xaa8d_45d6_963f_c115,
        ),
        (
            Signature::new("tally")
                .param_of::<std::collections::BTreeMap<String, i64>>()
                .returns_of::<Vec<i64>>(),
            "fn tally([string:int])->[int]",
            0x3b0c_101e_9aef_e596,
        ),
    ];
    for (sig, text, hash) in rows {
        assert_eq!(sig.text(), text);
        assert_eq!(sig.hash(), hash, "{text}");
    }
}

#[test]
fn trait_shapes() {
    // Manifold's `call-shared::Countable`, as its offers declare it.
    let count = TraitShape::new().function(&Signature::new("count").returns_of::<i64>());
    assert_eq!(count.text(), "fn count()->int;");
    assert_eq!(count.hash(), 0x7626_ebc5_c496_74c4);
    let counted = count.clone().event("counted", &["int"]);
    assert_eq!(counted.text(), "fn count()->int;event counted(int);");
    assert_eq!(counted.hash(), 0x313e_1fd0_f46c_d623);
    // Keyed, as a data-only host's find by trait names it.
    let changed = count.event("changed", &[]);
    assert_eq!(
        changed.keyed_hash("call-shared::Countable"),
        fnv1a(b"call-shared::Countable#fn count()->int;event changed;")
    );
    assert_eq!(
        changed.keyed_hash("call-shared::Countable"),
        0xba3f_c913_3203_1775
    );
}
