//! The heap of a module that keeps memory between calls (`patina_ir::runtime::Kept`,
//! criterion 4's C06), run by the interpreter on the runtime's functions alone: a
//! call's heap never reaches into the kept region, an allocation that would cross it
//! starts past it, a reset starts the heap again below it, and a list grown one row
//! at a time is copied where the next allocation isn't after its rows.

use patina_interp::{Host, Machine, Memory, Reply, Trap, Val};
use patina_ir::runtime::{self, Kept};
use patina_ir::{Callee, GlobalId, HEAP, Module, ValTy, lists};

struct NoHost;

impl Host for NoHost {
    fn call(
        &mut self,
        _: &mut Memory,
        callee: &Callee,
        _: &[Val],
        _: &[ValTy],
    ) -> Result<Reply, Trap> {
        Err(Trap::Host(format!("no host for {callee:?}")))
    }
}

fn module() -> (Module, Kept) {
    let mut m = Module::new();
    let k = Kept {
        limit: m.global(0),
        lo: m.global(0),
        hi: m.global(0),
    };
    m.functions.extend(
        runtime::functions()
            .into_iter()
            .filter(|f| ![runtime::ALLOC, runtime::ALLOC_BARE, runtime::RESET].contains(&&*f.name)),
    );
    m.functions.extend(runtime::kept_functions(k));
    m.functions.push(lists::kept_push());
    (m, k)
}

fn g(m: &Machine<'_, NoHost>, id: GlobalId) -> i32 {
    m.globals[id.0 as usize]
}

fn alloc(m: &mut Machine<'_, NoHost>, size: i32) -> i32 {
    m.call(runtime::ALLOC, &[Val::I32(size), Val::I32(8)])
        .unwrap()[0]
        .i32()
}

#[test]
fn a_calls_heap_goes_around_the_kept_region() {
    let (module, k) = module();
    let mut m = Machine::new(&module, NoHost);
    m.fuel = u64::MAX;
    let base = m.heap_base() as i32;
    // A call allocates a little, then what it keeps.
    let scratch = alloc(&mut m, 40);
    assert_eq!(scratch, base);
    let lo = g(&m, HEAP);
    let kept = alloc(&mut m, 1_000);
    let hi = g(&m, HEAP);
    assert!(kept >= lo && kept + 1_000 <= hi);
    m.globals[k.lo.0 as usize] = lo;
    m.globals[k.hi.0 as usize] = hi;
    m.mem.write(kept as u32, &[7; 1_000]).unwrap();
    // The next call: the heap starts at its base again, and runs up to the kept
    // region, then past it.
    m.call(runtime::RESET, &[]).unwrap();
    assert_eq!(g(&m, HEAP), base);
    assert_eq!(g(&m, k.limit), lo);
    let mut got = Vec::new();
    for _ in 0..8 {
        let p = alloc(&mut m, 24);
        got.push(p);
        m.mem.write(p as u32, &[1; 24]).unwrap();
    }
    for p in &got {
        assert!(
            *p + 24 <= lo || *p >= hi,
            "{p} is in the kept region {lo}..{hi}"
        );
    }
    assert!(
        got.iter().any(|p| *p >= hi),
        "an allocation started past the region"
    );
    assert_eq!(m.mem.read(kept as u32, 1_000).unwrap(), &[7; 1_000][..]);
    // A large allocation grows the memory past the region.
    let big = alloc(&mut m, 200_000);
    assert!(big >= hi);
    m.mem.write(big as u32, &[2; 200_000]).unwrap();
    assert_eq!(m.mem.read(kept as u32, 1_000).unwrap(), &[7; 1_000][..]);
    // With no kept region the heap is as it always was.
    m.globals[k.lo.0 as usize] = 0;
    m.globals[k.hi.0 as usize] = 0;
    m.call(runtime::RESET, &[]).unwrap();
    assert_eq!(alloc(&mut m, 16), base);
}

#[test]
fn a_region_at_the_heaps_base_is_gone_around_from_the_first_allocation() {
    let (module, k) = module();
    let mut m = Machine::new(&module, NoHost);
    m.fuel = u64::MAX;
    let base = m.heap_base() as i32;
    let kept = alloc(&mut m, 64);
    assert_eq!(kept, base);
    m.globals[k.lo.0 as usize] = base;
    m.globals[k.hi.0 as usize] = g(&m, HEAP);
    let hi = g(&m, HEAP);
    m.call(runtime::RESET, &[]).unwrap();
    assert!(alloc(&mut m, 8) >= hi);
}

#[test]
fn a_list_is_grown_in_place_only_where_the_next_allocation_follows_it() {
    let (module, k) = module();
    let mut m = Machine::new(&module, NoHost);
    m.fuel = u64::MAX;
    let base = g(&m, HEAP);
    // A call's scratch, then what it keeps: 32 bytes of rows.
    alloc(&mut m, 64);
    let lo = g(&m, HEAP);
    let kept = alloc(&mut m, 32);
    let hi = g(&m, HEAP);
    m.mem.write(kept as u32, &[7; 32]).unwrap();
    m.globals[k.lo.0 as usize] = lo;
    m.globals[k.hi.0 as usize] = hi;
    m.call(runtime::RESET, &[]).unwrap();
    // The next call: a list whose rows end where the heap does, right below the
    // kept region. Its next row can't go after its rows (that is the region): it is
    // copied past it.
    alloc(&mut m, 32);
    let rows = alloc(&mut m, 32);
    assert_eq!(rows + 32, lo);
    assert_eq!(g(&m, HEAP), lo);
    let (n, stride) = (2, 16);
    let pushed = m
        .call(
            lists::PUSH,
            &[Val::I32(rows), Val::I32(n), Val::I32(stride)],
        )
        .unwrap()[0]
        .i32();
    assert_ne!(pushed, rows, "the next row would be in the kept region");
    assert!(pushed >= hi);
    assert_eq!(
        m.mem.read(pushed as u32, 32).unwrap(),
        m.mem.read(rows as u32, 32).unwrap()
    );
    assert_eq!(m.mem.read(kept as u32, 32).unwrap(), &[7; 32][..]);
    // A list made past the region, at the heap's end, grows in place.
    let own = alloc(&mut m, 32);
    let again = m
        .call(lists::PUSH, &[Val::I32(own), Val::I32(n), Val::I32(stride)])
        .unwrap()[0]
        .i32();
    assert_eq!(again, own);
    let _ = base;
}
