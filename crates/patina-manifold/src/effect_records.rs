//! Manifold's effect records in the debug section (kind 7): where a predicted
//! handler's code makes each effect the engine predicts and compares (0 a synced
//! write, 1 a cooldown start, 2 a tag, 3 a motion start, 4 a motion stop, 5 a sound
//! cue, 6 an effect cue). When the presser's run and the server's differ, the engine
//! names the line.
//!
//! ```text
//! kind 7   effect    handler:str  effect:u8  key:str  field:uleb  file:uleb  line:uleb  column:uleb
//! ```

use patina_backend::EffectRecord;
use patina_ir::{HostRecord, SrcPos};
use patina_wasm::debug::{read_string, read_uleb, string, uleb};

/// The record kind of an effect record.
pub const EFFECT: u8 = HostRecord::FIRST_KIND;

/// `e` as the record the engine reads.
pub fn encode(e: &EffectRecord) -> HostRecord {
    let mut p = Vec::new();
    string(&e.handler, &mut p);
    p.push(e.kind);
    string(&e.key, &mut p);
    uleb(u64::from(e.field), &mut p);
    uleb(u64::from(e.pos.file), &mut p);
    uleb(u64::from(e.pos.line), &mut p);
    uleb(u64::from(e.pos.col), &mut p);
    HostRecord {
        kind: EFFECT,
        payload: p,
    }
}

/// The effect records among a module's host records (`Module::host_records`, or a
/// parsed section's `host`), read back: for tests and tools.
pub fn decode(records: &[HostRecord]) -> Result<Vec<EffectRecord>, String> {
    records
        .iter()
        .filter(|r| r.kind == EFFECT)
        .map(|r| {
            let (b, p) = (&r.payload, &mut 0);
            let handler = read_string(b, p)?;
            let kind = *b.get(*p).ok_or("truncated")?;
            *p += 1;
            let key = read_string(b, p)?;
            let field = read_uleb(b, p)?;
            let pos = SrcPos {
                file: read_uleb(b, p)?,
                line: read_uleb(b, p)?,
                col: read_uleb(b, p)?,
            };
            Ok(EffectRecord {
                handler,
                kind,
                key,
                field,
                pos,
            })
        })
        .collect()
}
