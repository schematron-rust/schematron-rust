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

/// The seed that a run without `--seed` printed.
fn printed_seed(output: &Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    let (_, seed) = stderr
        .split_once("note: repeat this run with --seed ")
        .unwrap_or_else(|| panic!("no seed in {stderr:?}"));
    seed.lines().next().unwrap().to_string()
}

#[test]
fn a_run_without_a_seed_prints_a_random_one_that_repeats_it() {
    let dir = scratch("seed");
    let schema = invoice();
    let files = |name: &str, seed: Option<&str>| {
        let out = dir.join(name).display().to_string();
        let mut args = vec!["fake", "-s", &schema, "-n", "3", "--output-dir", &out];
        args.extend(seed.map(|seed| ["--seed", seed]).into_iter().flatten());
        let made = run(&args);
        assert_eq!(made.status.code(), Some(0), "{made:?}");
        let read = |index| std::fs::read(dir.join(name).join(format!("fake-{index}.xml"))).unwrap();
        (made, [1, 2, 3].map(read))
    };
    let (first, documents) = files("first", None);
    let seed = printed_seed(&first);
    let (repeated, same) = files("repeated", Some(&seed));
    assert_eq!(documents, same);
    // The seed is not news to whoever gave it.
    assert!(!String::from_utf8_lossy(&repeated.stderr).contains("--seed"));

    let (other, _) = files("other", None);
    assert_ne!(printed_seed(&other), seed);
    std::fs::remove_dir_all(dir).unwrap();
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
    // A run that fails can be repeated too.
    let schema_path = schema.display().to_string();
    let again = run(&["fake", "-s", &schema_path, "--seed", &printed_seed(&never)]);
    assert_eq!(again.status.code(), Some(1), "{again:?}");
    assert!(never.stderr.ends_with(&again.stderr), "{never:?} {again:?}");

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
fn fake_checks_the_phase_even_when_it_cannot_infer_an_element_name() {
    let dir = scratch("wildcard");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("wildcard.sch");
    std::fs::write(
        &path,
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern><rule context="*"><assert test="true()">ok</assert></rule></pattern>
           </schema>"#,
    )
    .unwrap();
    let schema = path.to_str().unwrap();
    let wildcard = run(&["fake", "-s", schema]);
    assert_eq!(wildcard.status.code(), Some(1), "{wildcard:?}");
    let missing = run(&["fake", "-s", schema, "-p", "missing"]);
    assert_eq!(missing.status.code(), Some(3), "{missing:?}");
    assert_contains!(String::from_utf8_lossy(&missing.stderr), "unknown phase");
    assert!(missing.stdout.is_empty());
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

#[test]
fn zero_count_is_a_usage_error_before_creating_any_directory() {
    let dir = scratch("zero");
    let schema = invoice();
    for extra in [vec![], vec!["--output-dir", dir.to_str().unwrap()]] {
        let mut args = vec!["fake", "-s", &schema, "--count", "0", "--phase", "absent"];
        args.extend(extra);
        let result = run(&args);
        assert_eq!(result.status.code(), Some(2), "{result:?}");
        assert!(String::from_utf8_lossy(&result.stderr).contains("--count"));
        assert!(!dir.exists());
    }
}

#[test]
fn candidates_use_the_uri_of_each_destination() {
    let dir = scratch("uri");
    std::fs::create_dir_all(&dir).unwrap();
    let schema = dir.join("uri.sch");
    let path = dir.join("out.xml");
    let require = |test: &str| {
        std::fs::write(
            &schema,
            format!(
                r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
        <pattern><rule context="r"><assert test="{test}">uri</assert></rule></pattern></schema>"#
            ),
        )
        .unwrap();
    };
    let schema_path = schema.to_str().unwrap();
    let make = |extra: &[&str]| {
        let mut args = vec!["fake", "-s", schema_path, "--seed", "1"];
        args.extend_from_slice(extra);
        run(&args)
    };
    require("empty(document-uri(root(.)))");
    assert_eq!(make(&[]).status.code(), Some(0));
    let single = ["-o", path.to_str().unwrap()];
    assert_eq!(make(&single).status.code(), Some(1));
    assert!(!path.exists());
    require("exists(document-uri(root(.)))");
    assert_eq!(make(&single).status.code(), Some(0));
    let many = make(&["-n", "2", "--output-dir", dir.to_str().unwrap()]);
    assert_eq!(many.status.code(), Some(0), "{many:?}");
    for file in [path, dir.join("fake-1.xml"), dir.join("fake-2.xml")] {
        let result = run(&["-s", schema_path, file.to_str().unwrap()]);
        assert_eq!(result.status.code(), Some(0), "{result:?}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}
