//! The compiler as a wasm module (docs/decisions.md, "Every host runs the compiler on
//! 16 MiB of stack"): built for `wasm32-unknown-unknown`, linked with
//! [`patina_syntax::COMPILER_STACK`] (`build.rs`), and run by a host that hands it a
//! mod folder and a host bundle as files and takes back the component and what the
//! build said. The Studio will host it [A11]; `tools/web/build.sh` builds it and
//! compiles a mod with it in node (`tools/web/compile.mjs`).
//!
//! It builds exactly as `patina build` does: the command line's driver
//! ([`patina::driver::Session`]) over a disk held in memory ([`patina::disk::MemDisk`]),
//! the host bundle read from the files an SDK folder or an engine checkout holds
//! ([`host_from_files`]). Nothing reads a file system or a clock.
//!
//! The request and the response are JSON ([`compile_json`]):
//!
//! ```text
//! request:  { "sdk": "sdk", "mod": "mod", "with": ["dep"], "ship": false,
//!             "files": { "sdk/crates/manifold-wit/wit/ORDER": "…", "mod/mod.toml": "…", … } }
//! response: { "built": true, "summary": "patina: built …", "errors": 0,
//!             "diagnostics": ["…"], "notes": ["…"], "component": "<base64>" | null }
//! ```
//!
//! `sdk` is the folder holding the host bundle, laid out as an engine checkout or an
//! installed SDK is (`crates/manifold-wit/wit/…`, `crates/manifold-contract/signatures.txt`,
//! `docs/engine-content/*.ron`); `mod` is the mod folder to build; `with` are the
//! folders a build reads with it (`patina build --with`).
//!
//! The module's exports ([`patina_alloc`], [`patina_free`], [`patina_compile`]) move
//! bytes across: the host allocates the request in the module's memory, calls
//! `patina_compile`, reads the response (its length, then its bytes) and frees both.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use patina::disk::{Disk, MemDisk};
use patina::driver::{FixedHost, Session};
use patina_host::{HostBundle, WitSources};
// bridge(stage 8): the browser build is Manifold's, its bundle from the texts the
// page holds; it moves with Manifold at the cut, and a host's browser build makes
// its backend from its own bundle.
use patina_manifold::Backend;

/// The stack the module is linked with, in bytes (`build.rs`): the compiler's,
/// [`patina_syntax::COMPILER_STACK`].
pub const LINKED_STACK: usize = parse_stack(env!("PATINA_WEB_STACK"));

const fn parse_stack(s: &str) -> usize {
    let b = s.as_bytes();
    let mut i = 0;
    let mut n = 0usize;
    while i < b.len() {
        n = n * 10 + (b[i] - b'0') as usize;
        i += 1;
    }
    n
}

/// Where a host bundle's files are in an SDK folder or an engine checkout.
pub const WIT_DIR: &str = "crates/manifold-wit/wit";
pub const SIGNATURES: &str = "crates/manifold-contract/signatures.txt";
pub const ENGINE_CONTENT: &str = patina_host::ENGINE_CONTENT_DIR;

/// The files directly in `dir` (not its subfolders) whose names end in `ext`, by
/// path: as [`HostBundle::read_dir`] lists a folder.
fn listed<'f>(
    files: &'f BTreeMap<String, String>,
    dir: &str,
    ext: &str,
) -> Vec<(&'f str, &'f str)> {
    let prefix = format!("{dir}/");
    files
        .range(prefix.clone()..)
        .take_while(|(p, _)| p.starts_with(&prefix))
        .filter(|(p, _)| {
            let name = &p[prefix.len()..];
            !name.contains('/') && name.ends_with(ext)
        })
        .map(|(p, t)| (&p[prefix.len()..], t.as_str()))
        .collect()
}

/// The host bundle the files under `sdk` hold, read as [`HostBundle::read_manifold_checkout`]
/// reads a checkout: the WIT packages in `ORDER`'s order, `host.json`, `contract.json`,
/// the signature list and the engine's content list.
pub fn host_from_files(files: &BTreeMap<String, String>, sdk: &str) -> Result<HostBundle, String> {
    let at = |rel: &str| {
        if sdk.is_empty() {
            rel.to_string()
        } else {
            format!("{sdk}/{rel}")
        }
    };
    let read = |rel: &str| {
        files
            .get(&at(rel))
            .map(String::as_str)
            .ok_or_else(|| format!("{}: no such file in the request", at(rel)))
    };
    let order = read(&format!("{WIT_DIR}/ORDER"))?;
    let mut wit = WitSources::default();
    for dir in order
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        let package = listed(files, &at(&format!("{WIT_DIR}/{dir}")), ".wit")
            .into_iter()
            .map(|(name, text)| (format!("{dir}/{name}"), text.to_string()))
            .collect();
        wit.packages.push((dir.to_string(), package));
    }
    let bundle = HostBundle::from_texts(
        read(&format!("{WIT_DIR}/host.json"))?,
        Some(read(&format!("{WIT_DIR}/contract.json"))?),
        Some(read(SIGNATURES)?),
        wit,
    )?;
    let content = listed(files, &at(ENGINE_CONTENT), ".ron")
        .into_iter()
        .map(|(name, text)| (name.to_string(), text.to_string()))
        .collect();
    Ok(bundle.with_engine_content(content))
}

/// The files of an engine checkout (or an installed SDK) a host bundle is read from,
/// under `sdk`, as a request carries them. Native only: a host in a browser reads
/// them its own way.
pub fn sdk_files(engine: &Path, sdk: &str) -> Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    let mut take = |rel: String| -> Result<(), String> {
        let path = engine.join(&rel);
        let text =
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        out.insert(format!("{sdk}/{rel}"), text);
        Ok(())
    };
    let wit = engine.join(WIT_DIR);
    let order = std::fs::read_to_string(wit.join("ORDER"))
        .map_err(|e| format!("{}: {e}", wit.display()))?;
    for name in ["ORDER", "host.json", "contract.json"] {
        take(format!("{WIT_DIR}/{name}"))?;
    }
    take(SIGNATURES.to_string())?;
    let list = |dir: String, ext: &str| -> Result<Vec<String>, String> {
        let entries = std::fs::read_dir(engine.join(&dir)).map_err(|e| format!("{dir}: {e}"))?;
        let mut names: Vec<String> = entries
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(ext))
            .collect();
        names.sort();
        Ok(names.into_iter().map(|n| format!("{dir}/{n}")).collect())
    };
    let mut rels = Vec::new();
    for dir in order
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        rels.extend(list(format!("{WIT_DIR}/{dir}"), ".wit")?);
    }
    rels.extend(list(ENGINE_CONTENT.to_string(), ".ron")?);
    for rel in rels {
        take(rel)?;
    }
    Ok(out)
}

/// What a request asks for.
#[derive(Clone, Debug, Default)]
pub struct Request {
    /// The folder of [`Request::files`] holding the host bundle.
    pub sdk: String,
    /// The mod folder to build.
    pub module: String,
    /// The folders read with it (`--with`).
    pub with: Vec<String>,
    /// Build it to ship (`patina build --ship`).
    pub ship: bool,
    /// Every file, by its path.
    pub files: BTreeMap<String, String>,
}

impl Request {
    /// The request as JSON.
    pub fn to_json(&self) -> String {
        serde_json::json!({
            "sdk": self.sdk,
            "mod": self.module,
            "with": self.with,
            "ship": self.ship,
            "files": self.files,
        })
        .to_string()
    }

    /// A request from its JSON.
    pub fn from_json(text: &str) -> Result<Self, String> {
        let v: serde_json::Value =
            serde_json::from_str(text).map_err(|e| format!("the request: {e}"))?;
        let string = |key: &str| -> Result<String, String> {
            v.get(key)
                .and_then(serde_json::Value::as_str)
                .map(str::to_string)
                .ok_or_else(|| format!("the request has no `{key}`"))
        };
        let with = match v.get("with") {
            None => Vec::new(),
            Some(w) => w
                .as_array()
                .ok_or("the request's `with` is no list")?
                .iter()
                .map(|x| {
                    x.as_str()
                        .map(str::to_string)
                        .ok_or("the request's `with` holds something not a folder")
                })
                .collect::<Result<_, _>>()?,
        };
        let files = v
            .get("files")
            .and_then(serde_json::Value::as_object)
            .ok_or("the request has no `files`")?
            .iter()
            .map(|(k, t)| {
                t.as_str()
                    .map(|t| (k.clone(), t.to_string()))
                    .ok_or_else(|| format!("the request's file {k} is not text"))
            })
            .collect::<Result<_, String>>()?;
        Ok(Request {
            sdk: string("sdk")?,
            module: string("mod")?,
            with,
            ship: v
                .get("ship")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false),
            files,
        })
    }
}

/// What a build gave.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Response {
    pub built: bool,
    pub summary: String,
    pub errors: usize,
    /// As the command line prints them.
    pub diagnostics: Vec<String>,
    pub notes: Vec<String>,
    /// The component, when it built.
    pub component: Option<Vec<u8>>,
}

impl Response {
    fn failed(why: String) -> Self {
        Response {
            summary: format!("patina: {why}"),
            errors: 1,
            ..Response::default()
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::json!({
            "built": self.built,
            "summary": self.summary,
            "errors": self.errors,
            "diagnostics": self.diagnostics,
            "notes": self.notes,
            "component": self.component.as_deref().map(base64),
        })
        .to_string()
    }

    pub fn from_json(text: &str) -> Result<Self, String> {
        let v: serde_json::Value =
            serde_json::from_str(text).map_err(|e| format!("the response: {e}"))?;
        let lines = |key: &str| -> Vec<String> {
            v.get(key)
                .and_then(serde_json::Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default()
        };
        Ok(Response {
            built: v.get("built").and_then(serde_json::Value::as_bool) == Some(true),
            summary: v
                .get("summary")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_string(),
            errors: v
                .get("errors")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or_default() as usize,
            diagnostics: lines("diagnostics"),
            notes: lines("notes"),
            component: match v.get("component").and_then(serde_json::Value::as_str) {
                Some(s) => Some(unbase64(s)?),
                None => None,
            },
        })
    }
}

/// Build the request's mod, as `patina build` builds a folder.
pub fn compile(request: &Request) -> Response {
    match build(request) {
        Ok(r) => r,
        Err(why) => Response::failed(why),
    }
}

fn build(request: &Request) -> Result<Response, String> {
    let bundle = host_from_files(&request.files, &request.sdk)?;
    let backend = Arc::new(Backend::new(bundle)?);
    let disk = Rc::new(MemDisk::new());
    for (path, text) in &request.files {
        disk.put(path, text);
    }
    let host = Rc::new(FixedHost::new(backend));
    let with: Vec<PathBuf> = request.with.iter().map(PathBuf::from).collect();
    let mut session = Session::open(
        disk as Rc<dyn Disk>,
        host as _,
        Path::new(&request.module),
        &with,
    )?;
    session.ship = request.ship;
    let out = session.build(true, false)?;
    Ok(Response {
        built: out.built,
        summary: out.summary.clone(),
        errors: out.errors(),
        diagnostics: out.diagnostics,
        notes: out.notes,
        component: out.component,
    })
}

/// [`compile`], JSON in and out.
pub fn compile_json(request: &str) -> String {
    match Request::from_json(request) {
        Ok(r) => compile(&r).to_json(),
        Err(why) => Response::failed(why).to_json(),
    }
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Bytes as standard base64, padded.
pub fn base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Standard base64 back to bytes.
pub fn unbase64(text: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in text.bytes().filter(|c| *c != b'=') {
        let v = ALPHABET
            .iter()
            .position(|a| *a == c)
            .ok_or_else(|| format!("`{}` is not base64", c as char))? as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Ok(out)
}

/// `len` bytes the host may write into, for [`patina_compile`]'s request; free them
/// with [`patina_free`].
#[unsafe(no_mangle)]
pub extern "C" fn patina_alloc(len: usize) -> *mut u8 {
    Box::into_raw(vec![0u8; len].into_boxed_slice()).cast()
}

/// Free `len` bytes [`patina_alloc`] or [`patina_compile`] gave.
///
/// # Safety
/// `ptr` and `len` are exactly what one of them gave, freed once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn patina_free(ptr: *mut u8, len: usize) {
    if !ptr.is_null() {
        // SAFETY: the caller hands back a boxed slice of `len` bytes this module gave.
        drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(ptr, len)) });
    }
}

/// Build the request in the `len` bytes at `ptr` (its JSON, [`compile_json`]). Gives
/// the response: four bytes of its length (little-endian), then its JSON; free them
/// with [`patina_free`] (`4 +` the length).
///
/// # Safety
/// `ptr` holds `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn patina_compile(ptr: *const u8, len: usize) -> *mut u8 {
    // SAFETY: the caller says `ptr` holds `len` bytes.
    let request = unsafe { std::slice::from_raw_parts(ptr, len) };
    let response = match std::str::from_utf8(request) {
        Ok(text) => compile_json(text),
        Err(e) => Response::failed(format!("the request is not UTF-8: {e}")).to_json(),
    };
    let mut out = Vec::with_capacity(4 + response.len());
    out.extend_from_slice(&(response.len() as u32).to_le_bytes());
    out.extend_from_slice(response.as_bytes());
    Box::into_raw(out.into_boxed_slice()).cast()
}
