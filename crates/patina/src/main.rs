//! `patina`: build, check and watch a Patina mod for Manifold. The command is
//! [`patina_cli::main_with`] over Manifold's host ([`patina::host`] says what it
//! does).

fn main() {
    std::process::exit(patina_cli::main_with(&[&patina::host::ManifoldHost]));
}
