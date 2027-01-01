//! The validation algorithm.
//!
//! Implements `spec/validation/`: active patterns, four scopes of variable,
//! and — the piece that defines the language — first-matching-rule-wins
//! within each pattern.

use super::options::{PhaseSelection, ValidateOptions};
use super::report::{
    ActivePattern, AssertionResult, DiagnosticResult, FiredRule, PropertyResult, Report, ResultKind,
};
use crate::error::{Error, Result};
use crate::schema::model::{Assertion, Content, Let, LetValue, Pattern, Rule, SchemaModel};
use crate::schema::{same_location, Schema};
use crate::xml::{ArenaMark, Document, NodeId, NodeKind};
use crate::xpath::{
    evaluate, evaluate_boolean, pattern_work, with_work_budget, with_work_policy, work_for_nodes,
    work_policy, Axis, BinaryOp, Documents, EvalContext, Expr, Item, Keys, NodeTest, PathExpr,
    PathStart, Step, Value, Variables, WorkPolicy, NO_CURRENT, SHIPPED_WORK,
};
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// How many times validation may re-run to load documents `document()` asked
/// for.
///
/// One pass discovers the URIs and the next has them, so two suffice unless a
/// loaded document itself names another. The cap turns a pathological chain —
/// or a schema that derives a new URI from each document it loads — into an
/// error rather than an unbounded loop.
const MAX_DOCUMENT_PASSES: usize = 8;

/// The clock and implicit timezone shared by every expression in a validation.
#[derive(Clone, Copy)]
struct ValidationTime {
    instant: Option<f64>,
    timezone_minutes: i32,
}

impl ValidationTime {
    fn from_options(options: &ValidateOptions) -> Self {
        Self {
            instant: options.resolve_current_time(),
            // RCA-IN-3: absent only — ValidateOptions::implicit_timezone defaults to UTC.
            timezone_minutes: options.implicit_timezone.unwrap_or(UTC_OFFSET_MINUTES),
        }
    }

    fn context<'a>(
        self,
        schema: &'a Schema,
        document: &'a Document,
        node: NodeId,
        variables: &'a Variables,
    ) -> EvalContext<'a> {
        let mut context = EvalContext::new(document, node, variables, schema.namespaces())
            .with_version(schema.version())
            .with_implicit_timezone(self.timezone_minutes);
        context.current_time = self.instant;
        context
    }
}

/// Everything that stays fixed for the length of one validation pass.
///
/// Bundled because these all travel together through every step of the
/// algorithm, and threading them individually turned each helper's signature
/// into a wall of parameters that obscured the one argument that varies.
///
/// `document` and `keys` are adjacent on purpose: a key indexes one document,
/// so the two change together and `Run::on` replaces both at once.
#[derive(Clone, Copy)]
struct Run<'a> {
    schema: &'a Schema,
    checking_wrapper: bool,
    /// The tree being validated. This is the target document for a pattern
    /// with `@documents`, not necessarily the instance.
    document: &'a Document,
    /// The root of the tree this run walks. The instance's own root, except
    /// for a pattern with `@documents`, whose target is merged into a copy
    /// of the instance arena so that schema- and phase-level node-sets stay
    /// valid; this is then the target's root.
    root: NodeId,
    /// The named indexes `key()` looks up, over `document`.
    keys: &'a Keys,
    documents: &'a Documents,
    time: ValidationTime,
    options: &'a ValidateOptions,
    /// How much the report holds so far, shared by every pattern and thread.
    report: &'a ReportSize,
}

/// A running total of what a report holds, against the most it may.
///
/// It counts each entry as it is made, so that no report is built far past
/// the limit before it is refused.
struct ReportSize {
    held: AtomicUsize,
    limit: usize,
}

impl ReportSize {
    fn new(options: &ValidateOptions) -> Self {
        Self {
            held: AtomicUsize::new(0),
            limit: options.report_limit(),
        }
    }

    /// How many more bytes fit.
    fn room(&self) -> usize {
        self.limit.saturating_sub(self.held.load(Ordering::Relaxed))
    }

    fn exceeded(&self) -> Error {
        Error::ReportTooLarge { limit: self.limit }
    }

    /// Counts `bytes` more, and fails once the total is over the limit.
    fn add(&self, bytes: usize) -> Result<()> {
        let before = self.held.fetch_add(bytes, Ordering::Relaxed);
        if before.saturating_add(bytes) > self.limit {
            return Err(self.exceeded());
        }
        Ok(())
    }
}

/// The bytes of the strings an entry holds, those it may not have included.
fn text_bytes(required: &[&str], optional: &[&Option<String>]) -> usize {
    required
        .iter()
        .copied()
        .chain(optional.iter().filter_map(|text| text.as_deref()))
        .fold(0, |total, text| total.saturating_add(text.len()))
}

impl<'a> Run<'a> {
    /// The same run, pointed at a different tree with its own key indexes.
    ///
    /// A key indexes one document, as it does in XSLT, so a pattern with
    /// `@documents` gets indexes built over its target rather than over the
    /// instance.
    fn on(self, document: &'a Document, root: NodeId, keys: &'a Keys) -> Self {
        Self {
            document,
            root,
            keys,
            ..self
        }
    }

    fn rule_expression(self, node: NodeId, source: &str) -> Result<&'a Expr> {
        if self.checking_wrapper {
            let on_attribute = self.document.kind(node) == crate::xml::NodeKind::Attribute;
            self.schema
                .streaming_wrapper_expression(source, on_attribute)
        } else {
            self.schema.expression(source)
        }
    }

    /// An evaluation context for `node`, wired to this run's registry.
    fn context(self, node: NodeId, variables: &'a Variables) -> EvalContext<'a> {
        self.time
            .context(self.schema, self.document, node, variables)
            .with_documents(self.documents)
            .with_keys(self.keys)
    }
}

/// Validates `document` against `schema`.
///
/// A schema that does not call XPath `document()` — nearly all of them — is
/// validated against the caller's tree directly, and pays nothing for the
/// machinery below.
pub(crate) fn validate(
    schema: &Schema,
    document: &Document,
    options: &ValidateOptions,
    indices: Option<&mut Vec<usize>>,
) -> Result<Report> {
    let mut input = Cow::Borrowed(document);
    let (report, ..) = validate_input(schema, &mut input, &mut Documents::new(), options, indices)?;
    Ok(report)
}

/// The generator can evaluate a failed comparison against the same tree,
/// clock and indexes, without resolving any URI a second time.
#[doc(hidden)]
pub struct ValidationSnapshot {
    document: Document,
    documents: Documents,
    keys: Keys,
    time: ValidationTime,
}

impl ValidationSnapshot {
    /// The instance with any documents loaded during validation.
    #[must_use]
    pub fn document(&self) -> &Document {
        &self.document
    }

    /// The values under which the primary instance has entries for `name`.
    #[must_use]
    pub fn key_values(&self, name: &str) -> Vec<&str> {
        self.keys.primary_values(name, &self.document)
    }

    /// The identifiers in the instance, in a stable order for seeded sampling.
    #[must_use]
    pub fn id_values(&self) -> Vec<&str> {
        let mut values: Vec<_> = self
            .document
            .id_index(self.document.root())
            .keys()
            .map(String::as_str)
            .collect();
        values.sort_unstable();
        values
    }

    /// Re-evaluate a candidate expression without loading missing documents.
    #[must_use]
    pub fn evaluate(
        &self,
        schema: &Schema,
        node: NodeId,
        variables: &Variables,
        expression: &Expr,
    ) -> Option<Value> {
        let context = self
            .time
            .context(schema, &self.document, node, variables)
            .with_keys(&self.keys)
            .with_documents(&self.documents);
        self.documents.clear_missing();
        let value = evaluate(expression, &context).ok()?;
        self.documents.missing().is_empty().then_some(value)
    }
}

impl Schema {
    /// Select patterns and phase bindings before building a candidate. The
    /// order must match the pattern indices returned by validation.
    ///
    /// # Errors
    ///
    /// Returns [`Error::UnknownPhase`] for an undeclared phase.
    #[doc(hidden)]
    pub fn patterns_for_generation(
        &self,
        selection: &PhaseSelection,
    ) -> Result<(Vec<&Pattern>, &[Let])> {
        let model = self.model();
        let name = resolve_phase(model, selection)?;
        let active = active_patterns(model, name.as_deref());
        let bindings = name
            .as_deref()
            .and_then(|id| model.phase(id))
            .map_or(&[][..], |phase| phase.lets.as_slice());
        Ok((active, bindings))
    }

    /// Keep the final validation pass for the fake data generator.
    ///
    /// # Errors
    ///
    /// As [`Schema::validate_with`].
    #[doc(hidden)]
    pub fn validate_for_generation(
        &self,
        document: Document,
        options: &ValidateOptions,
    ) -> Result<(Report, Vec<usize>, ValidationSnapshot)> {
        let mut input = Cow::Owned(document);
        let mut documents = Documents::new();
        let mut indices = Vec::new();
        let (report, keys, time) = validate_input(
            self,
            &mut input,
            &mut documents,
            options,
            Some(&mut indices),
        )?;
        let snapshot = ValidationSnapshot {
            document: input.into_owned(),
            documents,
            keys,
            time,
        };
        Ok((report, indices, snapshot))
    }
}

fn validate_input(
    schema: &Schema,
    input: &mut Cow<'_, Document>,
    documents: &mut Documents,
    options: &ValidateOptions,
    indices: Option<&mut Vec<usize>>,
) -> Result<(Report, Keys, ValidationTime)> {
    options.validate()?;
    let time = ValidationTime::from_options(options);
    let (report, keys) = if schema.uses_document_function() {
        // Only merging documents mutates the caller's tree.
        validate_loading_documents(schema, input.to_mut(), documents, options, time, indices)?
    } else {
        validate_once(schema, input, documents, options, time, indices)?
    };
    Ok((report, keys, time))
}

/// Validates a streamed document: one repeating record parsed, matched,
/// fired, and discarded at a time, so peak memory stays bounded by the
/// skeleton plus one record instead of growing with the document. See
/// `Schema::validate_streaming` and `spec/streaming/`.
///
/// Reuses `run_pattern`'s claim-then-fire algorithm unchanged for the
/// skeleton itself (there is nothing else there before the first record,
/// so a plain call already gives the right answer) and
/// `run_pattern_scoped_to_record` — the same algorithm, scoped to one
/// record's own subtree — for everything after.
pub(crate) fn validate_streaming<R: std::io::Read>(
    schema: &Schema,
    source: R,
    options: &ValidateOptions,
) -> Result<Report> {
    options.validate()?;
    if let Err(reason) = schema.streaming_eligible() {
        return Err(Error::streaming(reason.to_string()));
    }
    if options.parallel_patterns {
        return Err(Error::streaming(
            "--stream/validate_streaming cannot be combined with parallel pattern \
             evaluation: the arena streaming reuses across records is not safe to \
             share across threads",
        ));
    }

    let model = schema.model();
    let phase = resolve_phase(model, &options.phase)?;
    let active = active_patterns(model, phase.as_deref());
    if options.max_failures.is_some() && active.len() > 1 {
        return Err(Error::streaming(
            "a failure cap with multiple active patterns needs whole-document pattern order",
        ));
    }
    let keys = Keys::new(); // guaranteed empty: streaming_eligible refuses any <key>
    let documents = Documents::new();
    let time = ValidationTime::from_options(options);
    let report_size = ReportSize::new(options);
    let mut variables = Variables::new();
    let mut failures = 0usize;

    let mut combined: Vec<ActivePattern> = active
        .iter()
        .map(|pattern| ActivePattern {
            id: pattern.id.clone(),
            name: pattern.title.clone(),
            documents: None,
            rules: Vec::new(),
        })
        .collect();

    let mut reader = crate::xml::StreamingReader::open(source)?;

    // One allowance per pattern across the skeleton and all records, growing as
    // each record arrives.
    let mut work =
        vec![pattern_work(input_nodes(reader.document(), reader.document().root())); active.len()];

    // The skeleton alone, before any record exists: catches a rule whose
    // context matches the document element itself or its own attributes —
    // the only nodes that exist at this point. `claim_and_fire` shares the
    // per-pattern work budget that subsequent records add to.
    {
        let run = Run {
            schema,
            checking_wrapper: true,
            document: reader.document(),
            root: reader.document().root(),
            keys: &keys,
            documents: &documents,
            time,
            options,
            report: &report_size,
        };
        // No cap check between patterns: a cap is refused above when more
        // than one pattern is active.
        for ((pattern, out), left) in active.iter().zip(combined.iter_mut()).zip(&mut work) {
            let fired = with_work_budget(left, || {
                claim_and_fire(run, pattern, None, &mut variables, &mut failures)
            })?;
            out.rules.extend(fired.rules);
        }
    }

    while let Some(record) = reader.next_record()? {
        // Even after evaluation stops, malformed trailing XML is an error.
        // Keep recycling the record arena as we read to the end.
        if options.max_failures.is_some_and(|limit| failures >= limit) {
            continue;
        }
        let run = Run {
            schema,
            checking_wrapper: false,
            document: reader.document(),
            root: reader.document().root(),
            keys: &keys,
            documents: &documents,
            time,
            options,
            report: &report_size,
        };
        let more = work_for_nodes(input_nodes(run.document, record));
        for ((pattern, out), left) in active.iter().zip(combined.iter_mut()).zip(&mut work) {
            *left = left.saturating_add(more);
            let fired = with_work_budget(left, || {
                run_pattern_scoped_to_record(run, pattern, record, &mut variables, &mut failures)
            })?;
            out.rules.extend(fired.rules);
            if options.max_failures.is_some_and(|limit| failures >= limit) {
                break;
            }
        }
    }
    reader.finish()?;

    Ok(Report {
        title: model.title.clone(),
        phase,
        schema_version: model.schema_version.clone(),
        namespaces: model.namespaces.clone(),
        patterns: combined,
    })
}

/// Validation for a schema that calls `document()`.
///
/// Evaluation holds the tree immutably, so a `document()` call cannot load
/// anything on the spot; it records a miss instead. This runs validation,
/// merges whatever was asked for into a working copy of the tree, and runs
/// again — discarding the earlier report, which was computed against an
/// incomplete document set.
///
/// The repeated work is bounded and only paid by schemas that use the
/// feature. See `spec/xpath/`.
fn validate_loading_documents(
    schema: &Schema,
    working: &mut Document,
    documents: &mut Documents,
    options: &ValidateOptions,
    time: ValidationTime,
    mut indices: Option<&mut Vec<usize>>,
) -> Result<(Report, Keys)> {
    for _ in 0..MAX_DOCUMENT_PASSES {
        documents.clear_missing();
        // Discard the mapping from the previous, incomplete pass.
        if let Some(previous) = &mut indices {
            previous.clear();
        }
        let outcome = validate_once(
            schema,
            working,
            documents,
            options,
            time,
            indices.as_deref_mut(),
        );

        let wanted = documents.missing();
        if wanted.is_empty() {
            return outcome;
        }

        // A pending document looks empty, so an evaluation can ask for one
        // that its real control flow never needs. A failure to load is
        // reported only once a pass finds nothing else to load.
        let mut progressed = false;
        let mut failure = None;
        for request in &wanted {
            // `requested` is the key the call looked up under, and the insert
            // below must use it unchanged — resolving it first and inserting
            // under the resolved value leaves the original request forever
            // unsatisfied, and the loader spins until it gives up.
            //
            // The base to resolve against is the instance for
            // `document(uri)`, and the document holding the second argument's
            // first node for `document(uri, node-set)`.
            let (uri, requested) = request;
            let base = requested.as_deref().or_else(|| working.base_uri());
            let rebased = schema.resolver().rebase(uri, base);
            let origin = rebased.clone().unwrap_or_else(|| uri.clone());
            // Requesting the primary document itself reuses `working.root()`
            // rather than appending a duplicate copy into the arena.
            if working
                .base_uri()
                .zip(rebased.as_deref())
                .is_some_and(|(primary, name)| same_location(schema.resolver(), primary, name))
            {
                documents.insert(uri.clone(), requested.clone(), origin, working.root());
                progressed = true;
                continue;
            }
            let loaded = schema.resolver().resolve(uri, base).and_then(|text| {
                let parsed = Document::from_str(&text).map_err(|error| error.in_file(&origin))?;
                Ok((text, parsed))
            });
            let (text, mut parsed) = match loaded {
                Ok(loaded) => loaded,
                Err(error) => {
                    failure.get_or_insert(error);
                    continue;
                }
            };
            // Only a resolver that names a document can say two requests are
            // for the same one, and the same text must have come back.
            let known = rebased
                .as_deref()
                .and_then(|name| documents.root_for_source(name, &text));
            let root = known.unwrap_or_else(|| {
                parsed.set_base_uri(origin.clone());
                let root = working.append_document(&parsed);
                if let Some(name) = rebased {
                    documents.remember_source(name, text, root);
                }
                root
            });
            documents.insert(uri.clone(), requested.clone(), origin, root);
            progressed = true;
        }

        match failure {
            Some(error) if !progressed => return Err(error),
            _ => {}
        }
    }

    Err(Error::xpath_eval(
        "document()",
        format!(
            "still discovering new documents after {MAX_DOCUMENT_PASSES} passes; \
             a schema whose document() URIs depend on documents it has just \
             loaded cannot be resolved"
        ),
    ))
}

/// One validation pass, against a fixed set of loaded documents.
fn validate_once(
    schema: &Schema,
    document: &Document,
    documents: &Documents,
    options: &ValidateOptions,
    time: ValidationTime,
    indices: Option<&mut Vec<usize>>,
) -> Result<(Report, Keys)> {
    let keys = build_keys(schema, document, time)?;
    let report_size = ReportSize::new(options);
    let run = Run {
        schema,
        checking_wrapper: false,
        document,
        root: document.root(),
        keys: &keys,
        documents,
        time,
        options,
        report: &report_size,
    };
    let model = schema.model();
    let phase = resolve_phase(model, &options.phase)?;
    let active = active_patterns(model, phase.as_deref());

    let mut report = Report {
        title: model.title.clone(),
        phase: phase.clone(),
        schema_version: model.schema_version.clone(),
        namespaces: model.namespaces.clone(),
        patterns: Vec::new(),
    };

    let mut variables = Variables::new();

    // Schema-scoped and phase-scoped variables are evaluated against the root
    // of the instance document, and stay bound for the whole run. No pattern
    // pays for them, so together they have an allowance of their own, the
    // same size as one pattern's.
    let mut work = pattern_work(input_nodes(document, document.root()));
    with_work_budget(&mut work, || {
        bind_all(
            run,
            document.root(),
            &model.lets,
            &mut variables,
            "schema/let",
        )?;
        if let Some(phase_id) = &phase {
            let phase = model
                .phase(phase_id)
                .expect("phase selection was resolved against this model");
            bind_all(
                run,
                document.root(),
                &phase.lets,
                &mut variables,
                "phase/let",
            )?;
        }
        Ok::<(), Error>(())
    })?;

    report.patterns = if options.is_parallel() && active.len() > 1 {
        run_patterns_in_parallel(run, &active, &variables, indices)?
    } else {
        run_patterns_sequentially(run, &active, &mut variables, indices)?
    };
    Ok((report, keys))
}

/// Runs the active patterns one after another, honouring `max_failures`.
fn run_patterns_sequentially(
    run: Run<'_>,
    active: &[&Pattern],
    variables: &mut Variables,
    mut indices: Option<&mut Vec<usize>>,
) -> Result<Vec<ActivePattern>> {
    let mut out = Vec::new();
    let mut failures = 0;
    for (index, pattern) in active.iter().enumerate() {
        let done = run_over_targets(run, pattern, variables, &mut failures, &mut out)?;
        if let Some(indices) = &mut indices {
            indices.resize(out.len(), index);
        }
        if done {
            break;
        }
    }
    Ok(out)
}

/// Runs one pattern over the instance, or over each of its `@documents`
/// targets. `true` once `max_failures` is reached.
fn run_over_targets(
    run: Run<'_>,
    pattern: &Pattern,
    variables: &mut Variables,
    failures: &mut usize,
    out: &mut Vec<ActivePattern>,
) -> Result<bool> {
    let full = |failures: usize| {
        run.options
            .max_failures
            .is_some_and(|limit| failures >= limit)
            && run.documents.missing().is_empty()
    };
    let Some(source) = &pattern.documents else {
        out.push(run_pattern(run, pattern, None, variables, failures)?);
        return Ok(full(*failures));
    };
    // Outside any one pattern's rules, so it gets an allowance of its own.
    let mut work = pattern_work(input_nodes(run.document, run.root));
    let targets = with_work_budget(&mut work, || pattern_targets(run, source, variables))?;
    let mut arena = TargetArena::new(run);
    for (uri, index) in targets.references {
        let root = arena.enter(run, &targets.loaded[index])?;
        let run = run.on(&arena.document, root, &arena.keys);
        out.push(run_pattern(run, pattern, Some(uri), variables, failures)?);
        if full(*failures) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Runs the active patterns on worker threads, then restores schema order.
///
/// Patterns are independent — no pattern can observe another's results — so
/// this changes nothing about the report. Order is *restored* rather than
/// preserved: each pattern's output goes into its own slot, and the slots are
/// concatenated in schema order however the threads happened to finish.
///
/// Each worker starts from a clone of the schema- and phase-level variable
/// scope. Those bindings are already evaluated and read-only by this point,
/// and pattern- and rule-level bindings never escape the pattern that made
/// them, so there is nothing to synchronise.
///
/// `std::thread::scope` borrows the schema and document rather than requiring
/// `'static`, which is why this needs no thread-pool dependency.
fn run_patterns_in_parallel(
    run: Run<'_>,
    active: &[&Pattern],
    variables: &Variables,
    indices: Option<&mut Vec<usize>>,
) -> Result<Vec<ActivePattern>> {
    // One thread per pattern would be wasteful for a schema with fifty of
    // them, so the patterns are dealt out into at most this many chunks.
    let threads = std::thread::available_parallelism()
        .map_or(1, std::num::NonZeroUsize::get)
        // Bounds: at most one chunk per pattern, and never zero (the divisor
        // below). They come from the comment above, not from the input.
        .min(active.len())
        .max(1);
    let chunk_size = active.len().div_ceil(threads);

    let chunks: Vec<(usize, &[&Pattern])> = active
        .chunks(chunk_size)
        .enumerate()
        .map(|(index, chunk)| (index * chunk_size, chunk))
        .collect();

    // A worker starts with the shipped policy, not the caller's.
    let policy = work_policy();
    let results = std::thread::scope(|scope| {
        let handles: Vec<_> = chunks
            .into_iter()
            .map(|(offset, chunk)| {
                scope.spawn(move || {
                    with_work_policy(policy, || {
                        let mut out = Vec::new();
                        for (index, pattern) in chunk.iter().enumerate() {
                            // A fresh scope per pattern, from the shared base.
                            let mut variables = variables.clone();
                            let mut failures = 0;
                            let mut results = Vec::new();
                            // `max_failures` turns parallel evaluation off, so
                            // there is no cap to stop at.
                            run_over_targets(
                                run,
                                pattern,
                                &mut variables,
                                &mut failures,
                                &mut results,
                            )?;
                            out.extend(results.into_iter().map(|result| (offset + index, result)));
                        }
                        Ok::<Vec<(usize, ActivePattern)>, Error>(out)
                    })
                })
            })
            .collect();

        handles
            .into_iter()
            .map(|handle| worker_result(handle.join()))
            .collect::<Vec<_>>()
    });

    // Reassemble in schema order. A pattern with `@documents` contributes
    // several entries, which a stable sort keeps in their own order.
    let mut ordered: Vec<(usize, ActivePattern)> = Vec::new();
    for result in results {
        ordered.extend(result?);
    }
    ordered.sort_by_key(|(index, _)| *index);
    if let Some(indices) = indices {
        indices.extend(ordered.iter().map(|(index, _)| *index));
    }
    Ok(ordered.into_iter().map(|(_, pattern)| pattern).collect())
}

impl Schema {
    /// The shipped work allowance per pattern: a fixed part and a part per node.
    ///
    /// Not a tuning knob: for the crate's own tests, which pin these values.
    #[doc(hidden)]
    #[must_use]
    pub fn shipped_work_allowance() -> (u64, u64) {
        (SHIPPED_WORK.fixed, SHIPPED_WORK.per_node)
    }

    /// Runs `body` with every validation on this thread, and the worker
    /// threads it starts, allowing `fixed` plus `per_node` work for each node
    /// instead of [`Schema::shipped_work_allowance`].
    ///
    /// Not a tuning knob: it lets the crate's own tests reach the
    /// whole-document work boundaries with small fixtures, through the same
    /// validation paths.
    #[doc(hidden)]
    pub fn with_scaled_work_allowance<T>(fixed: u64, per_node: u64, body: impl FnOnce() -> T) -> T {
        with_work_policy(WorkPolicy { fixed, per_node }, body)
    }
}

fn worker_result<T>(result: std::thread::Result<Result<T>>) -> Result<T> {
    result.unwrap_or_else(|_| Err(Error::xpath_eval("validate", "a worker thread panicked")))
}

/// Index the arena's roots once each. Several requests can alias the
/// instance itself, and variables can reach it from a pattern target.
fn build_keys(schema: &Schema, document: &Document, time: ValidationTime) -> Result<Keys> {
    build_keys_under(schema, document, &document.roots(), time)
}

/// Index the documents rooted at `roots`.
fn build_keys_under(
    schema: &Schema,
    document: &Document,
    roots: &[NodeId],
    time: ValidationTime,
) -> Result<Keys> {
    if schema.keys().is_empty() {
        return Ok(Keys::new());
    }
    let nodes = roots
        .iter()
        .flat_map(|&root| document.nodes_in_subtree_order(root))
        .filter(|&node| document.kind(node) != NodeKind::Namespace)
        .count();
    let mut work = pattern_work(nodes);
    with_work_budget(&mut work, || index_keys(schema, document, roots, time))
}

/// The nodes under `root` that add to a work allowance. Namespace nodes do not:
/// a document can have far more of them than it has bytes of markup.
fn input_nodes(document: &Document, root: NodeId) -> usize {
    document
        .nodes_in_subtree_order(root)
        .into_iter()
        .filter(|&node| document.kind(node) != NodeKind::Namespace)
        .count()
}

fn index_keys(
    schema: &Schema,
    document: &Document,
    roots: &[NodeId],
    time: ValidationTime,
) -> Result<Keys> {
    let mut keys = Keys::new();

    let variables = Variables::new();
    for key in schema.keys() {
        // Declared even when it matches nothing, so that a lookup can tell
        // "no such node" from "no such key".
        keys.declare(key.name.clone());

        let match_expr = schema.expression(&key.match_pattern)?;
        let rooted = root_match_expression(match_expr);
        let use_expr = schema.expression(&key.use_expression)?;

        for &root in roots {
            let matched = {
                let mut context = time.context(schema, document, root, &variables);
                context.current = NO_CURRENT;
                match evaluate(&rooted, &context).map_err(|e| {
                    Error::xpath_eval(format!("key[@name='{}']/@match", key.name), e.message)
                })? {
                    Value::NodeSet(nodes) => nodes,
                    other => {
                        return Err(Error::xpath_eval(
                            format!("key[@name='{}']/@match", key.name),
                            format!(
                                "a key's @match must select nodes, but this one evaluated \
                                 to a {}",
                                other.type_name()
                            ),
                        ))
                    }
                }
            };

            for node in matched {
                let context = time.context(schema, document, node, &variables);
                evaluate(use_expr, &context)
                    .and_then(|value| {
                        value.for_each_key_value(document, |entry| {
                            keys.insert(key.name.clone(), entry, node);
                        })
                    })
                    .map_err(|e| {
                        Error::xpath_eval(format!("key[@name='{}']/@use", key.name), e.message)
                    })?;
            }
        }
    }
    Ok(keys)
}

/// Which phase to run: the caller's choice, the schema's default, or all.
fn resolve_phase(model: &SchemaModel, selection: &PhaseSelection) -> Result<Option<String>> {
    let wanted = match selection {
        PhaseSelection::All => return Ok(None),
        PhaseSelection::Default => match &model.default_phase {
            None => return Ok(None),
            Some(id) => id.clone(),
        },
        PhaseSelection::Named(name) => match name.as_str() {
            "#ALL" => return Ok(None),
            "#DEFAULT" => match &model.default_phase {
                None => return Ok(None),
                Some(id) => id.clone(),
            },
            other => other.to_string(),
        },
    };

    if model.phase(&wanted).is_none() {
        let available: Vec<&str> = model.phases.iter().map(|p| p.id.as_str()).collect();
        return Err(Error::UnknownPhase {
            phase: wanted,
            available: if available.is_empty() {
                "none; this schema declares no phases".to_string()
            } else {
                available.join(", ")
            },
        });
    }
    Ok(Some(wanted))
}

/// The patterns a phase activates, in schema order.
fn active_patterns<'a>(model: &'a SchemaModel, phase: Option<&str>) -> Vec<&'a Pattern> {
    let Some(phase_id) = phase else {
        return model.patterns.iter().collect();
    };
    let phase = model
        .phase(phase_id)
        .expect("resolve_phase has already checked that the phase exists");
    // Schema order, not phase order, so that report order is stable however
    // the phase happens to list its patterns.
    model
        .patterns
        .iter()
        .filter(|pattern| {
            pattern
                .id
                .as_ref()
                .is_some_and(|id| phase.actives.contains(id))
        })
        .collect()
}

/// An external target document loaded for `pattern/@documents`, together with
/// its rebased origin URI.
struct LoadedTarget {
    document: Document,
    existing: Option<NodeId>,
    origin: String,
}

/// The external documents a `@documents` pattern runs against.
struct Targets {
    /// Each different document, once.
    loaded: Vec<LoadedTarget>,
    /// Each URI in the order it was named, with its index in `loaded`.
    references: Vec<(String, usize)>,
}

/// Loads the documents that `source`, a `pattern/@documents` expression,
/// names: Schematron's own mechanism for cross-document validation.
fn pattern_targets(run: Run<'_>, source: &str, variables: &Variables) -> Result<Targets> {
    let Run {
        schema, document, ..
    } = run;

    let expr = schema.expression(source)?;
    let context = run.context(run.root, variables);
    let value = evaluate(expr, &context)
        .map_err(|e| Error::xpath_eval(format!("pattern/@documents: {source}"), e.message))?;

    let uris: Vec<String> = match value {
        Value::NodeSet(nodes) => nodes
            .iter()
            .map(|&node| document.string_value(node))
            .collect(),
        Value::Sequence(items) => items
            .iter()
            .map(|item| {
                if matches!(item, crate::xpath::Item::Function(_)) {
                    return Err(Error::xpath_eval(
                        format!("pattern/@documents: {source}"),
                        "FOTY0013: cannot atomize a function item in pattern/@documents",
                    ));
                }
                Ok(item.to_xpath_string(document))
            })
            .collect::<Result<Vec<_>>>()?,
        other => vec![other.to_xpath_string(document)],
    };

    let mut targets = Targets {
        loaded: Vec::new(),
        references: Vec::with_capacity(uris.len()),
    };
    // Every URI here resolves against the same base, so a repeated one names
    // the same document.
    let mut known: HashMap<String, usize> = HashMap::new();
    for uri in uris {
        if let Some(&index) = known.get(&uri) {
            targets.references.push((uri, index));
            continue;
        }
        let text = schema.resolver().resolve(&uri, document.base_uri())?;
        let rebased = schema.resolver().rebase(&uri, document.base_uri());
        let loaded = Document::from_str(&text)
            .map_err(|error| error.in_file(rebased.as_deref().unwrap_or(&uri)))?;
        let existing = rebased.as_deref().and_then(|name| {
            if document
                .base_uri()
                .is_some_and(|base| same_location(schema.resolver(), base, name))
            {
                Some(document.root())
            } else {
                run.documents.root_for_source(name, &text)
            }
        });
        let origin = rebased.unwrap_or_else(|| uri.clone());
        let index = targets.loaded.len();
        targets.loaded.push(LoadedTarget {
            document: loaded,
            existing,
            origin,
        });
        known.insert(uri.clone(), index);
        targets.references.push((uri, index));
    }
    Ok(targets)
}

/// A copy of the instance arena that holds one `pattern/@documents` target at
/// a time.
///
/// A node-set is a list of indices into one arena. Schema- and phase-level
/// `let` values are bound once, against the instance, and a pattern run over
/// a separate target arena would read those indices as nodes of the wrong
/// tree. Merging the target in beside the instance, as `document()` does,
/// keeps every bound node-set meaning what it meant. See `spec/validation/`.
///
/// Copying and indexing the instance once for each target would take time in
/// proportion to instance size times targets, and the instance usually grows
/// with the number of targets it names. So the pattern makes one copy, and
/// each target replaces the one before it.
struct TargetArena {
    document: Document,
    /// The arena without a target.
    instance: ArenaMark,
    instance_keys: Arc<Keys>,
    /// The current target's indexes, over `instance_keys`.
    keys: Keys,
}

impl TargetArena {
    fn new(run: Run<'_>) -> Self {
        let mut document = run.document.clone();
        // Each target's URI becomes the static base of its run. A node still
        // resolves against its own document, so record the instance's first.
        let instance_base = document.base_uri().map(ToString::to_string);
        document.set_root_base(run.document.root(), instance_base);
        Self {
            instance: document.mark(),
            document,
            instance_keys: Arc::new(run.keys.clone()),
            keys: Keys::new(),
        }
    }

    /// Replaces the current target with `loaded` and returns its root.
    fn enter(&mut self, run: Run<'_>, loaded: &LoadedTarget) -> Result<NodeId> {
        self.document.rewind(self.instance);
        self.document.set_base_uri(loaded.origin.clone());
        let mut added = None;
        let root = loaded.existing.unwrap_or_else(|| {
            let root = self.document.append_document(&loaded.document);
            self.document
                .set_root_base(root, Some(loaded.origin.clone()));
            *added.insert(root)
        });
        self.keys = build_keys_under(run.schema, &self.document, added.as_slice(), run.time)?
            .over(Arc::clone(&self.instance_keys));
        Ok(root)
    }
}

/// Runs one pattern over one document.
fn run_pattern(
    run: Run<'_>,
    pattern: &Pattern,
    documents_label: Option<String>,
    variables: &mut Variables,
    failures: &mut usize,
) -> Result<ActivePattern> {
    // Per pattern, not per run, so that sequential and parallel evaluation
    // refuse the same things.
    let mut work = pattern_work(input_nodes(run.document, run.root));
    with_work_budget(&mut work, || {
        claim_and_fire(run, pattern, documents_label, variables, failures)
    })
}

fn claim_and_fire(
    run: Run<'_>,
    pattern: &Pattern,
    documents_label: Option<String>,
    variables: &mut Variables,
    failures: &mut usize,
) -> Result<ActivePattern> {
    let Run {
        document, options, ..
    } = run;
    let mark = variables.mark();
    bind_all(run, run.root, &pattern.lets, variables, "pattern/let")?;

    let mut active = ActivePattern {
        id: pattern.id.clone(),
        name: pattern.title.clone(),
        documents: documents_label,
        rules: Vec::new(),
    };
    run.report.add(
        size_of::<ActivePattern>()
            + text_bytes(&[], &[&active.id, &active.name, &active.documents]),
    )?;

    // First-matching-rule-wins: each rule claims the nodes no earlier rule in
    // this pattern has already claimed. Evaluating each rule's context once
    // per document, rather than testing every rule against every node, is
    // what keeps this linear rather than quadratic.
    //
    // Claims are held in a vector indexed by node rather than a map keyed by
    // one. `NodeId` is a dense index into the arena, so hashing it buys
    // nothing and costs a great deal: profiling a 10,000-element document put
    // SipHash and its `RandomState` among the heaviest frames in the run,
    // above the XPath evaluation the pattern actually exists to do.
    //
    // The vector starts at the root being walked, whose tree is stored after
    // it, so a small `@documents` target does not pay for the instance.
    let first = run.root.0;
    let mut claims: Vec<usize> = vec![UNCLAIMED; document.nodes.len() - first];
    let mut claimed = false;
    for (index, rule) in pattern.rules.iter().enumerate() {
        for node in matched_nodes(run, rule, variables)? {
            // A node stored before the root belongs to another document, which
            // this run does not walk.
            let claim = node.0.checked_sub(first).map(|n| &mut claims[n]);
            if let Some(claim) = claim.filter(|claim| **claim == UNCLAIMED) {
                *claim = index;
                claimed = true;
            }
        }
    }

    if !claimed {
        variables.truncate(mark);
        return Ok(active);
    }

    for node in document.nodes_in_subtree_order(run.root) {
        let index = claims[node.0 - first];
        if index == UNCLAIMED {
            continue;
        }
        let rule = &pattern.rules[index];
        let fired = fire_rule(run, rule, node, variables, failures)?;
        if options.record_fired_rules || !fired.assertions.is_empty() {
            active.rules.push(fired);
        }
        if options.max_failures.is_some_and(|limit| *failures >= limit)
            && run.documents.missing().is_empty()
        {
            break;
        }
    }

    variables.truncate(mark);
    Ok(active)
}

/// Like [`run_pattern`], but claims and fires only within one streaming
/// record's own subtree — never the skeleton nodes (the document element
/// and its own attributes/namespaces) that stay resident across every
/// record, since [`validate_streaming`] already claims and fires those
/// exactly once, before the first record, with an ordinary `run_pattern`
/// call. Calling *this* on the skeleton too would refire on it every
/// record, because it never leaves the reused arena.
///
/// `matched_nodes` and `fire_rule` are reused completely unchanged — the
/// only difference from `run_pattern` is which nodes count as in scope:
/// matches outside `record`'s own subtree are discarded rather than
/// claimed, and firing walks `record`'s subtree instead of the whole
/// document.
fn run_pattern_scoped_to_record(
    run: Run<'_>,
    pattern: &Pattern,
    record: NodeId,
    variables: &mut Variables,
    failures: &mut usize,
) -> Result<ActivePattern> {
    let Run {
        document, options, ..
    } = run;
    let mark = variables.mark();
    // Guaranteed empty by `Schema::streaming_eligible`, so this binds
    // nothing — kept for structural parity with `run_pattern`, so the two
    // stay obviously comparable rather than silently diverging over time.
    bind_all(run, record, &pattern.lets, variables, "pattern/let")?;

    let mut active = ActivePattern {
        id: pattern.id.clone(),
        name: pattern.title.clone(),
        documents: None,
        rules: Vec::new(),
    };

    let mut claims: Vec<usize> = vec![UNCLAIMED; document.nodes.len()];
    let mut claimed = false;
    for (index, rule) in pattern.rules.iter().enumerate() {
        for node in matched_nodes(run, rule, variables)? {
            if node != record && !document.is_descendant_of(node, record) {
                // A skeleton-level match — `validate_streaming`'s one-time
                // pass over the bare skeleton already claimed and fired it.
                continue;
            }
            if claims[node.0] == UNCLAIMED {
                claims[node.0] = index;
                claimed = true;
            }
        }
    }

    if !claimed {
        variables.truncate(mark);
        return Ok(active);
    }

    for node in document.nodes_in_subtree_order(record) {
        let index = claims[node.0];
        if index == UNCLAIMED {
            continue;
        }
        let rule = &pattern.rules[index];
        let fired = fire_rule(run, rule, node, variables, failures)?;
        if options.record_fired_rules || !fired.assertions.is_empty() {
            active.rules.push(fired);
        }
        if options.max_failures.is_some_and(|limit| *failures >= limit)
            && run.documents.missing().is_empty()
        {
            break;
        }
    }

    variables.truncate(mark);
    Ok(active)
}

/// The offset of UTC in minutes, the declared reading of a date or time with no timezone.
const UTC_OFFSET_MINUTES: i32 = 0;

/// A node no rule in the pattern has claimed.
const UNCLAIMED: usize = usize::MAX;

/// The nodes a rule's context matches, evaluated once for the whole document.
///
/// A rule context is an XSLT match pattern, which selects downwards from some
/// ancestor. The standard reduction is to evaluate the pattern from the root
/// across the descendant-or-self axis; see `spec/validation/`.
fn matched_nodes(run: Run<'_>, rule: &Rule, variables: &Variables) -> Result<Vec<NodeId>> {
    let Run {
        schema, document, ..
    } = run;
    let Some(source) = &rule.context else {
        return Ok(Vec::new());
    };
    let expr = schema.expression(source)?;
    let rooted = root_match_expression(expr);
    let mut context = run.context(run.root, variables);
    context.current = NO_CURRENT;

    // The overwhelmingly common context is a bare name or wildcard, which
    // roots to `/descendant-or-self::node()/child::TEST`. Evaluated
    // generically that materialises every node in the document and then
    // filters it — once per rule, so a fifty-rule schema builds that vector
    // fifty times. Walking once and keeping only what matches does the same
    // work without the vector.
    if let Some(test) = simple_descendant_test(&rooted) {
        let matched = descendant_matches(document, run.root, test, &context);
        #[cfg(debug_assertions)]
        {
            let evaluated = evaluate(&rooted, &context)
                .expect("a compiled rule context must evaluate")
                .as_node_set()
                .expect("a compiled rule context must return a node-set")
                .to_vec();
            debug_assert_eq!(
                matched, evaluated,
                "the fast path for rule context {source:?} disagreed with the evaluator"
            );
        }
        return Ok(matched);
    }

    let value = evaluate(&rooted, &context)
        .map_err(|e| Error::xpath_eval(format!("rule/@context: {source}"), e.message))?;
    match value {
        Value::NodeSet(nodes) => Ok(nodes),
        other => Err(Error::xpath_eval(
            format!("rule/@context: {source}"),
            format!(
                "a rule context must select nodes, but this one evaluated to a {}",
                other.type_name()
            ),
        )),
    }
}

/// The node test of a rooted path that is exactly
/// `/descendant-or-self::node()/child::TEST`, with no predicates.
///
/// Anything else — a predicate, a longer path, an axis — returns `None` and
/// takes the general evaluator.
fn simple_descendant_test(expr: &Expr) -> Option<&NodeTest> {
    let Expr::Path(path) = expr else {
        return None;
    };
    if path.start != PathStart::Root || path.steps.len() != 2 {
        return None;
    }
    let (first, second) = (&path.steps[0], &path.steps[1]);
    let spread_is_plain = first.axis == Axis::DescendantOrSelf
        && first.node_test == NodeTest::AnyNode
        && first.predicates.is_empty();
    if !spread_is_plain || second.axis != Axis::Child || !second.predicates.is_empty() {
        return None;
    }
    Some(&second.node_test)
}

/// Every node reachable on the child axis that satisfies `test`, in document
/// order.
///
/// `descendant-or-self::node()` from the root is every node bar attributes
/// and namespaces, and the children of that set are the same minus the root
/// itself — so one filtered walk gives what the two steps would.
fn descendant_matches(
    document: &Document,
    root: NodeId,
    test: &NodeTest,
    context: &crate::xpath::EvalContext<'_>,
) -> Vec<NodeId> {
    fn walk(
        document: &Document,
        node: NodeId,
        test: &NodeTest,
        context: &crate::xpath::EvalContext<'_>,
        out: &mut Vec<NodeId>,
    ) {
        for &child in document.children(node) {
            if crate::xpath::matches_node_test(document, child, Axis::Child, test, context) {
                out.push(child);
            }
            walk(document, child, test, context, out);
        }
    }

    let mut out = Vec::new();
    walk(document, root, test, context, &mut out);
    out
}

/// Rewrites a match pattern into an absolute expression selecting every node
/// it matches anywhere in the document.
///
/// `a/b` becomes `/descendant-or-self::node()/a/b`; an absolute pattern is
/// already rooted and is left alone; a union rewrites each branch.
fn root_match_expression(expr: &Expr) -> Expr {
    match expr {
        Expr::Binary(BinaryOp::Union, left, right) => Expr::Binary(
            BinaryOp::Union,
            Box::new(root_match_expression(left)),
            Box::new(root_match_expression(right)),
        ),
        Expr::Path(path) => match path.start {
            PathStart::Context => {
                let mut steps = Vec::with_capacity(path.steps.len() + 1);
                steps.push(Step {
                    axis: Axis::DescendantOrSelf,
                    node_test: NodeTest::AnyNode,
                    predicates: Vec::new(),
                });
                steps.extend(path.steps.iter().cloned());
                Expr::Path(Box::new(PathExpr {
                    start: PathStart::Root,
                    steps,
                }))
            }
            _ => expr.clone(),
        },
        other => other.clone(),
    }
}

/// Evaluates one rule's assertions against the node it fired on.
fn fire_rule(
    run: Run<'_>,
    rule: &Rule,
    node: NodeId,
    variables: &mut Variables,
    failures: &mut usize,
) -> Result<FiredRule> {
    let options = run.options;
    let mark = variables.mark();
    bind_all(run, node, &rule.lets, variables, "rule/let")?;

    let mut fired = FiredRule {
        id: rule.id.clone(),
        context: rule.context.clone().unwrap_or_default(),
        role: rule.role.clone(),
        flag: rule.flag.clone(),
        location: String::new(),
        assertions: Vec::new(),
    };
    // A rule that will not be reported needs no location, which can be long.
    if options.record_fired_rules {
        record_firing(run, node, &mut fired)?;
    }

    for assertion in rule.assertions() {
        let expr = run.rule_expression(node, &assertion.test)?;
        let context = run.context(node, variables);
        let outcome = evaluate_boolean(expr, &context).map_err(|e| {
            Error::xpath_eval(
                format!("{}/@test: {}", assertion.kind.as_str(), assertion.test),
                e.message,
            )
        })?;

        if !assertion.kind.is_reported(outcome) {
            continue;
        }

        if fired.location.is_empty() {
            record_firing(run, node, &mut fired)?;
        }

        let subject = resolve_subject(
            run,
            node,
            assertion.subject.as_deref().or(rule.subject.as_deref()),
            variables,
        )?;

        let (diagnostics, properties) = attachments(run, node, assertion, variables)?;

        let kind = match assertion.kind {
            crate::schema::AssertionKind::Assert => ResultKind::FailedAssert,
            crate::schema::AssertionKind::Report => ResultKind::SuccessfulReport,
        };
        // The assertion's own label wins; the rule's is the fallback.
        let flag = assertion.flag.clone().or_else(|| rule.flag.clone());
        if kind == ResultKind::FailedAssert && options.counts_failure(flag.as_deref()) {
            *failures += 1;
        }

        let finding = AssertionResult {
            kind,
            test: assertion.test.clone(),
            location: report_location(run, subject)?,
            text: report_text(run, node, &assertion.content, variables)?,
            id: assertion.id.clone(),
            // The assertion's own label wins; the rule's is the fallback.
            role: assertion.role.clone().or_else(|| rule.role.clone()),
            flag,
            see: assertion.see.clone(),
            icon: assertion.icon.clone(),
            fpi: assertion.fpi.clone(),
            diagnostics,
            properties,
        };
        // Its location and text are counted already.
        run.report.add(
            size_of::<AssertionResult>()
                + text_bytes(
                    &[&finding.test],
                    &[
                        &finding.id,
                        &finding.role,
                        &finding.flag,
                        &finding.see,
                        &finding.icon,
                        &finding.fpi,
                    ],
                ),
        )?;
        fired.assertions.push(finding);

        if options.max_failures.is_some_and(|limit| *failures >= limit)
            && run.documents.missing().is_empty()
        {
            break;
        }
    }

    variables.truncate(mark);
    Ok(fired)
}

/// The diagnostics and properties that `assertion` attaches to a finding.
fn attachments(
    run: Run<'_>,
    node: NodeId,
    assertion: &Assertion,
    variables: &Variables,
) -> Result<(Vec<DiagnosticResult>, Vec<PropertyResult>)> {
    let schema = run.schema;
    let mut diagnostics = Vec::new();
    for id in &assertion.diagnostics {
        if let Some(diagnostic) = schema.model().diagnostic(id) {
            let text = report_text(run, node, &diagnostic.content, variables)?;
            run.report.add(size_of::<DiagnosticResult>() + id.len())?;
            diagnostics.push(DiagnosticResult {
                id: id.clone(),
                text,
            });
        }
    }

    let mut properties = Vec::new();
    for id in &assertion.properties {
        if let Some(property) = schema.model().property(id) {
            let text = report_text(run, node, &property.content, variables)?;
            run.report.add(
                size_of::<PropertyResult>()
                    + text_bytes(&[id], &[&property.role, &property.scheme]),
            )?;
            properties.push(PropertyResult {
                id: id.clone(),
                role: property.role.clone(),
                scheme: property.scheme.clone(),
                text,
            });
        }
    }

    Ok((diagnostics, properties))
}

/// Counts a fired rule that will be in the report, and says where it fired.
fn record_firing(run: Run<'_>, node: NodeId, fired: &mut FiredRule) -> Result<()> {
    run.report.add(
        size_of::<FiredRule>()
            + text_bytes(&[&fired.context], &[&fired.id, &fired.role, &fired.flag]),
    )?;
    fired.location = report_location(run, node)?;
    Ok(())
}

/// The location of `node` for the report, counted towards its limit.
fn report_location(run: Run<'_>, node: NodeId) -> Result<String> {
    let location = run
        .document
        .location_within(node, run.report.room())
        .ok_or_else(|| run.report.exceeded())?;
    run.report.add(location.len()).map(|()| location)
}

/// A message, diagnostic or property for the report, counted towards its limit.
fn report_text(
    run: Run<'_>,
    node: NodeId,
    content: &[Content],
    variables: &Variables,
) -> Result<String> {
    let text = instantiate(run, node, content, variables, run.report.room())?;
    run.report.add(text.len()).map(|()| text)
}

/// The node an assertion is *about*, which `@subject` can move away from the
/// context node.
fn resolve_subject(
    run: Run<'_>,
    node: NodeId,
    subject: Option<&str>,
    variables: &Variables,
) -> Result<NodeId> {
    let Some(source) = subject else {
        return Ok(node);
    };
    let expr = run.rule_expression(node, source)?;
    let context = run.context(node, variables);
    let value = evaluate(expr, &context)
        .map_err(|e| Error::xpath_eval(format!("@subject: {source}"), e.message))?;
    // A subject that selects nothing falls back to the context node rather
    // than failing: the finding is still real, only its location is coarser.
    Ok(first_node(&value).unwrap_or(node))
}

/// Whether a value contains a function item (which cannot be atomized).
fn contains_function_item(value: &Value) -> bool {
    matches!(
        value,
        Value::Sequence(items) if items.iter().any(|item| matches!(item, Item::Function(_)))
    )
}

/// The first node a value contains, accepting both XPath 1.0 node-sets and
/// XPath 2.0+ sequences containing nodes.
fn first_node(value: &Value) -> Option<NodeId> {
    match value {
        Value::NodeSet(nodes) => nodes.first().copied(),
        Value::Sequence(items) => items.iter().find_map(|item| match item {
            Item::Node(node) => Some(*node),
            _ => None,
        }),
        _ => None,
    }
}

/// Binds a scope's `let` variables, in order, each visible to the next.
fn bind_all(
    run: Run<'_>,
    node: NodeId,
    lets: &[Let],
    variables: &mut Variables,
    location: &str,
) -> Result<()> {
    for binding in lets {
        let value = match &binding.value {
            LetValue::Expression(source) => {
                let expr = run.rule_expression(node, source)?;
                let context = run.context(node, variables);
                evaluate(expr, &context).map_err(|e| {
                    Error::xpath_eval(
                        format!("{location}[@name='{}']: {source}", binding.name),
                        e.message,
                    )
                })?
            }
            LetValue::Content(content) => {
                // A variable's text is not in the report.
                Value::String(instantiate(run, node, content, variables, usize::MAX)?)
            }
        };
        variables.bind(binding.name.clone(), value);
    }
    Ok(())
}

/// Builds an assertion's message by walking its rich content.
// `content` and `context` are both the right names for what they hold, and
// renaming either to satisfy the similarity heuristic would read worse.
#[allow(clippy::similar_names)]
fn instantiate(
    run: Run<'_>,
    node: NodeId,
    content: &[Content],
    variables: &Variables,
    room: usize,
) -> Result<String> {
    let Run { document, .. } = run;
    let mut out = String::new();
    for fragment in content {
        match fragment {
            Content::Text(text) => out.push_str(text),

            Content::ValueOf { select } => {
                let expr = run.rule_expression(node, select)?;
                let context = run.context(node, variables);
                let value = evaluate(expr, &context).map_err(|e| {
                    Error::xpath_eval(format!("value-of/@select: {select}"), e.message)
                })?;
                if contains_function_item(&value) {
                    return Err(Error::xpath_eval(
                        format!("value-of/@select: {select}"),
                        "FOTY0013: a function item cannot be atomized",
                    ));
                }
                out.push_str(&value.to_xpath_string_in(document, context.version));
            }

            Content::Name { path } => {
                let target = match path {
                    None => Some(node),
                    Some(path_source) => {
                        let expr = run.rule_expression(node, path_source)?;
                        let context = run.context(node, variables);
                        let value = evaluate(expr, &context).map_err(|e| {
                            Error::xpath_eval(format!("name/@path: {path_source}"), e.message)
                        })?;
                        first_node(&value)
                    }
                };
                if let Some(name) = target.and_then(|t| document.name(t)) {
                    out.push_str(&name.display_name());
                }
            }

            // Presentation elements contribute their content; the markup is
            // kept in the model for renderers that want it, but the plain
            // text of a message is what SVRL carries.
            Content::Emph(inner)
            | Content::Span { content: inner, .. }
            | Content::Dir { content: inner, .. } => {
                out.push_str(&instantiate(run, node, inner, variables, room)?);
            }
        }
        if out.len() > room {
            return Err(run.report.exceeded());
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::model::{Key, Phase, RuleChild};
    use crate::schema::Assertion;
    use crate::schema::{MemoryResolver, Resolver, SchemaOptions};
    use crate::xpath::parse;
    use std::sync::Arc;

    const SCHEMA: &str = r#"
        <schema xmlns="http://purl.oclc.org/dsdl/schematron">
          <pattern id="one"><rule context="a"><assert test="false()">m</assert></rule></pattern>
        </schema>
    "#;

    fn assertion_mut(child: &mut RuleChild) -> &mut Assertion {
        match child {
            RuleChild::Assertion(assertion) => assertion,
            RuleChild::Extends(_) => panic!("compiled rules contain no extends"),
        }
    }

    #[test]
    fn relative_patterns_become_rooted_descendant_searches() {
        let expr = parse("a/b").unwrap();
        let rooted = root_match_expression(&expr);
        assert!(
            matches!(rooted, Expr::Path(path) if path.start == PathStart::Root && path.steps[0].axis == Axis::DescendantOrSelf && path.steps.len() == 3)
        );
    }

    #[test]
    fn absolute_patterns_are_left_alone() {
        let expr = parse("/a/b").unwrap();
        assert_eq!(root_match_expression(&expr), expr);
    }

    #[test]
    fn unions_rewrite_each_branch() {
        let rooted = root_match_expression(&parse("a | b").unwrap());
        assert!(matches!(rooted, Expr::Binary(BinaryOp::Union, left, right)
            if matches!(*left, Expr::Path(ref path) if path.start == PathStart::Root)
            && matches!(*right, Expr::Path(ref path) if path.start == PathStart::Root)));
    }

    #[test]
    fn generation_selects_the_validators_patterns_and_phase_bindings() {
        let schema = Schema::from_str(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" defaultPhase="some">
                 <phase id="some"><let name="limit" value="3"/>
                   <active pattern="last"/><active pattern="first"/>
                 </phase>
                 <pattern id="first"/><pattern id="middle"/><pattern id="last"/>
               </schema>"#,
        )
        .unwrap();
        let (active, bindings) = schema
            .patterns_for_generation(&PhaseSelection::Default)
            .unwrap();
        assert_eq!(active.len(), 2);
        assert_eq!(active[0].id.as_deref(), Some("first"));
        assert_eq!(active[1].id.as_deref(), Some("last"));
        assert_eq!(bindings[0].name, "limit");
        let (all, bindings) = schema
            .patterns_for_generation(&PhaseSelection::All)
            .unwrap();
        assert_eq!(all.len(), 3);
        assert!(bindings.is_empty());
        assert!(matches!(
            schema.patterns_for_generation(&PhaseSelection::from("missing")),
            Err(Error::UnknownPhase { .. })
        ));
    }

    #[test]
    fn phase_resolution_and_activation_cover_every_selection_shape() {
        let model = SchemaModel {
            default_phase: Some("quick".into()),
            phases: vec![Phase {
                id: "quick".into(),
                actives: vec!["two".into()],
                ..Phase::default()
            }],
            patterns: vec![
                Pattern {
                    id: Some("one".into()),
                    ..Pattern::default()
                },
                Pattern {
                    id: Some("two".into()),
                    ..Pattern::default()
                },
                Pattern::default(),
            ],
            ..SchemaModel::default()
        };

        assert_eq!(resolve_phase(&model, &PhaseSelection::All).unwrap(), None);
        assert_eq!(
            resolve_phase(&model, &PhaseSelection::Default).unwrap(),
            Some("quick".into())
        );
        assert_eq!(
            resolve_phase(&model, &PhaseSelection::Named("#ALL".into())).unwrap(),
            None
        );
        assert_eq!(
            resolve_phase(&model, &PhaseSelection::Named("#DEFAULT".into())).unwrap(),
            Some("quick".into())
        );
        assert_eq!(active_patterns(&model, None).len(), 3);
        let active = active_patterns(&model, Some("quick"));
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].id.as_deref(), Some("two"));

        let empty = SchemaModel::default();
        assert_eq!(
            resolve_phase(&empty, &PhaseSelection::Default).unwrap(),
            None
        );
        assert_eq!(
            resolve_phase(&empty, &PhaseSelection::Named("#DEFAULT".into())).unwrap(),
            None
        );
        let error = resolve_phase(&empty, &PhaseSelection::Named("missing".into())).unwrap_err();
        assert!(error.to_string().contains("no phases"));
        let error = resolve_phase(&model, &PhaseSelection::Named("missing".into())).unwrap_err();
        assert!(error.to_string().contains("quick"));
    }

    #[test]
    fn match_fast_path_recognises_only_its_exact_shape() {
        let rooted = root_match_expression(&parse("a").unwrap());
        assert!(simple_descendant_test(&rooted).is_some());
        assert!(simple_descendant_test(&Expr::Literal("x".into())).is_none());
        assert!(simple_descendant_test(&parse("a").unwrap()).is_none());
        assert!(simple_descendant_test(&root_match_expression(&parse("a/b").unwrap())).is_none());
        assert!(simple_descendant_test(&root_match_expression(&parse("a[1]").unwrap())).is_none());
        assert!(
            simple_descendant_test(&root_match_expression(&parse("attribute::a").unwrap()))
                .is_none()
        );
        assert_eq!(
            root_match_expression(&Expr::Literal("x".into())),
            Expr::Literal("x".into())
        );
    }

    #[test]
    fn record_scoping_skips_matches_on_the_streaming_skeleton() {
        let schema = Schema::from_str(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern>
                   <rule context="root"><assert test="true()">m</assert></rule>
                   <rule context="item"><assert test="true()">m</assert></rule>
                   <rule context="item"><assert test="true()">m</assert></rule>
                 </pattern>
               </schema>"#,
        )
        .unwrap();
        let document = Document::from_str("<root><item/></root>").unwrap();
        let root = document.document_element().unwrap();
        let record = document.children(root)[0];
        let keys = Keys::new();
        let documents = Documents::new();
        let options = ValidateOptions::new();
        let report_size = ReportSize::new(&options);
        let run = Run {
            schema: &schema,
            checking_wrapper: false,
            document: &document,
            root: document.root(),
            keys: &keys,
            documents: &documents,
            time: ValidationTime::from_options(&options),
            options: &options,
            report: &report_size,
        };
        let mut variables = Variables::new();
        let mut failures = 0;
        let active = run_pattern_scoped_to_record(
            run,
            &schema.model.patterns[0],
            record,
            &mut variables,
            &mut failures,
        )
        .unwrap();
        assert_eq!(active.rules.len(), 1);
    }

    #[test]
    fn streaming_propagates_phase_record_and_record_scope_errors() {
        let schema = Schema::from_str(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern><rule context="item"><assert test="false()">m</assert></rule></pattern>
               </schema>"#,
        )
        .unwrap();
        let options = ValidateOptions::new().with_phase(PhaseSelection::from("missing"));
        assert!(validate_streaming(&schema, "<root/>".as_bytes(), &options).is_err());

        let mut schema = schema;
        schema.expressions.remove("false()");
        assert!(validate_streaming(
            &schema,
            "<root><item/></root>".as_bytes(),
            &ValidateOptions::new()
        )
        .is_err());

        let document = Document::from_str("<root><item/></root>").unwrap();
        let root = document.document_element().unwrap();
        let record = document.children(root)[0];
        let keys = Keys::new();
        let documents = Documents::new();
        let options = ValidateOptions::new();

        let mut schema = Schema::from_str(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern><let name="x" value="1"/><rule context="item"><assert test="true()">m</assert></rule></pattern>
               </schema>"#,
        )
        .unwrap();
        schema.expressions.remove("1");
        let report_size = ReportSize::new(&options);
        let run = Run {
            schema: &schema,
            checking_wrapper: false,
            document: &document,
            root: document.root(),
            keys: &keys,
            documents: &documents,
            time: ValidationTime::from_options(&options),
            options: &options,
            report: &report_size,
        };
        assert!(run_pattern_scoped_to_record(
            run,
            &schema.model.patterns[0],
            record,
            &mut Variables::new(),
            &mut 0,
        )
        .is_err());

        let mut schema = Schema::from_str(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern><rule context="item"><assert test="true()">m</assert></rule></pattern>
               </schema>"#,
        )
        .unwrap();
        schema.expressions.remove("item");
        let run = Run {
            schema: &schema,
            ..run
        };
        assert!(run_pattern_scoped_to_record(
            run,
            &schema.model.patterns[0],
            record,
            &mut Variables::new(),
            &mut 0,
        )
        .is_err());
    }

    #[test]
    fn external_document_failures_propagate_from_each_validation_pass() {
        let resolver = MemoryResolver::new().with("bad.xml", "<");
        let options = SchemaOptions::new().with_resolver(Arc::new(resolver));
        let schema = Schema::from_str_with(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern><rule context="root"><assert test="document('bad.xml')">m</assert></rule></pattern>
               </schema>"#,
            &options,
        )
        .unwrap();
        assert!(schema
            .validate(&Document::from_str("<root/>").unwrap())
            .is_err());

        let resolver = MemoryResolver::new().with("loaded.xml", "<loaded/>");
        let options = SchemaOptions::new().with_resolver(Arc::new(resolver));
        let schema = Schema::from_str_with(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xpath3">
                 <pattern><rule context="root"><assert test="if (exists(document('loaded.xml'))) then 1 eq (1, 2) else true()">m</assert></rule></pattern>
               </schema>"#,
            &options,
        )
        .unwrap();
        assert!(schema
            .validate(&Document::from_str("<root/>").unwrap())
            .is_err());

        for parallel in [false, true] {
            let resolver = MemoryResolver::new().with("external.xml", "<external/>");
            let options = SchemaOptions::new().with_resolver(Arc::new(resolver));
            let schema = Schema::from_str_with(
                r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xpath2">
                     <key name="k" match="external" use="1 eq (1, 2)"/>
                     <pattern documents="'external.xml'"><rule context="external"><assert test="true()">m</assert></rule></pattern>
                     <pattern><rule context="root"><assert test="true()">m</assert></rule></pattern>
                   </schema>"#,
                &options,
            )
            .unwrap();
            let validate = ValidateOptions::new().with_parallel_patterns(parallel);
            assert!(schema
                .validate_with(&Document::from_str("<root/>").unwrap(), &validate)
                .is_err());
        }

        let resolver = MemoryResolver::new().with("external.xml", "<");
        let options = SchemaOptions::new().with_resolver(Arc::new(resolver));
        let schema = Schema::from_str_with(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern documents="'external.xml'"><rule context="external"><assert test="true()">m</assert></rule></pattern>
               </schema>"#,
            &options,
        )
        .unwrap();
        assert!(schema
            .validate(&Document::from_str("<root/>").unwrap())
            .is_err());
    }

    #[test]
    fn defensive_runtime_model_edges_return_contextual_errors() {
        let document = Document::from_str("<a id='x'/>").unwrap();

        let mut schema = Schema::from_str(SCHEMA).unwrap();
        schema.model.patterns[0].rules[0].context = None;
        assert!(schema
            .validate(&document)
            .unwrap()
            .fired_rules()
            .next()
            .is_none());

        let mut schema = Schema::from_str(SCHEMA).unwrap();
        schema.model.patterns[0].rules[0].context = Some("forced".into());
        schema
            .expressions
            .insert("forced".into(), Expr::Literal("not nodes".into()));
        assert!(schema
            .validate(&document)
            .unwrap_err()
            .to_string()
            .contains("must select nodes"));

        let mut schema = Schema::from_str(SCHEMA).unwrap();
        assert!(matches!(
            schema.model.patterns[0].rules[0].body[0],
            RuleChild::Assertion(_)
        ));
        assertion_mut(&mut schema.model.patterns[0].rules[0].body[0]).subject =
            Some("forced".into());
        schema
            .expressions
            .insert("forced".into(), parse("$missing").unwrap());
        assert!(schema
            .validate(&document)
            .unwrap_err()
            .to_string()
            .contains("@subject"));
    }

    #[test]
    fn key_building_covers_node_atomic_and_error_results() {
        let document = Document::from_str("<a id='x'><value>v</value></a>").unwrap();
        let mut schema = Schema::from_str(SCHEMA).unwrap();
        schema.model.keys.push(Key {
            name: "k".into(),
            match_pattern: "forced-match".into(),
            use_expression: "forced-use".into(),
        });

        schema
            .expressions
            .insert("forced-match".into(), Expr::Literal("not nodes".into()));
        schema
            .expressions
            .insert("forced-use".into(), Expr::Literal("value".into()));
        assert!(schema
            .validate(&document)
            .unwrap_err()
            .to_string()
            .contains("must select nodes"));

        schema.expressions.insert(
            "forced-match".into(),
            root_match_expression(&parse("a").unwrap()),
        );
        schema
            .expressions
            .insert("forced-use".into(), parse("$missing").unwrap());
        assert!(schema
            .validate(&document)
            .unwrap_err()
            .to_string()
            .contains("@use"));

        schema
            .expressions
            .insert("forced-use".into(), Expr::Literal("constant".into()));
        assert!(schema.validate(&document).is_ok());
        schema
            .expressions
            .insert("forced-use".into(), parse("value").unwrap());
        assert!(schema.validate(&document).is_ok());
    }

    #[test]
    fn missing_diagnostic_and_property_ids_are_defensively_ignored() {
        let mut schema = Schema::from_str(SCHEMA).unwrap();
        assert!(matches!(
            schema.model.patterns[0].rules[0].body[0],
            RuleChild::Assertion(_)
        ));
        let assertion = assertion_mut(&mut schema.model.patterns[0].rules[0].body[0]);
        assertion.diagnostics.push("missing".into());
        assertion.properties.push("missing".into());
        let report = schema
            .validate(&Document::from_str("<a/>").unwrap())
            .unwrap();
        let finding = report.failures().next().unwrap();
        assert!(finding.diagnostics.is_empty());
        assert!(finding.properties.is_empty());
    }

    #[test]
    fn parallel_external_targets_phase_and_content_bindings_work_together() {
        let resolver = MemoryResolver::new().with("external.xml", "<external id='x'/>");
        let options = SchemaOptions::new().with_resolver(Arc::new(resolver));
        let schema = Schema::from_str_with(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" defaultPhase="quick">
                 <phase id="quick"><let name="phase">ready</let><active pattern="external"/><active pattern="local"/></phase>
                 <key name="by-id" match="external" use="@id"/>
                 <pattern id="external" documents="'external.xml'">
                   <rule context="external"><assert test="$phase = 'ready' and key('by-id', @id)">m</assert></rule>
                 </pattern>
                 <pattern id="local"><rule context="root"><assert test="$phase = 'ready'">m</assert></rule></pattern>
               </schema>"#,
            &options,
        )
        .unwrap();
        let validate_options = ValidateOptions::new().with_parallel_patterns(true);
        let report = schema
            .validate_with(&Document::from_str("<root/>").unwrap(), &validate_options)
            .unwrap();
        assert!(report.is_valid());
        assert_eq!(report.patterns.len(), 2);
    }

    #[test]
    fn message_expression_errors_keep_their_construct_name() {
        for name_content in [false, true] {
            let mut schema = Schema::from_str(SCHEMA).unwrap();
            assert!(matches!(
                schema.model.patterns[0].rules[0].body[0],
                RuleChild::Assertion(_)
            ));
            let assertion = assertion_mut(&mut schema.model.patterns[0].rules[0].body[0]);
            assertion.content = if name_content {
                vec![Content::Name {
                    path: Some("forced".into()),
                }]
            } else {
                vec![Content::ValueOf {
                    select: "forced".into(),
                }]
            };
            schema
                .expressions
                .insert("forced".into(), parse("$missing").unwrap());
            let error = schema
                .validate(&Document::from_str("<a/>").unwrap())
                .unwrap_err()
                .to_string();
            assert!(
                error.contains(if name_content {
                    "name/@path"
                } else {
                    "value-of/@select"
                }),
                "{error}"
            );
        }
    }

    #[test]
    fn document_discovery_has_a_hard_pass_limit() {
        #[derive(Debug)]
        struct ChainResolver;

        impl Resolver for ChainResolver {
            fn resolve(&self, href: &str, _base: Option<&str>) -> Result<String> {
                let number = href
                    .strip_prefix("doc")
                    .and_then(|rest| rest.strip_suffix(".xml"))
                    .and_then(|number| number.parse::<usize>().ok())
                    .unwrap_or(0);
                Ok(format!("<next href='doc{}.xml'/>", number + 1))
            }

            fn rebase(&self, _href: &str, _base: Option<&str>) -> Option<String> {
                None
            }
        }

        let mut expression = "document('doc0.xml')/next/@href".to_string();
        for _ in 1..=MAX_DOCUMENT_PASSES {
            expression = format!("document({expression})/next/@href");
        }
        let source = format!(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern><rule context="root"><assert test="count({expression}) &gt;= 0">m</assert></rule></pattern>
               </schema>"#
        );
        let options = SchemaOptions::new().with_resolver(Arc::new(ChainResolver));
        let schema = Schema::from_str_with(&source, &options).unwrap();
        let error = schema
            .validate(&Document::from_str("<root/>").unwrap())
            .unwrap_err()
            .to_string();
        assert!(error.contains("still discovering new documents"), "{error}");
    }

    #[test]
    fn runtime_expression_errors_are_attributed_to_their_schema_constructs() {
        let document = Document::from_str("<a>text</a>").unwrap();

        let mut schema = Schema::from_str(SCHEMA).unwrap();
        schema.model.keys.push(Key {
            name: "k".into(),
            match_pattern: "forced".into(),
            use_expression: "forced-use".into(),
        });
        schema
            .expressions
            .insert("forced".into(), parse("$missing").unwrap());
        schema
            .expressions
            .insert("forced-use".into(), Expr::Literal("x".into()));
        assert!(schema
            .validate(&document)
            .unwrap_err()
            .to_string()
            .contains("/@match"));

        let mut schema = Schema::from_str(SCHEMA).unwrap();
        schema.model.patterns[0].documents = Some("forced".into());
        schema
            .expressions
            .insert("forced".into(), parse("$missing").unwrap());
        assert!(schema
            .validate(&document)
            .unwrap_err()
            .to_string()
            .contains("pattern/@documents"));

        let mut schema = Schema::from_str(SCHEMA).unwrap();
        schema.model.patterns[0].rules[0].context = Some("forced".into());
        schema
            .expressions
            .insert("forced".into(), parse("$missing").unwrap());
        assert!(schema
            .validate(&document)
            .unwrap_err()
            .to_string()
            .contains("rule/@context"));

        let mut schema = Schema::from_str(SCHEMA).unwrap();
        schema.model.lets.push(Let {
            name: "broken".into(),
            value: LetValue::Expression("forced".into()),
        });
        schema
            .expressions
            .insert("forced".into(), parse("$missing").unwrap());
        assert!(schema
            .validate(&document)
            .unwrap_err()
            .to_string()
            .contains("schema/let"));

        let mut schema = Schema::from_str(SCHEMA).unwrap();
        assertion_mut(&mut schema.model.patterns[0].rules[0].body[0]).content =
            vec![Content::Name {
                path: Some("text-node".into()),
            }];
        schema
            .expressions
            .insert("text-node".into(), parse("text()").unwrap());
        assert!(schema.validate(&document).is_ok());
    }

    fn validation_with_missing_expression(body: &str, expression: &str) -> Error {
        let source =
            format!(r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">{body}</schema>"#);
        let mut schema = Schema::from_str(&source).unwrap();
        assert!(
            schema.expressions.remove(expression).is_some(),
            "{expression}"
        );
        schema
            .validate(&Document::from_str("<root id='x'><item/></root>").unwrap())
            .unwrap_err()
    }

    #[test]
    fn missing_compiled_expressions_propagate_from_every_validation_construct() {
        let cases = [
            (
                r#"<key name="k" match="item" use="@id"/>
                   <pattern><rule context="root"><assert test="true()">m</assert></rule></pattern>"#,
                "item",
            ),
            (
                r#"<key name="k" match="item" use="@id"/>
                   <pattern><rule context="root"><assert test="true()">m</assert></rule></pattern>"#,
                "@id",
            ),
            (
                r#"<pattern documents="'external.xml'"><rule context="root"><assert test="true()">m</assert></rule></pattern>"#,
                "'external.xml'",
            ),
            (
                r#"<pattern><let name="x" value="41"/><rule context="root"><assert test="true()">m</assert></rule></pattern>"#,
                "41",
            ),
            (
                r#"<pattern><rule context="root"><assert test="false()" subject=".">m</assert></rule></pattern>"#,
                ".",
            ),
            (
                r#"<pattern><rule context="root"><assert test="false()" diagnostics="d">m</assert></rule></pattern>
                   <diagnostics><diagnostic id="d"><value-of select="'diagnostic'"/></diagnostic></diagnostics>"#,
                "'diagnostic'",
            ),
            (
                r#"<pattern><rule context="root"><assert test="false()" properties="p">m</assert></rule></pattern>
                   <properties><property id="p"><value-of select="'property'"/></property></properties>"#,
                "'property'",
            ),
            (
                r#"<pattern><rule context="root"><let name="x"><value-of select="'binding'"/></let><assert test="true()">m</assert></rule></pattern>"#,
                "'binding'",
            ),
            (
                r#"<pattern><rule context="root"><assert test="false()"><name path="child::item"/></assert></rule></pattern>"#,
                "child::item",
            ),
            (
                r#"<pattern><rule context="root"><assert test="false()"><emph><value-of select="'nested'"/></emph></assert></rule></pattern>"#,
                "'nested'",
            ),
        ];

        for (body, expression) in cases {
            let error = validation_with_missing_expression(body, expression);
            assert!(error.to_string().contains("not compiled"), "{error}");
        }

        let error = validation_with_missing_expression(
            r#"<pattern><rule context="missing-context"><assert test="true()">m</assert></rule></pattern>"#,
            "missing-context",
        );
        assert!(error.to_string().contains("not compiled"));

        let mut schema = Schema::from_str(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" defaultPhase="p">
                 <phase id="p"><let name="x" value="99"/><active pattern="one"/></phase>
                 <pattern id="one"><rule context="root"><assert test="true()">m</assert></rule></pattern>
               </schema>"#,
        )
        .unwrap();
        schema.expressions.remove("99");
        assert!(schema
            .validate(&Document::from_str("<root/>").unwrap())
            .is_err());

        let mut schema = Schema::from_str(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern documents="'external.xml'"><rule context="external"><assert test="true()">m</assert></rule></pattern>
                 <pattern><rule context="root"><assert test="true()">m</assert></rule></pattern>
               </schema>"#,
        )
        .unwrap();
        schema.expressions.remove("'external.xml'");
        assert!(schema
            .validate_with(
                &Document::from_str("<root/>").unwrap(),
                &ValidateOptions::new().with_parallel_patterns(true),
            )
            .is_err());
    }

    #[test]
    fn worker_panics_become_validation_errors() {
        let panic: Box<dyn std::any::Any + Send> = Box::new("boom");
        assert!(worker_result::<()>(Err(panic))
            .unwrap_err()
            .to_string()
            .contains("worker thread panicked"));
        assert!(worker_result::<()>(Ok(Ok(()))).is_ok());
        assert!(std::panic::catch_unwind(|| {
            let mut child = RuleChild::Extends("base".into());
            let _ = assertion_mut(&mut child);
        })
        .is_err());
    }

    #[test]
    fn unit_engine_covers_caps_targets_subjects_messages_and_streaming_paths() {
        use crate::schema::MemoryResolver;
        use std::sync::Arc;

        let multi = Schema::from_str(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern id="p1"><rule context="root/item">
                   <assert test="false()" subject="child">first <name/> <name path="child"/> <value-of select="'v'"/></assert>
                   <assert test="false()" subject="missing">second</assert>
                 </rule></pattern>
                 <pattern id="p2"><rule context="item"><assert test="false()">third</assert></rule></pattern>
               </schema>"#,
        )
        .unwrap();
        let doc = Document::from_str("<root><item><child/></item></root>").unwrap();
        assert!(multi
            .validate_with(
                &doc,
                &ValidateOptions::new().with_phase(PhaseSelection::Named("missing".into())),
            )
            .is_err());
        let capped = multi
            .validate_with(&doc, &ValidateOptions::new().with_max_failures(1))
            .unwrap();
        assert_eq!(capped.count_failures(), 1);
        let full = multi.validate(&doc).unwrap();
        assert_eq!(full.count_failures(), 3);

        // Parallel pattern error propagation.
        let par_err = Schema::from_str(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
                 <pattern id="p1"><rule context="root"><assert test="true()">ok</assert></rule></pattern>
                 <pattern id="p2"><rule context="root"><assert test="(1 div 0) = 0">bad</assert></rule></pattern>
               </schema>"#,
        )
        .unwrap();
        assert!(par_err
            .validate_with(&doc, &ValidateOptions::new().with_parallel_patterns(true))
            .is_err());

        // `pattern/@documents` with node-set, sequence, resolved XML, and resolver error.
        let resolver = Arc::new(MemoryResolver::new().with("a.xml", "<a/>"));
        for (binding, docs_expr) in [
            ("", "@doc"),
            (" queryBinding=\"xslt2\"", "('a.xml', 'a.xml')"),
        ] {
            let s = Schema::from_str_with(
                &format!(
                    r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron"{binding}>
                         <pattern documents="{docs_expr}"><rule context="a"><assert test="true()">ok</assert></rule></pattern>
                       </schema>"#
                ),
                &crate::SchemaOptions::new().with_resolver(resolver.clone()),
            )
            .unwrap();
            assert!(s
                .validate(&Document::from_str("<root doc='a.xml'/>").unwrap())
                .is_ok());
        }
        let missing_target = Schema::from_str_with(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern documents="'absent.xml'"><rule context="a"><assert test="true()">ok</assert></rule></pattern>
               </schema>"#,
            &crate::SchemaOptions::new().with_resolver(resolver),
        )
        .unwrap();
        assert!(missing_target.validate(&doc).is_err());

        // Function item in <value-of> fails atomization.
        let fn_val = Schema::from_str(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt3">
                 <pattern><rule context="root"><assert test="false()"><value-of select="true#0"/></assert></rule></pattern>
               </schema>"#,
        )
        .unwrap();
        assert!(fn_val.validate(&doc).is_err());

        // Streaming record-scoped unclaimed record + record_fired_rules: false + max_failures.
        let stream_schema = Schema::from_str(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern><rule context="item"><assert test="@ok">bad</assert></rule></pattern>
               </schema>"#,
        )
        .unwrap();
        let stream_report = stream_schema
            .validate_streaming(
                &b"<root><other/><item ok='1'/><item/><item/></root>"[..],
                &ValidateOptions::new()
                    .with_record_fired_rules(false)
                    .with_max_failures(1),
            )
            .unwrap();
        assert_eq!(stream_report.count_failures(), 1);
    }
}
