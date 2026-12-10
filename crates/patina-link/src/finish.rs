//! The end of a link: what every backend does to a module once its host
//! instructions are rewritten and its glue is in, before it is encoded.

use std::collections::BTreeSet;

use patina_ir::Module;

/// What [`finish`] is told of the module.
#[derive(Clone, Copy, Debug)]
pub struct Finish<'a> {
    /// The functions of the mod's source that may be inlined where its source calls
    /// them, and that calls in which are inlined (`patina_ir::opt::inline`): a
    /// backend lists those that do not wait, and leaves out any its runtime must
    /// see called (Manifold's client code).
    pub inline: &'a BTreeSet<String>,
    /// The heap goes around memory the backend keeps from one call to the next
    /// (`patina_ir::lists::kept_push`): a list's row goes after its rows only when
    /// the next allocation is there.
    pub keeps_memory: bool,
}

/// Finish `m`: inline small functions of the mod's source where its source calls
/// them, then add the runtime's string, maths, map and list functions the code
/// calls, and no others. After this the module is machine PIR, ready for
/// `patina_wasm::assemble`.
pub fn finish(m: &mut Module, how: Finish<'_>) {
    patina_ir::opt::inline(m, how.inline, how.inline);
    // The string functions the code calls, and no others [C02].
    let strings = patina_ir::strings::used(&m.functions);
    m.functions.extend(strings);
    // The maths functions the code calls [P7].
    let maths = patina_ir::maths::used(m);
    m.functions.extend(maths);
    // The map functions the code calls, and no others.
    let maps = patina_ir::maps::used(&m.functions);
    m.functions.extend(maps);
    // The list functions the code calls, and no others [lang-core-2].
    let mut lists = patina_ir::lists::used(&m.functions);
    // Where the heap goes around kept memory, a row goes after a list's rows only
    // when the next allocation is there (criterion 4's C06).
    if how.keeps_memory {
        for f in &mut lists {
            if f.name == patina_ir::lists::PUSH {
                *f = patina_ir::lists::kept_push();
            }
        }
    }
    m.functions.extend(lists);
}
