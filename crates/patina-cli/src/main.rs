//! `patina`: the front-end ([`patina_cli::front`]). It runs the host's own program,
//! `patina-<id>`, of the project a command names.

fn main() {
    std::process::exit(patina_cli::front::main());
}
