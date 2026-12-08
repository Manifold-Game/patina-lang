//! No stage of the compiler panics, hangs or overflows its stack, on any text
//! (`docs/fuzzing.md`), on the toy host. Each test runs a bounded number of seeded
//! cases (`PATINA_FUZZ_CASES` for more, `PATINA_FUZZ_SEED` for others); a failure is
//! minimised and printed, ready to become a regression test.

use std::time::Duration;

use patina_fuzz::campaign::{fnv, fuzz, programs};
use patina_fuzz::profile::{self, HOSTS};
use patina_fuzz::rng::Rng;
use patina_fuzz::{corpus, iface, stages};

#[test]
fn the_lexer_and_parsers_never_crash() {
    fuzz(
        "parse",
        4000,
        Duration::from_secs(20),
        corpus::core(),
        |t| {
            stages::lex(t)?;
            stages::parse(t)
        },
    );
}

#[test]
fn the_formatter_never_crashes() {
    fuzz(
        "format",
        2500,
        Duration::from_secs(20),
        corpus::core(),
        stages::format,
    );
}

#[test]
fn the_checker_and_lowering_never_crash() {
    fuzz(
        "check",
        2000,
        Duration::from_secs(30),
        corpus::core(),
        stages::check,
    );
}

#[test]
fn a_whole_build_never_crashes() {
    let (backend, assets) = stages::backend();
    fuzz(
        "build",
        400,
        Duration::from_secs(60),
        corpus::core(),
        move |t| stages::build(&backend, &assets, &[("a.pta".to_string(), t.to_string())]),
    );
}

#[test]
fn the_language_server_never_crashes() {
    let (backend, assets) = stages::backend();
    let words = &corpus::core().words;
    fuzz(
        "lsp",
        150,
        Duration::from_secs(90),
        corpus::core(),
        move |t| patina_fuzz::lsp::session(&backend, &assets, t, &[], words, fnv(t)),
    );
}

#[test]
fn a_whole_build_on_the_net_host_never_crashes() {
    let (backend, assets) = stages::net_backend();
    fuzz(
        "build-net",
        1500,
        Duration::from_secs(60),
        corpus::net(),
        move |t| stages::build(&backend, &assets, &[("a.pta".to_string(), t.to_string())]),
    );
}

#[test]
fn the_language_server_on_the_net_host_never_crashes() {
    let (backend, assets) = stages::net_backend();
    let words = &corpus::net().words;
    fuzz(
        "lsp-net",
        400,
        Duration::from_secs(90),
        corpus::net(),
        move |t| patina_fuzz::lsp::session(&backend, &assets, t, &[], words, fnv(t)),
    );
}

/// Every way `text` is with one of its lines taken out.
fn fewer_lines(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    (0..lines.len())
        .map(|i| {
            let mut l = lines.clone();
            l.remove(i);
            l.concat()
        })
        .collect()
}

/// An interface of the corpus (by its place), mutated.
#[derive(Clone, Debug)]
struct Interface {
    case: usize,
    text: String,
}

fn interface_check(i: &Interface) -> Result<(), String> {
    let case = &iface::corpus().cases[i.case];
    iface::stage(&case.module, &i.text, case.dependent.as_ref())
}

#[test]
fn interfaces_never_crash_the_check_or_the_reader() {
    programs(
        "interface",
        600,
        Duration::from_secs(30),
        |r: &mut Rng| {
            let c = iface::corpus();
            let case = r.index(c.cases.len());
            let other = &c.cases[r.index(c.cases.len())].text;
            let text = iface::mutate(r, &c.cases[case].text, &c.words, other);
            Interface { case, text }
        },
        interface_check,
        |i| {
            fewer_lines(&i.text)
                .into_iter()
                .map(|text| Interface { case: i.case, text })
                .collect()
        },
        |i| {
            format!(
                "the interface of `{}`:\n{}",
                iface::corpus().cases[i.case].module,
                i.text
            )
        },
    );
}

/// A host's profile, mutated, and a script of its own it is tried with.
#[derive(Clone, Debug)]
struct Profile {
    host: usize,
    script: usize,
    json: String,
}

fn profile_check(p: &Profile) -> Result<(), String> {
    let host = &HOSTS[p.host];
    let scripts = host.scripts();
    let script = scripts.get(p.script).map_or("", String::as_str);
    profile::stage(host, &p.json, script)
}

#[test]
fn changed_host_profiles_load_or_are_refused() {
    programs(
        "profile",
        1500,
        Duration::from_secs(30),
        |r: &mut Rng| {
            let host = r.index(HOSTS.len());
            let script = r.index(HOSTS[host].scripts().len().max(1));
            Profile {
                host,
                script,
                json: profile::mutate(r, HOSTS[host].json),
            }
        },
        profile_check,
        |p| {
            fewer_lines(&p.json)
                .into_iter()
                .map(|json| Profile { json, ..p.clone() })
                .collect()
        },
        |p| format!("{}'s host.json:\n{}", HOSTS[p.host].id, p.json),
    );
}
