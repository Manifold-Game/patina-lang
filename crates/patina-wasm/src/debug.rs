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
//! (its backend's `effect_records`).
//!
//! [`Writer`] writes the records one at a time, for a toolchain that has no Patina
//! module: a Rust mod's build writes the section from its compiler's line program,
//! so a host reads a Rust mod's trap the way it reads a Patina run's.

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

/// The section's records, written one at a time in the format above: how a
/// toolchain with no Patina module writes the same section (a Rust mod's build,
/// from the line program its compiler emits), and how [`section`] writes a Patina
/// module's.
///
/// ```
/// use patina_ir::SrcPos;
/// use patina_wasm::debug::{LineRow, Writer, parse};
///
/// let mut w = Writer::new("cargo-mod/0.3.1");
/// w.file(0, "src/lib.rs", &[0; 32], false);
/// w.function(7, "purse::add", 0, 40);
/// let at = |line| SrcPos { file: 0, line, col: 5 };
/// w.lines(7, &[LineRow { offset: 2, pos: at(41) }, LineRow { offset: 9, pos: at(42) }]);
/// let parsed = parse(&w.finish()).unwrap();
/// assert_eq!(parsed.line_at(7, 12), Some(42));
/// ```
pub struct Writer {
    out: Vec<u8>,
}

impl Writer {
    /// A section whose header names `producer` (`patina/0.4.0`, `cargo-mod/0.3.1`).
    pub fn new(producer: &str) -> Writer {
        let mut p = Vec::new();
        uleb(1, &mut p);
        string(producer, &mut p);
        let mut out = Vec::new();
        record(1, p, &mut out);
        Writer { out }
    }

    /// A source file, by the id rows name it with: its path relative to the mod's
    /// root, its SHA-256 (zeros when unknown), and whether it is a library's (a
    /// dependency's or the language runtime's) rather than the mod's own.
    pub fn file(&mut self, id: u32, path: &str, sha256: &[u8; 32], library: bool) {
        let mut p = Vec::new();
        uleb(u64::from(id), &mut p);
        string(path, &mut p);
        p.extend_from_slice(sha256);
        p.push(u8::from(library));
        record(2, p, &mut self.out);
    }

    /// Function `func` (its index in the core module, imports counted) is `name`,
    /// declared at `line` of file `file`.
    pub fn function(&mut self, func: u32, name: &str, file: u32, line: u32) {
        let mut p = Vec::new();
        uleb(u64::from(func), &mut p);
        string(name, &mut p);
        uleb(u64::from(file), &mut p);
        uleb(u64::from(line), &mut p);
        record(3, p, &mut self.out);
    }

    /// Function `func`'s line rows, in increasing offset: each body offset (from the
    /// body's locals declaration) where a statement starts.
    pub fn lines(&mut self, func: u32, rows: &[LineRow]) {
        let mut p = Vec::new();
        uleb(u64::from(func), &mut p);
        uleb(rows.len() as u64, &mut p);
        let mut last = 0;
        for r in rows {
            uleb(u64::from(r.offset - last), &mut p);
            last = r.offset;
            uleb(u64::from(r.pos.file), &mut p);
            uleb(u64::from(r.pos.line), &mut p);
            uleb(u64::from(r.pos.col), &mut p);
        }
        record(4, p, &mut self.out);
    }

    /// Fault site `id` is at `pos`.
    pub fn site(&mut self, id: u32, pos: SrcPos) {
        let mut p = Vec::new();
        uleb(u64::from(id), &mut p);
        uleb(u64::from(pos.file), &mut p);
        uleb(u64::from(pos.line), &mut p);
        uleb(u64::from(pos.col), &mut p);
        record(5, p, &mut self.out);
    }

    /// Cost label `id` is `name`, opened at `pos` (its column unsaid).
    pub fn label(&mut self, id: u32, name: &str, pos: SrcPos) {
        let mut p = Vec::new();
        uleb(u64::from(id), &mut p);
        string(name, &mut p);
        uleb(u64::from(pos.file), &mut p);
        uleb(u64::from(pos.line), &mut p);
        record(6, p, &mut self.out);
    }

    /// A record of the host's own (kind 7 or above), as its runtime reads it.
    pub fn host(&mut self, own: &patina_ir::HostRecord) {
        debug_assert!(
            own.kind >= patina_ir::HostRecord::FIRST_KIND,
            "a host's record takes a kind of its own"
        );
        record(own.kind, own.payload.clone(), &mut self.out);
    }

    /// The section's bytes.
    pub fn finish(self) -> Vec<u8> {
        self.out
    }
}

/// The section's contents for `module`, whose functions landed at `index` and whose
/// line rows are `lines` (by function index).
pub fn section(
    module: &Module,
    index: &BTreeMap<String, u32>,
    lines: &[(u32, Vec<LineRow>)],
    producer: &str,
) -> Vec<u8> {
    let mut w = Writer::new(producer);
    for (id, f) in module.files.iter().enumerate() {
        w.file(id as u32, &f.path, &f.sha256, f.library);
    }
    for f in &module.functions {
        let (Some(decl), Some(idx)) = (f.decl, index.get(&f.name)) else {
            continue;
        };
        w.function(*idx, &f.name, decl.file, decl.line);
    }
    for (func, rows) in lines {
        w.lines(*func, rows);
    }
    for (id, s) in module.sites.iter().enumerate() {
        w.site(id as u32, s.pos);
    }
    for (id, l) in module.labels.iter().enumerate() {
        w.label(id as u32, &l.name, l.pos);
    }
    for r in &module.host_records {
        w.host(r);
    }
    w.finish()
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
