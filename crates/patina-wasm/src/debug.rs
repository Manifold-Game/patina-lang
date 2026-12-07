//! The debug section (script-diagnostics §3.1): files, functions, line tables, fault
//! and print sites, and cost labels, so a trap or a `failing` call resolves to a
//! source line. It holds paths, lines and names, never source text.
//!
//! The section's name is the host's: its runtime reads the section by that name, so
//! the caller of [`crate::assemble`] gives it ([`crate::AssembleOptions::debug_section`];
//! Manifold's engine reads `manifold.debug`).
//!
//! ```text
//! section  := record*
//! record   := kind:u8  len:uleb  payload[len]
//! str      := len:uleb  utf8
//! kind 1   header    version:uleb (=1)  producer:str
//! kind 2   file      id:uleb  path:str  hash:[u8;32]  library:u8
//! kind 3   function  func:uleb  name:str  file:uleb  line:uleb
//! kind 4   lines     func:uleb  count:uleb  row*        row := Δoffset:uleb  file:uleb  line:uleb  column:uleb
//! kind 5   site      id:uleb  file:uleb  line:uleb  column:uleb
//! kind 6   label     id:uleb  name:str  file:uleb  line:uleb
//! kind 7+  the host's own (`patina_ir::HostRecord`): its bytes, as its runtime reads them
//! ```
//!
//! A host's records follow the core's, in the module's order
//! (`patina_ir::Module::host_records`); [`parse`] hands them back unread. Manifold's
//! kind 7 says where a predicted handler's code makes an effect the engine compares
//! (`patina_manifold::effect_records`).

use std::collections::BTreeMap;

use patina_ir::{Module, SrcPos};

/// One line-table row: from `offset` (relative to the function body's start, its
/// locals declaration) the code is `pos`'s statement, until the next row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineRow {
    pub offset: u32,
    pub pos: SrcPos,
}

/// Write `v` as an unsigned LEB128: how every number of a record is written, a
/// host's own included.
pub fn uleb(mut v: u64, out: &mut Vec<u8>) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

/// Write `s` as its length, then its UTF-8 bytes.
pub fn string(s: &str, out: &mut Vec<u8>) {
    uleb(s.len() as u64, out);
    out.extend_from_slice(s.as_bytes());
}

fn record(kind: u8, payload: Vec<u8>, out: &mut Vec<u8>) {
    out.push(kind);
    uleb(payload.len() as u64, out);
    out.extend(payload);
}

/// The section's contents for `module`, whose functions landed at `index` and whose
/// line rows are `lines` (by function index).
pub fn section(
    module: &Module,
    index: &BTreeMap<String, u32>,
    lines: &[(u32, Vec<LineRow>)],
    producer: &str,
) -> Vec<u8> {
    let mut out = Vec::new();
    let mut p = Vec::new();
    uleb(1, &mut p);
    string(producer, &mut p);
    record(1, p, &mut out);
    for (id, f) in module.files.iter().enumerate() {
        let mut p = Vec::new();
        uleb(id as u64, &mut p);
        string(&f.path, &mut p);
        p.extend_from_slice(&f.sha256);
        p.push(u8::from(f.library));
        record(2, p, &mut out);
    }
    for f in &module.functions {
        let (Some(decl), Some(idx)) = (f.decl, index.get(&f.name)) else {
            continue;
        };
        let mut p = Vec::new();
        uleb(u64::from(*idx), &mut p);
        string(&f.name, &mut p);
        uleb(u64::from(decl.file), &mut p);
        uleb(u64::from(decl.line), &mut p);
        record(3, p, &mut out);
    }
    for (func, rows) in lines {
        let mut p = Vec::new();
        uleb(u64::from(*func), &mut p);
        uleb(rows.len() as u64, &mut p);
        let mut last = 0;
        for r in rows {
            uleb(u64::from(r.offset - last), &mut p);
            last = r.offset;
            uleb(u64::from(r.pos.file), &mut p);
            uleb(u64::from(r.pos.line), &mut p);
            uleb(u64::from(r.pos.col), &mut p);
        }
        record(4, p, &mut out);
    }
    for (id, s) in module.sites.iter().enumerate() {
        let mut p = Vec::new();
        uleb(id as u64, &mut p);
        uleb(u64::from(s.pos.file), &mut p);
        uleb(u64::from(s.pos.line), &mut p);
        uleb(u64::from(s.pos.col), &mut p);
        record(5, p, &mut out);
    }
    for (id, l) in module.labels.iter().enumerate() {
        let mut p = Vec::new();
        uleb(id as u64, &mut p);
        string(&l.name, &mut p);
        uleb(u64::from(l.pos.file), &mut p);
        uleb(u64::from(l.pos.line), &mut p);
        record(6, p, &mut out);
    }
    for r in &module.host_records {
        debug_assert!(
            r.kind >= patina_ir::HostRecord::FIRST_KIND,
            "a host's record takes a kind of its own"
        );
        record(r.kind, r.payload.clone(), &mut out);
    }
    out
}

/// A function's lines: `(func, [(offset, file, line, col)])`.
pub type FunctionLines = (u32, Vec<(u32, u32, u32, u32)>);

/// A parsed section, for tests and tools: the same reading the engine does.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Parsed {
    pub producer: String,
    pub files: Vec<(u32, String, bool)>,
    pub functions: Vec<(u32, String, u32, u32)>,
    pub lines: Vec<FunctionLines>,
    pub sites: Vec<(u32, u32, u32, u32)>,
    pub labels: Vec<(u32, String, u32, u32)>,
    /// The host's own records, unread.
    pub host: Vec<patina_ir::HostRecord>,
}

impl Parsed {
    /// The line of the row covering body offset `offset` in function `func`.
    pub fn line_at(&self, func: u32, offset: u32) -> Option<u32> {
        let (_, rows) = self.lines.iter().find(|(f, _)| *f == func)?;
        rows.iter()
            .take_while(|(o, ..)| *o <= offset)
            .last()
            .map(|(_, _, line, _)| *line)
    }
}

pub fn parse(bytes: &[u8]) -> Result<Parsed, String> {
    let (rd, st) = (read_uleb, read_string);
    let mut out = Parsed::default();
    let mut pos = 0;
    while pos < bytes.len() {
        let kind = bytes[pos];
        pos += 1;
        let len = rd(bytes, &mut pos)? as usize;
        let b = bytes.get(pos..pos + len).ok_or("a truncated record")?;
        pos += len;
        let mut p = 0;
        match kind {
            1 => {
                rd(b, &mut p)?;
                out.producer = st(b, &mut p)?;
            }
            2 => {
                let id = rd(b, &mut p)?;
                let path = st(b, &mut p)?;
                p += 32;
                out.files.push((id, path, b[p] != 0));
            }
            3 => {
                let f = rd(b, &mut p)?;
                let n = st(b, &mut p)?;
                let file = rd(b, &mut p)?;
                let line = rd(b, &mut p)?;
                out.functions.push((f, n, file, line));
            }
            4 => {
                let f = rd(b, &mut p)?;
                let count = rd(b, &mut p)?;
                let mut rows = Vec::new();
                let mut off = 0;
                for _ in 0..count {
                    off += rd(b, &mut p)?;
                    rows.push((off, rd(b, &mut p)?, rd(b, &mut p)?, rd(b, &mut p)?));
                }
                out.lines.push((f, rows));
            }
            5 => out.sites.push((
                rd(b, &mut p)?,
                rd(b, &mut p)?,
                rd(b, &mut p)?,
                rd(b, &mut p)?,
            )),
            6 => {
                let id = rd(b, &mut p)?;
                let n = st(b, &mut p)?;
                out.labels.push((id, n, rd(b, &mut p)?, rd(b, &mut p)?));
            }
            kind if kind >= patina_ir::HostRecord::FIRST_KIND => {
                out.host.push(patina_ir::HostRecord {
                    kind,
                    payload: b.to_vec(),
                })
            }
            _ => {}
        }
    }
    Ok(out)
}

/// Read an unsigned LEB128 at `*p` in `b`, and move past it: how a host reads the
/// numbers of its own records.
pub fn read_uleb(b: &[u8], p: &mut usize) -> Result<u32, String> {
    let mut v = 0u64;
    let mut s = 0;
    loop {
        let x = *b.get(*p).ok_or("truncated")?;
        *p += 1;
        v |= u64::from(x & 0x7f) << s;
        if x & 0x80 == 0 {
            return Ok(v as u32);
        }
        s += 7;
    }
}

/// Read a string written by [`string`] at `*p` in `b`, and move past it.
pub fn read_string(b: &[u8], p: &mut usize) -> Result<String, String> {
    let n = read_uleb(b, p)? as usize;
    let s = String::from_utf8(b.get(*p..*p + n).ok_or("truncated")?.to_vec())
        .map_err(|e| e.to_string())?;
    *p += n;
    Ok(s)
}

/// The debug section named `name` of a core module, if it has one.
pub fn find(core: &[u8], name: &str) -> Option<Vec<u8>> {
    for payload in wasmparser::Parser::new(0).parse_all(core) {
        if let Ok(wasmparser::Payload::CustomSection(c)) = payload
            && c.name() == name
        {
            return Some(c.data().to_vec());
        }
    }
    None
}
