# Production readiness

Use whole-document validation for schemas that inspect a batch from its
wrapper or compare records. Use streaming when each rule can decide its
result from the current record and its wrapper attributes. The schema check
runs before input is read. The validator checks wrapper expressions when
a rule actually fires on the wrapper.

## Assessment

| Area | Evidence in this checkout | Production implication |
|---|---|---|
| Validation semantics | The corpus checks findings and locations. The differential suite compares these with the ISO skeleton and records known divergences. A separate Saxon-HE comparison checks selected XPath 2.0 and 3.0 expressions. | Use both when changing the meaning of an expression. A validator can return a plausible report with the wrong result. |
| Streaming | A wrapper assertion that tests for an `order` child now raises a streaming error. Attribute-only wrapper checks agree with whole-document validation. Positional match contexts and paths that leave a record are refused. | Use whole-document mode for batch totals, cross-record constraints and rules outside the supported streaming subset. |
| International text | The French amount fixture exercises narrow nonbreaking space in a number and nonbreaking space before a currency symbol. It also checks an ID list through both XPath argument forms. | Preserve the author's code points wherever XML treats them as data. Compare exact results in fixtures. |
| Encodings | File input through the library, CLI and default resolver shares the UTF-8 and BOM-marked UTF-16 decoder. A fixture follows a relative include and an external instance through non-ASCII paths. | Schema authors can use either UTF-16 byte order. Streamed instance input requires UTF-8. |
| Distribution | An external application consumes the crate archive with each advertised feature combination. The locked all-feature suite, Clippy and documentation checks passed locally on Apple silicon macOS and in an ARM64 Linux container. Hosted Linux, Windows and macOS jobs passed on the readiness revision. | Keep platform-specific path and CLI checks in the required hosted matrix. |
| Test coverage | `schematron-core` and `schematron-cli` have exact merged source coverage: every function and executable region is exercised, and CI enforces 100%. The other two crates must have 99% of their lines exercised. | Preserve semantic, corpus, differential and fuzz evidence rather than optimizing only for execution counts. LLVM's per-codegen-copy aggregate is retained as diagnostic output but is not the source-coverage gate. |
| Documentation integrity | The documentation audit verifies that every crate and repository specification directory contains an `index.md` and is linked from its tree's index. | New policy documents cannot become invisible, monorepo-only orphans. The repository-level check skips published crate archives, which intentionally exclude repository governance files. |
| Governance | Complete license texts ship in the crate archive; the root license index records the seven-way choice; maintainer ownership and private vulnerability reporting are explicit. | Downstream legal and security reviews no longer have to infer these facts from Cargo metadata or commit history. |
| Website | SvelteKit 3 migration findings are resolved, the displayed crate version is checked against `Cargo.toml`, and every route emits canonical Open Graph title and URL metadata. | Release and sharing metadata cannot silently drift in the monorepo CI path. |

The workspace can package all four crates together before publication.
`bin/test-packaged-features` checks the CLI release profile, compares the
wrapper's packaged examples and specification pages with the source tree,
and verifies that downstream builds resolve the local archives. It inspects
which libraries and features Cargo actually builds for each combination.
The 0.28.0 packaging rehearsal used an isolated copy of the manifests and
lockfile.

## Audit follow-up

The [current priorities](tasks.md#next-in-priority-order-2026-12-28) track
the workspace migration, portability checks and the next release.

The [audit](docs/audits/2026-12-22.md) found 38 items while the existing gates
passed. The [task list](tasks.md#audit-2026-12-22) has an acceptance check for
each. The order is by consequence:

1. **Wrong clean results and crashes (E01–E05).** Fixed in 0.23.0. In
   0.22.0 and earlier, do not rely on `@attribute = true()` or on types such as
   `xs:byte` in an `xslt2` schema, and do not compile untrusted schemas in a
   process that must not abort. E01 changes results for existing schemas.
2. **XPath 2.0 results and resource limits (E06–E12, E35).** Fixed in 0.24.0,
   each with a Saxon-HE comparison. Full coverage did not reveal these;
   comparison did.
3. **ISO conformance and the command line (E13–E19, E26, E27).** Fixed in 0.24.0.
4. **Tests, CI and project (E20–E25, E31, E36–E38).** Completed. The
   [December 25 audit](docs/audits/2026-12-25.md#coverage-and-ci) records
   two consecutive first-attempt CI passes on `main` (E36).
5. **The rest (E28–E30, E32–E34).** Fixed in 0.24.0.

## Next evidence to collect

1. **Streaming coverage.** When users need a currently refused but
   record-local pattern, capture the real schema and document. Extend the
   checker with a paired whole-document test covering findings, order and
   locations.

## Deferred by external prerequisites

The [task list](tasks.md) records the completed audits and the remaining
work. These items need evidence or decisions outside the checkout.

| Item | Prerequisite before work resumes |
|---|---|
| Broader streaming eligibility | A real refused-but-record-local schema and document whose semantics can define the extension |
| Open Collective | The maintainer creates and verifies the external collective account before repository links may advertise it |
| Trusted publishing | Codefloe/Forgejo gains a trustworthy crates.io OIDC path, or the repository policy deliberately changes its all-forges requirement |
| `no_std` core | Evidence justifies replacing the heavily fuzzed `quick-xml` parser, which requires `std` |

The streaming measurement isolates report retention in a million-order run.
Peak resident memory was 279 MiB for full SVRL, 24 MiB for findings-only
SVRL, and 5.1 MiB for findings-only SVRL capped at ten failures.
[Workload and measurements](schematron/spec/streaming/index.md#measured-peak-memory)

The [task list](tasks.md) gives acceptance checks. The [crate specification](schematron/spec/index.md)
defines runtime behavior and the [repository specification](spec/index.md)
defines project policy.
