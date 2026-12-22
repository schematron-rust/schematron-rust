//! The `schematron` command, installed by `cargo install schematron`.

#![forbid(unsafe_code)]

fn main() -> std::process::ExitCode {
    schematron::cli::run()
}
