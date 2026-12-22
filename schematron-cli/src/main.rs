//! The `schematron` command.

#![forbid(unsafe_code)]

fn main() -> std::process::ExitCode {
    schematron_cli::run()
}
