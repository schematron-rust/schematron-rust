//! The documentation audit.
//!
//! Documentation that does not work is worse than none, because the reader
//! trusts it. These tests machine-check the claims that would otherwise rot
//! silently:
//!
//! - every schema shown in `spec/*.md` and `README.md` compiles
//! - every example `.sch` file compiles
//! - every relative link resolves
//! - every crate and repository `spec/*/index.md` is reachable from its index
//! - the MSRV in the spec matches the one `Cargo.toml` enforces
//! - the XPath function list in the spec matches the engine's
//! - every runnable example is referenced from the documentation
//! - no documentation file exceeds its size budget
//! - every repository path a document names exists
//!
//! The principle throughout is **single source of truth**: a fact lives in
//! one place, and anywhere it is repeated, a test ties the copies together.
//! See `spec/index.md`.

use std::fs;
use std::path::{Path, PathBuf};

use schematron::Schema;

/// Every Markdown file that might contain a schema.
fn markdown_files() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = vec![root.join("README.md")];
    let mut specs = Vec::new();
    collect_markdown(&root.join("spec"), &mut specs);
    specs.sort();
    files.extend(specs);
    files
}

/// Pulls fenced ```xml blocks out of Markdown.
fn xml_blocks(source: &str) -> Vec<(usize, String)> {
    let mut blocks = Vec::new();
    let mut current: Option<(usize, Vec<&str>)> = None;

    for (index, line) in source.lines().enumerate() {
        let trimmed = line.trim();
        match &mut current {
            None => {
                if trimmed == "```xml" {
                    current = Some((index + 1, Vec::new()));
                }
            }
            Some((start, lines)) => {
                if trimmed == "```" {
                    blocks.push((*start, lines.join("\n")));
                    current = None;
                } else {
                    lines.push(line);
                }
            }
        }
    }
    blocks
}

/// Whether a block is a whole schema rather than a fragment.
///
/// Fragments — a lone `<pattern>`, a lone `<rule>` — are shown deliberately,
/// and cannot be compiled on their own.
fn is_whole_schema(block: &str) -> bool {
    let mut body = block.trim_start();

    // Skip an XML declaration and any leading comments, so that a schema
    // introduced by a comment still counts — and a bare fragment introduced
    // by one does not.
    if let Some(rest) = body.strip_prefix("<?xml") {
        body = rest
            .split_once("?>")
            .map_or(rest, |(_, tail)| tail)
            .trim_start();
    }
    while let Some(rest) = body.strip_prefix("<!--") {
        let Some((_, tail)) = rest.split_once("-->") else {
            return false;
        };
        body = tail.trim_start();
    }
    body.starts_with("<schema")
}

#[test]
fn every_documented_schema_compiles() {
    let mut checked = 0;
    let mut failures = Vec::new();

    for file in markdown_files() {
        let source = fs::read_to_string(&file).expect("markdown file should be readable");
        let name = file
            .strip_prefix(env!("CARGO_MANIFEST_DIR"))
            .unwrap_or(&file)
            .display()
            .to_string();

        for (line, block) in xml_blocks(&source) {
            if !is_whole_schema(&block) {
                continue;
            }
            checked += 1;
            if let Err(error) = Schema::from_str(&block) {
                failures.push(format!("{name}:{line}\n    {error}\n"));
            }
        }
    }

    assert!(checked > 0, "no documented schemas were found to check");
    assert!(
        failures.is_empty(),
        "{} of {checked} documented schemas do not compile:\n\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn the_example_schema_files_compile() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let mut checked = 0;

    for entry in fs::read_dir(&examples).expect("examples/ should exist") {
        let path = entry.expect("directory entry").path();
        if path.extension().is_some_and(|e| e == "sch") {
            Schema::from_path(&path)
                .unwrap_or_else(|e| panic!("{} does not compile: {e}", path.display()));
            checked += 1;
        }
    }

    assert!(checked > 0, "no example schemas were found");
}

#[test]
fn every_spec_document_is_linked_from_the_index() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let index = fs::read_to_string(root.join("spec/index.md")).expect("spec/index.md");

    for entry in fs::read_dir(root.join("spec")).expect("spec/ should exist") {
        let path = entry.expect("directory entry").path();
        if !path.is_dir() {
            continue;
        }
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        assert!(
            index.contains(&format!("({name}/index.md)")),
            "spec/{name}/index.md is not linked from spec/index.md"
        );
    }
}

#[test]
fn every_repository_spec_document_is_linked_from_the_index() {
    let crate_root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let Some(repository_root) = crate_root.parent() else {
        return;
    };
    let specification = repository_root.join("spec");
    let index_path = specification.join("index.md");

    // A published crate archive deliberately contains only schematron/.
    // Repository governance is enforceable only in the monorepo checkout.
    if !index_path.is_file() {
        return;
    }
    let index =
        fs::read_to_string(&index_path).expect("repository spec/index.md should be readable");

    let mut documents: Vec<PathBuf> = fs::read_dir(&specification)
        .expect("repository spec/ should be readable")
        .filter_map(std::result::Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    documents.sort();

    for path in documents {
        let name = path.file_name().unwrap().to_string_lossy();
        assert!(
            path.join("index.md").is_file(),
            "repository spec/{name}/ must contain index.md"
        );
        assert!(
            index.contains(&format!("({name}/index.md)")),
            "repository spec/{name}/index.md is not linked from spec/index.md"
        );
    }
}

#[test]
fn repository_governance_and_license_files_are_present() {
    let crate_root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let Some(repository_root) = crate_root.parent() else {
        return;
    };
    if !repository_root.join("spec/index.md").is_file() {
        return;
    }

    for name in ["LICENSE.md", "SECURITY.md", "MAINTAINERS.md"] {
        assert!(
            repository_root.join(name).is_file(),
            "the monorepo must contain {name}"
        );
    }
    for name in [
        "mit",
        "apache-2.0",
        "bsd-3-clause",
        "gpl-2.0-only",
        "gpl-3.0-only",
        "ogl-uk-3.0",
        "cc-by-sa-4.0",
    ] {
        assert!(
            crate_root
                .join("LICENSES")
                .join(name)
                .join("index.md")
                .is_file(),
            "the crate must ship LICENSES/{name}/index.md"
        );
    }
}

/// Reads a string key out of `Cargo.toml`.
fn declared_manifest_value(key: &str) -> String {
    let manifest = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"))
        .expect("Cargo.toml should be readable");
    manifest
        .lines()
        .find_map(|line| {
            let rest = line.trim().strip_prefix(key)?;
            let value = rest.split_once('=')?.1;
            // Take what is inside the quotes, ignoring any trailing comment.
            let value = value.split('"').nth(1)?;
            Some(value.to_string())
        })
        .unwrap_or_else(|| panic!("Cargo.toml should declare {key}"))
}

/// The declared crate version, read out of `Cargo.toml`.
fn declared_version() -> String {
    declared_manifest_value("version")
}

/// The declared MSRV, read out of `Cargo.toml`.
fn declared_msrv() -> String {
    declared_manifest_value("rust-version")
}

#[test]
fn agent_skills_agree_with_cargo_toml() {
    let crate_root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let Some(repository_root) = crate_root.parent() else {
        return;
    };
    if !repository_root.join("spec/index.md").is_file() {
        return;
    }

    let version = declared_version();
    let msrv = declared_msrv();

    let user_skill = fs::read_to_string(repository_root.join("schematron-skill/SKILL.md"))
        .expect("schematron-skill/SKILL.md should be readable");
    assert!(
        user_skill.contains(&format!("(version {version}; MSRV {msrv})")),
        "schematron-skill/SKILL.md should name version {version} and MSRV {msrv}"
    );

    let maintainer_skill =
        fs::read_to_string(repository_root.join("schematron-rust-maintainer-skill/SKILL.md"))
            .expect("schematron-rust-maintainer-skill/SKILL.md should be readable");
    assert!(
        maintainer_skill.contains(&format!("(currently `{version}`, MSRV {msrv},")),
        "schematron-rust-maintainer-skill/SKILL.md should name version {version} and MSRV {msrv}"
    );
    assert!(
        maintainer_skill.contains(&format!("the MSRV boundary, Rust {msrv}\n")),
        "schematron-rust-maintainer-skill/SKILL.md does not give {msrv} as the MSRV boundary"
    );
}

#[test]
fn crate_wide_allowed_lints_in_conventions_match_cargo_toml() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let manifest = fs::read_to_string(root.join("../schematron-core/Cargo.toml"))
        .expect("schematron-core/Cargo.toml");
    let conventions =
        fs::read_to_string(root.join("agents/conventions.md")).expect("agents/conventions.md");

    let mut in_clippy = false;
    let mut allowed = Vec::new();
    for line in manifest.lines().map(str::trim) {
        if line.starts_with('[') {
            in_clippy = line == "[lints.clippy]";
        } else if in_clippy && !line.starts_with('#') {
            if let Some((lint, value)) = line.split_once('=') {
                if value.contains("\"allow\"") {
                    allowed.push(lint.trim().to_string());
                }
            }
        }
    }
    assert!(!allowed.is_empty(), "expected clippy allows in Cargo.toml");
    for lint in allowed {
        let wanted = format!("`{lint}`");
        assert!(
            conventions.contains(&wanted),
            "agents/conventions.md does not list crate-wide allowed lint {wanted}"
        );
    }
}

#[test]
fn the_msrv_spec_agrees_with_cargo_toml() {
    // The MSRV policy is only worth anything if the number in the spec and the
    // number the toolchain actually enforces are the same one. Keeping them in
    // sync by hand is exactly the kind of bookkeeping that rots quietly.
    let msrv = declared_msrv();
    let spec = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("spec/rust-msrv-n-minus-2/index.md"),
    )
    .expect("spec/rust-msrv-n-minus-2/index.md should exist");

    assert!(
        spec.contains(&format!("rust-version = \"{msrv}\"")),
        "spec/rust-msrv-n-minus-2/index.md does not show rust-version = {msrv:?}, \
         which is what Cargo.toml declares"
    );
    assert!(
        spec.contains(&format!("**{msrv}**")),
        "spec/rust-msrv-n-minus-2/index.md does not name {msrv:?} as the current MSRV \
         in its value table"
    );
    assert!(
        spec.contains(&format!("cargo +{msrv} test")),
        "spec/rust-msrv-n-minus-2/index.md does not show how to verify {msrv:?}"
    );

    // The same command must be the one the testing spec tells people to run.
    let testing =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("spec/testing/index.md"))
            .expect("spec/testing/index.md should exist");
    assert!(
        testing.contains(&format!("cargo +{msrv} test")),
        "spec/testing/index.md does not list the MSRV check for {msrv:?}"
    );
}

#[test]
fn every_documented_toolchain_pin_is_the_declared_msrv() {
    // The MSRV appears in several documents, because a reader of any one of
    // them needs the command in front of them. Cargo.toml is the single
    // source; this ties every copy back to it, so a bump cannot leave a stale
    // `cargo +1.xx` behind in a file nobody thought to update.
    let msrv = declared_msrv();
    let mut stale = Vec::new();

    for file in documentation_files() {
        let source = fs::read_to_string(&file).expect("documentation should be readable");
        for (index, line) in source.lines().enumerate() {
            // Find `cargo +<version>`, or the words that describe the MSRV
            // script, and check the version, ignoring `+nightly` and
            // `+stable`, which are not pins.
            for marker in ["cargo +", "MSRV boundary, Rust "] {
                for after in line.split(marker).skip(1) {
                    let end = after
                        .find(|c: char| !c.is_ascii_digit() && c != '.')
                        .unwrap_or(after.len());
                    let version = &after[..end];
                    if !version.is_empty() && version != msrv {
                        stale.push(format!(
                            "{}:{}: pins {version}, but Cargo.toml declares {msrv}",
                            file.display(),
                            index + 1
                        ));
                    }
                }
            }
        }
    }

    assert!(
        stale.is_empty(),
        "stale toolchain pin(s) in documentation:\n  {}",
        stale.join("\n  ")
    );
}

/// The size budget for any single documentation file.
///
/// Agent instruction files are read into a model's context on every session,
/// so an oversized one is a tax paid repeatedly. The budget applies to the
/// human-facing documentation too, on the theory that a file nobody can
/// finish reading is a file nobody reads.
const MAX_DOC_BYTES: u64 = 40_000;

/// Every Markdown file in the repository that counts as documentation.
fn documentation_files() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();

    for name in ["README.md", "index.md", "AGENTS.md", "CLAUDE.md"] {
        let path = root.join(name);
        if path.exists() {
            files.push(path);
        }
    }
    for directory in ["spec", "agents"] {
        let directory = root.join(directory);
        if !directory.is_dir() {
            continue;
        }
        let mut found = Vec::new();
        collect_markdown(&directory, &mut found);
        found.sort();
        files.extend(found);
    }
    files
}

/// Every `.md` file under `directory`, recursively.
///
/// Spec documents live one level down as `<name>/index.md`, so a flat scan
/// would silently exclude all of them from the checks below — the worst kind
/// of failure for tests whose whole job is to catch rot.
fn collect_markdown(directory: &Path, found: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(directory).expect("documentation directory should be readable");
    for entry in entries.filter_map(std::result::Result::ok) {
        let path = entry.path();
        if path.is_dir() {
            collect_markdown(&path, found);
        } else if path.extension().is_some_and(|e| e == "md") {
            found.push(path);
        }
    }
}

/// Extracts `[text](target)` links, skipping absolute URLs and anchors.
fn relative_links(source: &str) -> Vec<String> {
    let mut links = Vec::new();
    let mut rest = source;
    while let Some(start) = rest.find("](") {
        let after = &rest[start + 2..];
        let Some(end) = after.find(')') else { break };
        let target = &after[..end];
        if !target.starts_with("http") && !target.starts_with('#') && !target.contains(' ') {
            links.push(target.to_string());
        }
        rest = &after[end..];
    }
    links
}

#[test]
fn every_relative_link_resolves() {
    let mut broken = Vec::new();

    for file in documentation_files() {
        let source = fs::read_to_string(&file).expect("documentation should be readable");
        let directory = file.parent().expect("a file has a parent directory");

        for link in relative_links(&source) {
            // Strip any `#anchor` before checking the path itself.
            let path = link.split('#').next().unwrap_or(&link);
            if path.is_empty() {
                continue;
            }
            if !directory.join(path).exists() {
                broken.push(format!("{}: {link}", file.display()));
            }
        }
    }

    assert!(
        broken.is_empty(),
        "{} broken link(s):\n  {}",
        broken.len(),
        broken.join("\n  ")
    );
}

#[test]
fn documentation_files_are_within_the_size_budget() {
    let mut oversized = Vec::new();

    for file in documentation_files() {
        let bytes = fs::metadata(&file)
            .expect("documentation should be readable")
            .len();
        if bytes > MAX_DOC_BYTES {
            oversized.push(format!(
                "{}: {bytes} bytes, over the {MAX_DOC_BYTES} budget",
                file.display()
            ));
        }
    }

    assert!(
        oversized.is_empty(),
        "{} file(s) over budget — split them:\n  {}",
        oversized.len(),
        oversized.join("\n  ")
    );
}

#[test]
fn the_xpath_function_list_in_the_spec_matches_the_engine() {
    // The engine is the source of truth; the spec must not drift from it.
    let spec =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("spec/xpath/index.md"))
            .expect("spec/xpath/index.md should exist");

    for function in schematron::xpath::function_names() {
        // Either spelling counts: the core functions are listed bare, while
        // `current()` is documented with parentheses in its own table.
        let bare = format!("`{function}`");
        let called = format!("`{function}(");
        assert!(
            spec.contains(&bare) || spec.contains(&called),
            "spec/xpath/index.md does not mention the `{function}` function"
        );
    }
}

#[test]
fn the_xpath_two_function_list_in_the_spec_matches_the_engine() {
    let spec =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("spec/xpath2/index.md"))
            .expect("spec/xpath2/index.md should exist");

    for function in schematron::xpath::function_names_v2() {
        let bare = format!("`{function}`");
        let called = format!("`{function}(");
        assert!(
            spec.contains(&bare) || spec.contains(&called),
            "spec/xpath2/index.md does not document the `{function}` function"
        );
    }
}

#[test]
fn the_xpath_three_function_list_in_the_spec_matches_the_engine() {
    let spec =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("spec/xpath3/index.md"))
            .expect("spec/xpath3/index.md should exist");

    for function in schematron::xpath::function_names_v3() {
        let bare = format!("`{function}`");
        let called = format!("`{function}(");
        assert!(
            spec.contains(&bare) || spec.contains(&called),
            "spec/xpath3/index.md does not document the `{function}` function"
        );
    }
}

#[test]
fn the_lint_table_in_the_spec_matches_the_linter() {
    // Every lint must be documented, and every documented lint must exist.
    // A lint nobody can look up is a lint nobody acts on.
    let spec =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("spec/linting/index.md"))
            .expect("spec/linting/index.md should exist");

    // The kind names as the source spells them, taken from the source rather
    // than from a list here, so the two cannot drift.
    let source = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../schematron-core/src/lint.rs"),
    )
    .expect("schematron-core/src/lint.rs should exist");

    // Any match arm mapping a variant to its string, however rustfmt has
    // wrapped it: a long variant name puts the string on the next line, and
    // matching only the one-line form reports the lint as missing when it is
    // merely formatted differently.
    let mut kinds = Vec::new();
    for line in source.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("LintKind::") else {
            continue;
        };
        if !line.contains("=>") {
            continue;
        }
        let name: String = rest
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        if !name.is_empty() {
            kinds.push(name);
        }
    }
    assert!(!kinds.is_empty(), "no LintKind variants were found");

    let documented: Vec<String> = spec
        .lines()
        .filter_map(|line| line.strip_prefix("| `"))
        .filter_map(|rest| rest.split('`').next())
        .map(ToString::to_string)
        .collect();

    for kind in &kinds {
        assert!(
            documented.contains(kind),
            "spec/linting/index.md does not document the {kind} lint"
        );
    }
    for name in &documented {
        // The table also lists non-lint rows elsewhere in the file; only
        // check rows that look like a variant name.
        if !name.chars().next().is_some_and(char::is_uppercase) {
            continue;
        }
        assert!(
            kinds.contains(name),
            "spec/linting/index.md documents a {name} lint, which does not exist"
        );
    }
}

#[test]
fn every_runnable_example_is_referenced_from_the_documentation() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let readme = fs::read_to_string(root.join("README.md")).expect("README.md");
    let tutorial =
        fs::read_to_string(root.join("spec/tutorial/index.md")).expect("spec/tutorial/index.md");
    let both = format!("{readme}{tutorial}");

    let mut unreferenced = Vec::new();
    for entry in fs::read_dir(root.join("examples")).expect("examples/ should exist") {
        let path = entry.expect("directory entry").path();
        if path.extension().is_none_or(|e| e != "rs") {
            continue;
        }
        let stem = path.file_stem().unwrap().to_string_lossy().to_string();
        if !both.contains(&stem) {
            unreferenced.push(stem);
        }
    }

    assert!(
        unreferenced.is_empty(),
        "example(s) not referenced from README.md or spec/tutorial/index.md: {}",
        unreferenced.join(", ")
    );
}

#[test]
fn directories_are_lowercase() {
    // spec/agents-directory-name-is-lowercase/index.md. The check is worth having
    // because macOS and Windows filesystems are case-insensitive: a directory
    // that regressed to `AGENTS/` would work on the machine that made the
    // change and fail only on Linux, in CI, later.
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut offenders = Vec::new();

    for entry in fs::read_dir(root).expect("the repository root should be readable") {
        let path = entry.expect("directory entry").path();
        if !path.is_dir() {
            continue;
        }
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        // Skip build output and version control, which are not ours to name.
        // `LICENSES` is the fixed, uppercase license-text layout shared by every repository.
        if name.starts_with('.') || name == "target" || name == "LICENSES" {
            continue;
        }
        if name != name.to_lowercase() {
            offenders.push(name);
        }
    }

    assert!(
        offenders.is_empty(),
        "directory names must be lowercase; see spec/agents-directory-name-is-lowercase/index.md: {}",
        offenders.join(", ")
    );
}

#[test]
fn the_agents_directory_is_lowercase() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    assert!(
        root.join("agents").is_dir(),
        "the agent documentation directory must be `agents/`, lowercase"
    );

    // On a case-insensitive filesystem `agents` and `AGENTS` are the same
    // directory, so existence proves nothing about the recorded case. Read
    // the parent listing instead, which preserves it.
    let recorded = fs::read_dir(root)
        .expect("the repository root should be readable")
        .filter_map(std::result::Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().to_string())
        .find(|name| name.eq_ignore_ascii_case("agents"));

    assert_eq!(
        recorded.as_deref(),
        Some("agents"),
        "the agent documentation directory is recorded with the wrong case"
    );
}

#[test]
fn every_agent_document_is_reachable() {
    // A document nobody links to is a document nobody reads, and it rots
    // faster than the ones that are read. Everything under agents/ must be
    // reachable from AGENTS.md or from the repository index.
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let directory = root.join("agents");
    if !directory.is_dir() {
        return;
    }

    let entry_points = format!(
        "{}{}",
        fs::read_to_string(root.join("AGENTS.md")).unwrap_or_default(),
        fs::read_to_string(root.join("index.md")).unwrap_or_default()
    );

    let mut orphans = Vec::new();
    for entry in fs::read_dir(&directory).expect("agents/ should be readable") {
        let path = entry.expect("directory entry").path();
        if path.extension().is_none_or(|e| e != "md") {
            continue;
        }
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if !entry_points.contains(&format!("agents/{name}")) {
            orphans.push(name);
        }
    }

    assert!(
        orphans.is_empty(),
        "agents/ document(s) not linked from AGENTS.md or index.md: {}",
        orphans.join(", ")
    );
}

#[test]
fn documentation_does_not_hard_code_volatile_counts() {
    // A test count or a line count written into prose is stale within a day,
    // and a stale number is worse than no number because it is quietly
    // trusted. This caught a real one: the MSRV spec claimed "290 tests
    // passing" after the suite had grown to 297.
    //
    // Reference the command that produces the number instead.
    let pattern = regex_lite_tests_count();
    let mut offenders = Vec::new();

    for file in documentation_files() {
        let source = fs::read_to_string(&file).expect("documentation should be readable");
        for (index, line) in source.lines().enumerate() {
            if pattern(line) {
                offenders.push(format!("{}:{}: {}", file.display(), index + 1, line.trim()));
            }
        }
    }

    assert!(
        offenders.is_empty(),
        "documentation hard-codes a test count; reference the command instead:\n  {}",
        offenders.join("\n  ")
    );
}

/// Matches prose that hard-codes a count of tests, without pulling in a regex
/// dependency for one check.
fn regex_lite_tests_count() -> impl Fn(&str) -> bool {
    |line: &str| {
        let lower = line.to_lowercase();
        for marker in [" tests", " tests.", " tests,", " tests:", " tests passing"] {
            let Some(position) = lower.find(marker) else {
                continue;
            };
            // Look at the token immediately before "tests".
            let before = lower[..position].trim_end();
            let token = before
                .rsplit(|c: char| c.is_whitespace())
                .next()
                .unwrap_or("");
            let digits = token.trim_start_matches(|c: char| !c.is_ascii_digit());
            if digits.len() >= 2 && digits.chars().all(|c| c.is_ascii_digit()) {
                return true;
            }
        }
        false
    }
}

/// `autotests` is off, so a test file without a `mod` line in `main.rs` would
/// compile nowhere and pass by never running.
#[test]
fn every_integration_test_file_is_a_module() {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let main = fs::read_to_string(tests.join("main.rs")).unwrap();
    for entry in fs::read_dir(&tests).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|extension| extension == "rs") {
            let name = path.file_stem().unwrap().to_str().unwrap();
            assert!(
                name == "main" || main.lines().any(|line| line == format!("mod {name};")),
                "tests/{name}.rs is not a module of tests/main.rs"
            );
        }
    }
}

/// Cryptographic, TLS and token packages worth a row in the inventory.
const CRYPTO_CRATES: &[&str] = &[
    "aes",
    "aes-gcm",
    "argon2",
    "aws-lc-rs",
    "aws-lc-sys",
    "bcrypt",
    "blake3",
    "boring",
    "chacha20poly1305",
    "curve25519-dalek",
    "ecdsa",
    "ed25519-dalek",
    "hmac",
    "jsonwebtoken",
    "libcrux-ml-dsa",
    "libcrux-ml-kem",
    "libssh2-sys",
    "md-5",
    "ml-dsa",
    "ml-kem",
    "native-tls",
    "openssl",
    "openssl-sys",
    "oqs",
    "p256",
    "pqcrypto",
    "quinn",
    "reqwest",
    "ring",
    "rsa",
    "russh",
    "rustls",
    "scrypt",
    "sha1",
    "sha2",
    "sqlx",
    "ureq",
    "x25519-dalek",
];
const CRYPTO_NPM: &[&str] = &[
    "@noble/ciphers",
    "@noble/curves",
    "@noble/hashes",
    "@noble/post-quantum",
    "bcrypt",
    "crypto-js",
    "elliptic",
    "jose",
    "jsonwebtoken",
    "jsrsasign",
    "node-forge",
    "tweetnacl",
];

/// Names declared in the dependency tables of a `Cargo.toml`.
fn declared_in_manifest(manifest: &str) -> Vec<String> {
    let mut inside = false;
    let mut names = Vec::new();
    for line in manifest.lines() {
        if line.starts_with('[') {
            inside = line.ends_with("dependencies]");
        } else if inside && !line.starts_with('#') {
            if let Some((name, _)) = line.split_once('=') {
                names.push(name.trim().to_string());
            }
        }
    }
    names
}

/// Names declared in the dependency objects of a `package.json`.
fn declared_in_package_json(package: &str) -> Vec<String> {
    let mut inside = false;
    let mut names = Vec::new();
    for line in package.lines().map(str::trim) {
        if line.ends_with('{') {
            inside = line.to_ascii_lowercase().contains("dependencies\"");
        } else if line.starts_with('}') {
            inside = false;
        } else if inside {
            if let Some(name) = line.split('"').nth(1) {
                names.push(name.to_string());
            }
        }
    }
    names
}

#[test]
fn the_cryptography_inventory_names_every_dependency_it_must() {
    let crate_root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let Some(repository_root) = crate_root.parent() else {
        return;
    };
    // A published crate archive has no repository governance files.
    if !repository_root.join("spec/index.md").is_file() {
        return;
    }
    let read = |path: &str| {
        fs::read_to_string(repository_root.join(path))
            .unwrap_or_else(|error| panic!("{path}: {error}"))
    };
    let inventory = read("spec/post-quantum-cryptography/inventory.md");

    let mut required = Vec::new();
    for manifest in [
        "schematron/Cargo.toml",
        "schematron-core/Cargo.toml",
        "schematron-core/fuzz/Cargo.toml",
        "schematron-cli/Cargo.toml",
        "schematron-fake/Cargo.toml",
    ] {
        required.extend(declared_in_manifest(&read(manifest)));
    }
    required.extend(declared_in_package_json(&read(
        "schematron-rust.github.io/package.json",
    )));
    assert!(
        required.iter().any(|name| name == "quick-xml")
            && required.iter().any(|name| name == "vite"),
        "the manifest readers found too little: {required:?}"
    );

    for lock in ["Cargo.lock", "schematron-core/fuzz/Cargo.lock"] {
        let lock = read(lock).replace('\r', "");
        for name in CRYPTO_CRATES {
            if lock.contains(&format!("\nname = \"{name}\"\n")) {
                required.push((*name).to_string());
            }
        }
    }
    let lock = read("schematron-rust.github.io/pnpm-lock.yaml");
    for name in CRYPTO_NPM {
        if lock.lines().any(|line| {
            let key = line.trim_start().trim_start_matches('\'');
            key.strip_prefix(name)
                .is_some_and(|rest| rest.starts_with('@'))
        }) {
            required.push((*name).to_string());
        }
    }

    // Only a table row counts: prose that mentions a package, such as the
    // sentence about what is banned, is not an inventory entry.
    let rows: Vec<&str> = inventory
        .lines()
        .filter(|line| line.starts_with('|'))
        .collect();
    for name in required {
        let wanted = format!("`{name}`");
        assert!(
            rows.iter().any(|row| row.contains(&wanted)),
            "{wanted} has no table row in spec/post-quantum-cryptography/inventory.md"
        );
    }
}

#[test]
fn workflow_actions_are_pinned_to_full_commits() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    if !root.join("spec/index.md").is_file() {
        return; // Published crate archives omit the workflows.
    }
    let mut pinned: std::collections::HashMap<String, (String, PathBuf)> =
        std::collections::HashMap::new();
    for directory in [
        ".github/workflows",
        "schematron-rust.github.io/.github/workflows",
    ] {
        for entry in fs::read_dir(root.join(directory)).unwrap() {
            let path = entry.unwrap().path();
            if !matches!(
                path.extension().and_then(|ext| ext.to_str()),
                Some("yml" | "yaml")
            ) {
                continue;
            }
            let workflow = fs::read_to_string(&path).unwrap();
            for line in workflow.lines() {
                let Some(value) = line.trim().trim_start_matches("- ").strip_prefix("uses:") else {
                    continue;
                };
                let (action_ref, comment) = value
                    .split_once('#')
                    .map_or((value, None), |(before, after)| {
                        (before, Some(after.trim()))
                    });
                let action = action_ref.trim().trim_matches(['\'', '"']);
                if action.starts_with("./") {
                    continue;
                }
                let Some((name, sha)) = action.rsplit_once('@') else {
                    panic!("{} contains an unpinned action: {action}", path.display());
                };
                assert!(
                    sha.len() == 40 && sha.bytes().all(|byte| byte.is_ascii_hexdigit()),
                    "{} contains an unpinned action: {action}",
                    path.display()
                );
                assert!(
                    comment.is_some_and(|tag| !tag.is_empty()),
                    "{} pins {action} without a # version comment",
                    path.display()
                );
                if let Some((previous_sha, previous_path)) = pinned.get(name) {
                    assert_eq!(
                        previous_sha,
                        sha,
                        "action `{name}` pin differs between {} and {}",
                        previous_path.display(),
                        path.display()
                    );
                } else {
                    pinned.insert(name.to_string(), (sha.to_string(), path.clone()));
                }
            }
        }
    }
}

/// Splitting the crate left documents naming files at their old paths, which no
/// link check sees. `tasks.md`, `NEWS.md` and the audits describe the past.
#[test]
fn every_repository_path_a_document_names_exists() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    if !root.join("spec/index.md").is_file() {
        return; // Published crate archives hold one crate.
    }
    let mut files = documentation_files();
    for name in [
        "AGENTS.md",
        "AI_STATEMENT.md",
        "CONTRIBUTING.md",
        "README.md",
    ] {
        files.push(root.join(name));
    }
    for name in [
        "spec",
        "schematron-skill",
        "schematron-rust-maintainer-skill",
    ] {
        collect_markdown(&root.join(name), &mut files);
    }
    let mut missing = Vec::new();
    for file in files {
        let source = fs::read_to_string(&file).expect("documentation should be readable");
        for (index, line) in source.lines().enumerate() {
            for path in line.split('`').skip(1).step_by(2) {
                let in_repository = [
                    "schematron/",
                    "schematron-core/",
                    "schematron-cli/",
                    "schematron-fake/",
                    "bin/",
                ]
                .iter()
                .any(|top| path.starts_with(top));
                // The first word is the path, as in `bin/ci-local --fast`.
                let path = path.split([' ', '#']).next().unwrap_or(path);
                let path = path.split("::").next().unwrap_or(path);
                if in_repository && !path.contains(['*', '{', '<']) && !root.join(path).exists() {
                    missing.push(format!("{}:{}: {path}", file.display(), index + 1));
                }
            }
        }
    }
    assert!(
        missing.is_empty(),
        "document(s) naming a path that does not exist:\n  {}",
        missing.join("\n  ")
    );
}

/// The crates are released together, and each names the others by path and
/// version, so their versions and minimum Rust must not drift apart.
#[test]
fn every_crate_has_the_same_version_and_msrv() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    if !root.join("spec/index.md").is_file() {
        return; // Published crate archives hold one crate.
    }
    let version = format!("version = \"{}\"", declared_version());
    let msrv = format!("rust-version = \"{}\"", declared_msrv());
    for name in ["schematron-core", "schematron-fake", "schematron-cli"] {
        let manifest = fs::read_to_string(root.join(name).join("Cargo.toml")).unwrap();
        for wanted in [&version, &msrv] {
            assert!(
                manifest
                    .lines()
                    .any(|line| line.starts_with(wanted.as_str())),
                "{name}/Cargo.toml should declare {wanted}"
            );
        }
    }
}

#[test]
fn streaming_table_lists_the_functions_refused_by_the_compiler() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    if !root.join("spec/index.md").is_file() {
        return; // The published wrapper omits the compiler source.
    }
    let source = fs::read_to_string(root.join("schematron-core/src/schema/compile.rs")).unwrap();
    let functions = source
        .split_once("const UNSAFE_FUNCTIONS:")
        .unwrap()
        .1
        .split_once("= [")
        .unwrap()
        .1
        .split_once("];")
        .unwrap()
        .0;
    let spec = fs::read_to_string(root.join("schematron/spec/streaming/index.md")).unwrap();
    let table = spec
        .split_once("| Disqualifies streaming |")
        .unwrap()
        .1
        .split_once("\n\n")
        .unwrap()
        .0;
    let names: Vec<_> = functions.split('"').skip(1).step_by(2).collect();
    assert!(!names.is_empty());
    for name in names {
        assert!(
            table
                .lines()
                .filter_map(|row| row.split('|').nth(1))
                .any(|cell| cell.contains(&format!("`{name}()`"))),
            "streaming eligibility table omits {name}()"
        );
    }
}

#[test]
fn containerfile_and_podman_spec_follow_supply_chain_policy() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    if !root.join("spec/index.md").is_file() {
        return; // Published crate archives hold one crate.
    }
    let read = |path: &str| {
        fs::read_to_string(root.join(path)).unwrap_or_else(|error| panic!("{path}: {error}"))
    };
    for path in [
        "Containerfile",
        ".containerignore",
        "bin/container",
        "spec/containerization-with-podman/index.md",
        "spec/containerization-with-podman/inventory.md",
        "spec/containerization-with-podman/exceptions.json",
    ] {
        assert!(root.join(path).is_file(), "missing {path}");
    }

    let containerfile = read("Containerfile");
    let inventory = read("spec/containerization-with-podman/inventory.md");
    let toolchain = read("rust-toolchain.toml");
    let channel = toolchain
        .lines()
        .find_map(|line| {
            line.trim()
                .strip_prefix("channel = \"")
                .and_then(|rest| rest.strip_suffix('"'))
        })
        .expect("rust-toolchain.toml must declare channel");

    assert!(
        containerfile.contains(&format!("ARG RUST_VERSION={channel}")),
        "Containerfile ARG RUST_VERSION must match rust-toolchain.toml channel {channel}"
    );
    assert!(
        containerfile.contains("FROM scratch"),
        "Containerfile must use FROM scratch for the runtime stage"
    );
    assert!(
        containerfile.contains("USER 65532:65532"),
        "Containerfile must run as non-root UID:GID 65532:65532"
    );
    assert!(
        containerfile.contains("ENTRYPOINT [\"/usr/bin/schematron\"]"),
        "Containerfile must use executable-form ENTRYPOINT"
    );

    let mut checked_digests = 0;
    for raw_line in containerfile.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        for forbidden in ["docker.io", "gcr.io", "pkg.dev"] {
            assert!(
                !line.contains(forbidden),
                "Containerfile references forbidden host {forbidden}: {line}"
            );
        }
        if let Some((_, digest)) = line.split_once("@sha256:") {
            let hex: String = digest.chars().take_while(char::is_ascii_hexdigit).collect();
            assert_eq!(
                hex.len(),
                64,
                "Containerfile contains malformed sha256 digest: {line}"
            );
            assert!(
                inventory.contains(&format!("sha256:{hex}")),
                "inventory.md does not record Containerfile digest sha256:{hex}"
            );
            checked_digests += 1;
        }
    }
    assert!(
        checked_digests > 0,
        "Containerfile must pin at least one image by @sha256 digest"
    );

    let container_script = read("bin/container");
    let mut checked_script_digests = 0;
    for raw_line in container_script.lines() {
        let line = raw_line.trim();
        if line.starts_with('#') {
            continue;
        }
        if let Some((_, digest)) = line.split_once("@sha256:") {
            let hex: String = digest.chars().take_while(char::is_ascii_hexdigit).collect();
            if hex.len() == 64 {
                assert!(
                    inventory.contains(&format!("sha256:{hex}")),
                    "inventory.md does not record bin/container digest sha256:{hex}"
                );
                checked_script_digests += 1;
            }
        }
    }
    assert!(
        checked_script_digests >= 2,
        "bin/container must pin Trivy and zot images by @sha256 digest"
    );
}

/// The blocks a reader can paste: fenced blocks in Markdown, and the code
/// blocks of the website's pages.
fn command_blocks(path: &Path) -> Vec<String> {
    let source = fs::read_to_string(path).expect("documentation should be readable");
    if path.extension().is_some_and(|e| e == "svelte") {
        source
            .split("{`")
            .skip(1)
            .filter_map(|rest| rest.split_once("`}"))
            .map(|(block, _)| block.to_string())
            .collect()
    } else {
        source
            .split("\n```")
            .skip(1)
            .step_by(2)
            .map(str::to_string)
            .collect()
    }
}

fn collect_pages(directory: &Path, found: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(directory).expect("the website's routes should be readable");
    for path in entries.filter_map(|entry| entry.ok().map(|e| e.path())) {
        if path.is_dir() {
            collect_pages(&path, found);
        } else if path.extension().is_some_and(|e| e == "svelte") {
            found.push(path);
        }
    }
}

/// A script that is not where the reader stands fails, and the `cargo test`
/// after it then runs no test at all and exits 0. So a published block that
/// runs a test script must `cd`, from the repository root, to where it is.
#[test]
fn published_test_commands_run_where_their_scripts_are() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    if !root.join("spec/index.md").is_file() {
        return; // Published crate archives hold one crate.
    }
    let mut files = vec![
        root.join("README.md"),
        root.join("schematron/README.md"),
        root.join("schematron-cli/README.md"),
    ];
    collect_pages(
        &root.join("schematron-rust.github.io/src/routes"),
        &mut files,
    );

    let mut checked = 0;
    let mut wrong = Vec::new();
    for file in files {
        for block in command_blocks(&file) {
            let mut directory = root.to_path_buf();
            for line in block.lines().map(str::trim) {
                if let Some(rest) = line.strip_prefix("cd ") {
                    // The first word; a comment may follow it.
                    directory.push(rest.split_whitespace().next().unwrap_or_default());
                } else if let Some(rest) = line.strip_prefix("sh tests/") {
                    checked += 1;
                    let script = rest.split_whitespace().next().unwrap_or_default();
                    if !directory.join("tests").join(script).is_file() {
                        wrong.push(format!("{}: {line}", file.display()));
                    }
                }
            }
        }
    }
    assert!(checked > 0, "found no published test command to check");
    assert!(
        wrong.is_empty(),
        "command(s) without a `cd` to where the script is:\n  {}",
        wrong.join("\n  ")
    );
}

/// A check that no workflow runs reports nothing when it starts to fail.
#[test]
fn workflows_run_the_repository_checks() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    if !root.join("spec/index.md").is_file() {
        return; // Published crate archives hold one crate.
    }
    for (workflow, command) in [
        // The container and packaging script tests.
        ("ci.yml", "run: sh ../bin/test-ci-local --no-cargo"),
        // The base image pins going stale.
        ("container.yml", "run: bin/container check-digests"),
    ] {
        let path = root.join(".github/workflows").join(workflow);
        let source = fs::read_to_string(&path).expect("the workflow should be readable");
        assert!(
            source.lines().any(|line| line.trim() == command),
            "{}: no step has `{command}`",
            path.display()
        );
    }
}
