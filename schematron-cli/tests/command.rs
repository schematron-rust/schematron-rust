//! The `schematron` command that this crate installs, run on the examples.

use std::path::Path;
use std::process::Command;

#[test]
fn the_command_validates_and_reports_its_version() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../schematron/examples");
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_schematron"))
            .current_dir(&examples)
            .args(args)
            .output()
            .unwrap()
    };
    let good = run(&["--schema", "invoice.sch", "invoice-good.xml"]);
    assert_eq!(good.status.code(), Some(0), "{good:?}");
    let bad = run(&["--schema", "invoice.sch", "invoice-bad.xml"]);
    assert_eq!(bad.status.code(), Some(1), "{bad:?}");
    let version = String::from_utf8(run(&["--version"]).stdout).unwrap();
    assert!(version.contains(env!("CARGO_PKG_VERSION")), "{version}");
}
