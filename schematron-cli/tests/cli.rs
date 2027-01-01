//! Integration tests for the command line tool.
//!
//! These run the built binary, so they check the parts the library tests
//! cannot: argument parsing, output selection, and — most importantly — the
//! exit codes, which is what a build pipeline actually depends on.

use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use assertables::*;

/// The path of the binary Cargo built for this test run.
fn binary() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_schematron"))
}

/// The library crate, which owns the examples and the CLI's specification.
fn library() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../schematron")
}

fn examples() -> PathBuf {
    library().join("examples")
}

fn run(args: &[&str]) -> Output {
    Command::new(binary())
        .args(args)
        .output()
        .expect("the schematron binary should run")
}

fn run_with_stdin(args: &[&str], input: &[u8]) -> Output {
    let mut child = Command::new(binary())
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the schematron binary should start");
    let written = child
        .stdin
        .take()
        .expect("standard input should be piped")
        .write_all(input);
    // A command that fails before it reads its input can exit first.
    if let Err(error) = written {
        assert_eq!(error.kind(), ErrorKind::BrokenPipe, "{error}");
    }
    child
        .wait_with_output()
        .expect("the schematron binary should finish")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// A command with nothing to do is not a usage error: installers, winget's
/// validation among them, run the bare command to see that it starts.
#[test]
fn no_arguments_prints_the_help_and_exits_0() {
    let bare = run(&[]);
    assert_eq!(code(&bare), 0);
    assert_eq!(stdout(&bare), stdout(&run(&["--help"])));
    assert!(stdout(&bare).contains("Usage:"));
    assert!(bare.stderr.is_empty());
    // Any argument still asks for work, which needs a schema.
    assert_eq!(code(&run(&["--quiet"])), 2);
}

fn code(output: &Output) -> i32 {
    output
        .status
        .code()
        .expect("the process should exit normally")
}

fn schema_path() -> String {
    examples().join("invoice.sch").display().to_string()
}

fn good() -> String {
    examples().join("invoice-good.xml").display().to_string()
}

fn bad() -> String {
    examples().join("invoice-bad.xml").display().to_string()
}

#[test]
fn a_valid_document_exits_zero() {
    let output = run(&["--schema", &schema_path(), "--phase", "#ALL", &good()]);
    assert_eq!(code(&output), 0);
    assert_contains!(stdout(&output), "no findings");
}

#[test]
fn an_invalid_document_exits_one() {
    let output = run(&["--schema", &schema_path(), "--phase", "#ALL", &bad()]);
    assert_eq!(code(&output), 1);
    assert_contains!(stdout(&output), "An invoice must have an id.");
}

#[test]
fn no_documents_is_a_usage_error() {
    let output = run(&["--schema", &schema_path()]);
    assert_eq!(code(&output), 2);
}

#[test]
fn an_unreadable_schema_exits_three() {
    let output = run(&["--schema", "/nonexistent/rules.sch", &good()]);
    assert_eq!(code(&output), 3);
}

#[test]
fn an_unreadable_document_exits_four() {
    let output = run(&["--schema", &schema_path(), "/nonexistent/data.xml"]);
    assert_eq!(code(&output), 4);
}

#[test]
fn standard_input_uses_document_exit_codes_in_both_modes() {
    let schema = temp_schema(
        "stdin",
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern><rule context="order"><assert test="@id">id</assert></rule></pattern>
           </schema>"#,
    );
    let schema = schema.display().to_string();
    for mode in [None, Some("--stream")] {
        let mut args = vec!["--schema", &schema, "--phase", "#ALL"];
        if let Some(flag) = mode {
            args.push(flag);
        }
        args.push("-");

        let valid = run_with_stdin(&args, b"<orders><order id='ok'/></orders>");
        assert_eq!(
            code(&valid),
            0,
            "{}",
            String::from_utf8_lossy(&valid.stderr)
        );

        let malformed = run_with_stdin(&args, b"<orders><order>");
        assert_eq!(code(&malformed), 4);
        assert_contains!(String::from_utf8_lossy(&malformed.stderr), "standard input");
    }
    let _ = std::fs::remove_file(schema);
}

#[test]
fn streaming_and_parallelism_are_rejected_together() {
    let output = run(&[
        "--schema",
        &schema_path(),
        "--stream",
        "--parallel",
        &good(),
    ]);
    assert_eq!(code(&output), 2);
    assert_contains!(
        String::from_utf8_lossy(&output.stderr),
        "cannot be combined"
    );
}

#[test]
fn file_encodings_preserve_relative_references_findings_and_exit_codes() {
    fn encode(text: &str, encoding: &str) -> Vec<u8> {
        match encoding {
            "le" => [0xff, 0xfe]
                .into_iter()
                .chain(text.encode_utf16().flat_map(u16::to_le_bytes))
                .collect(),
            "be" => [0xfe, 0xff]
                .into_iter()
                .chain(text.encode_utf16().flat_map(u16::to_be_bytes))
                .collect(),
            _ => text.as_bytes().to_vec(),
        }
    }
    let directory = std::env::temp_dir().join(format!("schéma 東京 {}", std::process::id()));
    std::fs::create_dir(&directory).unwrap();
    let schema = directory.join("règles.sch");
    let fragment = directory.join("共通.sch");
    let lookup = directory.join("品.xml");
    let instance = directory.join("entrée.xml");
    let run_files = || {
        Command::new(binary())
            .arg("--schema")
            .arg(&schema)
            .args(["--format", "svrl"])
            .arg(&instance)
            .output()
            .unwrap()
    };
    let mut baseline = None;
    for encoding in ["utf8", "le", "be"] {
        for (path, contents) in [
            (
                &schema,
                r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron"><include href="共通.sch#p"/></schema>"#,
            ),
            (
                &fragment,
                r#"<pattern xmlns="http://purl.oclc.org/dsdl/schematron" id="p"><rule context="lot"><assert test="document('品.xml')/品 = @ref">Référence inconnue 📦</assert></rule></pattern>"#,
            ),
            (&lookup, "<品>abc</品>"),
            (&instance, "<lot ref='xyz'/>"),
        ] {
            std::fs::write(path, encode(contents, encoding)).unwrap();
        }
        let compiled = schematron_core::Schema::from_path(&schema).unwrap();
        let document = schematron_core::Document::from_path(&instance).unwrap();
        let report = compiled.validate(&document).unwrap();
        let failure = report.failures().next().unwrap();
        assert_eq!(failure.location, "/lot[1]");
        assert_eq!(failure.text, "Référence inconnue 📦");
        let output = run_files();
        assert_eq!(
            code(&output),
            1,
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let svrl = stdout(&output);
        assert_contains!(svrl, "Référence inconnue 📦");
        assert_eq!(baseline.get_or_insert_with(|| svrl.clone()), &svrl);
    }
    std::fs::write(&lookup, [0xfe, 0xff, 0x01]).unwrap();
    let loaded = schematron_core::Schema::from_path(&schema).unwrap();
    let document = schematron_core::Document::from_path(&instance).unwrap();
    let error = loaded.validate(&document).unwrap_err().to_string();
    assert!(
        error.contains(lookup.to_str().unwrap()) && error.contains("UTF-16"),
        "{error}"
    );
    for path in [&fragment, &schema] {
        std::fs::write(path, [0xff, 0xfe, 0x01]).unwrap();
        let error = schematron_core::Schema::from_path(&schema)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains(path.to_str().unwrap()) && error.contains("UTF-16"),
            "{error}"
        );
        assert_eq!(code(&run_files()), 3);
    }
    std::fs::write(&schema, r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron"><pattern><rule context="order"><assert test="@id">id</assert></rule></pattern></schema>"#).unwrap();
    std::fs::write(&instance, "<orders><order/><unclosed>").unwrap();
    let streamed = Command::new(binary())
        .args(["--stream", "--max-failures", "1", "--schema"])
        .arg(&schema)
        .arg(&instance)
        .output()
        .unwrap();
    assert_eq!(code(&streamed), 4);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn the_default_phase_applies_when_none_is_named() {
    // The default phase runs only the structure pattern, so the totals
    // warning from the bad invoice does not appear.
    let output = run(&["--schema", &schema_path(), &bad()]);
    let text = stdout(&output);
    assert_contains!(text, "An invoice must have an id.");
    assert_not_contains!(text, "the lines plus tax");
}

#[test]
fn svrl_output_is_well_formed_and_carries_findings() {
    let output = run(&[
        "--schema",
        &schema_path(),
        "--phase",
        "#ALL",
        "--format",
        "svrl",
        &bad(),
    ]);
    let text = stdout(&output);
    assert!(text.starts_with("<?xml"), "{text}");
    assert_contains!(text, "svrl:schematron-output");
    assert_contains!(text, "svrl:failed-assert");
    assert_contains!(text, "</svrl:schematron-output>");
    assert_contains!(text, "svrl:fired-rule");

    let findings_only = run(&[
        "--schema",
        &schema_path(),
        "--phase",
        "#ALL",
        "--format",
        "svrl",
        "--svrl-findings-only",
        &bad(),
    ]);
    assert_eq!(code(&findings_only), code(&output));
    let findings = stdout(&findings_only);
    assert!(findings.lines().eq(text
        .lines()
        .filter(|line| !line.contains("<svrl:fired-rule"))));
}

#[test]
#[cfg(feature = "serde")]
fn json_output_parses_as_json() {
    let output = run(&[
        "--schema",
        &schema_path(),
        "--phase",
        "#ALL",
        "--format",
        "json",
        &bad(),
    ]);
    assert_eq!(code(&output), 1);
    let report: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("the report should be valid JSON");
    let mut findings = Vec::new();
    for pattern in report["patterns"].as_array().unwrap() {
        for rule in pattern["rules"].as_array().unwrap() {
            for finding in rule["assertions"].as_array().unwrap() {
                assert_eq!(finding["kind"], "FailedAssert", "{finding}");
                findings.push((
                    finding["location"].as_str().unwrap(),
                    finding["test"].as_str().unwrap(),
                ));
            }
        }
    }
    assert_eq!(
        findings,
        [
            ("/invoice[1]", "@id"),
            ("/invoice[1]/line[1]", "number(@qty) > 0"),
            ("/invoice[1]/line[2]", "number(@amount) < 0"),
            (
                "/invoice[1]",
                "number(total) >= $expected - 0.01 and number(total) <= $expected + 0.01"
            ),
        ]
    );
}

#[test]
fn flag_filtering_narrows_both_output_and_exit_code() {
    // Only the warning-flagged finding survives, so it is still an exit 1.
    let output = run(&[
        "--schema",
        &schema_path(),
        "--phase",
        "#ALL",
        "--flag",
        "warning",
        &bad(),
    ]);
    let text = stdout(&output);
    assert_contains!(text, "the lines plus tax");
    assert_not_contains!(text, "An invoice must have an id.");
    assert_eq!(code(&output), 1);
}

#[test]
fn quiet_suppresses_output_but_keeps_the_exit_code() {
    let output = run(&[
        "--schema",
        &schema_path(),
        "--phase",
        "#ALL",
        "--quiet",
        &bad(),
    ]);
    assert_eq!(code(&output), 1);
    assert_is_empty!(stdout(&output));
}

#[test]
fn max_failures_stops_early() {
    let output = run(&[
        "--schema",
        &schema_path(),
        "--phase",
        "#ALL",
        "--max-failures",
        "1",
        &bad(),
    ]);
    let text = stdout(&output);
    assert_contains!(text, "1 finding");
    assert_eq!(code(&output), 1);
}

#[test]
fn max_failures_counts_only_the_flags_being_reported() {
    // An earlier warning must not use up the cap: the error after it is
    // the finding --flag error keeps, and the exit code depends on it.
    let path = temp_schema(
        "flag-cap",
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern><rule context="/doc">
               <assert test="false()" flag="warning">a warning</assert>
               <assert test="false()" flag="error">an error</assert>
               <assert test="false()" flag="error">a second error</assert>
             </rule></pattern>
           </schema>"#,
    );
    let schema = path.to_string_lossy().into_owned();
    let output = run_with_stdin(
        &[
            "--schema",
            &schema,
            "--flag",
            "error",
            "--max-failures",
            "1",
            "-",
        ],
        b"<doc/>",
    );
    let text = stdout(&output);
    assert_contains!(text, "an error");
    assert_not_contains!(text, "a warning");
    assert_not_contains!(text, "a second error");
    assert_contains!(text, "1 finding");
    assert_eq!(code(&output), 1);
    let _ = std::fs::remove_file(path);
}

#[test]
fn machine_readable_reports_refuse_several_documents() {
    // Two SVRL documents back to back are not one XML document, so a
    // consumer cannot parse the result. Refuse instead of writing it.
    let good = examples().join("invoice-good.xml").display().to_string();
    let formats: &[&str] = &[
        "svrl",
        #[cfg(feature = "serde")]
        "json",
    ];
    for &format in formats {
        let output = run(&["--schema", &schema_path(), "-f", format, &good, &bad()]);
        assert_eq!(code(&output), 2, "{format}");
        assert_is_empty!(stdout(&output));
        assert_contains!(
            String::from_utf8_lossy(&output.stderr),
            "run once per document"
        );
    }

    // One document, text output, or --quiet are all still fine.
    let single = run(&["--schema", &schema_path(), "-f", "svrl", &bad()]);
    assert_eq!(code(&single), 1);
    assert_eq!(stdout(&single).matches("<?xml").count(), 1);
    let text = run(&["--schema", &schema_path(), &good, &bad()]);
    assert_eq!(code(&text), 1);
    let quiet = run(&[
        "--schema",
        &schema_path(),
        "-f",
        "svrl",
        "--quiet",
        &good,
        &bad(),
    ]);
    assert_eq!(code(&quiet), 1);
    assert_is_empty!(stdout(&quiet));
}

#[test]
fn list_phases_and_explain_honour_output_and_quiet_and_json_records_fired_rules() {
    let dir = std::env::temp_dir().join(format!("schematron-cli-wave2-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let schema = dir.join("s.sch");
    let doc = dir.join("d.xml");
    let phases_out = dir.join("phases.txt");
    let explain_out = dir.join("explain.txt");
    std::fs::write(
        &schema,
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <phase id="p1"><active pattern="pat"/></phase>
             <pattern id="pat"><title>Pat title</title><rule context="a"><assert test="true()">ok</assert></rule></pattern>
           </schema>"#,
    )
    .unwrap();
    std::fs::write(&doc, "<a/>").unwrap();

    let output = run(&[
        "-s",
        schema.to_str().unwrap(),
        "--list-phases",
        "-o",
        phases_out.to_str().unwrap(),
    ]);
    assert_eq!(output.status.code(), Some(0));
    assert!(std::fs::read_to_string(&phases_out).unwrap().contains("p1"));

    let output = run(&[
        "-s",
        schema.to_str().unwrap(),
        "--explain",
        "-o",
        explain_out.to_str().unwrap(),
    ]);
    assert_eq!(output.status.code(), Some(0));
    assert!(std::fs::read_to_string(&explain_out)
        .unwrap()
        .contains("query binding"));

    let quiet_phases = run(&["-s", schema.to_str().unwrap(), "--list-phases", "-q"]);
    assert_eq!(quiet_phases.status.code(), Some(0));
    assert!(quiet_phases.stdout.is_empty());

    let quiet_explain = run(&["-s", schema.to_str().unwrap(), "--explain", "-q"]);
    assert_eq!(quiet_explain.status.code(), Some(0));
    assert!(quiet_explain.stdout.is_empty());

    #[cfg(feature = "serde")]
    {
        let json = run(&[
            "-s",
            schema.to_str().unwrap(),
            "-f",
            "json",
            doc.to_str().unwrap(),
        ]);
        assert_eq!(json.status.code(), Some(0));
        let json_text = String::from_utf8(json.stdout).unwrap();
        assert!(json_text.contains("\"context\": \"a\""), "{json_text}");
        assert!(json_text.ends_with('\n'), "{json_text:?}");
    }

    // Mutually exclusive mode flags and schema-only modes with documents are usage errors.
    for bad_args in [
        vec!["-s", schema.to_str().unwrap(), "--lint", "--portability"],
        vec!["-s", schema.to_str().unwrap(), "--list-phases", "--explain"],
        vec![
            "-s",
            schema.to_str().unwrap(),
            "--explain",
            doc.to_str().unwrap(),
        ],
    ] {
        let out = run(&bad_args);
        assert_eq!(out.status.code(), Some(2), "{bad_args:?}");
    }

    // Schema-only modes report output write errors cleanly, and --portability runs via CLI.
    let bad_out = dir.join("missing-parent/out.txt");
    for mode in ["--list-phases", "--explain", "--lint"] {
        let out = run(&[
            "-s",
            schema.to_str().unwrap(),
            mode,
            "-o",
            bad_out.to_str().unwrap(),
        ]);
        assert_eq!(out.status.code(), Some(2), "{mode}");
    }
    let port = run(&["-s", schema.to_str().unwrap(), "--portability"]);
    assert_eq!(port.status.code(), Some(0));

    // Streaming CLI reports missing files (exit 4) and streaming errors cleanly.
    let missing_stream = run(&[
        "-s",
        schema.to_str().unwrap(),
        "--stream",
        dir.join("missing.xml").to_str().unwrap(),
    ]);
    assert_eq!(missing_stream.status.code(), Some(4));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn list_phases_prints_the_phases_and_the_default() {
    let output = run(&["--schema", &schema_path(), "--list-phases"]);
    let text = stdout(&output);
    assert_contains!(text, "basic");
    assert_contains!(text, "strict");
    assert_contains!(text, "(default)");
    assert_eq!(code(&output), 0);
}

#[test]
fn list_phases_explains_when_none_are_declared() {
    let path = temp_schema(
        "no-phases",
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern><rule context="a"><assert test="true()">m</assert></rule></pattern>
           </schema>"#,
    );
    let output = run(&["--schema", &path.display().to_string(), "--list-phases"]);
    assert_eq!(code(&output), 0);
    assert_contains!(stdout(&output), "declares no phases");
    let _ = std::fs::remove_file(path);
}

#[test]
fn explain_shows_the_compiled_schema() {
    let output = run(&["--schema", &schema_path(), "--explain"]);
    let text = stdout(&output);
    assert_contains!(text, "pattern structure");
    assert_contains!(text, "context invoice");
    assert_contains!(text, "no earlier rule claimed");
    assert_eq!(code(&output), 0);
}

#[test]
fn verbose_shows_tests_and_rules() {
    let output = run(&[
        "--schema",
        &schema_path(),
        "--phase",
        "#ALL",
        "--verbose",
        &bad(),
    ]);
    let text = stdout(&output);
    assert_contains!(text, "test: @id");
    assert_contains!(text, "rule: invoice");
}

#[test]
fn verbose_lists_the_rules_that_fired_without_finding_anything() {
    let fired = "fired  /invoice[1]/line[1]  (rule context line)";
    let args = ["--schema", &schema_path(), "--phase", "#ALL", &good()];
    let quiet = run(&args);
    assert_eq!(code(&quiet), 0);
    assert_not_contains!(stdout(&quiet), "fired");

    let verbose = run(&[&args[..], &["--verbose"]].concat());
    assert_eq!(code(&verbose), 0);
    assert_contains!(stdout(&verbose), fired);
}

#[test]
fn portability_reports_a_construct_that_lint_accepts_and_exits_one() {
    let path = temp_schema(
        "portability",
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <let name="limit" value="1"/>
             <pattern>
               <let name="limit" value="2"/>
               <rule context="r"><assert test="$limit = 2">m</assert></rule>
             </pattern>
           </schema>"#,
    );
    let schema = path.display().to_string();

    let output = run(&["--schema", &schema, "--portability"]);
    assert_eq!(code(&output), 1);
    assert_contains!(stdout(&output), "variable-shadows-outer-scope");
    assert_contains!(stdout(&output), "pattern[1]/let[@name='limit']");

    let quiet = run(&["--schema", &schema, "--portability", "--quiet"]);
    assert_eq!(code(&quiet), 1);
    assert_is_empty!(stdout(&quiet));
    let _ = std::fs::remove_file(path);
}

#[test]
fn an_unknown_query_binding_is_compiled_only_when_allowed() {
    let path = temp_schema(
        "unknown-binding",
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xpath31">
             <pattern><rule context="a"><assert test="@b">needs b</assert></rule></pattern>
           </schema>"#,
    );
    let schema = path.display().to_string();
    let validate = ["--schema", &schema, "-"];
    let fake = ["fake", "--schema", &schema, "--seed", "1"];

    let refused = run_with_stdin(&validate, b"<a/>");
    assert_eq!(code(&refused), 3);
    assert_contains!(String::from_utf8_lossy(&refused.stderr), "xpath31");
    assert_eq!(code(&run(&fake)), 3);

    let allow = "--allow-unknown-query-binding";
    let checked = run_with_stdin(&[&[allow][..], &validate].concat(), b"<a/>");
    assert_eq!(code(&checked), 1, "{checked:?}");
    assert_contains!(stdout(&checked), "needs b");
    let made = run(&[&fake[..], &[allow]].concat());
    assert_eq!(code(&made), 0, "{made:?}");
    assert_contains!(stdout(&made), "<a ");
    let _ = std::fs::remove_file(path);
}

#[test]
fn a_failed_write_does_not_lower_an_earlier_exit_code() {
    let directory =
        std::env::temp_dir().join(format!("schematron-cli-write-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let file = |name: &str, content: &str| {
        let path = directory.join(name);
        std::fs::write(&path, content).unwrap();
        path.display().to_string()
    };
    let schema = file(
        "rules.sch",
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
             <pattern><rule context="r"><assert test="sum(n) = 3">wrong total</assert></rule></pattern>
           </schema>"#,
    );
    let good = file("good.xml", "<r><n>3</n></r>");
    let bad = file("bad.xml", "<r><n>4</n></r>");
    let raises = file("raises.xml", "<r><n>x</n></r>");
    let broken = file("broken.xml", "<r>");
    // A directory cannot be written as a file.
    let unwritable = directory.display().to_string();

    for (documents, expected) in [
        (vec![&broken, &good], 4),
        (vec![&raises, &good], 3),
        (vec![&bad], 2),
        (vec![&good], 2),
    ] {
        let mut args = vec!["--schema", &schema, "--output", &unwritable];
        args.extend(documents.iter().map(|path| path.as_str()));
        let output = run(&args);
        assert_eq!(code(&output), expected, "{documents:?}");
        assert_contains!(String::from_utf8_lossy(&output.stderr), "cannot write");
    }
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn max_failures_of_zero_is_a_usage_error() {
    let schema = schema_path();
    // Refused with the arguments, so nothing wrong with a file can speak first.
    for (schema, document) in [
        (schema.as_str(), good()),
        (schema.as_str(), "/nonexistent/data.xml".to_string()),
        ("/nonexistent/rules.sch", good()),
    ] {
        let output = run(&["--schema", schema, "--max-failures", "0", &document]);
        assert_eq!(code(&output), 2, "{schema} {document}");
        assert_contains!(String::from_utf8_lossy(&output.stderr), "--max-failures");
        assert_is_empty!(stdout(&output));
    }
}

/// Standard output the command cannot write to: a pipe nobody reads, or a
/// descriptor open only for reading, which `std::io::stdout` would treat as
/// success.
#[cfg(unix)]
#[test]
fn a_standard_output_that_cannot_be_written_is_a_usage_error() {
    let schema = schema_path();
    let good = good();
    for args in [
        vec!["--schema", &schema, &good],
        vec!["--schema", &schema, "--lint"],
        vec!["fake", "--schema", &schema, "--seed", "1"],
    ] {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        for stdout in [
            Stdio::from(writer),
            Stdio::from(std::fs::File::open("/dev/null").unwrap()),
        ] {
            let output = Command::new(binary())
                .args(&args)
                .stdout(stdout)
                .stderr(Stdio::piped())
                .output()
                .unwrap();
            assert_eq!(code(&output), 2, "{args:?}");
            assert_contains!(String::from_utf8_lossy(&output.stderr), "cannot write");
        }
    }
}

#[test]
fn several_documents_are_validated_in_one_run() {
    let output = run(&[
        "--schema",
        &schema_path(),
        "--phase",
        "#ALL",
        &good(),
        &bad(),
    ]);
    let text = stdout(&output);
    assert_contains!(text, "invoice-good.xml");
    assert_contains!(text, "invoice-bad.xml");
    // One bad document is enough to fail the run.
    assert_eq!(code(&output), 1);
}

#[test]
fn a_document_that_cannot_be_checked_does_not_hide_the_others() {
    let directory =
        std::env::temp_dir().join(format!("schematron-cli-batch-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let file = |name: &str, content: &str| {
        let path = directory.join(name);
        std::fs::write(&path, content).unwrap();
        path.display().to_string()
    };
    let schema = file(
        "rules.sch",
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
             <pattern><rule context="r"><assert test="sum(n) = 3">wrong total</assert></rule></pattern>
           </schema>"#,
    );
    let good = file("good.xml", "<all><r><n>3</n></r></all>");
    let bad = file("bad.xml", "<all><r><n>4</n></r></all>");
    let raises = file("raises.xml", "<all><r><n>x</n></r></all>");
    let broken = file("broken.xml", "<all>");
    let missing = directory.join("missing.xml").display().to_string();

    for mode in [None, Some("--stream")] {
        let check = |documents: &[&str]| {
            let mut args = vec!["--schema", &schema];
            args.extend(mode);
            args.extend(documents);
            run(&args)
        };
        // Each trouble comes first, so the finding is found only by going on.
        for (trouble, expected) in [(&raises, 3), (&broken, 4), (&missing, 4)] {
            let output = check(&[trouble, &bad, &good]);
            assert_eq!(code(&output), expected, "{mode:?} {trouble}");
            assert_contains!(stdout(&output), "wrong total");
            assert_contains!(stdout(&output), "good.xml");
            let errors = String::from_utf8_lossy(&output.stderr).into_owned();
            assert_eq!(errors.matches(trouble.as_str()).count(), 1, "{errors}");
        }
        // The highest code wins, in any order.
        assert_eq!(code(&check(&[&broken, &raises, &bad])), 4);
        assert_eq!(code(&check(&[&bad, &raises, &good])), 3);
    }

    // A global error stops validation, but cannot erase an earlier parse error.
    for (first, second, expected) in [(&broken, &good, 4), (&good, &broken, 3)] {
        let result = run(&["-s", &schema, "--phase", "absent", first, second]);
        assert_eq!(code(&result), expected);
        assert!(String::from_utf8_lossy(&result.stderr).contains("unknown phase"));
    }

    // With nothing to report, an earlier report is left alone.
    let report = file("report.txt", "earlier");
    let output = run(&["--schema", &schema, "--output", &report, &broken]);
    assert_eq!(code(&output), 4);
    assert_eq!(std::fs::read_to_string(&report).unwrap(), "earlier");

    // What every document would meet is said once.
    let output = run(&["--schema", &schema, "--phase", "none", &good, &bad]);
    assert_eq!(code(&output), 3);
    let errors = String::from_utf8_lossy(&output.stderr).into_owned();
    assert_eq!(errors.matches("unknown phase").count(), 1, "{errors}");
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn a_closed_standard_error_does_not_change_the_exit_code() {
    let schema = schema_path();
    for (args, expected) in [
        (vec!["--schema", "/nonexistent/rules.sch", "data.xml"], 3),
        (vec!["--schema", &schema, "/nonexistent/data.xml"], 4),
    ] {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let status = Command::new(binary())
            .args(args)
            .stderr(writer)
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(expected));
    }
}

#[test]
fn flag_says_when_it_leaves_out_failures_that_have_no_flag() {
    let path = temp_schema(
        "unflagged",
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron"><pattern><rule context="a">
             <assert test="b">plain</assert><assert test="c" flag="warning">flagged</assert>
           </rule></pattern></schema>"#,
    );
    let schema = path.display().to_string();
    let output = run_with_stdin(&["--schema", &schema, "--flag", "error", "-"], b"<a/>");
    assert_eq!(code(&output), 0);
    let errors = String::from_utf8_lossy(&output.stderr).into_owned();
    assert_contains!(errors, "leaves out 1 failed assertion(s) that have no flag");
    // Nothing to say when only findings with another flag are left out.
    let output = run_with_stdin(
        &["--schema", &schema, "--flag", "error", "-"],
        b"<a><b/></a>",
    );
    assert_is_empty!(String::from_utf8_lossy(&output.stderr));
    let _ = std::fs::remove_file(path);
}

#[test]
fn output_can_be_written_to_a_file() {
    let target = std::env::temp_dir().join(format!("schematron-cli-{}.svrl", std::process::id()));
    let _ = std::fs::remove_file(&target);
    let output = run(&[
        "--schema",
        &schema_path(),
        "--phase",
        "#ALL",
        "--format",
        "svrl",
        "--output",
        &target.display().to_string(),
        &bad(),
    ]);
    assert_eq!(code(&output), 1);
    let written = std::fs::read_to_string(&target).expect("the report should have been written");
    assert_contains!(written, "svrl:schematron-output");
    let _ = std::fs::remove_file(&target);
}

#[test]
fn report_and_lint_output_write_failures_are_usage_errors() {
    let directory = std::env::temp_dir().display().to_string();
    let report = run(&["--schema", &schema_path(), "--output", &directory, &good()]);
    assert_eq!(code(&report), 2);
    assert_contains!(String::from_utf8_lossy(&report.stderr), "cannot write");

    let lint = run(&["--schema", &schema_path(), "--lint", "--output", &directory]);
    assert_eq!(code(&lint), 2);
    assert_contains!(String::from_utf8_lossy(&lint.stderr), "cannot write");
}

#[test]
fn help_and_version_work() {
    let help = run(&["--help"]);
    assert_eq!(code(&help), 0);
    assert_contains!(stdout(&help), "EXIT CODES");
    assert_contains!(stdout(&help), "--phase");

    let version = run(&["--version"]);
    assert_eq!(code(&version), 0);
    assert_contains!(stdout(&version), "schematron");
}

/// Extracts long option names (`--like-this`) from a body of text.
fn long_flags(source: &str) -> std::collections::BTreeSet<String> {
    let mut flags = std::collections::BTreeSet::new();
    let bytes = source.as_bytes();
    let mut i = 0;
    while i + 2 < bytes.len() {
        if bytes[i] == b'-' && bytes[i + 1] == b'-' && bytes[i + 2].is_ascii_alphabetic() {
            let start = i + 2;
            let mut end = start;
            while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'-') {
                end += 1;
            }
            // Trim a trailing hyphen left by a line break or an em-dash.
            let name = source[start..end].trim_end_matches('-');
            if !name.is_empty() {
                flags.insert(name.to_string());
            }
            i = end;
            continue;
        }
        i += 1;
    }
    flags
}

#[test]
fn every_cli_flag_is_documented_and_every_documented_flag_exists() {
    // The binary is the source of truth; spec/cli/ must match it exactly.
    // Drift in either direction is a defect: an undocumented flag is hidden,
    // and a documented flag that does not exist is a promise the tool breaks.
    let help = stdout(&run(&["--help"])) + &stdout(&run(&["fake", "--help"]));
    let mut actual = long_flags(&help);
    // `--help` and `--version` are clap's, and are described in prose rather
    // than in the options table.
    actual.remove("help");
    actual.remove("version");

    let spec_path = library().join("spec/cli/index.md");
    let spec = std::fs::read_to_string(&spec_path).expect("spec/cli/ should exist");
    let documented = long_flags(&spec);

    let undocumented: Vec<&String> = actual.difference(&documented).collect();
    assert!(
        undocumented.is_empty(),
        "flag(s) the tool accepts but spec/cli/ does not document: {undocumented:?}"
    );

    // Anything in the spec that looks like a flag must actually exist. The
    // spec also names flags of *other* tools in its examples, so only check
    // the ones listed in its options table.
    let table: String = spec
        .lines()
        .filter(|line| line.starts_with("| `-"))
        .collect::<Vec<_>>()
        .join("\n");
    let promised = long_flags(&table);
    let missing: Vec<&String> = promised.difference(&actual).collect();
    assert!(
        missing.is_empty(),
        "spec/cli/ documents flag(s) the tool does not accept: {missing:?}"
    );
}

#[test]
fn strict_invoice_transcript_matches_the_command() {
    let args = [
        "-s",
        "examples/invoice.sch",
        "-p",
        "strict",
        "examples/invoice-bad.xml",
    ];
    let output = Command::new(binary())
        .current_dir(library())
        .args(args)
        .output()
        .unwrap();
    assert_eq!(code(&output), 1);
    let spec = std::fs::read_to_string(library().join("spec/cli/index.md")).unwrap();
    let transcript = format!("$ schematron {}\n\n{}", args.join(" "), stdout(&output));
    assert!(
        spec.replace("\r\n", "\n")
            .contains(&format!("```console\n{transcript}```")),
        "expected the CLI spec to show:\n{transcript}"
    );
}

#[test]
fn generated_part_references_validate_when_piped_to_the_command() {
    let path = examples().join("parts.sch");
    let schema = path.to_str().unwrap();
    let made = run(&["fake", "-s", schema, "--seed", "7"]);
    assert_eq!(code(&made), 0, "{made:?}");
    assert_contains!(stdout(&made), "<part ");
    assert_contains!(stdout(&made), "<line ");
    let checked = run_with_stdin(&["-s", schema, "-"], &made.stdout);
    assert_eq!(code(&checked), 0, "{checked:?}");
}

#[test]
fn every_documented_exit_code_is_described_consistently() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let help = stdout(&run(&["--help"]));
    let spec = std::fs::read_to_string(library().join("spec/cli/index.md")).expect("spec/cli/");
    let readme = std::fs::read_to_string(root.join("README.md")).expect("README.md");

    for (name, text) in [("--help", help), ("spec/cli/", spec), ("README.md", readme)] {
        assert!(exit_codes_match(&text), "{name} has incorrect exit codes");
        let swapped = text
            .replace("3  schema error", "4  schema error")
            .replace("4  document error", "3  document error")
            .replace("| 3 |", "| tmp |")
            .replace("| 4 |", "| 3 |")
            .replace("| tmp |", "| 4 |");
        assert!(!exit_codes_match(&swapped), "{name} accepted swapped codes");
    }
}

fn exit_codes_match(text: &str) -> bool {
    let text = text.to_lowercase();
    [
        "every document valid",
        "at least one failed assertion",
        "usage error",
        "schema error",
        "document error",
    ]
    .iter()
    .enumerate()
    .all(|(code, meaning)| {
        text.lines().any(|line| {
            let mut fields = line.trim_matches([' ', '|']).split_whitespace();
            fields.next() == Some(code.to_string().as_str())
                && fields
                    .filter(|word| *word != "|")
                    .collect::<Vec<_>>()
                    .join(" ")
                    .starts_with(meaning)
        })
    })
}

/// Writes a schema to a temporary file and returns its path.
fn temp_schema(name: &str, source: &str) -> PathBuf {
    // The temporary directory is shared, and another run of these tests may be
    // writing and removing the same names at the same moment.
    let path =
        std::env::temp_dir().join(format!("schematron-cli-{name}-{}.sch", std::process::id()));
    std::fs::write(&path, source).expect("temporary schema should be writable");
    path
}

#[test]
fn lint_reports_nothing_for_a_clean_schema() {
    let output = run(&["--schema", &schema_path(), "--lint"]);
    assert_eq!(code(&output), 0);
    assert_contains!(stdout(&output), "no lints");
}

#[test]
fn lint_reports_problems_and_exits_one() {
    // Exit 1 so a build can gate on the schema being clean.
    let path = temp_schema(
        "lint-dirty",
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern>
               <rule context="*"><assert test="@id">m</assert></rule>
               <rule context="invoice"><assert test="total">m</assert></rule>
             </pattern>
             <diagnostics><diagnostic id="unused">text</diagnostic></diagnostics>
           </schema>"#,
    );

    let output = run(&["--schema", &path.display().to_string(), "--lint"]);
    assert_eq!(code(&output), 1);

    let text = stdout(&output);
    assert_contains!(text, "unreachable-rule");
    assert_contains!(text, "unreferenced-diagnostic");
    // Every lint must carry a location and actionable help.
    assert_contains!(text, "pattern[1]/rule[2]");
    assert_contains!(text, "help:");
    assert_contains!(text, "2 lints");

    let _ = std::fs::remove_file(&path);
}

#[test]
fn lint_needs_no_document() {
    // The schema is the whole input; passing a document is not required.
    let output = run(&["--schema", &schema_path(), "--lint"]);
    assert_eq!(code(&output), 0);
}

#[test]
fn lint_catches_the_missing_namespace_prefix_mistake() {
    // The single most common reason a schema silently does nothing.
    let path = temp_schema(
        "lint-namespace",
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <ns prefix="inv" uri="urn:invoice"/>
             <pattern>
               <rule context="invoice"><assert test="total">m</assert></rule>
             </pattern>
           </schema>"#,
    );

    let output = run(&["--schema", &path.display().to_string(), "--lint"]);
    assert_eq!(code(&output), 1);
    let text = stdout(&output);
    assert_contains!(text, "unprefixed-name");
    assert_contains!(text, "no default namespace");

    let _ = std::fs::remove_file(&path);
}

#[test]
fn the_bundled_example_schema_is_lint_clean() {
    // The crate's own worked example must not model bad practice.
    let output = run(&["--schema", &schema_path(), "--lint"]);
    assert_eq!(code(&output), 0, "{}", stdout(&output));
}

#[test]
fn parallel_produces_the_same_output_as_sequential() {
    // The flag is a performance switch, not a behaviour switch. If the two
    // ever diverge, that is the bug this catches.
    let sequential = run(&["--schema", &schema_path(), "--phase", "#ALL", &bad()]);
    let parallel = run(&[
        "--schema",
        &schema_path(),
        "--phase",
        "#ALL",
        "--parallel",
        &bad(),
    ]);

    assert_eq!(stdout(&sequential), stdout(&parallel));
    assert_eq!(code(&sequential), code(&parallel));
}

#[test]
fn parallel_produces_the_same_svrl_as_sequential() {
    let schema = schema_path();
    let document = bad();
    let base = ["--schema", &schema, "--phase", "#ALL", "--format", "svrl"];

    let mut sequential_args = base.to_vec();
    sequential_args.push(&document);
    let sequential = run(&sequential_args);

    let mut parallel_args = base.to_vec();
    parallel_args.push("--parallel");
    parallel_args.push(&document);
    let parallel = run(&parallel_args);

    assert_eq!(stdout(&sequential), stdout(&parallel));
}

#[test]
fn runtime_eval_error_exits_schema_and_unwritable_lint_output_fails() {
    let path = temp_schema(
        "runtime-eval-error",
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
             <pattern><rule context="a"><assert test="(1 div 0) = 0">bad</assert></rule></pattern>
           </schema>"#,
    );
    let schema = path.to_string_lossy().into_owned();
    let eval_err = run_with_stdin(&["--schema", &schema, "-"], b"<a/>");
    assert_eq!(code(&eval_err), 3);

    let bad_out = run(&[
        "--schema",
        &schema,
        "--lint",
        "--output",
        "missing-parent-dir/lints.txt",
    ]);
    assert_eq!(code(&bad_out), 2);
    let quiet_lint = run(&["--schema", &schema, "--lint", "--quiet"]);
    assert_eq!(code(&quiet_lint), 0);
    assert_is_empty!(stdout(&quiet_lint));
    let _ = std::fs::remove_file(&path);

    let ineligible = temp_schema(
        "stream-ineligible",
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern><rule context="item"><assert test="preceding::item">m</assert></rule></pattern>
           </schema>"#,
    );
    let ineligible_str = ineligible.to_string_lossy().into_owned();
    let stream_err = run_with_stdin(
        &["--schema", &ineligible_str, "--stream", "-"],
        b"<r><item/></r>",
    );
    assert_eq!(code(&stream_err), 3);
    let _ = std::fs::remove_file(&ineligible);
}

#[test]
fn max_report_size_limits_each_report_and_can_be_raised() {
    // Three findings that each quote 600,000 characters: over 1 MiB, under 4.
    let schema = temp_schema(
        "report-size",
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern><rule context="e">
               <assert test="false()"><value-of select="/r/t"/></assert>
             </rule></pattern>
           </schema>"#,
    );
    let document = format!("<r><t>{}</t><e/><e/><e/></r>", "x".repeat(600_000));
    let schema_arg = schema.display().to_string();
    let limited = |size: &str| {
        run_with_stdin(
            &["--schema", &schema_arg, "--max-report-size", size, "-"],
            document.as_bytes(),
        )
    };

    let over = limited("1");
    assert_eq!(code(&over), 3);
    assert!(over.stdout.is_empty());
    let message = String::from_utf8_lossy(&over.stderr);
    assert_contains!(message, "1048576 bytes");
    assert_contains!(message, "--max-report-size");

    assert_eq!(code(&limited("4")), 1);
    // Too many MiB to count in bytes is no limit, not a small one.
    assert_eq!(code(&limited("18446744073709551615")), 1);
    assert_eq!(code(&limited("0")), 2);
    std::fs::remove_file(schema).unwrap();
}
