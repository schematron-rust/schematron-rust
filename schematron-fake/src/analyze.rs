//! Reads names, nesting and likely values out of a schema's expressions.

use std::collections::{BTreeMap, BTreeSet};

use schematron_core::schema::{Content, LetValue, Pattern, Rule};
use schematron_core::xpath::{
    parse, Axis, BinaryOp, Expr, NameTest, NodeTest, PathExpr, PathStart,
};

/// An element name (`None` for text) and attribute name: where a value lives.
pub(crate) type Slot = (String, Option<String>);

#[derive(Default)]
pub(crate) struct Element {
    pub attributes: BTreeSet<String>,
    pub children: BTreeSet<String>,
}

#[derive(Default)]
pub(crate) struct Model {
    pub elements: BTreeMap<String, Element>,
    pub hints: BTreeMap<Slot, BTreeSet<String>>,
    /// `line[@type='discount']`: an extra element with these attributes.
    pub variants: BTreeSet<(String, Vec<(String, String)>)>,
    /// Elements a context names first, which are candidates for the root.
    pub tops: Vec<String>,
    /// Elements that `count()` or an aggregate reads, so there may be several.
    pub repeated: BTreeSet<String>,
    /// Elements an absolute context such as `/order` requires at the root.
    pub absolute: BTreeSet<String>,
}

impl Model {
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
        self.hints
            .entry(slot.clone())
            .or_default()
            .insert(value.into());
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
        for element in self.read_context(&context) {
            let element = Some(element.as_str());
            for binding in &rule.lets {
                if let LetValue::Expression(source) = &binding.value {
                    self.read_source(source, element);
                }
            }
            for assertion in rule.assertions() {
                self.read_source(&assertion.test, element);
                for content in &assertion.content {
                    if let Content::ValueOf { select } = content {
                        self.read_source(select, element);
                    }
                }
            }
        }
    }

    fn read_source(&mut self, source: &str, element: Option<&str>) {
        if let Ok(expression) = parse(source) {
            self.walk(&expression, element);
        }
    }

    /// Records a match pattern's nesting and returns the elements it matches.
    fn read_context(&mut self, context: &Expr) -> Vec<String> {
        match context {
            Expr::Binary(BinaryOp::Union, left, right) => {
                let mut matched = self.read_context(left);
                matched.extend(self.read_context(right));
                matched
            }
            Expr::Path(path) => {
                let mut current: Option<String> = None;
                for step in &path.steps {
                    let (Axis::Child, NodeTest::Name(name)) = (step.axis, &step.node_test) else {
                        continue;
                    };
                    let name = name.to_string();
                    if current.is_none() {
                        self.tops.push(name.clone());
                        // `//x` starts with another axis, so it is not one.
                        let first = path.steps.first().is_some_and(|s| s == step);
                        if first && matches!(path.start, PathStart::Root) {
                            self.absolute.insert(name.clone());
                        }
                    }
                    self.child(current.as_deref(), &name);
                    let mut fixed = Vec::new();
                    for predicate in &step.predicates {
                        match attribute_equals(predicate) {
                            Some(pair) => fixed.push(pair),
                            None => self.walk(predicate, Some(&name)),
                        }
                    }
                    if !fixed.is_empty() {
                        self.variants.insert((name.clone(), fixed));
                    }
                    current = Some(name);
                }
                current.into_iter().collect()
            }
            _ => Vec::new(),
        }
    }

    /// Follows a path from `element`, recording what it names, and says where
    /// its value lives.
    fn path(&mut self, path: &PathExpr, element: Option<&str>) -> Option<Slot> {
        let mut current = match &path.start {
            PathStart::Context => element.map(str::to_string),
            PathStart::Root => None,
            PathStart::Expr(start, predicates) => {
                self.walk(start, element);
                for predicate in predicates {
                    self.walk(predicate, element);
                }
                return None;
            }
        };
        let mut attribute = None;
        for step in &path.steps {
            let name: Option<&NameTest> = match &step.node_test {
                NodeTest::Name(name) => Some(name),
                _ => None,
            };
            match (step.axis, name) {
                (Axis::Child | Axis::Descendant, Some(name)) => {
                    let name = name.to_string();
                    self.child(current.as_deref(), &name);
                    current = Some(name);
                }
                (Axis::Attribute, Some(name)) => {
                    if let Some(owner) = &current {
                        let name = name.to_string();
                        self.element(owner).attributes.insert(name.clone());
                        attribute = Some(name);
                    }
                }
                _ => {}
            }
            for predicate in &step.predicates {
                self.walk(predicate, current.as_deref());
            }
        }
        current.map(|element| (element, attribute))
    }

    fn walk(&mut self, expression: &Expr, element: Option<&str>) {
        match expression {
            Expr::Path(path) => {
                self.path(path, element);
            }
            Expr::Binary(op, left, right) => {
                self.compare(*op, left, right, element);
                self.compare(*op, right, left, element);
                self.walk(left, element);
                self.walk(right, element);
            }
            Expr::Chain(first, rest) => {
                self.walk(first, element);
                for (_, operand) in rest {
                    self.walk(operand, element);
                }
            }
            Expr::Function { name, args } => {
                self.function(name, args, element);
                for argument in args {
                    self.walk(argument, element);
                }
            }
            Expr::Negate(inner) | Expr::Arrow(inner) => self.walk(inner, element),
            Expr::TypeOp {
                value,
                sequence_type,
                ..
            } => {
                if let Some(slot) = self.slot(value, element) {
                    let written = sequence_type.as_written();
                    let examples: &[&str] = if written.contains("dateTime") {
                        &["2024-01-31T12:00:00Z"]
                    } else if written.contains("date") {
                        &["2024-01-31"]
                    } else if written.contains("int") || written.contains("decimal") {
                        &["7", "42"]
                    } else {
                        &[]
                    };
                    for example in examples {
                        self.hint(&slot, *example);
                    }
                }
                self.walk(value, element);
            }
            Expr::Sequence(items) => {
                for item in items {
                    self.walk(item, element);
                }
            }
            Expr::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.walk(condition, element);
                self.walk(then_branch, element);
                self.walk(else_branch, element);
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
                self.walk(a, element);
                self.walk(b, element);
            }
            _ => {}
        }
    }

    /// The slot an operand reads, looking through conversion functions.
    fn slot(&mut self, expression: &Expr, element: Option<&str>) -> Option<Slot> {
        self.path(target_path(expression)?, element)
    }

    fn compare(&mut self, op: BinaryOp, side: &Expr, other: &Expr, element: Option<&str>) {
        if matches!(op, BinaryOp::Or | BinaryOp::And | BinaryOp::Union) {
            return;
        }
        let literal = match other {
            Expr::Literal(text) => text.clone(),
            Expr::Number(number, _) => schematron_core::xpath::format_number(*number),
            _ => return,
        };
        if let Expr::Function { name, args } = side {
            if name == "string-length" {
                if let (Some(slot), Ok(length)) = (
                    args.first().and_then(|a| self.slot(a, element)),
                    literal.parse::<usize>(),
                ) {
                    for length in [length, length + 1, length.saturating_sub(1)] {
                        self.hint(&slot, "a".repeat(length.min(1000)));
                    }
                }
                return;
            }
        }
        if let Some(slot) = self.slot(side, element) {
            if let Ok(number) = literal.parse::<f64>() {
                for near in [number + 1.0, number - 1.0] {
                    self.hint(&slot, schematron_core::xpath::format_number(near));
                }
            }
            self.hint(&slot, literal);
        }
    }

    fn function(&mut self, name: &str, args: &[Expr], element: Option<&str>) {
        if matches!(name, "count" | "sum" | "avg" | "min" | "max") {
            if let Some((counted, None)) = args.first().and_then(|a| self.slot(a, element)) {
                self.repeated.insert(counted);
            }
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
        if let Some(slot) = self.slot(first, element) {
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
                "number" | "string" | "normalize-space" | "xs:decimal" | "xs:integer" | "xs:date"
            ) =>
        {
            args.first().and_then(target_path)
        }
        _ => None,
    }
}

fn attribute_equals(predicate: &Expr) -> Option<(String, String)> {
    let Expr::Binary(BinaryOp::Equal | BinaryOp::ValueEqual, left, right) = predicate else {
        return None;
    };
    let (Expr::Path(path), Expr::Literal(value)) = (left.as_ref(), right.as_ref()) else {
        return None;
    };
    match path.steps.as_slice() {
        [step] if step.axis == Axis::Attribute => match &step.node_test {
            NodeTest::Name(name) => Some((name.to_string(), value.clone())),
            _ => None,
        },
        _ => None,
    }
}
