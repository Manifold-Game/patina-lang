//! `patina-toy`: the toy host's program, which the front-end `patina` runs for a toy
//! project ([`patina_toy::factory`] says what it does).

fn main() {
    std::process::exit(patina_cli::main_with(&[&patina_toy::ToyHost]));
}
