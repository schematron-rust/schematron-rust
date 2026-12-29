//! Reads names, nesting and likely values out of a schema's expressions.

use std::collections::{BTreeMap, BTreeSet};

use schematron_core::schema::{Content, Let, LetValue, Ns, Pattern, Rule};
use schematron_core::xpath::{
    format_number, parse, Axis, BinaryOp, Expr, NameTest, NodeTest, PathExpr, PathStart, TypeOp,
};

/// An element name and attribute name (`None` for text): where a value lives.
///
/// The element is empty for the context `@x`, an attribute of any element.
pub(crate) type Slot = (String, Option<String>);

/// The variables of a rule and what they are bound to, in order.
pub(crate) type Bindings = Vec<(String, Expr)>;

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
    /// The variables each rule sees, indexed by active pattern and rule.
    pub bindings: BTreeMap<(usize, usize), Bindings>,
    /// The ones for the rule being read.
    bound: Bindings,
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

    /// Reads `pattern`, whose rules also see the variables in `outer`.
    pub(crate) fn read_pattern(
        &mut self,
        index: usize,
        pattern: &Pattern,
        outer: &[Let],
        phase: &[Let],
    ) {
        // Outer paths start at the document. Resolve constant aliases in
        // declaration order, before a later scope can shadow their sources.
        let mut constants = Bindings::new();
        for (name, expression) in outer
            .iter()
            .chain(phase)
            .chain(&pattern.lets)
            .filter_map(bound)
        {
            if let Some(value) = literal(&expression, &constants) {
                constants.push((name, Expr::Literal(value)));
            } else {
                constants.retain(|(earlier, _)| *earlier != name);
            }
        }
        for (rule_index, rule) in pattern.rules.iter().enumerate() {
            let Some(context) = &rule.context else {
                continue;
            };
            self.bound.clone_from(&constants);
            self.bound.extend(rule.lets.iter().filter_map(bound));
            self.read_rule(rule, context);
            self.bindings
                .insert((index, rule_index), self.bound.clone());
        }
    }

    fn read_rule(&mut self, rule: &Rule, context: &str) {
        let context = parse(context).map(|context| self.read_context(&context));
        for matched in context.unwrap_or_default() {
            let context = matched.as_ref();
            for (_, value) in rule.lets.iter().filter_map(bound) {
                self.walk(&value, context);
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

    /// Records a match pattern's nesting and returns the nodes it matches:
    /// `None` for `/`, the document itself.
    fn read_context(&mut self, context: &Expr) -> Vec<Option<Slot>> {
        match context {
            Expr::Binary(BinaryOp::Union, left, right) => {
                let mut matched = self.read_context(left);
                matched.extend(self.read_context(right));
                matched
            }
            Expr::Path(path) if path.steps.is_empty() => vec![None],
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
                        // Not a match pattern.
                        _ => return Vec::new(),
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
                current.map(Some).into_iter().collect()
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
        let path = &if let PathStart::Expr(start, predicates) = &path.start {
            self.walk(start, context);
            for predicate in predicates {
                self.walk(predicate, context);
            }
            flatten(path, &self.bound)?
        } else {
            path.clone()
        };
        let mut current = match path.start {
            PathStart::Root => None,
            _ => context.cloned(),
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
            Expr::Range(from, to) => {
                self.walk(from, context);
                self.walk(to, context);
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
                self.walk(input, context);
                self.bound
                    .push((variable.to_string(), input.as_ref().clone()));
                self.walk(body, context);
                self.bound.pop();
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
        let path = target_path(expression, &self.bound)?;
        self.path(&path, context)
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
        let Some(literal) = literal(other, &self.bound) else {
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
            if name == "matches" {
                let Some(pattern) = args.get(1).and_then(|arg| literal(arg, &self.bound)) else {
                    return;
                };
                let flags = match args.get(2) {
                    Some(arg) => literal(arg, &self.bound),
                    None => Some(String::new()),
                };
                if let Some(flags) = flags {
                    for value in crate::pattern::examples(&pattern, &flags) {
                        self.hint(slot, value);
                    }
                }
                return;
            }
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

/// Plain text is a constant. Rich content needs the validator to render
/// it, so give it no reads or hints while still hiding an outer binding.
fn bound(binding: &Let) -> Option<(String, Expr)> {
    let value = match &binding.value {
        LetValue::Expression(source) => parse(source).ok()?,
        LetValue::Content(content) => match content.as_slice() {
            [Content::Text(text)] => Expr::Literal(text.clone()),
            _ => Expr::Sequence(Vec::new()),
        },
    };
    Some((binding.name.clone(), value))
}

/// What a variable is bound to, and the bindings that value can use.
pub(crate) fn resolve<'a>(
    name: &NameTest,
    bindings: &'a [(String, Expr)],
) -> Option<(&'a Expr, &'a [(String, Expr)])> {
    let name = name.to_string();
    let index = bindings.iter().rposition(|(bound, _)| *bound == name)?;
    Some((&bindings[index].1, &bindings[..index]))
}

/// `path` from the context or the root: `$l/@n` is `line/@n` when `$l` is bound
/// to `line`, and so is `(line)[1]/@n`.
pub(crate) fn flatten(path: &PathExpr, bindings: &[(String, Expr)]) -> Option<PathExpr> {
    let PathStart::Expr(start, _) = &path.start else {
        return Some(path.clone());
    };
    let mut whole = target_path(start, bindings)?;
    whole.steps.extend(path.steps.iter().cloned());
    Some(whole)
}

/// The path an operand reads: itself, what a variable is bound to, or the
/// argument of a conversion.
pub(crate) fn target_path(expression: &Expr, bindings: &[(String, Expr)]) -> Option<PathExpr> {
    match expression {
        Expr::Path(path) => flatten(path, bindings),
        Expr::Function { name, args }
            if matches!(
                name.as_str(),
                "number" | "string" | "data" | "normalize-space" | "xs:string"
            ) || !cast_examples(name).is_empty() =>
        {
            target_path(args.first()?, bindings)
        }
        Expr::TypeOp {
            op: TypeOp::CastAs | TypeOp::TreatAs,
            value,
            ..
        } => target_path(value, bindings),
        Expr::Variable(name) => {
            let (value, earlier) = resolve(name, bindings)?;
            target_path(value, earlier)
        }
        _ => None,
    }
}

/// Split a lookup argument into the one writable path and its constant
/// surroundings. Follow aliases in the scope where each one was defined.
pub(crate) fn reference_target<'a>(
    mut argument: &'a Expr,
    mut bindings: &'a [(String, Expr)],
    mut remaining: usize,
) -> Option<(PathExpr, String, String)> {
    while let Expr::Variable(name) = argument {
        (argument, bindings) = resolve(name, bindings)?;
    }
    let mut prefix = String::new();
    let mut suffix = String::new();
    if let Expr::Function { name, args } = argument {
        if name == "concat" {
            let mut path = None;
            for part in args {
                if let Some(text) = literal(part, bindings) {
                    // Repeated aliases must not expand beyond the longest
                    // indexed value that could possibly match.
                    remaining = remaining.checked_sub(text.len())?;
                    if path.is_some() {
                        suffix.push_str(&text);
                    } else {
                        prefix.push_str(&text);
                    }
                } else if path.is_none() {
                    path = Some(target_path(part, bindings)?);
                } else {
                    return None;
                }
            }
            return Some((path?, prefix, suffix));
        }
    }
    Some((target_path(argument, bindings)?, prefix, suffix))
}

/// The text of a literal, or of one in a cast such as `xs:date('2024-01-31')`.
pub(crate) fn literal(expression: &Expr, bindings: &[(String, Expr)]) -> Option<String> {
    match expression {
        Expr::Literal(text) => Some(text.clone()),
        Expr::Number(number, _) => Some(format_number(*number)),
        Expr::Function { name, args } if !cast_examples(name).is_empty() => {
            literal(args.first()?, bindings)
        }
        Expr::TypeOp {
            op: TypeOp::CastAs,
            value,
            ..
        } => literal(value, bindings),
        Expr::Variable(name) => {
            let (value, earlier) = resolve(name, bindings)?;
            literal(value, earlier)
        }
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

#[test]
fn abstract_rules_and_unreadable_bindings_supply_no_hints() {
    let mut model = Model::default();
    let mut pattern = Pattern::default();
    pattern.rules.push(Rule {
        is_abstract: true,
        ..Rule::default()
    });
    let invalid = Let {
        name: "x".into(),
        value: LetValue::Expression("(".into()),
    };
    assert!(bound(&invalid).is_none());
    model.read_pattern(0, &pattern, &[], &[]);
    assert!(model.bindings.is_empty());
}

#[test]
fn a_pattern_alias_keeps_the_value_visible_when_it_was_bound() {
    let schema = schematron_core::Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
            <let name="format" value="'^INV-[0-9]{6}$'"/>
            <pattern>
              <let name="saved" value="$format"/>
              <let name="format" value="string(/*/@format)"/>
              <rule context="invoice">
                <assert test="matches(@id, $saved)">identifier</assert>
                <assert test="matches(@code, $format)">variable format</assert>
              </rule>
            </pattern>
          </schema>"#,
    )
    .unwrap();
    let mut model = Model::default();
    model.read_pattern(0, &schema.patterns()[0], &schema.model().lets, &[]);
    let slot = |attribute: &str| ("invoice".into(), Some(attribute.into()));
    let hints = &model.hints[&slot("id")];
    assert!(hints.len() > 1);
    assert!(hints
        .iter()
        .all(|id| id.starts_with("INV-") && id.len() == 10));
    assert!(!model.hints.contains_key(&slot("code")));
}

#[test]
fn references_need_one_writable_input_and_room_for_the_constants() {
    for source in [
        "concat('A', 'B')",
        "concat(@a, @b)",
        "concat('SKU-', @a, '-EU')",
        "concat('A', count(item))",
        "$unknown",
    ] {
        assert!(
            reference_target(&parse(source).unwrap(), &[], 6).is_none(),
            "{source}"
        );
    }
    let bindings = vec![("prefix".into(), Expr::Literal("Ω-".into()))];
    let expr = parse("concat($prefix, @code, '-', 'A')").unwrap();
    let (path, before, after) = reference_target(&expr, &bindings, 8).unwrap();
    assert_eq!(before, "Ω-");
    assert_eq!(after, "-A");
    assert_eq!(path, target_path(&parse("@code").unwrap(), &[]).unwrap());
}

#[test]
fn dynamic_regex_inputs_do_not_supply_constant_hints() {
    let mut model = Model::new(&[]);
    let slot = ("item".to_string(), None);
    for source in ["matches(@id, @pattern)", "matches(@id, '^abc$', @flags)"] {
        model.read_source(source, Some(&slot));
        assert!(model.hints.is_empty());
    }
}

#[test]
fn only_match_patterns_and_resolvable_casts_contribute_hints() {
    let mut model = Model::new(&[]);
    for source in ["1 + 1", "parent::r"] {
        assert_eq!(model.read_context(&parse(source).unwrap()), Vec::new());
    }
    model.read_source("(", None);
    assert!(model.elements.is_empty());
    assert!(target_path(&parse("string()").unwrap(), &[]).is_none());
    assert!(literal(&parse("xs:date()").unwrap(), &[]).is_none());
}
