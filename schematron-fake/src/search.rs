//! Builds a random document and hill-climbs until the schema accepts it.

use std::collections::{BTreeSet, HashMap};

use schematron_core::schema::{Content, Let, LetValue, Pattern};
use schematron_core::validate::ValidationSnapshot;
use schematron_core::xpath::{parse, BinaryOp, Expr, PathExpr, PathStart, Value, Variables};
use schematron_core::xpath::{Axis, NodeTest, Step};
use schematron_core::Error as CoreError;
use schematron_core::{Document, Schema, ValidateOptions};

use crate::analyze::{flatten, literal, reference_target, resolve, target_path, Model, Slot};
use crate::rng::Rng;
use crate::tree::Node;
use crate::values;
use crate::{Error, Fake, Options};

/// Candidates without improvement before starting again from a new document.
const STALL: usize = 400;
/// Keeps a schema with recursive names from growing without bound.
const MAX_DEPTH: usize = 6;
/// The document element plus up to 200 descendants.
const MAX_ELEMENTS: usize = 201;

#[derive(Clone)]
struct Failure {
    /// The node the rule fired on, in the validator's location syntax.
    location: String,
    /// The active pattern and rule. External documents cannot be repaired here.
    rule: Option<(usize, usize)>,
    test: String,
    message: String,
}

struct Judged {
    outcome: Outcome,
    snapshot: ValidationSnapshot,
}

/// Keep the winning candidate's findings without retaining the external
/// documents and indexes used to repair the current candidate.
#[derive(Clone)]
struct Outcome {
    failures: Vec<Failure>,
    unfired: Vec<String>,
    reports: usize,
}

impl Outcome {
    /// What to keep: validity first, then rule coverage, then quiet reports.
    fn score(&self) -> (usize, usize, usize) {
        (self.failures.len(), self.unfired.len(), self.reports)
    }

    /// Where to climb from: coverage first, or the quickest way to "fix" a
    /// failure would be to delete the element that the rule checks.
    fn climb(&self) -> (usize, usize, usize) {
        (self.unfired.len(), self.failures.len(), self.reports)
    }
}

struct Search<'a> {
    schema: &'a Schema,
    model: Model,
    active: Vec<&'a Pattern>,
    /// First competing rule per context, indexed once for all candidates.
    rules: Vec<HashMap<&'a str, usize>>,
    phase_lets: &'a [Let],
    base_uri: Option<&'a str>,
    validate: ValidateOptions,
    rng: Rng,
}

pub(crate) fn search(schema: &Schema, options: &Options) -> Result<Fake, Error> {
    let mut search = Search::new(schema, options)?;
    let shadowed = shadowed_rules(&search.active);
    let root = search.root_name();

    let mut best: Option<(Node, Outcome)> = None;
    // Where to climb from. Not judged when an expression raised on it.
    let mut current: Option<(Node, Option<Judged>)> = None;
    let mut stalled = 0;
    let mut raised = None;
    for _ in 0..options.attempts.max(1) {
        let candidate = match &current {
            Some((tree, judged)) if stalled < STALL => search.mutate(tree, judged.as_ref()),
            _ => {
                stalled = 0;
                current = None;
                search.build(&root)
            }
        };
        let judged = match search.judge(&candidate) {
            Ok(judged) => judged,
            // A bad value can make an expression raise. The next candidate
            // changes something in this one, unless a better one is known.
            Err(e @ (CoreError::XPathEval { .. } | CoreError::Resolve { .. })) => {
                raised = Some(e);
                stalled += 1;
                if current.as_ref().is_none_or(|(_, judged)| judged.is_none()) {
                    current = Some((candidate, None));
                }
                continue;
            }
            // Anything else would happen to every candidate.
            Err(e) => return Err(Error::Schematron(e)),
        };
        let score = judged.outcome.score();
        if score == (0, 0, 0) {
            best = Some((candidate, judged.outcome));
            break;
        }
        if best.as_ref().is_none_or(|(_, b)| score < b.score()) {
            best = Some((candidate.clone(), judged.outcome.clone()));
        }
        match &current {
            Some((_, Some(c))) if judged.outcome.climb() > c.outcome.climb() => stalled += 1,
            Some((_, Some(c))) => {
                stalled = if judged.outcome.climb() < c.outcome.climb() {
                    0
                } else {
                    stalled + 1
                };
                current = Some((candidate, Some(judged)));
            }
            _ => {
                stalled = 0;
                current = Some((candidate, Some(judged)));
            }
        }
        // Valid already: stop looking for better coverage once it stops coming.
        if stalled >= STALL && best.as_ref().is_some_and(|(_, b)| b.failures.is_empty()) {
            break;
        }
    }

    match best {
        Some((tree, outcome)) if outcome.failures.is_empty() => Ok(Fake {
            xml: tree.to_xml(&search.model.namespaces),
            unfired: outcome
                .unfired
                .into_iter()
                .chain(shadowed)
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect(),
        }),
        Some((_, outcome)) => Err(Error::Unsatisfied {
            attempts: options.attempts,
            failures: outcome
                .failures
                .iter()
                .map(|f| format!("  {}: {} [test: {}]", f.location, f.message, f.test))
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect(),
        }),
        // Every candidate made an expression raise.
        None => Err(Error::Unsatisfied {
            attempts: options.attempts,
            failures: raised.iter().map(|e| format!("  {e}")).collect(),
        }),
    }
}

/// Rules that an earlier rule of the same pattern, with the same context, keeps
/// from ever firing. The search cannot do anything about these.
fn shadowed_rules(active: &[&Pattern]) -> Vec<String> {
    let mut shadowed = Vec::new();
    for (index, pattern) in active.iter().enumerate() {
        let mut seen = BTreeSet::new();
        for context in pattern.rules.iter().filter_map(|r| r.context.as_ref()) {
            if !seen.insert(context) {
                shadowed.push(rule_label(active, index, context));
            }
        }
    }
    shadowed
}

fn rule_label(active: &[&Pattern], index: usize, context: &str) -> String {
    if active.iter().enumerate().any(|(other, p)| {
        other != index
            && p.rules
                .iter()
                .any(|r| r.context.as_deref() == Some(context))
    }) {
        let label = active[index]
            .id
            .clone()
            .unwrap_or_else(|| (index + 1).to_string());
        format!("{context} (pattern {label})")
    } else {
        context.to_string()
    }
}

impl<'a> Search<'a> {
    fn new(schema: &'a Schema, options: &'a Options) -> Result<Self, Error> {
        let (active, phase_lets) = schema.patterns_for_generation(&options.phase)?;
        let mut model = Model::new(&schema.model().namespaces);
        let mut rules = Vec::new();
        for (index, pattern) in active.iter().enumerate() {
            model.read_pattern(index, pattern, &schema.model().lets, phase_lets);
            let mut first = HashMap::new();
            for (r, rule) in pattern.rules.iter().enumerate() {
                if let Some(context) = &rule.context {
                    first.entry(context.as_str()).or_insert(r);
                }
            }
            rules.push(first);
        }
        if model.elements.is_empty() {
            return Err(Error::NoElements);
        }
        Ok(Self {
            schema,
            model,
            active,
            rules,
            phase_lets,
            base_uri: options.base_uri.as_deref(),
            validate: ValidateOptions::new().with_phase(options.phase.clone()),
            rng: Rng::new(options.seed),
        })
    }

    /// Picks the document element, and hangs everything else under it so that
    /// each rule has somewhere to match.
    fn root_name(&mut self) -> String {
        let elements = &self.model.elements;
        let contained: BTreeSet<&String> = elements
            .iter()
            .flat_map(|(name, e)| e.children.iter().filter(move |c| *c != name))
            .collect();
        let reach = |name: &String| {
            let mut seen = BTreeSet::from([name]);
            let mut queue = vec![name];
            while let Some(next) = queue.pop() {
                for child in &elements[next].children {
                    if seen.insert(child) {
                        queue.push(child);
                    }
                }
            }
            seen.len()
        };
        let best = |names: &mut dyn Iterator<Item = &String>| {
            names
                .max_by_key(|name| (reach(name), self.model.tops.contains(name)))
                .cloned()
        };
        let absolute = best(&mut self.model.absolute.iter());
        let is_absolute = absolute.is_some();
        let mut root = absolute
            .or_else(|| best(&mut elements.keys().filter(|n| !contained.contains(n))))
            .or_else(|| best(&mut elements.keys()))
            .unwrap_or_default();
        let mut orphans: Vec<String> = elements
            .keys()
            .filter(|name| !contained.contains(name) && **name != root)
            .cloned()
            .collect();
        // `line[@type='x']` and `line` need two lines, so something must hold them.
        if !is_absolute && self.model.variants.iter().any(|(name, _)| *name == root) {
            let mut wrapper = "root".to_string();
            while self.model.elements.contains_key(&wrapper) {
                wrapper.push('_');
            }
            orphans.push(std::mem::replace(&mut root, wrapper));
        }
        // The root takes the attributes that a context names on any element.
        for values in [&mut self.model.hints, &mut self.model.typed] {
            let loose: Vec<_> = values
                .iter()
                .filter(|((element, _), _)| element.is_empty())
                .map(|((_, attribute), values)| (attribute.clone(), values.clone()))
                .collect();
            for (attribute, loose) in loose {
                let slot = (root.clone(), attribute);
                values.entry(slot).or_default().extend(loose);
            }
        }
        let shape = self.model.elements.entry(root.clone()).or_default();
        shape.children.extend(orphans);
        shape.attributes.append(&mut self.model.loose);
        root
    }

    fn value(&mut self, slot: &Slot) -> String {
        let loose = slot
            .1
            .as_ref()
            .filter(|_| !slot.0.is_empty())
            .map(|attribute| (String::new(), Some(attribute.clone())));
        let typed = self
            .model
            .typed
            .get(slot)
            .or_else(|| loose.as_ref().and_then(|key| self.model.typed.get(key)));
        if let Some(typed) = typed {
            let typed: Vec<&String> = typed.iter().collect();
            if self.rng.below(10) < 9 {
                return self.rng.pick(&typed).copied().cloned().unwrap_or_default();
            }
        }
        let hints: Vec<&String> = self
            .model
            .hints
            .get(slot)
            .or_else(|| loose.as_ref().and_then(|key| self.model.hints.get(key)))
            .into_iter()
            .flatten()
            .collect();
        if !hints.is_empty() && self.rng.below(10) < 7 {
            return self.rng.pick(&hints).copied().cloned().unwrap_or_default();
        }
        values::by_name(slot.1.as_ref().unwrap_or(&slot.0), &mut self.rng)
    }

    /// Whether siblings of this name are expected: a bare value such as
    /// `total` normally appears once, a structured `line` many times.
    fn repeats(&self, name: &str) -> bool {
        self.model.repeated.contains(name)
            || self
                .model
                .elements
                .get(name)
                .is_some_and(|e| !e.attributes.is_empty() || !e.children.is_empty())
    }

    fn element(&mut self, name: &str, path: &mut Vec<String>, budget: &mut usize) -> Node {
        let mut node = Node::new(name);
        let shape = self.model.elements.entry(name.to_string()).or_default();
        let attributes: Vec<String> = shape.attributes.iter().cloned().collect();
        let children: Vec<String> = shape.children.iter().cloned().collect();
        for attribute in attributes {
            let value = self.value(&(name.to_string(), Some(attribute.clone())));
            node.attributes.push((attribute, value));
        }
        if children.is_empty() {
            let slot = (name.to_string(), None);
            // An element known only by its attributes stays empty.
            if node.attributes.is_empty() || self.model.hints.contains_key(&slot) {
                node.text = self.value(&slot);
            }
        }
        path.push(name.to_string());
        for child in children {
            if path.len() >= MAX_DEPTH || path.iter().filter(|p| **p == child).count() > 2 {
                continue;
            }
            let copies = if self.repeats(&child) {
                1 + self.rng.below(3)
            } else {
                1
            };
            for _ in 0..copies {
                if *budget == 0 {
                    break;
                }
                *budget -= 1;
                node.children.push(self.element(&child, path, budget));
            }
            let variants: Vec<_> = self
                .model
                .variants
                .iter()
                .filter(|(element, _)| *element == child)
                .cloned()
                .collect();
            for (_, fixed) in variants {
                if *budget > 0 {
                    *budget -= 1;
                    let mut variant = self.element(&child, path, budget);
                    for (attribute, value) in fixed {
                        variant.set_attribute(&attribute, value);
                    }
                    node.children.push(variant);
                }
            }
        }
        path.pop();
        node
    }

    fn build(&mut self, root: &str) -> Node {
        let mut budget = MAX_ELEMENTS - 1;
        let mut node = self.element(root, &mut Vec::new(), &mut budget);
        for (element, fixed) in self.model.variants.clone() {
            if element == root {
                for (attribute, value) in fixed {
                    node.set_attribute(&attribute, value);
                }
            }
        }
        node
    }

    fn judge(&self, tree: &Node) -> schematron_core::Result<Judged> {
        let mut document = Document::from_str(&tree.to_xml(&self.model.namespaces))?;
        if let Some(uri) = self.base_uri {
            document.set_base_uri(uri);
        }
        let (report, indices, snapshot) = self
            .schema
            .validate_for_generation(document, &self.validate)?;
        let mut fired = BTreeSet::new();
        let mut failures = Vec::new();
        for (run, index) in report.patterns.iter().zip(indices) {
            for rule in &run.rules {
                let identity = self.rules[index].get(rule.context.as_str()).and_then(|&r| {
                    fired.insert((index, r));
                    run.documents.is_none().then_some((index, r))
                });
                for assertion in &rule.assertions {
                    if assertion.kind == schematron_core::validate::ResultKind::FailedAssert {
                        failures.push(Failure {
                            location: rule.location.clone(),
                            rule: identity,
                            test: assertion.test.clone(),
                            message: assertion.text.trim().to_string(),
                        });
                    }
                }
            }
        }
        let mut unfired = Vec::new();
        for (index, rules) in self.rules.iter().enumerate() {
            for (&context, &r) in rules {
                if !fired.contains(&(index, r)) {
                    unfired.push(rule_label(&self.active, index, context));
                }
            }
        }
        Ok(Judged {
            outcome: Outcome {
                failures,
                unfired,
                reports: report.reports().count(),
            },
            snapshot,
        })
    }

    fn mutate(&mut self, tree: &Node, judged: Option<&Judged>) -> Node {
        let mut next = tree.clone();
        let Some(judged) = judged else {
            self.disturb(&mut next);
            return next;
        };
        let failure = self.rng.pick(&judged.outcome.failures);
        let repaired = match failure {
            Some(failure) if self.rng.below(10) < 7 => self.repair(&mut next, judged, failure),
            _ => false,
        };
        if !repaired {
            self.disturb(&mut next);
        }
        next
    }

    /// Changes something the failing test reads.
    fn repair(&mut self, tree: &mut Node, judged: &Judged, failure: &Failure) -> bool {
        let (Some(rule), Ok(test)) = (failure.rule, parse(&failure.test)) else {
            return false;
        };
        let addresses = locations(tree, judged.snapshot.document());
        let Some((context, attribute)) = addresses.get(&failure.location) else {
            return false;
        };
        if let Some((mut path, value)) = self
            .reference(&test, rule, judged)
            .or_else(|| self.computed_match(&test, failure, judged))
        {
            if failure.location == "/" {
                path.start = PathStart::Root;
            }
            return self.write_path(tree, context, attribute.as_ref(), &path, Some(value));
        }
        let mut reads = Reads::default();
        let bindings = self.model.bindings.get(&rule);
        reads.collect(&test, bindings.map_or(&[], Vec::as_slice));
        if failure.location == "/" {
            let sides = reads.comparisons.iter_mut().flat_map(|(a, b)| [a, b]);
            let paths = sides.filter_map(|side| side.path.as_mut());
            for path in paths.chain(&mut reads.paths) {
                path.start = PathStart::Root;
            }
        }

        // `total = sum(line/@amount)`: compute one side and write it to the other.
        if !reads.comparisons.is_empty() && self.rng.below(2) == 0 {
            let (left, right) = &reads.comparisons[self.rng.below(reads.comparisons.len())];
            for (target, source) in [(left, right), (right, left)] {
                let Some(path) = &target.path else {
                    continue;
                };
                let Some(value) = self.compute(&source.expression, failure, judged) else {
                    continue;
                };
                // A missing lookup has no value to copy. Fill its reference
                // first, then recompute the comparison on the next candidate.
                if value.as_node_set().is_some_and(<[_]>::is_empty) {
                    let Some((mut reference, id)) =
                        self.reference(&source.expression, rule, judged)
                    else {
                        // Do not overwrite an existing value with the string
                        // conversion of a missing node. Try the other side.
                        continue;
                    };
                    if failure.location == "/" {
                        reference.start = PathStart::Root;
                    }
                    return self.write_path(
                        tree,
                        context,
                        attribute.as_ref(),
                        &reference,
                        Some(id),
                    );
                }
                let value = value.to_xpath_string(judged.snapshot.document());
                let value = match (value.trim().parse::<f64>(), self.rng.below(5)) {
                    (Ok(n), 1) => schematron_core::xpath::format_number(n + 1.0),
                    (Ok(n), 2) => schematron_core::xpath::format_number(n - 1.0),
                    (Ok(n), 3) => schematron_core::xpath::format_number(n + 0.01),
                    _ => value,
                };
                return self.write_path(tree, context, attribute.as_ref(), path, Some(value));
            }
        }
        let count = reads.paths.len();
        let Some(path) = reads.paths.get(self.rng.below(count)) else {
            return false;
        };
        self.write_path(tree, context, attribute.as_ref(), path, None)
    }

    /// Choose a reference from the same validation pass that found the failure.
    fn reference(
        &mut self,
        test: &Expr,
        rule: (usize, usize),
        judged: &Judged,
    ) -> Option<(PathExpr, String)> {
        let bindings = self.model.bindings.get(&rule)?;
        let mut lookup = test;
        loop {
            match lookup {
                Expr::Path(path) => {
                    let PathStart::Expr(inner, _) = &path.start else {
                        return None;
                    };
                    lookup = inner;
                }
                Expr::Function { name, args } if matches!(name.as_str(), "exists" | "boolean") => {
                    lookup = args.first()?;
                }
                _ => break,
            }
        }
        let Expr::Function { name, args } = lookup else {
            return None;
        };
        let (argument, values) = match (name.as_str(), args.as_slice()) {
            ("key", [name, argument]) => {
                let key = literal(name, bindings)?;
                (argument, judged.snapshot.key_values(&key))
            }
            ("id", [argument]) => (argument, judged.snapshot.id_values()),
            _ => return None,
        };
        let longest = values.iter().map(|value| value.len()).max()?;
        let (path, prefix, suffix) = reference_target(argument, bindings, longest)?;
        let candidates: Vec<_> = values
            .into_iter()
            .filter_map(|s| s.strip_prefix(&prefix)?.strip_suffix(&suffix))
            .collect();
        Some((path, (*self.rng.pick(&candidates)?).to_string()))
    }

    /// Sample a value for a failing `matches()` assertion at the node where it
    /// fired, covering both computed patterns and wildcard rule contexts.
    fn computed_match(
        &mut self,
        test: &Expr,
        failure: &Failure,
        judged: &Judged,
    ) -> Option<(PathExpr, String)> {
        let Expr::Function { name, args } = test else {
            return None;
        };
        if name != "matches" {
            return None;
        }
        let bindings = self.model.bindings.get(&failure.rule?)?;
        let path = target_path(args.first()?, bindings)?;
        let string = |arg| {
            self.compute(arg, failure, judged)
                .map(|value| value.to_xpath_string(judged.snapshot.document()))
        };
        let pattern = string(args.get(1)?)?;
        let flags = match args.get(2) {
            Some(arg) => string(arg)?,
            None => String::new(),
        };
        let examples = crate::pattern::examples(&pattern, &flags);
        Some((path, self.rng.pick(&examples)?.clone()))
    }

    /// Evaluates `expression` where a failing rule fired, with its variables.
    fn compute(&self, expression: &Expr, failure: &Failure, judged: &Judged) -> Option<Value> {
        let document = judged.snapshot.document();
        let node = document
            .all_nodes_in_document_order()
            .into_iter()
            .find(|&n| document.location(n) == failure.location)?;
        let model = self.schema.model();
        let mut variables = Variables::new();
        let (index, rule) = failure.rule?;
        let pattern = self.active[index];
        let outer = model
            .lets
            .iter()
            .chain(self.phase_lets)
            .chain(&pattern.lets);
        let bindings = outer.map(|binding| (document.root(), binding)).chain(
            pattern.rules[rule]
                .lets
                .iter()
                .map(|binding| (node, binding)),
        );
        for (focus, binding) in bindings {
            let value = match &binding.value {
                LetValue::Expression(source) => judged.snapshot.evaluate(
                    self.schema,
                    focus,
                    &variables,
                    &parse(source).ok()?,
                )?,
                LetValue::Content(content) => {
                    // A rich message needs the validator's rendering context.
                    // Never let an outer variable of the same name leak through.
                    let [Content::Text(text)] = content.as_slice() else {
                        return None;
                    };
                    Value::String(text.clone())
                }
            };
            variables.bind(binding.name.clone(), value);
        }
        judged
            .snapshot
            .evaluate(self.schema, node, &variables, expression)
    }

    /// Follows `path` from `context`, or from `attribute` of it, then writes `value` there. With no value,
    /// picks one, or adds or removes what the path names.
    fn write_path(
        &mut self,
        tree: &mut Node,
        context: &[usize],
        attribute: Option<&String>,
        path: &PathExpr,
        value: Option<String>,
    ) -> bool {
        let mut address = context.to_vec();
        let mut attribute = attribute.cloned();
        if matches!(path.start, PathStart::Root) {
            address.clear();
            attribute = None;
        }
        for (index, step) in path.steps.iter().enumerate() {
            if step.node_test == NodeTest::Text {
                return attribute.is_none()
                    && index + 1 == path.steps.len()
                    && self.write_text(tree, &address, step, value);
            }
            if step.axis == Axis::Parent {
                if attribute.take().is_none() && address.pop().is_none() {
                    return false;
                }
                continue;
            }
            let NodeTest::Name(name) = &step.node_test else {
                continue;
            };
            if attribute.is_some() {
                return false;
            }
            let name = self.model.name(name);
            match step.axis {
                Axis::Attribute => attribute = Some(name),
                Axis::Child | Axis::Descendant => {
                    // An absolute path's first step names the root itself.
                    if matches!(path.start, PathStart::Root) && index == 0 {
                        continue;
                    }
                    let node = tree.at_mut(&address);
                    let matching: Vec<usize> = (0..node.children.len())
                        .filter(|&i| node.children[i].name == name)
                        .collect();
                    let last = index + 1 == path.steps.len();
                    let another = last && value.is_none() && self.repeats(&name);
                    if matching.is_empty() || (another && self.rng.below(4) == 0) {
                        // Reserve the new child before expanding its shape.
                        let room = MAX_ELEMENTS - tree.element_count();
                        if room == 0 {
                            return false;
                        }
                        let mut budget = (room - 1).min(8);
                        let child = self.element(&name, &mut Vec::new(), &mut budget);
                        tree.at_mut(&address).children.push(child);
                        return true;
                    }
                    let chosen = matching[self.rng.below(matching.len())];
                    if last && value.is_none() && self.rng.below(5) == 0 {
                        node.remove_child(chosen);
                        return true;
                    }
                    address.push(chosen);
                }
                _ => return false,
            }
        }
        let node = tree.at_mut(&address);
        let slot = (node.name.clone(), attribute.clone());
        if let Some(attribute) = attribute {
            if value.is_none() && self.rng.below(8) == 0 {
                node.attributes.retain(|(n, _)| *n != attribute);
                return true;
            }
            let value = value.unwrap_or_else(|| self.fresh(&slot));
            node.set_attribute(&attribute, value);
        } else if node.children.is_empty() {
            node.text = value.unwrap_or_else(|| self.fresh(&slot));
        } else {
            return false;
        }
        true
    }

    /// Text positions count nonempty runs in axis order. Only consider the
    /// gaps that actually exist, even for a very large numeric predicate.
    fn write_text(
        &mut self,
        tree: &mut Node,
        address: &[usize],
        step: &Step,
        value: Option<String>,
    ) -> bool {
        let (node, gaps): (_, Vec<usize>) = match (step.axis, address.split_last()) {
            (Axis::Child, _) => {
                let node = tree.at_mut(address);
                let gaps = (0..=node.children.len()).collect();
                (node, gaps)
            }
            (Axis::FollowingSibling, Some((&i, parent))) => {
                let node = tree.at_mut(parent);
                let gaps = (i + 1..=node.children.len()).collect();
                (node, gaps)
            }
            (Axis::PrecedingSibling, Some((&i, parent))) => {
                (tree.at_mut(parent), (0..=i).rev().collect())
            }
            _ => return false,
        };
        let gap = match step.predicates.as_slice() {
            [] if node.has_text(gaps[0]) => gaps[self.rng.below(gaps.len())],
            [] => gaps[0],
            [Expr::Function { name, .. }] if name == "last" => gaps[gaps.len() - 1],
            [Expr::Number(number, _)] => {
                let Some(position) = schematron_core::xpath::format_number(*number)
                    .parse::<usize>()
                    .ok()
                    .and_then(|n| n.checked_sub(1))
                    .filter(|&n| n < gaps.len())
                else {
                    return false;
                };
                let existing = gaps
                    .iter()
                    .copied()
                    .filter(|&gap| node.has_text(gap))
                    .nth(position);
                match existing {
                    // A later run may have been written first. Try inserting
                    // the missing earlier run as well as editing in place.
                    Some(gap) if gap == gaps[position] || self.rng.below(2) == 0 => gap,
                    Some(_) => gaps[position],
                    None => *gaps
                        .iter()
                        .find(|&&gap| !node.has_text(gap))
                        .expect("room for a missing text node"),
                }
            }
            _ => return false,
        };
        let text = value.unwrap_or_else(|| self.fresh(&(node.name.clone(), None)));
        *node.text_mut(gap) = text;
        true
    }

    fn fresh(&mut self, slot: &Slot) -> String {
        if !self.model.typed.contains_key(slot) && self.rng.below(4) == 0 {
            values::generic(&mut self.rng)
        } else {
            self.value(slot)
        }
    }

    /// An undirected change: rewrite a value, or drop or copy an element.
    fn disturb(&mut self, tree: &mut Node) {
        let addresses = tree.addresses();
        let address = &addresses[self.rng.below(addresses.len())];
        let choice = self.rng.below(4);
        if choice < 2 {
            let node = tree.at_mut(address);
            let name = node.name.clone();
            if !node.attributes.is_empty() {
                let index = self.rng.below(node.attributes.len());
                let slot = (name, Some(node.attributes[index].0.clone()));
                node.attributes[index].1 = self.fresh(&slot);
            } else if node.children.is_empty() {
                node.text = self.fresh(&(name, None));
            }
        } else if let Some((&index, parent)) = address.split_last() {
            let room = MAX_ELEMENTS - addresses.len();
            let node = tree.at_mut(parent);
            if choice == 2 {
                node.remove_child(index);
            } else if self.repeats(&node.children[index].name)
                && node.children[index].element_count() <= room
            {
                node.copy_child(index);
            }
        }
    }
}

/// An element's address in the tree, and the name of an attribute of it.
type Address = (Vec<usize>, Option<String>);

/// Maps the validator's location strings back to addresses in the tree.
fn locations(tree: &Node, document: &Document) -> HashMap<String, Address> {
    let mut map = HashMap::from([("/".to_string(), (Vec::new(), None))]);
    let root = document.document_element();
    let mut queue: Vec<_> = root
        .map(|root| (tree, root, Vec::new()))
        .into_iter()
        .collect();
    while let Some((node, id, address)) = queue.pop() {
        let elements = document
            .children(id)
            .iter()
            .filter(|&&c| document.kind(c) == schematron_core::xml::NodeKind::Element);
        for (index, (child, &child_id)) in node.children.iter().zip(elements).enumerate() {
            let mut next = address.clone();
            next.push(index);
            queue.push((child, child_id, next));
        }
        for ((name, _), &attribute) in node.attributes.iter().zip(document.attributes(id)) {
            let here = (address.clone(), Some(name.clone()));
            map.insert(document.location(attribute), here);
        }
        map.insert(document.location(id), (address, None));
    }
    map
}

/// One side of a comparison, and the path it reads if it is one.
struct Side {
    expression: Expr,
    path: Option<PathExpr>,
}

/// The comparisons in a test, and every path it reads.
#[derive(Default)]
struct Reads {
    comparisons: Vec<(Side, Side)>,
    paths: Vec<PathExpr>,
}

impl Reads {
    fn collect(&mut self, expression: &Expr, bindings: &[(String, Expr)]) {
        match expression {
            Expr::Path(path) => self.paths.extend(flatten(path, bindings)),
            Expr::Variable(name) => {
                if let Some((value, earlier)) = resolve(name, bindings) {
                    self.collect(value, earlier);
                }
            }
            Expr::Binary(op, left, right) => {
                if matches!(
                    op,
                    BinaryOp::Equal
                        | BinaryOp::Less
                        | BinaryOp::LessEqual
                        | BinaryOp::Greater
                        | BinaryOp::GreaterEqual
                        | BinaryOp::ValueEqual
                        | BinaryOp::ValueLess
                        | BinaryOp::ValueLessEqual
                        | BinaryOp::ValueGreater
                        | BinaryOp::ValueGreaterEqual
                ) {
                    let side = |expression: &Expr| Side {
                        expression: expression.clone(),
                        path: target_path(expression, bindings),
                    };
                    self.comparisons.push((side(left), side(right)));
                }
                self.collect(left, bindings);
                self.collect(right, bindings);
            }
            Expr::Chain(first, rest) => {
                self.collect(first, bindings);
                for (_, operand) in rest {
                    self.collect(operand, bindings);
                }
            }
            Expr::Function { args, .. } | Expr::Sequence(args) => {
                for argument in args {
                    self.collect(argument, bindings);
                }
            }
            Expr::Negate(inner) | Expr::Arrow(inner) | Expr::TypeOp { value: inner, .. } => {
                self.collect(inner, bindings);
            }
            Expr::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.collect(condition, bindings);
                self.collect(then_branch, bindings);
                self.collect(else_branch, bindings);
            }
            Expr::For {
                variable,
                input,
                body,
            }
            | Expr::Let {
                variable,
                value: input,
                body,
            }
            | Expr::Quantified {
                variable,
                input,
                test: body,
                ..
            } => {
                self.collect(input, bindings);
                let mut bindings = bindings.to_vec();
                bindings.push((variable.to_string(), input.as_ref().clone()));
                self.collect(body, &bindings);
            }
            _ => {}
        }
    }
}

#[test]
fn repair_declines_missing_locations_and_failed_bindings() {
    let schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
        <pattern><rule context="r"><let name="x" value="xs:integer(@a)"/>
        <assert test="@b = $x">wrong b</assert></rule></pattern></schema>"#,
    )
    .unwrap();
    let options = Options::new();
    let mut search = Search::new(&schema, &options).unwrap();
    let mut tree = Node::new("r");
    tree.attributes.push(("a".into(), "42".into()));
    let mut judged = search.judge(&tree).unwrap();
    let mut failure = judged.outcome.failures.pop().unwrap();
    let empty = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron"><pattern/></schema>"#,
    )
    .unwrap();
    judged.snapshot = empty
        .validate_for_generation(
            Document::from_str("<r a='unknown'/>").unwrap(),
            &search.validate,
        )
        .unwrap()
        .2;
    assert!(search
        .compute(&parse("$x").unwrap(), &failure, &judged)
        .is_none());
    let rule = failure.rule.take();
    assert!(search
        .compute(&parse("$x").unwrap(), &failure, &judged)
        .is_none());
    failure.rule = rule;
    failure.location = "/missing".into();
    assert!(search
        .compute(&parse("$x").unwrap(), &failure, &judged)
        .is_none());
    assert!(!search.repair(&mut tree, &judged, &failure));
    failure.test = "(".into();
    assert!(!search.repair(&mut tree, &judged, &failure));
}

#[test]
fn lookup_repair_respects_filtered_keys_and_computed_values() {
    let schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
          <key name="active" match="part[@active]" use="@id"/>
          <key name="computed" match="part" use="concat('x', @id)"/>
          <pattern><rule context="part"><assert test="id(@ref)">ref</assert></rule></pattern>
        </schema>"#,
    )
    .unwrap();
    let options = Options::new();
    let mut search = Search::new(&schema, &options).unwrap();
    let mut tree = Node::new("part");
    tree.set_attribute("id", "item-1".to_string());
    let judged = search.judge(&tree).unwrap();
    for source in [
        "key('computed', @ref)",
        "boolean(key('computed', @ref)/@id)",
        "exists(key('computed', @ref))",
    ] {
        let (path, value) = search
            .reference(&parse(source).unwrap(), (0, 0), &judged)
            .unwrap();
        assert_eq!(value, "xitem-1");
        assert_eq!(path, target_path(&parse("@ref").unwrap(), &[]).unwrap());
    }
    for source in [
        "key('active', @ref)",
        "key(@name, @ref)",
        "id(concat('x', @ref))",
    ] {
        assert!(
            search
                .reference(&parse(source).unwrap(), (0, 0), &judged)
                .is_none(),
            "{source}"
        );
    }
    let direct = parse("id(@ref)").unwrap();
    assert!(search.reference(&direct, (1, 0), &judged).is_none());
    assert_eq!(
        search.reference(&direct, (0, 0), &judged).unwrap().1,
        "item-1"
    );
    assert!(search.repair(&mut tree, &judged, &judged.outcome.failures[0]));
    assert!(search.judge(&tree).unwrap().outcome.failures.is_empty());
}

#[test]
fn document_rule_repairs_the_reference_before_copying_the_price() {
    let schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
          <key name="prices" match="part" use="@code"/>
          <pattern><rule context="/">
            <let name="index">prices</let>
            <assert test="order/@price = key($index, order/@ref)/@price">price</assert>
          </rule></pattern>
        </schema>"#,
    )
    .unwrap();
    let options = Options::new();
    let mut search = Search::new(&schema, &options).unwrap();
    let mut tree = Node::new("order");
    let mut part = Node::new("part");
    part.set_attribute("code", "SKU-513".into());
    part.set_attribute("price", "GBP-50".into());
    tree.children.push(part);
    for _ in 0..32 {
        let judged = search.judge(&tree).unwrap();
        let Some(failure) = judged.outcome.failures.first() else {
            break;
        };
        search.repair(&mut tree, &judged, failure);
    }
    let xml = tree.to_xml(&[]);
    assert!(
        xml.contains("ref=\"SKU-513\"") && xml.matches("price=\"GBP-50\"").count() == 2,
        "{xml}"
    );
    assert!(search.judge(&tree).unwrap().outcome.failures.is_empty());
}

#[test]
fn empty_comparison_side_does_not_erase_the_existing_value() {
    let schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
        <pattern><rule context="r"><assert test="@code = @copy">copy</assert></rule></pattern>
        </schema>"#,
    )
    .unwrap();
    let options = Options::new();
    let mut search = Search::new(&schema, &options).unwrap();
    let mut tree = Node::new("r");
    tree.set_attribute("code", "ABC-871".into());
    let judged = search.judge(&tree).unwrap();
    let mut copied = false;
    for _ in 0..16 {
        let mut candidate = tree.clone();
        search.repair(&mut candidate, &judged, &judged.outcome.failures[0]);
        let xml = candidate.to_xml(&[]);
        assert!(!xml.contains("code=\"\""), "{xml}");
        copied |= xml.contains("copy=\"ABC-871\"");
    }
    assert!(copied);
}

#[test]
fn rich_content_cannot_supply_an_outer_pattern_during_repair() {
    let schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
        <let name="pattern" value="'^outer$'"/>
        <pattern><rule context="r">
          <let name="pattern">^<value-of select="name()"/>$</let>
          <assert test="matches(@id, $pattern)">wrong id</assert>
          <assert test="@format = $pattern">wrong format</assert>
        </rule></pattern></schema>"#,
    )
    .unwrap();
    let options = Options::new();
    let mut search = Search::new(&schema, &options).unwrap();
    assert!(search.model.hints.is_empty());
    let judged = search.judge(&Node::new("r")).unwrap();
    for _ in 0..16 {
        let mut candidate = Node::new("r");
        search.repair(&mut candidate, &judged, &judged.outcome.failures[1]);
        assert!(!candidate.to_xml(&[]).contains("^outer$"));
    }
    let failure = &judged.outcome.failures[0];
    assert!(search
        .compute(&parse("$pattern").unwrap(), failure, &judged)
        .is_none());
}

#[test]
fn repairs_and_copies_must_fit_the_whole_subtree() {
    let schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
        <pattern><rule context="r"><assert test="i/j/k">missing</assert></rule></pattern>
        </schema>"#,
    )
    .unwrap();
    let options = Options::new();
    let mut search = Search::new(&schema, &options).unwrap();
    let mut tree = Node::new("r");
    let mut item = Node::new("i");
    item.children.push(Node::new("j"));
    item.children[0].children.push(Node::new("k"));
    tree.children = vec![item; 66];
    // Only two slots remain. Copying a three-element subtree cannot fit.
    for _ in 0..64 {
        let mut candidate = tree.clone();
        search.disturb(&mut candidate);
        assert!(candidate.addresses().len() <= 201);
    }
    let path = target_path(&parse("i/j/k").unwrap(), &[]).unwrap();
    tree.children = vec![Node::new("other"); 199];
    assert!(search.write_path(&mut tree, &[], None, &path, None));
    assert_eq!(tree.addresses().len(), 201);
    assert!(!search.write_path(&mut tree, &[], None, &path, None));
    assert_eq!(tree.addresses().len(), 201);
}

#[test]
fn a_variant_cannot_exceed_the_remaining_tree_budget() {
    let schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
        <pattern><rule context="r/i[@code='x']"><assert test="true()">ok</assert></rule></pattern>
        </schema>"#,
    )
    .unwrap();
    let options = Options::new();
    let mut search = Search::new(&schema, &options).unwrap();
    let mut budget = 1;
    let tree = search.element("r", &mut Vec::new(), &mut budget);
    assert_eq!(tree.children.len(), 1);
    assert_eq!(budget, 0);
    assert!(search.judge(&Node::new("bad name")).is_err());
}
