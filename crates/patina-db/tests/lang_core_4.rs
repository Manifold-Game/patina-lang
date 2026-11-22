//! lang-core-4: data types 2, compiled. Each mod is built from strings through every
//! stage against Manifold's real host bundle, and its linked module run on a scripted
//! host (`patina_interp::scripted`). Fails without an engine.

mod review_backend_support;

use patina_interp::scripted::Scripted;
use review_backend_support::*;

// ---- I1: maps keyed by entities -------------------------------------------------------

const MARKS: &str = "component Watch {
    var marks: [Entity: int] = [:]
    var seen = 0

    on use(by) {
        seen = marks.count
    }
}
";

/// An entity key whose entity is gone drops out of a map kept in a var as the run
/// reads it (dec:774-775); the rest are found again by their lasting ids, and the map
/// written back holds them alone. A map is written back from its first changed row
/// (dec:796-797): the row before the one dropped keeps its bytes, its stored handle a
/// hint the lasting id corrects; the row after it is written anew.
#[test]
fn a_gone_entity_key_drops_out_of_a_kept_map() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("watch.pta", MARKS)]));
    let mut h = Scripted::new();
    h.server = true;
    // Three keys: lasting ids 1001, 1002 (gone) and 1003, by stale handles.
    let mut start = Bytes::default().uint(3);
    for (handle, id, value) in [(11u64, 1001u64, 5i64), (12, 1002, 6), (13, 1003, 7)] {
        start = start.uint(handle).uint(id).int(value);
    }
    h.parts.insert((4, part("watch")), start.int(0).done());
    h.on("manifold:entity/entity#resolve-id", |cx, args| {
        let found = match args[0].i64() {
            1001 => Some(111u64),
            1003 => Some(113),
            _ => None,
        };
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 8, u8::from(found.is_some()));
        cx.u64(rp + 16, found.unwrap_or(0));
        Ok(vec![])
    });
    h.on("manifold:world/world-time#tick", |_, _| {
        Ok(vec![patina_interp::Val::I64(100)])
    });
    let mut run = Run::new(&linked, h);
    run.dispatch("Watch", "use", (4, 40), (5, 50)).unwrap();
    let after = run.host().parts[&(4, part("watch"))].clone();
    let want = Bytes::default()
        .uint(2)
        .uint(11)
        .uint(1001)
        .int(5)
        .uint(113)
        .uint(1003)
        .int(7)
        .int(2)
        .done();
    assert_eq!(after, want, "two found again, the gone one left out");
}

// ---- I2: `unique struct` and `destroy()` ----------------------------------------------

const TICKETS: &str = "unique struct Ticket {
    seat: int
}

component Booth {
    var seats: [int: Ticket] = [:]
    var torn = 0

    on use(by) {
        seats[3] = Ticket(seat: 3)
        let t = seats.remove(3) ?? return
        torn += t.seat
        t.destroy()
    }
}
";

/// A map of unique structs is kept, and one taken out and destroyed, through every
/// stage and on a scripted host: the struct of plain values is a row like any other.
#[test]
fn a_unique_struct_in_a_map_is_taken_out_and_destroyed() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("booth.pta", TICKETS)]));
    let mut h = Scripted::new();
    h.server = true;
    h.parts
        .insert((4, part("booth")), Bytes::default().uint(0).int(0).done());
    let mut run = Run::new(&linked, h);
    run.dispatch("Booth", "use", (4, 40), (5, 50)).unwrap();
    let after = run.host().parts[&(4, part("booth"))].clone();
    assert_eq!(
        after,
        Bytes::default().uint(0).int(3).done(),
        "taken out, torn"
    );
}

#[test]
fn where_a_unique_struct_is_kept() {
    let Some(backend) = backend() else { return };
    let b = build(
        &backend,
        &[(
            "booth.pta",
            "unique struct Ticket {
    seat: int
}

component Booth {
    var held: Ticket? = none
}
",
        )],
    );
    let errs: Vec<&str> = b
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| d.code)
        .collect();
    // Not in a plain var: nothing would take it out, so reading it would copy it.
    assert_eq!(errs, ["P0407"], "{:#?}", b.diagnostics);
}

// ---- I3: a thing as a map's value or a struct's field ---------------------------------

const HOT: &str = "trait Hot {
    fn heat() -> int
}

component Stove: Hot {
    fn heat() -> int {
        return 3
    }
}
";

/// The errors building `HOT` and `src` gives, by code.
fn errors_with_hot(src: &str) -> Vec<&'static str> {
    let backend = backend().expect("an engine");
    let b = build(&backend, &[("hot.pta", HOT), ("k.pta", src)]);
    b.diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| d.code)
        .collect()
}

#[test]
fn a_thing_is_a_map_s_value_and_a_struct_s_field() {
    let Some(_) = backend() else { return };
    // A map of things kept in a var.
    let kept = "component Keeper {
    var kept: [int: Hot] = [:]

    pub fn f() {
        for t in world.all(Hot) {
            kept[kept.count] = t
        }
    }
}
";
    assert_eq!(errors_with_hot(kept), Vec::<&str>::new());
    // A struct with a thing field, made and read in code.
    let pair = "struct Pair {
    t: Hot
    n: int
}

component Keeper {
    var heat = 0

    pub fn f() {
        for t in world.all(Hot) {
            let p = Pair(t: t, n: 2)
            heat += p.t.heat() * p.n
        }
    }
}
";
    assert_eq!(errors_with_hot(pair), Vec::<&str>::new());
    // Kept in a var, a struct's thing may be missing: it reads `none` once gone.
    let maybe = "struct Pair {
    t: Hot?
    n: int
}

component Keeper {
    var last: Pair? = none
}
";
    assert_eq!(errors_with_hot(maybe), Vec::<&str>::new());
    let must = "struct Pair {
    t: Hot
    n: int
}

component Keeper {
    var last: Pair? = none
}
";
    assert_eq!(errors_with_hot(must), ["P0407"]);
}

const KEEPER: &str = "component Keeper {
    var kept: [int: Hot] = [:]
    var seen = 0

    on use(by) {
        seen = kept.count
    }
}
";

/// A map entry whose thing's entity is gone drops out as the run reads the map
/// (lang-core-4, PROVISIONAL), as a gone entity key does.
#[test]
fn a_gone_thing_drops_out_of_a_kept_map() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("hot.pta", HOT), ("keeper.pta", KEEPER)]));
    let mut h = Scripted::new();
    h.server = true;
    // Three things: an entity's (case 0), offer 77, lasting ids 1001, 1002 (gone)
    // and 1003, by stale handles.
    let mut start = Bytes::default().uint(3);
    for (key, handle, id) in [(1i64, 11u64, 1001u64), (2, 12, 1002), (3, 13, 1003)] {
        start = start.int(key).uint(0).uint(77).uint(handle).uint(id);
    }
    h.parts.insert((4, part("keeper")), start.int(0).done());
    h.on("manifold:entity/entity#resolve-id", |cx, args| {
        let found = match args[0].i64() {
            1001 => Some(111u64),
            1003 => Some(113),
            _ => None,
        };
        let rp = args[1].i32() as u32;
        cx.u8(rp, 0);
        cx.u8(rp + 8, u8::from(found.is_some()));
        cx.u64(rp + 16, found.unwrap_or(0));
        Ok(vec![])
    });
    h.on("manifold:world/world-time#tick", |_, _| {
        Ok(vec![patina_interp::Val::I64(100)])
    });
    let mut run = Run::new(&linked, h);
    run.dispatch("Keeper", "use", (4, 40), (5, 50)).unwrap();
    let after = run.host().parts[&(4, part("keeper"))].clone();
    let want = Bytes::default()
        .uint(2)
        .int(1)
        .uint(0)
        .uint(77)
        .uint(11)
        .uint(1001)
        .int(3)
        .uint(0)
        .uint(77)
        .uint(113)
        .uint(1003)
        .int(2)
        .done();
    assert_eq!(after, want, "the gone thing's entry left out");
}

// ---- I4: a mod's own generic functions ------------------------------------------------

const SHAPES: &str = "trait Shape {
    fn area() -> int
}

struct Square: Shape {
    side: int

    fn area() -> int {
        return side * side
    }
}

struct Rect: Shape {
    w: int
    h: int

    fn area() -> int {
        return w * h
    }
}

struct Plain {
    n: int
}

component Board {
    var total = 0

    fn add(s: Shape) {
        total += s.area()
    }

    on use(by) {
        add(Square(side: 3))
        add(Rect(w: 2, h: 5))
    }
}
";

/// `src`'s `Board.use` run on a scripted host, from a total of 0: the total after.
fn board_total(linked: &patina_manifold::Linked) -> Vec<u8> {
    let mut h = Scripted::new();
    h.server = true;
    h.parts
        .insert((4, part("board")), Bytes::default().int(0).done());
    let mut run = Run::new(linked, h);
    run.dispatch("Board", "use", (4, 40), (5, 50)).unwrap();
    run.host().parts[&(4, part("board"))].clone()
}

/// Whether the module has a function of that name.
fn has(linked: &patina_manifold::Linked, name: &str) -> bool {
    linked.pir.function(name).is_some()
}

/// A copy calls its struct's functions directly: it neither decodes a struct from
/// bytes nor compares a struct's name.
fn direct(linked: &patina_manifold::Linked, name: &str) {
    let text = patina_ir::print::function(linked.pir.function(name).unwrap());
    for not in [patina_ir::DATA_DECODE, patina_ir::runtime::STR_EQ] {
        assert!(!text.contains(not), "`{name}` calls `{not}`: {text}");
    }
}

/// A function of the mod's taking a trait takes any struct offering it, and each
/// call's trait functions are its struct's (dec:1545-1551): 3 × 3 and 2 × 5. Each
/// struct type has its copy of the function, whose trait calls are direct
/// (dec:1543; generics per type); nothing calls the function itself, so it is left
/// out.
#[test]
fn a_mod_s_generic_function_takes_any_struct_offering_its_trait() {
    let Some(backend) = backend() else { return };
    let linked = linked(build(&backend, &[("board.pta", SHAPES)]));
    assert_eq!(board_total(&linked), Bytes::default().int(19).done());
    for copy in ["Board.add#Square", "Board.add#Rect"] {
        assert!(has(&linked, copy), "no `{copy}`");
        direct(&linked, copy);
    }
    assert!(
        !has(&linked, "Board.add"),
        "the generic function is left out"
    );
}

/// A copy's own call of a generic function calls that function's copy, and a local
/// that only holds the parameter is the struct too: 2 × (9 + 10).
#[test]
fn a_copy_calls_copies() {
    let Some(backend) = backend() else { return };
    let src = SHAPES
        .replace(
            "        total += s.area()\n    }\n",
            "        let t = s\n        total += t.area()\n    }\n\n    fn twice(s: Shape) {\n        add(s)\n        add(s)\n    }\n",
        )
        .replace("        add(Square", "        twice(Square")
        .replace("        add(Rect", "        twice(Rect");
    let linked = linked(build(&backend, &[("board.pta", &src)]));
    assert_eq!(board_total(&linked), Bytes::default().int(38).done());
    for copy in [
        "Board.twice#Square",
        "Board.twice#Rect",
        "Board.add#Square",
        "Board.add#Rect",
    ] {
        assert!(has(&linked, copy), "no `{copy}`");
        direct(&linked, copy);
    }
    assert!(!has(&linked, "Board.add") && !has(&linked, "Board.twice"));
}

/// A trait value passed on (a `pub` function's parameter, which other entities call
/// with bytes) calls the generic function itself, which finds the struct by its
/// name; a struct calls its copy, and a copy passes its struct on to a copy.
#[test]
fn a_trait_value_calls_the_generic_function_itself() {
    let Some(backend) = backend() else { return };
    let src = SHAPES
        .replace(
            "    on use(by) {",
            "    pub fn relay(s: Shape) {\n        add(s)\n    }\n\n    on use(by) {",
        )
        .replace(
            "        add(Rect(w: 2, h: 5))",
            "        relay(Rect(w: 2, h: 5))",
        );
    let linked = linked(build(&backend, &[("board.pta", &src)]));
    assert_eq!(board_total(&linked), Bytes::default().int(19).done());
    // `relay` is `pub`, and calls `add` with its trait value: both stay.
    for f in ["Board.relay", "Board.add"] {
        assert!(has(&linked, f), "no `{f}`");
    }
    for copy in ["Board.relay#Rect", "Board.add#Rect", "Board.add#Square"] {
        assert!(has(&linked, copy), "no `{copy}`");
        direct(&linked, copy);
    }
    assert!(
        !has(&linked, "Board.relay#Square"),
        "no call gives it a `Square`"
    );
}

/// The generic function itself, which a `pub fn` passing its trait value on keeps
/// (the struct's name and its bytes): its call through the value works out the
/// struct once (`patina.data.offer.<trait>`, the function a kept kind's read runs
/// for each of its trait values) and dispatches on it, and the call site neither
/// compares names nor decodes [trait-values-in-data].
#[test]
fn a_trait_value_in_bytes_is_worked_out_once_a_call() {
    let Some(backend) = backend() else { return };
    let src = SHAPES
        .replace(
            "    on use(by) {",
            "    pub fn relay(s: Shape) {\n        add(s)\n    }\n\n    on use(by) {",
        )
        .replace(
            "        add(Rect(w: 2, h: 5))",
            "        relay(Rect(w: 2, h: 5))",
        );
    let linked = linked(build(&backend, &[("board.pta", &src)]));
    assert_eq!(board_total(&linked), Bytes::default().int(19).done());
    let add = patina_ir::print::function(linked.pir.function("Board.add").unwrap());
    for not in [patina_ir::DATA_DECODE, patina_ir::runtime::STR_EQ] {
        assert!(!add.contains(not), "`Board.add` calls `{not}`: {add}");
    }
    assert!(add.contains(patina_ir::DATA_OFFER), "{add}");
    assert!(
        linked
            .pir
            .functions
            .iter()
            .any(|f| f.name.starts_with(patina_ir::DATA_OFFER)),
        "no `{}<trait>`",
        patina_ir::DATA_OFFER
    );
}

/// A host function takes a struct, never a trait value.
#[test]
fn a_trait_value_isn_t_passed_to_the_host() {
    let Some(backend) = backend() else { return };
    let b = build(
        &backend,
        &[(
            "mover.pta",
            "pub struct Halt: Motion {
    fn step(body: Body, input: StepInput) -> Step {
        return .end(.arrived)
    }
}

component Mover {
    fn go(m: Motion) {
        entity.motion.start(m)
    }

    on use(by) {
        go(Halt())
    }
}
",
        )],
    );
    let (code, message) = first_error(&b);
    assert_eq!(code, "P0423", "{:#?}", b.diagnostics);
    assert!(message.contains("not a `Motion` value"), "{message}");
}

#[test]
fn a_generic_function_takes_only_a_struct_offering_its_trait() {
    let Some(backend) = backend() else { return };
    let src = SHAPES.replace("add(Rect(w: 2, h: 5))", "add(Plain(n: 1))");
    let b = build(&backend, &[("board.pta", &src)]);
    assert_eq!(first_error(&b).0, "P0423", "{:#?}", b.diagnostics);
}

// ---- I5: an amount as a struct's field; more than one stack in a struct ---------------

const SALES: &str = "pub amount Coins

struct Sale {
    price: Coins
    item: ItemStack
    extra: ItemStack
    n: int
}

component Shop {
    var sales: [int: Sale] = [:]

    pub fn list(id: int, item: ItemStack, extra: ItemStack, n: int) {
        sales[id] = Sale(price: Coins.mint(n, reason: \"test\"), item: item, extra: extra, n: n)
    }

    pub fn close(id: int, to: Player) {
        let s = sales.remove(id) ?? return
        s.price.burn(\"sold\")
        to.receive(s.item)
        to.receive(s.extra)
    }
}
";

/// A struct with coins and two stacks is kept in a map: each in a cell of its own,
/// named after the var, the key and the field.
#[test]
fn a_struct_with_coins_and_two_stacks_is_kept_in_a_map() {
    let Some(backend) = backend() else { return };
    let b = build(&backend, &[("shop.pta", SALES)]);
    let errs: Vec<_> = b.diagnostics.iter().filter(|d| d.is_error()).collect();
    assert!(errs.is_empty(), "{errs:#?}");
    let linked = linked(b);
    // Each cell's name ends with its field's.
    for cell in ["/price", "/item", "/extra"] {
        assert!(
            linked.pir.data.iter().any(|d| d == cell.as_bytes()),
            "no `{cell}` cell"
        );
    }
    // Put in, each in its cell; taken out, each from its cell.
    for (f, op) in [
        ("Shop.list", "patina.amount.put_at("),
        ("Shop.close", "patina.amount.take("),
    ] {
        let text = patina_ir::print::function(linked.pir.function(f).unwrap());
        assert_eq!(text.matches(op).count(), 3, "{text}");
    }
}

// ---- Unique values and generic functions --------------------------------------------

/// A unique struct isn't passed where a trait is wanted: a trait parameter takes no
/// value of its own to hand on, so the struct would vanish in the function (or be
/// copied, as a trait value's bytes). P0729, at the argument.
#[test]
fn a_unique_struct_isn_t_passed_as_a_trait() {
    let Some(backend) = backend() else { return };
    let src = "trait Shape {
    fn area() -> int
}

unique struct Ticket: Shape {
    seat: int

    fn area() -> int {
        return seat
    }
}

component Board {
    var total = 0

    fn add(s: Shape) {
        total += s.area()
    }

    on use(by) {
        let t = Ticket(seat: 3)
        add(t)
        t.destroy()
    }
}
";
    let b = build(&backend, &[("board.pta", src)]);
    let (code, message) = first_error(&b);
    assert_eq!(code, "P0729", "{:#?}", b.diagnostics);
    assert!(
        message.contains("`t` is unique"),
        "the message names the value: {message}"
    );
    // The fix: read it through its own function, which reads `self` and changes
    // nothing (dec:621-627), then spend it.
    let fixed = src.replace("        add(t)\n", "        total += t.area()\n");
    let linked = linked(build(&backend, &[("board.pta", &fixed)]));
    assert_eq!(board_total(&linked), Bytes::default().int(3).done());
    // A struct's function hands nothing on (P0720): giving back the struct's stack
    // would leave it in the struct too.
    let hands = "unique struct Parcel {
    item: ItemStack

    fn open() -> ItemStack {
        return item
    }
}
";
    let b = build(&backend, &[("parcel.pta", hands)]);
    assert_eq!(first_error(&b).0, "P0720", "{:#?}", b.diagnostics);
}
