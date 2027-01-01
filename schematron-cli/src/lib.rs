//! The `schematron` command line tool.
//!
//! A thin shell over the libraries: parse arguments, compile the schema once,
//! validate each document, render the report, and choose an exit code. The
//! `fake` subcommand writes documents instead, through `schematron-fake`. See
//! `schematron/spec/cli/`.

#![forbid(unsafe_code)]

use std::io::Read;
use std::io::Write;
use std::process::ExitCode;

use clap::builder::RangedU64ValueParser;
use clap::{Args, Parser, Subcommand, ValueEnum};

use schematron_core::schema::QueryBinding;
use schematron_core::svrl::SvrlOptions;
use schematron_core::text::TextOptions;
use schematron_core::validate::{PhaseSelection, Report, ValidateOptions};
use schematron_core::{Document, Error, Lint, Schema, SchemaOptions};

/// Exit code: every document was valid.
const EXIT_VALID: u8 = 0;
/// Exit code: at least one assertion failed.
const EXIT_INVALID: u8 = 1;
/// Exit code: the arguments did not make sense.
const EXIT_USAGE: u8 = 2;
/// Exit code: the schema could not be compiled.
const EXIT_SCHEMA: u8 = 3;
/// Exit code: an input document could not be read or parsed.
const EXIT_DOCUMENT: u8 = 4;

/// Validate XML documents against a Schematron schema.
///
/// Schematron is a rule-based schema language: instead of describing the
/// shape a document may take, it asserts conditions the document must satisfy,
/// written as `XPath` expressions. This tool implements ISO/IEC 19757-3 in pure
/// Rust, with no XSLT processor and no C library.
// Command line flags are independent switches by nature.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Parser)]
#[command(
    name = "schematron",
    version,
    about = "Validate XML documents against a Schematron schema",
    long_about = None,
    args_conflicts_with_subcommands = true,
    subcommand_negates_reqs = true,
    after_help = "\
EXIT CODES:
  0  every document valid
  1  at least one failed assertion
  2  usage error, including output that cannot be written
  3  schema error
  4  document error

EXAMPLES:
  schematron --schema rules.sch data.xml
  schematron -s rules.sch -p strict -f svrl -o report.svrl data.xml
  schematron -s rules.sch --flag error docs/*.xml
  cat data.xml | schematron -s rules.sch -
  schematron -s rules.sch --explain
  schematron fake -s rules.sch --seed 7
"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,

    /// Schematron schema file, usually with a .sch extension.
    // Optional only in the type: `fake` takes its own, and clap requires it
    // otherwise.
    #[arg(short, long, value_name = "PATH", required = true)]
    schema: Option<String>,

    /// XML documents to validate; `-` reads standard input.
    #[arg(value_name = "DOCUMENT")]
    documents: Vec<String>,

    /// Phase to run: a phase id, or `#ALL`, or `#DEFAULT`.
    #[arg(short, long, value_name = "NAME")]
    phase: Option<String>,

    /// Output format.
    #[arg(short, long, value_enum, default_value_t = Format::Text)]
    format: Format,

    /// Write the report here instead of to standard output.
    #[arg(short, long, value_name = "PATH")]
    output: Option<String>,

    /// Report only findings carrying this flag; repeatable. Findings with no
    /// flag are left out too.
    #[arg(long, value_name = "FLAG")]
    flag: Vec<String>,

    /// Stop after this many failed assertions, at least 1; with --flag, counts
    /// only failed assertions carrying one of those flags.
    // Refused here, or a schema or document error would be reported first.
    #[arg(long, value_name = "N", value_parser = RangedU64ValueParser::<usize>::new().range(1..))]
    max_failures: Option<usize>,

    /// The most one document's report may hold, in MiB, at least 1; 256 when
    /// not given. A run over it ends with an error, not a partial report.
    #[arg(long, value_name = "MIB", value_parser = RangedU64ValueParser::<usize>::new().range(1..))]
    max_report_size: Option<usize>,

    /// Evaluate the schema's patterns on separate threads.
    ///
    /// The report is unchanged; only the wall-clock time differs. Worth it
    /// for a schema with many patterns over a large document, and no help at
    /// all for a schema with one. Ignored when --max-failures is given.
    #[arg(long)]
    parallel: bool,

    /// Validate one repeating record at a time, never holding the whole
    /// document in memory.
    ///
    /// Only for a schema whose active patterns are provably local to one
    /// record's own subtree, and a document shaped as a wrapper element
    /// around many repeating children — see spec/streaming/. Refused with
    /// a named reason, not a silent fallback to ordinary validation, when
    /// either does not qualify: a fallback that might exhaust memory
    /// defeats the reason to ask for this in the first place. Cannot be
    /// combined with --parallel.
    #[arg(long)]
    stream: bool,

    /// Omit `fired-rule` events from SVRL output.
    #[arg(long)]
    svrl_findings_only: bool,

    /// Compile a schema whose queryBinding this crate does not implement.
    ///
    /// `XPath` 3.1 and later are a different language, so this is best
    /// effort: any construct that really needs one of them will still fail
    /// to compile.
    #[arg(long)]
    allow_unknown_query_binding: bool,

    /// Print the schema's phases and exit.
    #[arg(long, conflicts_with_all = ["lint", "portability", "explain", "documents"])]
    list_phases: bool,

    /// Check the schema for constructs that are legal but probably wrong,
    /// then exit. No document is needed.
    #[arg(long, conflicts_with_all = ["list_phases", "portability", "explain", "documents"])]
    lint: bool,

    /// Report constructs that behave differently under other Schematron
    /// processors, then exit. Not mistakes; see spec/linting/.
    #[arg(long, conflicts_with_all = ["list_phases", "lint", "explain", "documents"])]
    portability: bool,

    /// Print the compiled schema — patterns, rules, contexts, tests — and exit.
    #[arg(long, conflicts_with_all = ["list_phases", "lint", "portability", "documents"])]
    explain: bool,

    /// Suppress the report; use the exit code only.
    #[arg(short, long)]
    quiet: bool,

    /// Include successful reports, fired rules, and tests in text output.
    #[arg(short, long)]
    verbose: bool,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Generate fake XML documents that satisfy a schema.
    ///
    /// Every document written passes validation. A schema the search cannot
    /// satisfy is an error (exit 1) that lists what still failed.
    Fake(FakeArgs),
}

#[derive(Debug, Args)]
struct FakeArgs {
    /// Schematron schema file the documents must satisfy.
    #[arg(short, long, value_name = "PATH")]
    schema: String,

    /// Phase the documents must satisfy: a phase id, `#ALL`, or `#DEFAULT`.
    #[arg(short, long, value_name = "NAME")]
    phase: Option<String>,

    /// Generate at least one document. More than one needs --output-dir.
    #[arg(short = 'n', long, value_name = "N", default_value_t = 1, value_parser = clap::value_parser!(u64).range(1..))]
    count: u64,

    /// Repeat an earlier run exactly. Without it the seed is random, and is
    /// printed on standard error.
    #[arg(long, value_name = "N")]
    seed: Option<u64>,

    /// Write the document here instead of to standard output.
    #[arg(short, long, value_name = "PATH", conflicts_with = "output_dir")]
    output: Option<String>,

    /// Write fake-1.xml, fake-2.xml, … into this directory, creating it.
    #[arg(long, value_name = "DIR")]
    output_dir: Option<String>,

    /// Compile a schema whose queryBinding this crate does not implement.
    #[arg(long)]
    allow_unknown_query_binding: bool,
}

/// The report formats the tool can write.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Format {
    /// Human-readable text.
    Text,
    /// Schematron Validation Report Language, the standard XML report format.
    Svrl,
    /// JSON, keeping the report's tree structure.
    #[cfg(feature = "serde")]
    Json,
}

/// Runs the command with this process's arguments and returns its exit code.
///
/// This is the whole of the `schematron` binary, shared by this crate's and
/// the `schematron` crate's.
pub fn run() -> ExitCode {
    let mut args: Vec<_> = std::env::args_os().collect();
    // Nothing asked for is not a mistake. clap's own
    // `arg_required_else_help` would print the help and still exit 2.
    if args.len() == 1 {
        args.push("--help".into());
    }
    let cli = Cli::parse_from(args);
    match execute(&cli) {
        Ok(code) => ExitCode::from(code),
        Err(exit) => {
            warn(&exit.message);
            ExitCode::from(exit.code)
        }
    }
}

/// Writes a message to standard error, where `eprintln!` would panic if nobody
/// reads it any more. The exit code still tells.
fn warn(message: &str) {
    let _ = writeln!(std::io::stderr(), "schematron: {message}");
}

/// A fatal error, paired with the exit code it should produce.
#[derive(Debug)]
struct Exit {
    code: u8,
    message: String,
}

impl Exit {
    fn new(code: u8, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

fn load_schema(path: &str, allow_unknown_query_binding: bool) -> Result<Schema, Exit> {
    let options =
        SchemaOptions::new().with_allow_unknown_query_binding(allow_unknown_query_binding);
    let source = Document::from_path(path).map_err(|e| Exit::new(EXIT_SCHEMA, e.to_string()))?;
    Schema::from_document(&source, &options).map_err(|e| Exit::new(EXIT_SCHEMA, e.to_string()))
}

/// A seed from the operating system's randomness, which is where the standard
/// library gets the keys of a `RandomState`.
fn random_seed() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish()
}

fn fake(args: &FakeArgs) -> Result<u8, Exit> {
    if args.count != 1 && args.output_dir.is_none() {
        return Err(Exit::new(
            EXIT_USAGE,
            "two XML documents written back to back are not XML; use --output-dir with --count",
        ));
    }
    let schema = load_schema(&args.schema, args.allow_unknown_query_binding)?;
    if let Some(directory) = &args.output_dir {
        std::fs::create_dir_all(directory)
            .map_err(|e| Exit::new(EXIT_USAGE, format!("cannot create {directory}: {e}")))?;
    }
    // Before the first document, so that a run that fails can be repeated too.
    let seed = args.seed.unwrap_or_else(|| {
        let seed = random_seed();
        warn(&format!("note: repeat this run with --seed {seed}"));
        seed
    });
    let options = schematron_fake::Options::new().with_phase(
        args.phase
            .as_deref()
            .map_or(PhaseSelection::Default, PhaseSelection::from),
    );
    for index in 0..args.count {
        let path = match &args.output_dir {
            Some(directory) => {
                let file = format!("fake-{}.xml", index.saturating_add(1));
                Some(
                    std::path::Path::new(directory)
                        .join(file)
                        .display()
                        .to_string(),
                )
            }
            None => args.output.clone(),
        };
        let mut options = options.clone().with_seed(seed.wrapping_add(index));
        if let Some(path) = &path {
            options = options.with_base_uri(path);
        }
        let document = schematron_fake::generate(&schema, &options).map_err(|error| {
            let code = match error {
                schematron_fake::Error::Schematron(_) => EXIT_SCHEMA,
                _ => EXIT_INVALID,
            };
            Exit::new(code, error.to_string())
        })?;
        if !document.unfired.is_empty() {
            warn(&format!(
                "note: no node matched the rule context(s) {}",
                document.unfired.join(", ")
            ));
        }
        write_output(path.as_deref(), &document.xml)?;
    }
    Ok(EXIT_VALID)
}

/// The modes that describe the schema and need no document.
fn inspect(cli: &Cli, schema: &Schema) -> Result<u8, Exit> {
    if cli.list_phases {
        if !cli.quiet {
            write_output(cli.output.as_deref(), &render_phases(schema))?;
        }
        return Ok(EXIT_VALID);
    }
    if cli.explain {
        if !cli.quiet {
            write_output(cli.output.as_deref(), &explain(schema))?;
        }
        return Ok(EXIT_VALID);
    }
    let lints = if cli.portability {
        schema.portability()
    } else {
        schema.lint()
    };
    if !cli.quiet {
        write_output(cli.output.as_deref(), &render_lints(&lints))?;
    }
    // Exit 1 when anything was reported, so a build can gate on it.
    Ok(if lints.is_empty() {
        EXIT_VALID
    } else {
        EXIT_INVALID
    })
}

fn validation_options(cli: &Cli) -> ValidateOptions {
    let record_fired_rules = !cli.quiet
        && match cli.format {
            Format::Svrl => !cli.svrl_findings_only,
            #[cfg(feature = "serde")]
            Format::Json => true,
            Format::Text => cli.verbose,
        };
    let mut validate_options = ValidateOptions::new()
        .with_phase(
            cli.phase
                .as_deref()
                .map_or(PhaseSelection::Default, PhaseSelection::from),
        )
        .with_record_fired_rules(record_fired_rules)
        .with_parallel_patterns(cli.parallel);
    if let Some(limit) = cli.max_failures {
        // The cap must count only what --flag keeps, or discarded findings
        // can exhaust it and the filtered report would claim validity.
        validate_options = validate_options
            .with_max_failures(limit)
            .with_failure_flags(cli.flag.iter().cloned());
    }
    if let Some(mebibytes) = cli.max_report_size {
        validate_options =
            validate_options.with_max_report_bytes(mebibytes.saturating_mul(1024 * 1024));
    }
    validate_options
}

fn execute(cli: &Cli) -> Result<u8, Exit> {
    if let Some(Command::Fake(args)) = &cli.command {
        return fake(args);
    }
    let Some(schema_path) = &cli.schema else {
        return Err(Exit::new(EXIT_USAGE, "no schema given; pass --schema"));
    };
    let schema = load_schema(schema_path, cli.allow_unknown_query_binding)?;

    if cli.list_phases || cli.explain || cli.lint || cli.portability {
        return inspect(cli, &schema);
    }
    if cli.documents.is_empty() {
        return Err(Exit::new(
            EXIT_USAGE,
            "no documents given; pass one or more file paths, or `-` for standard input",
        ));
    }
    // An SVRL or JSON report is one document, and concatenating two gives
    // output no XML or JSON reader accepts. There is no standard SVRL wrapper
    // for several instances, so refuse rather than invent one. --quiet writes
    // no report, so it can still gate on many documents at once.
    if cli.documents.len() > 1 && cli.format != Format::Text && !cli.quiet {
        return Err(Exit::new(
            EXIT_USAGE,
            "SVRL and JSON reports describe one document; run once per document, \
             or use --format text or --quiet to check several in one run",
        ));
    }
    if cli.stream && cli.parallel {
        return Err(Exit::new(
            EXIT_USAGE,
            "--stream cannot be combined with --parallel: the arena streaming reuses \
             across records is not safe to share across threads",
        ));
    }
    if cli.stream {
        schema.streaming_eligible().map_err(|reason| {
            Exit::new(
                EXIT_SCHEMA,
                format!("streaming validation is not possible: {reason}"),
            )
        })?;
    }

    let validate_options = validation_options(cli);
    let mut rendered = String::new();
    let mut code = EXIT_VALID;

    for path in &cli.documents {
        let result = if cli.stream {
            validate_streaming_path(&schema, path, &validate_options)
        } else {
            validate_path(&schema, path, &validate_options)
        };
        let mut report = match result {
            Ok(report) => report,
            // One document that cannot be checked must not hide what is wrong
            // with the others.
            Err(Unchecked::Document(exit)) => {
                warn(&exit.message);
                code = code.max(exit.code);
                continue;
            }
            Err(Unchecked::Run(mut exit)) => {
                exit.code = code.max(exit.code);
                return Err(exit);
            }
        };

        if !cli.flag.is_empty() {
            let unflagged = report
                .failures()
                .filter(|assertion| assertion.flag.is_none())
                .count();
            if unflagged > 0 {
                warn(&format!(
                    "note: {path}: --flag leaves out {unflagged} failed \
                     assertion(s) that have no flag"
                ));
            }
            retain_flags(&mut report, &cli.flag);
        }
        if report.count_failures() > 0 {
            code = code.max(EXIT_INVALID);
        }

        if !cli.quiet {
            rendered.push_str(&render(&report, cli, path));
        }
    }

    // Empty when no document could be checked, and then an --output file from
    // an earlier run is left as it was.
    if !rendered.is_empty() {
        write_output(cli.output.as_deref(), &rendered).map_err(|mut exit| {
            // The highest code still applies: a document that could not be
            // checked is not forgotten because the report was lost too.
            exit.code = exit.code.max(code);
            exit
        })?;
    }
    Ok(code)
}

/// Why a document has no report.
#[derive(Debug)]
enum Unchecked {
    /// Something about this document; the others can still be checked.
    Document(Exit),
    /// Something that every document would meet.
    Run(Exit),
}

impl Unchecked {
    fn unreadable(message: impl Into<String>) -> Self {
        Self::Document(Exit::new(EXIT_DOCUMENT, message))
    }

    /// The document at `path` was not well-formed, or could not be read.
    fn unparsed(path: &str, error: &Error) -> Self {
        Self::unreadable(if path == "-" {
            format!("{}: {error}", label(path))
        } else {
            // The message names the file already.
            error.to_string()
        })
    }

    /// Validating the document at `path` ended in an error.
    fn unvalidated(path: &str, error: &Error) -> Self {
        if matches!(
            error,
            Error::UnknownPhase { .. } | Error::InvalidOption { .. }
        ) {
            return Self::Run(Exit::new(EXIT_SCHEMA, error.to_string()));
        }
        let hint = if matches!(error, Error::ReportTooLarge { .. }) {
            " (--max-report-size, in MiB)"
        } else {
            ""
        };
        Self::Document(Exit::new(
            EXIT_SCHEMA,
            format!("{}: {error}{hint}", label(path)),
        ))
    }
}

/// How messages name the document at `path`.
fn label(path: &str) -> &str {
    if path == "-" {
        "standard input"
    } else {
        path
    }
}

/// Validates the document at `path`, or standard input for `-`.
fn validate_path(
    schema: &Schema,
    path: &str,
    options: &ValidateOptions,
) -> Result<Report, Unchecked> {
    let document = if path == "-" {
        read_document_stream(std::io::stdin())?
    } else {
        Document::from_path(path).map_err(|e| Unchecked::unparsed(path, &e))?
    };
    schema
        .validate_with(&document, options)
        .map_err(|e| Unchecked::unvalidated(path, &e))
}

fn read_document_stream(mut reader: impl Read) -> Result<Document, Unchecked> {
    let mut bytes = Vec::new();
    reader
        .read_to_end(&mut bytes)
        .map_err(|e| Unchecked::unreadable(format!("cannot read standard input: {e}")))?;
    Document::from_bytes(&bytes).map_err(|e| Unchecked::unparsed("-", &e))
}

/// The `--stream` counterpart to [`validate_path`]: streaming reads and
/// validates as it goes rather than parsing to a [`Document`] first.
fn validate_streaming_path(
    schema: &Schema,
    path: &str,
    options: &ValidateOptions,
) -> Result<Report, Unchecked> {
    let result = if path == "-" {
        schema.validate_streaming(std::io::stdin(), options)
    } else {
        let file = std::fs::File::open(path)
            .map_err(|e| Unchecked::unreadable(format!("cannot read {path}: {e}")))?;
        schema.validate_streaming(file, options)
    };
    result.map_err(|e| match e {
        Error::XmlParse { .. } | Error::Io { .. } => {
            Unchecked::unreadable(format!("{}: {e}", label(path)))
        }
        _ => Unchecked::unvalidated(path, &e),
    })
}

/// Keeps only the findings whose flag is in `flags`.
///
/// Filtering happens on the report, so it changes both what is printed and
/// what the exit code counts — which is what makes `--flag error` mean "fail
/// the build on errors, and leave warnings to a different run".
fn retain_flags(report: &mut Report, flags: &[String]) {
    for pattern in &mut report.patterns {
        for rule in &mut pattern.rules {
            rule.assertions
                .retain(|a| a.flag.as_ref().is_some_and(|f| flags.contains(f)));
        }
    }
}

fn render(report: &Report, cli: &Cli, path: &str) -> String {
    match cli.format {
        Format::Text => {
            let mut options = if cli.verbose {
                TextOptions::verbose()
            } else {
                TextOptions::new()
            };
            options.label = Some(path.to_string());
            report.to_text_with(&options)
        }
        Format::Svrl => {
            let options = if cli.svrl_findings_only {
                SvrlOptions::findings_only()
            } else {
                SvrlOptions::new()
            };
            report.to_svrl_with(&options)
        }
        #[cfg(feature = "serde")]
        Format::Json => format!(
            "{}\n",
            report
                .to_json()
                .expect("serializing a report to JSON cannot fail")
        ),
    }
}

fn write_output(path: Option<&str>, text: &str) -> Result<(), Exit> {
    match path {
        None => write_stdout(standard_output(), text),
        Some(path) => std::fs::write(path, text)
            .map_err(|e| Exit::new(EXIT_USAGE, format!("cannot write {path}: {e}"))),
    }
}

/// Standard output as a plain file, because `std::io::stdout` reports a write
/// to a descriptor that is not open for writing as a success.
#[cfg(unix)]
fn standard_output() -> std::io::Result<impl Write> {
    use std::os::fd::AsFd;
    std::io::stdout()
        .as_fd()
        .try_clone_to_owned()
        .map(std::fs::File::from)
}

/// Standard output. Only the standard library's handle writes Unicode to a
/// Windows console correctly.
#[cfg(not(unix))]
#[expect(
    clippy::unnecessary_wraps,
    reason = "the signature of the Unix version, which can fail"
)]
fn standard_output() -> std::io::Result<impl Write> {
    Ok(std::io::stdout())
}

fn write_stdout(writer: std::io::Result<impl Write>, text: &str) -> Result<(), Exit> {
    writer
        .and_then(|mut writer| writer.write_all(text.as_bytes()))
        .map_err(|e| Exit::new(EXIT_USAGE, format!("cannot write output: {e}")))
}

/// Renders lints for a person, one block each.
fn render_lints(lints: &[Lint]) -> String {
    if lints.is_empty() {
        return "no lints\n".to_string();
    }

    let mut out = String::new();
    for lint in lints {
        out.push_str(&format!("{:<24} {}\n", lint.kind.as_str(), lint.location));
        out.push_str(&format!("    {}\n", lint.message));
        if let Some(help) = &lint.help {
            // Wrap the help text, labelling the first line only so that the
            // continuation reads as one paragraph rather than a list.
            for (index, line) in wrap(help, 68).into_iter().enumerate() {
                let label = if index == 0 {
                    "    help: "
                } else {
                    "          "
                };
                out.push_str(&format!("{label}{line}\n"));
            }
        }
        out.push('\n');
    }
    out.push_str(&format!(
        "{} lint{}\n",
        lints.len(),
        if lints.len() == 1 { "" } else { "s" }
    ));
    out
}

/// Greedy word wrap, so help text does not run off the terminal.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        if !current.is_empty() && current.len() + 1 + word.len() > width {
            lines.push(std::mem::take(&mut current));
        }
        if !current.is_empty() {
            current.push(' ');
        }
        current.push_str(word);
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

fn render_phases(schema: &Schema) -> String {
    let phases: Vec<&str> = schema.phases().collect();
    if phases.is_empty() {
        return "This schema declares no phases; every pattern always runs.\n".to_string();
    }
    let mut out = String::from("Phases:\n");
    for phase in phases {
        let marker = if schema.default_phase() == Some(phase) {
            "  (default)"
        } else {
            ""
        };
        out.push_str(&format!("  {phase}{marker}\n"));
    }
    out.push_str("\nAlso accepted: #ALL, #DEFAULT\n");
    out
}

/// Renders the compiled schema, which is the fastest way to see what a schema
/// will actually do — including which rules compete inside a pattern.
fn explain(schema: &Schema) -> String {
    let mut out = String::new();
    if let Some(title) = schema.title() {
        out.push_str(&format!("{title}\n\n"));
    }
    out.push_str(&format!(
        "query binding: {}\n",
        schema
            .query_binding()
            .as_str()
            .unwrap_or("(default, XPath 1.0)")
    ));
    if matches!(schema.query_binding(), QueryBinding::Other(_)) {
        out.push_str("  warning: this binding is not implemented; expressions run as XPath 1.0\n");
    }
    let namespaces: Vec<String> = schema
        .namespaces()
        .iter()
        .map(|(prefix, uri)| format!("{prefix}={uri}"))
        .collect();
    if namespaces.is_empty() {
        out.push_str("namespaces: none declared\n");
    } else {
        out.push_str(&format!("namespaces: {}\n", namespaces.join(" ")));
    }
    out.push('\n');

    for pattern in schema.patterns() {
        let id = pattern.id.as_deref().unwrap_or("(unnamed)");
        out.push_str(&format!("pattern {id}\n"));
        if let Some(title) = &pattern.title {
            out.push_str(&format!("  {title}\n"));
        }
        for (index, rule) in pattern.rules.iter().enumerate() {
            out.push_str(&format!(
                "  rule {} context {}\n",
                index + 1,
                rule.context.as_deref().unwrap_or("(none)")
            ));
            if index > 0 {
                out.push_str("       (only fires on nodes no earlier rule claimed)\n");
            }
            for assertion in rule.assertions() {
                out.push_str(&format!(
                    "    {:<7} {}\n",
                    assertion.kind.as_str(),
                    assertion.test
                ));
            }
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn execute_requires_a_schema_even_without_clap() {
        let mut cli = Cli::try_parse_from(["schematron", "-s", "unused.sch", "input.xml"]).unwrap();
        cli.schema = None;
        assert_eq!(execute(&cli).unwrap_err().code, EXIT_USAGE);
    }

    struct FailingIo;

    enum TestIo {
        Bytes(&'static [u8]),
        Fail,
    }

    impl Read for TestIo {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            match self {
                Self::Bytes(slice) => slice.read(buffer),
                Self::Fail => Err(std::io::Error::other("expected read failure")),
            }
        }
    }

    impl Write for FailingIo {
        fn write(&mut self, _buffer: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("expected write failure"))
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn schema() -> Schema {
        Schema::from_str(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" defaultPhase="quick">
                 <phase id="quick"><active pattern="p"/></phase>
                 <pattern id="p">
                   <title>Quick checks</title>
                   <rule context="a"><assert test="b" flag="error">m</assert></rule>
                   <rule context="*"><assert test="true()">n</assert></rule>
                 </pattern>
               </schema>"#,
        )
        .unwrap()
    }

    #[test]
    fn explain_lists_patterns_rules_and_tests() {
        let text = explain(&schema());
        assert!(text.contains("pattern p"), "{text}");
        assert!(text.contains("context a"), "{text}");
        assert!(text.contains("assert  b"), "{text}");
    }

    #[test]
    fn explain_warns_that_later_rules_only_get_unclaimed_nodes() {
        let text = explain(&schema());
        assert!(text.contains("no earlier rule claimed"), "{text}");
    }

    #[test]
    fn explain_names_defaults_namespaces_titles_and_forced_bindings() {
        let default = Schema::from_str(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <title>Untyped checks</title>
                 <pattern><rule context="a"><assert test="true()">m</assert></rule></pattern>
               </schema>"#,
        )
        .unwrap();
        let text = explain(&default);
        assert!(text.starts_with("Untyped checks\n\n"), "{text}");
        assert!(text.contains("(default, XPath 1.0)"), "{text}");
        assert!(text.contains("namespaces: none declared"), "{text}");

        let document = Document::from_str(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="vendor-xpath">
                 <ns prefix="p" uri="urn:products"/>
                 <pattern><rule context="p:a"><assert test="true()">m</assert></rule></pattern>
               </schema>"#,
        )
        .unwrap();
        let options = SchemaOptions::new().with_allow_unknown_query_binding(true);
        let forced = Schema::from_document(&document, &options).unwrap();
        let text = explain(&forced);
        assert!(text.contains("query binding: vendor-xpath"), "{text}");
        assert!(
            text.contains("warning: this binding is not implemented"),
            "{text}"
        );
        assert!(text.contains("namespaces: p=urn:products"), "{text}");
    }

    #[test]
    fn flag_filtering_removes_other_findings() {
        let schema = Schema::from_str(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern><rule context="a">
                   <assert test="b" flag="error">e</assert>
                   <assert test="c" flag="warning">w</assert>
                 </rule></pattern>
               </schema>"#,
        )
        .unwrap();
        let document = Document::from_str("<a/>").unwrap();
        let mut report = schema.validate(&document).unwrap();
        assert_eq!(report.count_failures(), 2);
        retain_flags(&mut report, &["error".to_string()]);
        assert_eq!(report.count_failures(), 1);
    }

    #[test]
    fn renderers_wrapping_and_file_output_cover_cli_helpers() {
        let schema = schema();
        let document = Document::from_str("<a/>").unwrap();
        let report = schema.validate(&document).unwrap();
        let mut cli =
            Cli::try_parse_from(["schematron", "--schema", "rules.sch", "data.xml"]).unwrap();

        cli.format = Format::Svrl;
        assert!(render(&report, &cli, "data.xml").contains("schematron-output"));
        #[cfg(feature = "serde")]
        {
            cli.format = Format::Json;
            assert!(render(&report, &cli, "data.xml").contains("patterns"));
        }

        assert!(wrap("", 10).is_empty());
        assert_eq!(wrap("one two three", 7), ["one two", "three"]);

        let path =
            std::env::temp_dir().join(format!("schematron-cli-output-{}.txt", std::process::id()));
        assert!(write_output(path.to_str(), "result").is_ok());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "result");
        std::fs::remove_file(path).unwrap();
        assert!(write_output(Some("missing-parent/output.txt"), "result").is_err());
        assert!(read_document_stream(TestIo::Fail).is_err());
        assert!(read_document_stream(TestIo::Bytes(b"<a/>")).is_ok());
        assert!(read_document_stream(TestIo::Bytes(b"not xml")).is_err());
        assert!(write_stdout(Ok(FailingIo), "result").is_err());
        FailingIo.flush().unwrap();

        let without_help = Lint {
            kind: schematron_core::LintKind::ConstantTest,
            location: "pattern[1]".into(),
            message: "fixed".into(),
            help: None,
        };
        let with_help = Lint {
            kind: schematron_core::LintKind::ConstantTest,
            location: "pattern[2]".into(),
            message: "fixed".into(),
            help: Some(
                "A help sentence long enough to wrap cleanly across more than sixty-eight characters when formatted."
                    .into(),
            ),
        };
        assert!(render_lints(std::slice::from_ref(&without_help)).contains("1 lint\n"));
        assert!(render_lints(&[without_help, with_help]).contains("2 lints\n"));
    }

    #[test]
    fn run_covers_schema_only_batch_and_streaming_cli_modes() {
        let directory = std::env::temp_dir().join(format!(
            "schematron-cli-modes-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let schema_path = directory.join("rules.sch");
        let document_path = directory.join("data.xml");
        let output_path = directory.join("lints.txt");
        std::fs::write(
            &schema_path,
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" defaultPhase="quick">
                 <phase id="quick"><active pattern="p"/></phase>
                 <pattern id="p"><rule context="item"><assert test="@ok">missing</assert></rule></pattern>
               </schema>"#,
        )
        .unwrap();
        std::fs::write(&document_path, "<root><item ok='yes'/></root>").unwrap();
        let schema_arg = schema_path.to_str().unwrap();
        let document_arg = document_path.to_str().unwrap();

        for extra in ["--list-phases", "--explain", "--lint"] {
            let cli = Cli::try_parse_from([
                "schematron",
                "-s",
                schema_arg,
                extra,
                "--output",
                output_path.to_str().unwrap(),
            ])
            .unwrap();
            assert_eq!(execute(&cli).unwrap(), EXIT_VALID, "{extra}");
            let failing = Cli::try_parse_from([
                "schematron",
                "-s",
                schema_arg,
                extra,
                "--output",
                "missing-parent/out.txt",
            ])
            .unwrap();
            assert!(execute(&failing).is_err());
        }
        let cli = Cli::try_parse_from(["schematron", "-s", schema_arg, "--portability", "--quiet"])
            .unwrap();
        assert_eq!(execute(&cli).unwrap(), EXIT_VALID);

        for stream in [false, true] {
            let mut args = vec!["schematron", "-s", schema_arg, "--quiet"];
            if stream {
                args.push("--stream");
            }
            args.push(document_arg);
            let cli = Cli::try_parse_from(args).unwrap();
            assert_eq!(execute(&cli).unwrap(), EXIT_VALID);
        }

        let missing = directory.join("missing.xml");
        let cli = Cli::try_parse_from([
            "schematron",
            "-s",
            schema_arg,
            "--stream",
            missing.to_str().unwrap(),
        ])
        .unwrap();
        assert_eq!(execute(&cli).unwrap(), EXIT_DOCUMENT);

        let external_schema_path = directory.join("external.sch");
        std::fs::write(
            &external_schema_path,
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern documents="'absent.xml'"><rule context="item"><assert test="true()">m</assert></rule></pattern>
               </schema>"#,
        )
        .unwrap();
        let cli = Cli::try_parse_from([
            "schematron",
            "-s",
            external_schema_path.to_str().unwrap(),
            "--quiet",
            document_arg,
        ])
        .unwrap();
        assert_eq!(execute(&cli).unwrap(), EXIT_SCHEMA);

        let non_streaming = Schema::from_str(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern><rule context="item"><assert test="preceding::item">m</assert></rule></pattern>
               </schema>"#,
        )
        .unwrap();
        // `--stream` with this schema is refused before any document is read.
        assert!(non_streaming.streaming_eligible().is_err());
        assert!(matches!(
            validate_streaming_path(&non_streaming, document_arg, &ValidateOptions::new()),
            Err(Unchecked::Document(Exit {
                code: EXIT_SCHEMA,
                ..
            }))
        ));
        std::fs::remove_dir_all(directory).unwrap();
    }
}
