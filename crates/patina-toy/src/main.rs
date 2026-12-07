//! `patina-toy`: the core's `patina` command, over the toy host
//! ([`patina_toy::factory`] says what it does).

fn main() {
    std::process::exit(patina_cli::main_with(&[&patina_toy::ToyHost]));
}
