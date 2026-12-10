//! Who owns each diagnostic code: the core, or one host.
//!
//! A code (`P0835`) names one rule across releases, so the studio, the language
//! server and tests can name it, and an error index explains it. Each code has one
//! owner. The core's are [`CORE_CODES`]. A host declares its own in its
//! [`super::HostProfile`], and [`check_codes`] holds it to that: a front end asserts
//! it in debug builds when it takes the host's dialect. Code numbers never change
//! owner's hands silently: a rule that moves keeps its code, and the lists move with
//! it.

/// One code a host's rules raise.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CodeInfo {
    /// The code (`P0835`).
    pub code: &'static str,
    /// What it means, in a line: its error-index title.
    pub summary: &'static str,
}

/// Whether `dialect` declares its codes as a host must: each once, none the core
/// owns, and each it borrows the core's. The error names every code that breaks the rule.
pub fn check_codes(dialect: &dyn super::Dialect) -> Result<(), String> {
    let mut seen: Vec<&str> = Vec::new();
    let mut wrong: Vec<String> = Vec::new();
    for c in dialect.profile().codes {
        if seen.contains(&c.code) {
            wrong.push(format!("{} is declared twice", c.code));
        } else if CORE_CODES.binary_search(&c.code).is_ok() {
            wrong.push(format!("{} is the core's", c.code));
        }
        seen.push(c.code);
    }
    for c in dialect.profile().borrows {
        if CORE_CODES.binary_search(c).is_err() {
            wrong.push(format!("{c} is borrowed but isn't the core's"));
        }
    }
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "the `{}` host's codes: {}",
            dialect.profile().name,
            wrong.join("; ")
        ))
    }
}

/// Every code the core compiler raises (its parser, checker, database, lowering
/// and tools), sorted. `patina-db`'s reference test keeps it exact: a code a core
/// crate's source raises is here, and nothing else is.
pub static CORE_CODES: &[&str] = &include!("core_codes.in");

#[cfg(test)]
#[path = "../../tests/src/dialect/codes_test.rs"]
mod tests;
