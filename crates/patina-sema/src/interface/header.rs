//! The first line of an interface's section, and who wrote it [X6].
//!
//! A built component carries its mod's interface in the custom section
//! [`super::SECTION`], and a mod with no code (a contract mod, or a mod another
//! toolchain built) carries the same text as `interface.pta` beside its manifest. Its
//! first line says which format the rest is in and who wrote it:
//!
//! ```text
//! patina-interface 2 producer=patina/0.4.0 edition=2026 ns=belts
//! ```
//!
//! - `2` is the format's version. Version 1 (`patina-interface 1 <namespace>`, `-`
//!   for none) wrote its marks as comments; it is still read, its marks rewritten as
//!   version 2's ([`super::marks::upgrade_v1`]).
//! - `producer` is the tool that wrote it and the tool's version. Diagnostics about
//!   the interface name it ("declared by cargo-mod 0.3"); grading treats every
//!   producer alike. Version 1 was written only by Patina.
//! - `edition` is the language edition the declarations are written in
//!   ([`patina_syntax::EDITION`]).
//! - `ns` is the namespace the mod keys what it declares in: its `mod.toml`'s, or
//!   its id when it names none.
//!
//! `docs/reference/interfaces.md` is the format's specification.

use std::fmt;

/// The format's version this compiler writes.
pub const VERSION: u32 = 2;

/// What every interface section's first line starts with.
const MAGIC: &str = "patina-interface";

/// The tool that wrote an interface, and its version (`cargo-mod/0.3.1`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Producer {
    /// The tool's name (`patina`, `cargo-mod`).
    pub tool: String,
    /// Its version, as it says it (`0.3.1`); empty when unknown (a version 1
    /// section).
    pub version: String,
}

impl Producer {
    /// The name Patina's own compiler writes as its producer.
    pub const PATINA: &'static str = "patina";

    /// This compiler, as it names itself in the interfaces it writes.
    pub fn patina() -> Producer {
        Producer {
            tool: Self::PATINA.to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
        }
    }

    /// Whether Patina's compiler wrote it: its interface says what the checker
    /// worked out of the mod's code. Another producer's says what that tool says,
    /// and may declare only what version 1 of a foreign surface allows
    /// ([`super::foreign`]).
    pub fn is_patina(&self) -> bool {
        self.tool == Self::PATINA
    }
}

impl Default for Producer {
    fn default() -> Producer {
        Producer::patina()
    }
}

impl fmt::Display for Producer {
    /// `cargo-mod 0.3.1`, as a diagnostic names it; the tool alone when its version
    /// is unknown.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.version.is_empty() {
            f.write_str(&self.tool)
        } else {
            write!(f, "{} {}", self.tool, self.version)
        }
    }
}

/// An interface section's first line, read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    /// The format's version: 1 or 2.
    pub version: u32,
    /// Who wrote it.
    pub producer: Producer,
    /// The language edition its declarations are written in.
    pub edition: String,
    /// The namespace it keys what it declares in; `None` for its mod's id.
    pub namespace: Option<String>,
}

impl Header {
    /// The line as this compiler writes it, for mod `module`: version 2, every key
    /// in order.
    pub fn line(&self, module: &str) -> String {
        format!(
            "{MAGIC} {VERSION} producer={}/{} edition={} ns={}",
            self.producer.tool,
            self.producer.version,
            self.edition,
            self.namespace.as_deref().unwrap_or(module)
        )
    }

    /// Read the first line of mod `module`'s section, or say why it can't be
    /// read: not an interface, a version this compiler doesn't know, or a version 2
    /// line missing a key, naming one it doesn't know, or giving one twice.
    pub fn read(line: &str, module: &str) -> Result<Header, String> {
        let mut words = line.split_whitespace();
        if words.next() != Some(MAGIC) {
            return Err(format!("an interface's first line starts `{MAGIC}`"));
        }
        let version = words.next().unwrap_or("");
        match version {
            // `patina-interface 1 <namespace>`: Patina's own, before marks were
            // syntax.
            "1" => {
                let ns = words.next().unwrap_or("-");
                Ok(Header {
                    version: 1,
                    producer: Producer {
                        tool: Producer::PATINA.to_string(),
                        version: String::new(),
                    },
                    edition: patina_syntax::EDITION.to_string(),
                    namespace: (ns != "-" && ns != module).then(|| ns.to_string()),
                })
            }
            "2" => {
                let (mut producer, mut edition, mut ns) = (None, None, None);
                for word in words {
                    let (key, value) = word
                        .split_once('=')
                        .ok_or_else(|| format!("`{word}` is not `key=value`"))?;
                    let slot = match key {
                        "producer" => &mut producer,
                        "edition" => &mut edition,
                        "ns" => &mut ns,
                        _ => {
                            return Err(format!(
                                "`{key}` is not a key of a version 2 header (`producer`, `edition`, `ns`)"
                            ));
                        }
                    };
                    if slot.replace(value.to_string()).is_some() {
                        return Err(format!("`{key}` is given twice"));
                    }
                }
                let producer = producer.ok_or("the header names no `producer=<tool>/<version>`")?;
                let (tool, version) = producer.split_once('/').unwrap_or((&producer, ""));
                if tool.is_empty() {
                    return Err("`producer` names no tool".into());
                }
                let edition = edition.ok_or("the header names no `edition`")?;
                if edition != patina_syntax::EDITION {
                    return Err(format!(
                        "edition `{edition}` is not one this compiler reads ({})",
                        patina_syntax::EDITION
                    ));
                }
                let ns = ns.ok_or("the header names no `ns`")?;
                Ok(Header {
                    version: 2,
                    producer: Producer {
                        tool: tool.to_string(),
                        version: version.to_string(),
                    },
                    edition,
                    namespace: (ns != module).then_some(ns),
                })
            }
            other => Err(format!(
                "`{other}` is not an interface version this compiler reads (1 or {VERSION})"
            )),
        }
    }
}
