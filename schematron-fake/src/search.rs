//! Builds a random document and hill-climbs until the schema accepts it.

use std::collections::{BTreeSet, HashMap};

use schematron_core::schema::{Content, Let, LetValue, Pattern};
use schematron_core::xpath::{
    evaluate, parse, BinaryOp, EvalContext, Expr, PathExpr, PathStart, Value, Variables,
};
use schematron_core::xpath::{Axis, NodeTest};
use schematron_core::Error as CoreError;
use schematron_core::{Document, PhaseSelection, Schema, ValidateOptions};

use crate::analyze::{flatten, resolve, target_path, Model, Slot};
use crate::rng::Rng;
use crate::tree::Node;
use crate::values;
use crate::{Error, Fake, Options};

/// Candidates without improvement before starting again from a new document.
const STALL: usize = 400;
/// Keeps a schema with recursive names from growing without bound.
const MAX_DEPTH: usize = 6;
const MAX_NODES: usize = 200;

struct Failure {
    /// The node the rule fired on, in the validator's location syntax.
    location: String,
    /// The active pattern and rule. External documents cannot be repaired here.
    rule: Option<(usize, usize)>,
    test: String,
    message: String,
}

struct Judged {
    failures: Vec<Failure>,
    unfired: Vec<String>,
    reports: usize,
    document: Document,
}

impl Judged {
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

    let mut best: Option<(Node, Judged)> = None;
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
        let score = judged.score();
        if score == (0, 0, 0) {
            best = Some((candidate, judged));
            break;
        }
        if best.as_ref().is_none_or(|(_, b)| score < b.score()) {
            best = Some((candidate.clone(), search.judge(&candidate)?));
        }
        match &current {
            Some((_, Some(c))) if judged.climb() > c.climb() => stalled += 1,
            Some((_, Some(c))) => {
                stalled = if judged.climb() < c.climb() {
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
        Some((tree, judged)) if judged.failures.is_empty() => Ok(Fake {
            xml: tree.to_xml(&search.model.namespaces),
            unfired: judged
                .unfired
                .into_iter()
                .chain(shadowed)
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect(),
        }),
        Some((_, judged)) => Err(Error::Unsatisfied {
            attempts: options.attempts,
            failures: judged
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

fn active_patterns<'a>(
    schema: &'a Schema,
    phase: &PhaseSelection,
) -> (Vec<&'a Pattern>, &'a [Let]) {
    let named = match phase {
        PhaseSelection::All => None,
        PhaseSelection::Named(name) if name == "#ALL" => None,
        PhaseSelection::Named(name) if name != "#DEFAULT" => Some(name.as_str()),
        _ => schema.default_phase(),
    };
    let phase = named.and_then(|name| schema.model().phase(name));
    let active = schema
        .patterns()
        .iter()
        .filter(|pattern| !pattern.is_abstract)
        .filter(|pattern| {
            phase.is_none_or(|phase| {
                pattern
                    .id
                    .as_ref()
                    .is_some_and(|id| phase.actives.contains(id))
            })
        })
        .collect();
    (active, phase.map_or(&[], |p| p.lets.as_slice()))
}

impl<'a> Search<'a> {
    fn new(schema: &'a Schema, options: &'a Options) -> Result<Self, Error> {
        let (active, phase_lets) = active_patterns(schema, &options.phase);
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
        if let Some(typed) = self.model.typed.get(slot) {
            let typed: Vec<&String> = typed.iter().collect();
            if self.rng.below(10) < 9 {
                return self.rng.pick(&typed).copied().cloned().unwrap_or_default();
            }
        }
        let hints: Vec<&String> = self.model.hints.get(slot).into_iter().flatten().collect();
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
        let mut budget = MAX_NODES;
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
        let report = self.schema.validate_with(&document, &self.validate)?;
        let mut fired = BTreeSet::new();
        let mut failures = Vec::new();
        // Each primary pattern produces exactly one report, in schema order.
        // A documents expression can instead produce zero or many reports.
        let mut primary = self
            .active
            .iter()
            .enumerate()
            .filter(|(_, p)| p.documents.is_none());
        for run in &report.patterns {
            let pattern = if run.documents.is_some() {
                self.active
                    .iter()
                    .enumerate()
                    .find(|(_, p)| p.documents.is_some() && p.id == run.id)
            } else {
                primary.next()
            };
            for rule in &run.rules {
                let identity = pattern.and_then(|(index, _)| {
                    let &r = self.rules[index].get(rule.context.as_str())?;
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
            failures,
            unfired,
            reports: report.reports().count(),
            document,
        })
    }

    fn mutate(&mut self, tree: &Node, judged: Option<&Judged>) -> Node {
        let mut next = tree.clone();
        let Some(judged) = judged else {
            self.disturb(&mut next);
            return next;
        };
        let failure = self.rng.pick(&judged.failures);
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
        let addresses = locations(tree, &judged.document);
        let Some((context, attribute)) = addresses.get(&failure.location) else {
            return false;
        };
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

    /// Evaluates `expression` where a failing rule fired, with its variables.
    fn compute(&self, expression: &Expr, failure: &Failure, judged: &Judged) -> Option<String> {
        let document = &judged.document;
        let node = document
            .all_nodes_in_document_order()
            .into_iter()
            .find(|&n| document.location(n) == failure.location)?;
        let namespaces = self.schema.namespaces();
        let version = self.schema.query_binding().version();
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
                LetValue::Expression(source) => {
                    let context = EvalContext::new(document, focus, &variables, namespaces)
                        .with_version(version);
                    evaluate(&parse(source).ok()?, &context).ok()?
                }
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
        let context =
            EvalContext::new(document, node, &variables, namespaces).with_version(version);
        let value = evaluate(expression, &context).ok()?;
        Some(value.to_xpath_string(document))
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
                        let mut budget = 8;
                        let child = self.element(&name, &mut Vec::new(), &mut budget);
                        node.children.push(child);
                        return true;
                    }
                    let chosen = matching[self.rng.below(matching.len())];
                    if last && value.is_none() && self.rng.below(5) == 0 {
                        node.children.remove(chosen);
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
            let room = addresses.len() < MAX_NODES;
            let node = tree.at_mut(parent);
            if choice == 2 {
                node.children.remove(index);
            } else if room && self.repeats(&node.children[index].name) {
                let copy = node.children[index].clone();
                node.children.push(copy);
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
    let mut failure = judged.failures.pop().unwrap();
    judged.document = Document::from_str("<r a='unknown'/>").unwrap();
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
