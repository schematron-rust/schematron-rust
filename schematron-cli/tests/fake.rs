//! `schematron fake`: what it writes must pass `schematron` itself.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use assertables::*;

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_schematron"))
        .args(args)
        .output()
        .expect("the schematron binary should run")
}

fn invoice() -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../schematron/examples/invoice.sch")
        .display()
        .to_string()
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("schematron-fake-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn fake_documents_validate() {
    let dir = scratch("many");
    let schema = invoice();
    let out = dir.display().to_string();
    let made = run(&[
        "fake",
        "-s",
        &schema,
        "-p",
        "strict",
        "-n",
        "3",
        "--output-dir",
        &out,
    ]);
    assert_eq!(made.status.code(), Some(0), "{made:?}");
    for index in 1..=3 {
        let document = dir.join(format!("fake-{index}.xml")).display().to_string();
        let checked = run(&["-s", &schema, "-p", "strict", &document]);
        assert_eq!(checked.status.code(), Some(0), "{checked:?}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_seed_repeats_a_document_on_standard_output() {
    let schema = invoice();
    let args = ["fake", "--schema", &schema, "--seed", "42"];
    let (first, second) = (run(&args), run(&args));
    assert_eq!(first.status.code(), Some(0), "{first:?}");
    assert_eq!(first.stdout, second.stdout);
    assert_contains!(String::from_utf8_lossy(&first.stdout), "<invoice");
}

#[test]
fn fake_reports_usage_schema_and_unsatisfiable_errors() {
    let several = run(&["fake", "-s", &invoice(), "-n", "2"]);
    assert_eq!(several.status.code(), Some(2), "{several:?}");

    assert_eq!(run(&["fake"]).status.code(), Some(2));
    assert_eq!(run(&["fake", "-s", "no-such.sch"]).status.code(), Some(3));

    let dir = scratch("never");
    std::fs::create_dir_all(&dir).unwrap();
    let schema = dir.join("never.sch");
    std::fs::write(
        &schema,
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern><rule context="a"><assert test="false()">never</assert></rule></pattern>
           </schema>"#,
    )
    .unwrap();
    let never = run(&["fake", "-s", &schema.display().to_string()]);
    assert_eq!(never.status.code(), Some(1), "{never:?}");
    assert!(
        never.stdout.is_empty(),
        "no invalid document may be written"
    );
    assert_contains!(String::from_utf8_lossy(&never.stderr), "never");

    // The rules can be met, but the phase does not exist.
    let unknown = run(&["fake", "-s", &invoice(), "-p", "no-such-phase"]);
    assert_eq!(unknown.status.code(), Some(3), "{unknown:?}");
    // A file is where the directory, or a document's directory, should be.
    let inside = schema.join("inside").display().to_string();
    for option in ["--output-dir", "--output"] {
        let blocked = run(&["fake", "-s", &invoice(), option, &inside]);
        assert_eq!(blocked.status.code(), Some(2), "{blocked:?}");
        assert_contains!(String::from_utf8_lossy(&blocked.stderr), "inside");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_rule_that_matched_nothing_is_named_on_standard_error() {
    let dir = scratch("unfired");
    std::fs::create_dir_all(&dir).unwrap();
    let schema = dir.join("unfired.sch");
    std::fs::write(
        &schema,
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron"><pattern>
             <rule context="a"><assert test="@b">m</assert></rule>
             <rule context="a[@c]"><assert test="@d">m</assert></rule>
           </pattern></schema>"#,
    )
    .unwrap();
    let made = run(&["fake", "-s", &schema.display().to_string()]);
    assert_eq!(made.status.code(), Some(0), "{made:?}");
    let note = "note: no node matched the rule context(s) a[@c]";
    assert_contains!(String::from_utf8_lossy(&made.stderr), note);
    std::fs::remove_dir_all(dir).unwrap();
}
