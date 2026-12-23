//! Reads names, nesting and likely values out of a schema's expressions.

use std::collections::{BTreeMap, BTreeSet};

use schematron_core::schema::{Content, LetValue, Ns, Pattern, Rule};
use schematron_core::xpath::{
    format_number, parse, Axis, BinaryOp, Expr, NameTest, NodeTest, PathExpr, PathStart, TypeOp,
};

/// An element name and attribute name (`None` for text): where a value lives.
///
/// The element is empty for the context `@x`, an attribute of any element.
pub(crate) type Slot = (String, Option<String>);

const NUMBERS: &[&str] = &["1", "7", "42"];

#[derive(Default)]
pub(crate) struct Element {
    pub attributes: BTreeSet<String>,
    pub children: BTreeSet<String>,
}

#[derive(Default)]
pub(crate) struct Model {
    pub elements: BTreeMap<String, Element>,
    pub hints: BTreeMap<Slot, BTreeSet<String>>,
    /// Values for a slot that some expression casts, or uses as a number, a
    /// date or a boolean. Any other value there can make that expression raise.
    pub typed: BTreeMap<Slot, BTreeSet<String>>,
    /// `line[@type='discount']`: an extra element with these attributes.
    pub variants: BTreeSet<(String, Vec<(String, String)>)>,
    /// Elements a context names first, which are candidates for the root.
    pub tops: Vec<String>,
    /// Elements that `count()` or an aggregate reads, so there may be several.
    pub repeated: BTreeSet<String>,
    /// Elements an absolute context such as `/order` requires at the root.
    pub absolute: BTreeSet<String>,
    /// Attributes that a context such as `@x` names without an element.
    pub loose: BTreeSet<String>,
    /// The namespaces to declare: the schema's own, and those that only a
    /// `Q{uri}name` mentions.
    pub namespaces: Vec<Ns>,
}

impl Model {
    pub(crate) fn new(namespaces: &[Ns]) -> Self {
        Self {
            namespaces: namespaces.to_vec(),
            ..Self::default()
        }
    }

    /// `name` as the document writes it, with one prefix for each namespace
    /// however the schema names it.
    pub(crate) fn name(&mut self, name: &NameTest) -> String {
        let declared = |prefix: &str| self.namespaces.iter().find(|ns| ns.prefix == prefix);
        let uri = match (&name.uri, &name.prefix) {
            (Some(uri), _) => uri.clone(),
            (None, Some(prefix)) => match declared(prefix) {
                Some(ns) => ns.uri.clone(),
                // `xml`, which needs no declaration.
                None => return name.to_string(),
            },
            (None, None) => String::new(),
        };
        if uri.is_empty() {
            return name.local.clone();
        }
        if uri == "http://www.w3.org/XML/1998/namespace" {
            return format!("xml:{}", name.local);
        }
        let known = self.namespaces.iter().find(|ns| ns.uri == uri);
        if let Some(ns) = known {
            return format!("{}:{}", ns.prefix, name.local);
        }
        let mut prefix = "ns".to_string();
        while declared(&prefix).is_some() {
            prefix.push('_');
        }
        let written = format!("{prefix}:{}", name.local);
        self.namespaces.push(Ns { prefix, uri });
        written
    }

    fn element(&mut self, name: &str) -> &mut Element {
        self.elements.entry(name.to_string()).or_default()
    }

    fn child(&mut self, parent: Option<&str>, name: &str) {
        self.element(name);
        if let Some(parent) = parent {
            self.element(parent).children.insert(name.to_string());
        }
    }

    fn hint(&mut self, slot: &Slot, value: impl Into<String>) {
        let values = self.hints.entry(slot.clone()).or_default();
        values.insert(value.into());
    }

    fn typed(&mut self, slot: &Slot, examples: &[&str]) {
        if !examples.is_empty() {
            let values = self.typed.entry(slot.clone()).or_default();
            values.extend(examples.iter().map(ToString::to_string));
        }
    }

    pub(crate) fn read_pattern(&mut self, pattern: &Pattern) {
        for rule in &pattern.rules {
            self.read_rule(rule);
        }
    }

    fn read_rule(&mut self, rule: &Rule) {
        let Some(context) = rule.context.as_deref().and_then(|c| parse(c).ok()) else {
            return;
        };
        for matched in self.read_context(&context) {
            let context = Some(&matched);
            for binding in &rule.lets {
                if let LetValue::Expression(source) = &binding.value {
                    self.read_source(source, context);
                }
            }
            for assertion in rule.assertions() {
                self.read_source(&assertion.test, context);
                for content in &assertion.content {
                    if let Content::ValueOf { select } = content {
                        self.read_source(select, context);
                    }
                }
            }
        }
    }

    fn read_source(&mut self, source: &str, context: Option<&Slot>) {
        if let Ok(expression) = parse(source) {
            self.walk(&expression, context);
        }
    }

    /// Records a match pattern's nesting and returns the nodes it matches.
    fn read_context(&mut self, context: &Expr) -> Vec<Slot> {
        match context {
            Expr::Binary(BinaryOp::Union, left, right) => {
                let mut matched = self.read_context(left);
                matched.extend(self.read_context(right));
                matched
            }
            Expr::Path(path) => {
                let mut current: Option<Slot> = None;
                for step in &path.steps {
                    let NodeTest::Name(name) = &step.node_test else {
                        continue;
                    };
                    let name = self.name(name);
                    let next = match (step.axis, current.take()) {
                        (Axis::Child, None) => {
                            self.tops.push(name.clone());
                            // `//x` starts with another axis, so it is not one.
                            let first = path.steps.first().is_some_and(|s| s == step);
                            if first && matches!(path.start, PathStart::Root) {
                                self.absolute.insert(name.clone());
                            }
                            self.child(None, &name);
                            (name, None)
                        }
                        (Axis::Child, Some((parent, None))) => {
                            self.child(Some(&parent), &name);
                            (name, None)
                        }
                        (Axis::Attribute, Some((owner, None))) => {
                            self.element(&owner).attributes.insert(name.clone());
                            (owner, Some(name))
                        }
                        (Axis::Attribute, None) => {
                            self.loose.insert(name.clone());
                            (String::new(), Some(name))
                        }
                        (_, other) => {
                            current = other;
                            continue;
                        }
                    };
                    let mut fixed = Vec::new();
                    for predicate in &step.predicates {
                        match self.attribute_equals(predicate) {
                            Some(pair) if next.1.is_none() => fixed.push(pair),
                            _ => self.walk(predicate, Some(&next)),
                        }
                    }
                    if !fixed.is_empty() {
                        self.variants.insert((next.0.clone(), fixed));
                    }
                    current = Some(next);
                }
                current.into_iter().collect()
            }
            _ => Vec::new(),
        }
    }

    /// The parent of an attribute, or an element that holds the element.
    fn parent(&self, slot: Slot) -> Option<Slot> {
        let (element, attribute) = slot;
        if attribute.is_some() {
            return (!element.is_empty()).then_some((element, None));
        }
        self.elements
            .iter()
            .find(|(_, shape)| shape.children.contains(&element))
            .map(|(name, _)| (name.clone(), None))
    }

    /// Follows a path from `context`, recording what it names, and says where
    /// its value lives.
    fn path(&mut self, path: &PathExpr, context: Option<&Slot>) -> Option<Slot> {
        let mut current = match &path.start {
            PathStart::Context => context.cloned(),
            PathStart::Root => None,
            PathStart::Expr(start, predicates) => {
                self.walk(start, context);
                for predicate in predicates {
                    self.walk(predicate, context);
                }
                return None;
            }
        };
        for step in &path.steps {
            let name = match &step.node_test {
                NodeTest::Name(name) => Some(self.name(name)),
                _ => None,
            };
            current = match (step.axis, name, current) {
                // An attribute has neither children nor attributes.
                (Axis::Child | Axis::Descendant | Axis::Attribute, Some(_), Some((_, Some(_)))) => {
                    return None;
                }
                (Axis::Child | Axis::Descendant, Some(name), parent) => {
                    self.child(parent.as_ref().map(|(element, _)| element.as_str()), &name);
                    Some((name, None))
                }
                (Axis::Attribute, Some(name), Some((owner, None))) => {
                    self.element(&owner).attributes.insert(name.clone());
                    Some((owner, Some(name)))
                }
                (Axis::Parent, _, Some(child)) => Some(self.parent(child)?),
                (_, _, unchanged) => unchanged,
            };
            for predicate in &step.predicates {
                self.walk(predicate, current.as_ref());
            }
        }
        current
    }

    fn walk(&mut self, expression: &Expr, context: Option<&Slot>) {
        match expression {
            Expr::Path(path) => {
                self.path(path, context);
            }
            Expr::Binary(op, left, right) => {
                self.compare(*op, left, right, context);
                self.compare(*op, right, left, context);
                self.walk(left, context);
                self.walk(right, context);
            }
            Expr::Chain(first, rest) => {
                self.walk(first, context);
                for (_, operand) in rest {
                    self.walk(operand, context);
                }
            }
            Expr::Function { name, args } => {
                self.function(name, args, context);
                for argument in args {
                    self.walk(argument, context);
                }
            }
            Expr::Negate(inner) | Expr::Arrow(inner) => self.walk(inner, context),
            Expr::TypeOp {
                op,
                value,
                sequence_type,
            } => {
                if let Some(slot) = self.slot(value, context) {
                    let examples = examples_of(&sequence_type.as_written());
                    if matches!(op, TypeOp::CastAs | TypeOp::TreatAs) {
                        self.typed(&slot, examples);
                    }
                    for example in examples {
                        self.hint(&slot, *example);
                    }
                }
                self.walk(value, context);
            }
            Expr::Sequence(items) => {
                for item in items {
                    self.walk(item, context);
                }
            }
            Expr::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.walk(condition, context);
                self.walk(then_branch, context);
                self.walk(else_branch, context);
            }
            Expr::Range(a, b)
            | Expr::For {
                input: a, body: b, ..
            }
            | Expr::Let {
                value: a, body: b, ..
            }
            | Expr::Quantified {
                input: a, test: b, ..
            } => {
                self.walk(a, context);
                self.walk(b, context);
            }
            _ => {}
        }
    }

    /// The attribute and value of a predicate such as `[@type='x']`.
    fn attribute_equals(&mut self, predicate: &Expr) -> Option<(String, String)> {
        let Expr::Binary(BinaryOp::Equal | BinaryOp::ValueEqual, left, right) = predicate else {
            return None;
        };
        let (Expr::Path(path), Expr::Literal(value)) = (left.as_ref(), right.as_ref()) else {
            return None;
        };
        let [step] = path.steps.as_slice() else {
            return None;
        };
        match (step.axis, &step.node_test) {
            (Axis::Attribute, NodeTest::Name(name)) => Some((self.name(name), value.clone())),
            _ => None,
        }
    }

    /// The slot an operand reads, looking through conversion functions.
    fn slot(&mut self, expression: &Expr, context: Option<&Slot>) -> Option<Slot> {
        self.path(target_path(expression)?, context)
    }

    fn compare(&mut self, op: BinaryOp, side: &Expr, other: &Expr, context: Option<&Slot>) {
        if matches!(op, BinaryOp::Or | BinaryOp::And | BinaryOp::Union) {
            return;
        }
        // `@a = true()`, or a comparison with a date: `@a` has to be one too.
        if let (Some(slot), Expr::Function { name, .. }) = (self.slot(side, context), other) {
            let examples = match name.as_str() {
                "true" | "false" => examples_of("xs:boolean"),
                "current-date" => examples_of("xs:date"),
                "current-dateTime" => examples_of("xs:dateTime"),
                "current-time" => examples_of("xs:time"),
                name => cast_examples(name),
            };
            self.typed(&slot, examples);
        }
        let Some(literal) = literal(other) else {
            return;
        };
        if let Expr::Function { name, args } = side {
            if name == "string-length" {
                if let (Some(slot), Ok(length)) = (
                    args.first().and_then(|a| self.slot(a, context)),
                    literal.parse::<usize>(),
                ) {
                    for length in [length, length.saturating_add(1), length.saturating_sub(1)] {
                        self.hint(&slot, "a".repeat(length.min(1000)));
                    }
                }
                return;
            }
        }
        if let Some(slot) = self.slot(side, context) {
            let mut values = vec![literal];
            if let Ok(number) = values[0].parse::<f64>() {
                values.extend([number + 1.0, number - 1.0].map(format_number));
            }
            for value in values {
                if is_cast(side) || is_cast(other) {
                    self.typed(&slot, &[&value]);
                }
                self.hint(&slot, value);
            }
        }
    }

    fn function(&mut self, name: &str, args: &[Expr], context: Option<&Slot>) {
        let read = args.first().and_then(|a| self.slot(a, context));
        let aggregate = matches!(name, "sum" | "avg" | "min" | "max");
        if let Some(slot) = &read {
            self.typed(
                slot,
                if aggregate {
                    NUMBERS
                } else {
                    cast_examples(name)
                },
            );
        }
        if let (true, Some((counted, None))) = (aggregate || name == "count", read) {
            self.repeated.insert(counted);
        }
        let (Some(first), Some(Expr::Literal(text))) = (args.first(), args.get(1)) else {
            return;
        };
        let value = match name {
            "starts-with" => format!("{text}1"),
            "ends-with" => format!("a{text}"),
            "contains" => format!("a{text}b"),
            _ => return,
        };
        if let Some(slot) = self.slot(first, context) {
            self.hint(&slot, value);
        }
    }
}

/// The path an operand reads: itself, or the argument of a conversion.
pub(crate) fn target_path(expression: &Expr) -> Option<&PathExpr> {
    match expression {
        Expr::Path(path) => Some(path),
        Expr::Function { name, args }
            if matches!(
                name.as_str(),
                "number" | "string" | "data" | "normalize-space"
            ) || !cast_examples(name).is_empty() =>
        {
            args.first().and_then(target_path)
        }
        Expr::TypeOp {
            op: TypeOp::CastAs | TypeOp::TreatAs,
            value,
            ..
        } => target_path(value),
        _ => None,
    }
}

/// The text of a literal, or of one in a cast such as `xs:date('2024-01-31')`.
fn literal(expression: &Expr) -> Option<String> {
    match expression {
        Expr::Literal(text) => Some(text.clone()),
        Expr::Number(number, _) => Some(format_number(*number)),
        Expr::Function { name, args } if !cast_examples(name).is_empty() => {
            args.first().and_then(literal)
        }
        Expr::TypeOp {
            op: TypeOp::CastAs,
            value,
            ..
        } => literal(value),
        _ => None,
    }
}

/// Whether `expression` is a cast, which raises on text of another type.
fn is_cast(expression: &Expr) -> bool {
    match expression {
        Expr::Function { name, .. } => !cast_examples(name).is_empty(),
        Expr::TypeOp { op, .. } => matches!(op, TypeOp::CastAs | TypeOp::TreatAs),
        _ => false,
    }
}

/// Values for the argument of the constructor function `name`. Empty when
/// `name` is not one, or takes any text.
fn cast_examples(name: &str) -> &'static [&'static str] {
    if name.contains(':') {
        examples_of(name)
    } else {
        &[]
    }
}

/// Values of the atomic type `name`, written with any prefix and occurrence.
fn examples_of(name: &str) -> &'static [&'static str] {
    let name = name.rsplit(':').next().unwrap_or(name);
    match name.trim_end_matches(['?', '*', '+']) {
        "date" => &["1999-12-31", "2024-01-31", "2030-06-15"],
        "dateTime" => &[
            "1999-12-31T12:00:00Z",
            "2024-01-31T12:00:00Z",
            "2030-06-15T12:00:00Z",
        ],
        "time" => &["09:00:00", "17:30:00"],
        "boolean" => &["true", "false"],
        "dayTimeDuration" => &["PT12H", "P1D", "P30D"],
        "yearMonthDuration" => &["P6M", "P1Y", "P10Y"],
        "decimal" | "double" | "float" => &["0.5", "1", "7", "42"],
        "int" | "long" | "short" | "byte" => NUMBERS,
        "nonPositiveInteger" | "negativeInteger" => &["-1", "-7"],
        name if name.starts_with("unsigned") || name.to_ascii_lowercase().ends_with("integer") => {
            NUMBERS
        }
        _ => &[],
    }
}
