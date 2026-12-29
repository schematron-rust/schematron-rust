//! Schema linting: finding constructs that are legal but almost certainly
//! wrong.
//!
//! Schematron makes two mistakes easy to write and neither produces an error.
//! A rule shadowed by an earlier one in the same pattern never fires; an
//! unprefixed name in a namespaced vocabulary matches nothing. Both leave a
//! schema that compiles, runs, and reports nothing — which reads exactly like
//! a clean document.
//!
//! A lint is not a validation finding and not a compile error. It is a remark
//! about the schema, made without looking at any document. See
//! `spec/linting/`.
//!
//! # Examples
//!
//! ```
//! use schematron_core::Schema;
//!
//! let schema = Schema::from_str(r#"
//!     <schema xmlns="http://purl.oclc.org/dsdl/schematron">
//!       <pattern>
//!         <rule context="*"><assert test="@id">needs an id</assert></rule>
//!         <rule context="invoice"><assert test="total">needs a total</assert></rule>
//!       </pattern>
//!     </schema>
//! "#)?;
//!
//! let lints = schema.lint();
//! assert_eq!(lints.len(), 1);
//! assert!(lints[0].message.contains("can never fire"));
//! # Ok::<(), schematron_core::Error>(())
//! ```

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

use crate::schema::{Content, Pattern, Rule, Schema};
use crate::xpath::{Axis, BinaryOp, Expr, NodeTest, PathStart, Step};

/// What kind of problem a [`Lint`] reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[non_exhaustive]
pub enum LintKind {
    /// A `let` that redeclares a name from an enclosing scope. **Portability
    /// only** — see [`Schema::portability`].
    VariableShadowsAnOuterScope,
    /// The `following` axis taken from an attribute node. **Portability
    /// only.**
    FollowingFromAnAttribute,
    /// Rules on `@x` and `@p:x` in one pattern. **Portability only.**
    CollidingAttributeContexts,
    /// Whitespace between two inline elements in a message. **Portability
    /// only.**
    SpaceBetweenInlineElements,
    /// A rule context selecting text, comment or processing-instruction
    /// nodes. **Portability only.**
    ContextSelectsANonElementKind,
    /// `@flag` or `@role` on a rule, inherited by its assertions.
    /// **Portability only.**
    FlagOrRoleOnTheRule,
    /// `@subject`, which moves the reported location. **Portability only.**
    SubjectMovesTheLocation,
    /// A rule no node can reach, because an earlier rule in the same pattern
    /// claims everything it would match.
    UnreachableRule,
    /// Two rules in one pattern share a `@context`; the second never fires.
    DuplicateRuleContext,
    /// An unprefixed element name, in a schema that declares prefixes.
    UnprefixedNameInNamespacedSchema,
    /// A `diagnostic` that no assertion references.
    UnreferencedDiagnostic,
    /// A `property` that no assertion references.
    UnreferencedProperty,
    /// An assertion whose human-readable message is empty.
    EmptyMessage,
    /// A test that does not depend on the document.
    ConstantTest,
    /// A pattern that no phase activates, in a schema that declares phases.
    PatternInNoPhase,
    /// A `key` that no expression looks up.
    UnreferencedKey,
    /// A `let` whose name no expression mentions.
    UnreferencedVariable,
    /// A rule that matches nodes and reports nothing.
    RuleWithNoAssertions,
    /// A pattern with no rules, which cannot do anything.
    PatternWithNoRules,
    /// An abstract pattern that no pattern uses.
    UnusedAbstractPattern,
    /// Two assertions in one rule testing the same thing.
    DuplicateAssertionTest,
    /// A phase that activates no pattern.
    PhaseWithNoPatterns,
}

impl LintKind {
    /// A short stable identifier, for filtering and for machine consumers.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            LintKind::VariableShadowsAnOuterScope => "variable-shadows-outer-scope",
            LintKind::FollowingFromAnAttribute => "following-from-an-attribute",
            LintKind::CollidingAttributeContexts => "colliding-attribute-contexts",
            LintKind::SpaceBetweenInlineElements => "space-between-inline-elements",
            LintKind::ContextSelectsANonElementKind => "context-selects-non-element-kind",
            LintKind::FlagOrRoleOnTheRule => "flag-or-role-on-the-rule",
            LintKind::SubjectMovesTheLocation => "subject-moves-the-location",
            LintKind::UnreachableRule => "unreachable-rule",
            LintKind::DuplicateRuleContext => "duplicate-rule-context",
            LintKind::UnprefixedNameInNamespacedSchema => "unprefixed-name",
            LintKind::UnreferencedDiagnostic => "unreferenced-diagnostic",
            LintKind::UnreferencedProperty => "unreferenced-property",
            LintKind::EmptyMessage => "empty-message",
            LintKind::ConstantTest => "constant-test",
            LintKind::PatternInNoPhase => "pattern-in-no-phase",
            LintKind::UnreferencedKey => "unreferenced-key",
            LintKind::UnreferencedVariable => "unreferenced-variable",
            LintKind::RuleWithNoAssertions => "rule-with-no-assertions",
            LintKind::PatternWithNoRules => "pattern-with-no-rules",
            LintKind::UnusedAbstractPattern => "unused-abstract-pattern",
            LintKind::DuplicateAssertionTest => "duplicate-assertion-test",
            LintKind::PhaseWithNoPatterns => "phase-with-no-patterns",
        }
    }
}

/// One remark about a schema.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct Lint {
    /// What kind of problem this is.
    pub kind: LintKind,
    /// Where in the schema, as a readable path such as
    /// `pattern[@id='lines']/rule[@context='line']`.
    pub location: String,
    /// What is wrong.
    pub message: String,
    /// What to do about it.
    pub help: Option<String>,
}

impl Lint {
    fn new(
        kind: LintKind,
        location: impl Into<String>,
        message: impl Into<String>,
        help: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            location: location.into(),
            message: message.into(),
            help: Some(help.into()),
        }
    }
}

impl std::fmt::Display for Lint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.location, self.message)
    }
}

impl Schema {
    /// Constructs that behave differently under other Schematron processors.
    ///
    /// These are **not mistakes**. A schema that uses `@subject` is correct,
    /// and this crate implements it as the standard describes. But the ISO
    /// reference implementation — the XSLT skeleton most other tools are
    /// built on — behaves differently for each of the constructs reported
    /// here, and a schema author has no way to discover that. Every one is
    /// backed by a divergence recorded in `spec/conformance/`, established
    /// by running both implementations.
    ///
    /// They are deliberately kept out of [`Schema::lint`]. A linter that
    /// reports correct code as a problem gets switched off, and then it
    /// catches nothing; portability is a separate question, asked separately.
    ///
    /// # Examples
    ///
    /// ```
    /// use schematron_core::Schema;
    ///
    /// let schema = Schema::from_str(
    ///     r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
    ///          <pattern>
    ///            <rule context="a" flag="warning">
    ///              <assert test="b">needs a b</assert>
    ///            </rule>
    ///          </pattern>
    ///        </schema>"#,
    /// )
    /// .unwrap();
    ///
    /// // Correct, and portable nowhere: the reference drops a rule's flag.
    /// assert!(schema.lint().is_empty());
    /// assert_eq!(schema.portability().len(), 1);
    /// ```
    #[must_use]
    // Compilation populates the expression table for every construct visited
    // here; a missing entry is an internal invariant violation, not an input
    // condition callers can trigger on a successfully constructed `Schema`.
    #[allow(clippy::missing_panics_doc)]
    pub fn portability(&self) -> Vec<Lint> {
        let mut lints = Vec::new();
        let model = self.model();

        // Some libxslt releases reject the reference's generated variables
        // when two bindings share a name.
        let mut outer: Vec<(&str, &str)> = model
            .lets
            .iter()
            .map(|binding| (binding.name.as_str(), "schema"))
            .collect();
        for phase in &model.phases {
            let at = format!("phase[@id='{}']", phase.id);
            for binding in &phase.lets {
                shadowing(&outer, binding, &at, &mut lints);
            }
        }
        for (index, pattern) in model.patterns.iter().enumerate() {
            let location = pattern_location(pattern, index);
            let mut here = outer.clone();
            if let Some(pattern_id) = pattern.id.as_deref() {
                for phase in &model.phases {
                    if phase.actives.iter().any(|id| id == pattern_id) {
                        for binding in &phase.lets {
                            here.push((binding.name.as_str(), "phase"));
                        }
                    }
                }
            }
            for binding in &pattern.lets {
                shadowing(&here, binding, &location, &mut lints);
                here.push((binding.name.as_str(), "pattern"));
            }
            // Rules on `@x` and `@p:x` in one pattern (including union branches).
            // The reference's `@x` rule claims both, so the first one written
            // takes every node and the second never fires.
            let mut attributes: Vec<(usize, &str, Option<&str>, &str)> = Vec::new();
            for (rule_index, rule) in pattern.rules.iter().enumerate() {
                let context = rule
                    .context
                    .as_deref()
                    .expect("concrete rules have a context after compilation");
                let expr = self
                    .expression(context)
                    .expect("rule contexts were compiled before linting");
                let mut paths = Vec::new();
                context_paths(expr, &mut paths);
                for path in paths {
                    if let Some(step) = path.steps.last() {
                        if step.axis == Axis::Attribute {
                            if let NodeTest::Name(name) = &step.node_test {
                                attributes.push((
                                    rule_index,
                                    name.local.as_str(),
                                    name.prefix.as_deref(),
                                    context,
                                ));
                            }
                        }
                    }
                }
            }
            for (index, (rule_index, local, prefix, context)) in attributes.iter().enumerate() {
                let clash =
                    attributes[..index]
                        .iter()
                        .find(|(other_rule, other, other_prefix, _)| {
                            other_rule != rule_index && other == local && other_prefix != prefix
                        });
                if let Some((_, _, _, earlier)) = clash {
                    lints.push(Lint::new(
                        LintKind::CollidingAttributeContexts,
                        format!("{location}/rule[@context='{context}']"),
                        format!("this pattern has rules on both {earlier} and {context}"),
                        "an unprefixed attribute name test matches only the \
                         no-namespace attribute here, correctly; the reference's \
                         template matcher ignores the namespace, so its earlier rule \
                         claims both and this one never fires. See \
                         spec/conformance/.",
                    ));
                }
            }

            for rule in &pattern.rules {
                let context = rule.context.as_deref().unwrap_or_default();
                let at = format!("{location}/rule[@context='{context}']");
                for binding in &rule.lets {
                    shadowing(&here, binding, &at, &mut lints);
                }
                self.portability_of_rule(rule, &location, &mut lints);
            }
        }
        outer.clear();
        lints
    }

    /// The rule-level portability checks.
    fn portability_of_rule(
        &self,
        rule: &crate::schema::Rule,
        location: &str,
        lints: &mut Vec<Lint>,
    ) {
        let context = rule.context.as_deref().unwrap_or_default();
        let at = format!("{location}/rule[@context='{context}']");

        // A context selecting text, comment or processing-instruction nodes
        // (including union branches such as `a | text()`). The reference walks
        // the tree with `@*|*`, so it never offers such a node to a rule and
        // the rule silently never fires.
        let context_expr = self
            .expression(context)
            .expect("rule contexts were compiled before linting");
        if let Some(kind) = non_element_context_kind(context_expr) {
            lints.push(Lint::new(
                LintKind::ContextSelectsANonElementKind,
                at.clone(),
                format!("the context selects {kind} nodes"),
                "the ISO reference implementation visits only elements \
                 and attributes, so this rule never fires there. It \
                 works here. See spec/conformance/.",
            ));
        }

        // `@flag` or `@role` on the rule, inherited by an assertion that does
        // not override that attribute. The reference leaves it off the finding.
        let inherits = rule.assertions().any(|assertion| {
            (rule.flag.is_some() && assertion.flag.is_none())
                || (rule.role.is_some() && assertion.role.is_none())
        });
        if inherits {
            lints.push(Lint::new(
                LintKind::FlagOrRoleOnTheRule,
                at.clone(),
                "the rule sets @flag or @role, and an assertion below it sets neither".to_string(),
                "findings inherit the rule's value here; the ISO reference \
                 implementation leaves them off, so anything filtering on the \
                 flag sees different results. Set it on the assertion to be \
                 portable.",
            ));
        }

        // `following::` taken from an attribute node. The reference gives the
        // attribute's *element's* following nodes, excluding its children.
        let attribute = selects_attribute(context_expr, false);
        let mut sources = Vec::new();
        crate::schema::collect_rule(rule, location, &mut sources);
        for (source, where_, is_context) in sources {
            let expr = self
                .expression(&source)
                .expect("rule expressions were compiled before linting");
            if following_from_an_attribute(expr, !is_context && attribute) {
                lints.push(Lint::new(
                    LintKind::FollowingFromAnAttribute,
                    where_,
                    format!("{source} takes the following axis from an attribute"),
                    "an attribute's following nodes include its own element's \
                     children here, which is what XPath 1.0 says and what Java's \
                     engine gives; the ISO reference implementation excludes them. \
                     See spec/conformance/.",
                ));
                break;
            }
        }

        // Whitespace between two inline elements in a message, which the
        // reference cannot preserve.
        for assertion in rule.assertions() {
            if space_between_inline_elements(&assertion.content) {
                lints.push(Lint::new(
                    LintKind::SpaceBetweenInlineElements,
                    at.clone(),
                    "the message has whitespace between two inline elements".to_string(),
                    "the validator the reference generates is itself an XSLT \
                     stylesheet, and XSLT strips whitespace-only text from a \
                     stylesheet, so the space is lost there. Put a word between them, \
                     or accept the difference.",
                ));
                break;
            }
        }

        // `@subject`, which moves the reported location.
        let subject = rule.subject.is_some()
            || rule
                .assertions()
                .any(|assertion| assertion.subject.is_some());
        if subject {
            lints.push(Lint::new(
                LintKind::SubjectMovesTheLocation,
                at,
                "@subject moves the reported location to the node it selects".to_string(),
                "the ISO reference implementation reports the context node \
                 instead, although its own source says the subject should be \
                 used. Consumers reading @location will disagree.",
            ));
        }
    }

    /// Inspects this schema for constructs that are legal but probably wrong.
    ///
    /// Returns lints in schema order, so the output reads down the file. An
    /// empty result does not mean the schema is correct — only that none of
    /// the patterns in `spec/linting/` matched.
    ///
    /// For constructs that are correct here but behave differently under
    /// other processors, see [`Schema::portability`], which is deliberately
    /// separate.
    ///
    /// # Examples
    ///
    /// ```
    /// use schematron_core::Schema;
    ///
    /// let schema = Schema::from_str(r#"
    ///     <schema xmlns="http://purl.oclc.org/dsdl/schematron">
    ///       <pattern><rule context="a"><assert test="b">m</assert></rule></pattern>
    ///     </schema>
    /// "#)?;
    /// assert!(schema.lint().is_empty());
    /// # Ok::<(), schematron_core::Error>(())
    /// ```
    #[must_use]
    pub fn lint(&self) -> Vec<Lint> {
        let mut lints = Vec::new();
        let model = self.model();

        for (index, pattern) in model.patterns.iter().enumerate() {
            // It has no rule and needs no phase: other patterns use its rules.
            if self.expansion.rule_libraries.contains(&index) {
                continue;
            }
            let location = pattern_location(pattern, index);
            self.lint_pattern(pattern, &location, &mut lints);
            lint_pattern_phases(self, pattern, &location, &mut lints);
        }
        for id in &self.expansion.unused_patterns {
            lints.push(Lint::new(
                LintKind::UnusedAbstractPattern,
                format!("pattern[@id='{id}']"),
                "no pattern uses this abstract pattern, so its rules never run",
                format!("add a <pattern is-a=\"{id}\">, or delete it."),
            ));
        }

        lint_phases(self, &mut lints);
        lint_variables(self, &mut lints);
        lint_unreferenced(self, &mut lints);
        lints
    }

    fn lint_pattern(&self, pattern: &Pattern, location: &str, lints: &mut Vec<Lint>) {
        if pattern.rules.is_empty() {
            lints.push(Lint::new(
                LintKind::PatternWithNoRules,
                location,
                "this pattern has no rules, so it cannot do anything",
                "add a <rule>, or delete the pattern.",
            ));
        }

        // A rule is unreachable when an earlier rule in the same pattern
        // matches everything it would. Comparison is pairwise, because the
        // relation is between two contexts rather than a property of one.
        for (index, rule) in pattern.rules.iter().enumerate() {
            let context = rule
                .context
                .as_deref()
                .expect("concrete rules have a context after compilation");
            let rule_location = format!("{location}/{}", rule_step(index));

            let duplicate = pattern.rules[..index]
                .iter()
                .filter_map(|earlier| earlier.context.as_deref())
                .find(|&earlier| earlier == context);

            // The exact-duplicate case is checked first: it is a special case
            // of subsumption, and its message is the more specific one.
            let shadow = if duplicate.is_some() {
                None
            } else {
                pattern.rules[..index].iter().find_map(|earlier| {
                    let earlier_context = earlier
                        .context
                        .as_deref()
                        .expect("compiled concrete rules have contexts");
                    self.subsumes(earlier_context, context)
                        .then_some(earlier_context)
                })
            };

            if let Some(earlier) = shadow {
                lints.push(Lint::new(
                    LintKind::UnreachableRule,
                    &rule_location,
                    format!(
                        "the rule with context {context:?} can never fire: an earlier \
                         rule in the same pattern, context={earlier:?}, already matches \
                         every node this one would"
                    ),
                    "within one pattern a node is processed by the first matching rule \
                     only. Move this rule into a pattern of its own, or put it before \
                     the broader rule.",
                ));
            } else if let Some(earlier) = duplicate {
                lints.push(Lint::new(
                    LintKind::DuplicateRuleContext,
                    &rule_location,
                    format!(
                        "the rule with context {context:?} can never fire: an earlier \
                         rule in the same pattern has the same context {earlier:?}"
                    ),
                    "merge the two rules, or move this one into a pattern of its own.",
                ));
            }

            self.lint_rule(rule, &rule_location, lints);
        }
    }

    fn lint_rule(&self, rule: &Rule, location: &str, lints: &mut Vec<Lint>) {
        let context = rule
            .context
            .as_deref()
            .expect("concrete rules have a context after compilation");
        self.lint_unprefixed(context, location, "@context", lints);

        if rule.assertions().next().is_none() {
            lints.push(Lint::new(
                LintKind::RuleWithNoAssertions,
                location,
                "this rule matches nodes and reports nothing",
                "it still claims those nodes, so a later rule in the same pattern \
                 will not see them. Add an assert or report, or delete the rule.",
            ));
        }

        // Two assertions testing the same thing: whichever fires, the reader
        // cannot tell which was meant.
        let mut seen: Vec<&str> = Vec::new();
        for assertion in rule.assertions() {
            if seen.contains(&assertion.test.as_str()) {
                lints.push(Lint::new(
                    LintKind::DuplicateAssertionTest,
                    location,
                    format!("two assertions in this rule test {:?}", assertion.test),
                    "merge them, or check whether one was meant to test something \
                     else.",
                ));
            }
            seen.push(&assertion.test);
        }

        for (index, assertion) in rule.assertions().enumerate() {
            let where_ = format!("{location}/{}[{}]", assertion.kind.as_str(), index + 1);

            if is_message_empty(&assertion.content) {
                lints.push(Lint::new(
                    LintKind::EmptyMessage,
                    &where_,
                    "this assertion has no message",
                    "a report that says nothing cannot be acted on; describe what is \
                     wrong and, where it helps, what the value was.",
                ));
            }

            if let Some(constant) = constant_test(self, &assertion.test) {
                lints.push(Lint::new(
                    LintKind::ConstantTest,
                    &where_,
                    format!(
                        "the test {:?} is constant, so this assertion {constant} \
                         regardless of the document",
                        assertion.test
                    ),
                    "a constant test is usually a placeholder left behind, or a \
                     mistake in the expression.",
                ));
            }

            self.lint_unprefixed(&assertion.test, &where_, "@test", lints);
        }
    }

    /// Reports an unprefixed element name in a schema that declares prefixes.
    fn lint_unprefixed(
        &self,
        source: &str,
        location: &str,
        attribute: &str,
        lints: &mut Vec<Lint>,
    ) {
        if self.namespaces().is_empty() {
            return;
        }
        let expr = self
            .expression(source)
            .expect("linted expressions were compiled with the schema");
        let Some(name) = first_unprefixed_element_name(expr) else {
            return;
        };
        let prefixes: Vec<&str> = self
            .model()
            .namespaces
            .iter()
            .map(|ns| ns.prefix.as_str())
            .collect();
        lints.push(Lint::new(
            LintKind::UnprefixedNameInNamespacedSchema,
            location,
            format!(
                "{attribute}={source:?} uses the unprefixed name {name:?}, which \
                 matches only elements in no namespace"
            ),
            format!(
                "XPath 1.0 has no default namespace. If {name:?} is in a namespace, \
                 write it with one of the prefixes this schema declares: {}.",
                prefixes.join(", ")
            ),
        ));
    }
}

/// Whether an expression calls `key()` with this name as a literal.
///
/// A computed name cannot be traced, so a schema that builds one is
/// conservatively treated as looking up every key.
fn key_call_matches(args: &[Expr], name: &str) -> bool {
    let direct = match args.first() {
        Some(Expr::Literal(literal)) => literal == name,
        // A computed name might be any key, so assume it is this one.
        Some(_) => true,
        None => false,
    };
    direct || args.iter().skip(1).any(|arg| looks_up_key(arg, name))
}

fn looks_up_key(expr: &Expr, name: &str) -> bool {
    match expr {
        Expr::Function { name: called, args } if called == "key" => key_call_matches(args, name),
        Expr::Function { name: called, args } if called == "function-lookup" => {
            let direct = matches!(args.first(), Some(Expr::Literal(literal)) if literal == "key")
                || matches!(args.first(), Some(other) if !matches!(other, Expr::Literal(_)));
            direct || args.iter().any(|arg| looks_up_key(arg, name))
        }
        Expr::Function { args, .. } => args.iter().any(|arg| looks_up_key(arg, name)),
        Expr::NamedFunctionRef { name: called, .. } => {
            matches!(called.as_str(), "key" | "function-lookup")
        }
        Expr::Literal(_) | Expr::Number(_, _) | Expr::Variable(_) => false,
        Expr::Negate(inner) => looks_up_key(inner, name),
        Expr::Binary(_, left, right) => looks_up_key(left, name) || looks_up_key(right, name),
        Expr::Chain(first, rest) => {
            looks_up_key(first, name) || rest.iter().any(|(_, operand)| looks_up_key(operand, name))
        }
        Expr::TypeOp { value, .. } => looks_up_key(value, name),
        Expr::Sequence(members) => members.iter().any(|m| looks_up_key(m, name)),
        Expr::Range(from, to) => looks_up_key(from, name) || looks_up_key(to, name),
        Expr::For { input, body, .. } => looks_up_key(input, name) || looks_up_key(body, name),
        Expr::Let { value, body, .. } => looks_up_key(value, name) || looks_up_key(body, name),
        Expr::Quantified { input, test, .. } => {
            looks_up_key(input, name) || looks_up_key(test, name)
        }
        Expr::If {
            condition,
            then_branch,
            else_branch,
        } => {
            looks_up_key(condition, name)
                || looks_up_key(then_branch, name)
                || looks_up_key(else_branch, name)
        }
        Expr::InlineFunction { body, .. } => looks_up_key(body, name),
        Expr::DynamicCall { function, args } => match function.as_ref() {
            Expr::NamedFunctionRef { name: called, .. } if called == "key" => {
                key_call_matches(args, name)
            }
            Expr::Function {
                name: called,
                args: lookup_args,
            } if called == "function-lookup"
                && matches!(lookup_args.first(), Some(Expr::Literal(literal)) if literal == "key") =>
            {
                lookup_args.iter().any(|arg| looks_up_key(arg, name))
                    || key_call_matches(args, name)
            }
            _ => looks_up_key(function, name) || args.iter().any(|a| looks_up_key(a, name)),
        },
        Expr::Arrow(called) => looks_up_key(called, name),
        Expr::Path(path) => {
            let start = match &path.start {
                PathStart::Expr(expr, predicates) => {
                    looks_up_key(expr, name) || predicates.iter().any(|p| looks_up_key(p, name))
                }
                PathStart::Root | PathStart::Context => false,
            };
            start
                || path
                    .steps
                    .iter()
                    .any(|step| step.predicates.iter().any(|p| looks_up_key(p, name)))
        }
    }
}

impl Schema {
    /// Whether every node matching `narrow` also matches `broad`.
    ///
    /// Deciding this in general is not practical, so the test is deliberately
    /// one-directional and conservative: `broad` must carry no predicates,
    /// and its steps must generalise a **suffix** of `narrow`'s. That covers
    /// the shapes the mistake actually takes —
    ///
    /// | `broad` | `narrow` | why |
    /// |---|---|---|
    /// | `*` | `a` | a wildcard generalises a name |
    /// | `node()` | `text()` | a node test generalises a kind |
    /// | `a` | `a[@x]` | a predicate only narrows |
    /// | `b` | `a/b` | a longer path only narrows |
    ///
    /// — and reports nothing it is not certain of, because a linter with
    /// false positives gets switched off, after which it catches nothing.
    fn subsumes(&self, broad: &str, narrow: &str) -> bool {
        let (Ok(Expr::Path(broad)), Ok(Expr::Path(narrow))) =
            (self.expression(broad), self.expression(narrow))
        else {
            return false;
        };

        // Only relative paths are compared. An absolute context is anchored
        // and the reasoning below does not hold for it.
        if broad.start != PathStart::Context || narrow.start != PathStart::Context {
            return false;
        }
        // Any predicate on the broader rule could exclude a node, so it is no
        // longer certainly broader.
        if broad.steps.iter().any(|step| !step.predicates.is_empty()) {
            return false;
        }
        if broad.steps.is_empty() || broad.steps.len() > narrow.steps.len() {
            return false;
        }

        // Align at the end: `b` generalises the `b` of `a/b`.
        let offset = narrow.steps.len() - broad.steps.len();
        broad
            .steps
            .iter()
            .zip(&narrow.steps[offset..])
            .all(|(broad, narrow)| {
                broad.axis == narrow.axis && node_test_subsumes(&broad.node_test, &narrow.node_test)
            })
    }
}

/// Whether every node passing `narrow` also passes `broad`, on one axis.
fn node_test_subsumes(broad: &NodeTest, narrow: &NodeTest) -> bool {
    match (broad, narrow) {
        // `node()` admits everything the axis yields. `*` admits every node
        // of the axis's principal type, which is what a name test and a
        // namespace wildcard both select — so on one axis the two cases
        // coincide.
        (NodeTest::AnyNode | NodeTest::ContextItem, _)
        | (
            NodeTest::Wildcard,
            NodeTest::Wildcard
            | NodeTest::Name(_)
            | NodeTest::NamespaceWildcard(_)
            | NodeTest::LocalNameWildcard(_),
        ) => true,
        (NodeTest::LocalNameWildcard(local), NodeTest::Name(name)) => *local == name.local,
        // Anything else only subsumes itself.
        (a, b) => a == b,
    }
}

/// Whether a test is a constant, and what that makes the assertion do.
fn constant_test(schema: &Schema, source: &str) -> Option<&'static str> {
    let expr = schema.expression(source).ok()?;
    match expr {
        Expr::Function { name, args } if args.is_empty() && name == "true" => Some("always holds"),
        Expr::Function { name, args } if args.is_empty() && name == "false" => Some("never holds"),
        Expr::Number(_, _) | Expr::Literal(_) => Some("has a fixed outcome"),
        _ => None,
    }
}

/// The first unprefixed element name test in an expression, if any.
///
/// Wildcards and node-type tests are not reported: `*` and `node()` are not
/// namespace mistakes, and neither is an attribute name, since an unprefixed
/// attribute really is in no namespace.
fn first_unprefixed_element_name(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Literal(_)
        | Expr::Number(_, _)
        | Expr::Variable(_)
        | Expr::NamedFunctionRef { .. } => None,
        Expr::Negate(inner) => first_unprefixed_element_name(inner),
        Expr::Binary(_, left, right) => {
            first_unprefixed_element_name(left).or_else(|| first_unprefixed_element_name(right))
        }
        Expr::Chain(first, rest) => first_unprefixed_element_name(first).or_else(|| {
            rest.iter()
                .find_map(|(_, operand)| first_unprefixed_element_name(operand))
        }),
        Expr::Function { args, .. } => args.iter().find_map(first_unprefixed_element_name),
        Expr::If {
            condition,
            then_branch,
            else_branch,
        } => [condition, then_branch, else_branch]
            .into_iter()
            .find_map(|branch| first_unprefixed_element_name(branch)),
        Expr::TypeOp { value, .. } => first_unprefixed_element_name(value),
        Expr::Sequence(members) => members.iter().find_map(first_unprefixed_element_name),
        Expr::Range(from, to) => [from, to]
            .into_iter()
            .find_map(|part| first_unprefixed_element_name(part)),
        Expr::For { input, body, .. } => [input, body]
            .into_iter()
            .find_map(|part| first_unprefixed_element_name(part)),
        Expr::Let { value, body, .. } => [value, body]
            .into_iter()
            .find_map(|part| first_unprefixed_element_name(part)),
        Expr::Quantified { input, test, .. } => [input, test]
            .into_iter()
            .find_map(|part| first_unprefixed_element_name(part)),
        Expr::InlineFunction { body, .. } => first_unprefixed_element_name(body),
        Expr::DynamicCall { function, args } => first_unprefixed_element_name(function)
            .or_else(|| args.iter().find_map(first_unprefixed_element_name)),
        Expr::Arrow(called) => first_unprefixed_element_name(called),
        Expr::Path(path) => {
            if let PathStart::Expr(start, predicates) = &path.start {
                if let Some(found) = first_unprefixed_element_name(start) {
                    return Some(found);
                }
                if let Some(found) = predicates.iter().find_map(first_unprefixed_element_name) {
                    return Some(found);
                }
            }
            for step in &path.steps {
                if step.axis != crate::xpath::Axis::Attribute {
                    if let NodeTest::Name(name) = &step.node_test {
                        if name.prefix.is_none() && name.uri.is_none() {
                            return Some(name.local.clone());
                        }
                    }
                }
                if let Some(found) = step
                    .predicates
                    .iter()
                    .find_map(first_unprefixed_element_name)
                {
                    return Some(found);
                }
            }
            None
        }
    }
}

/// Whether an assertion's rich content renders to nothing.
fn is_message_empty(content: &[Content]) -> bool {
    content.iter().all(|fragment| match fragment {
        Content::Text(text) => text.trim().is_empty(),
        // A `value-of` or a `name` produces text at validation time, so a
        // message made only of those is not empty.
        Content::ValueOf { .. } | Content::Name { .. } => false,
        Content::Emph(inner)
        | Content::Span { content: inner, .. }
        | Content::Dir { content: inner, .. } => is_message_empty(inner),
    })
}

fn lint_pattern_phases(schema: &Schema, pattern: &Pattern, location: &str, lints: &mut Vec<Lint>) {
    let model = schema.model();
    if model.phases.is_empty() {
        return;
    }
    let Some(id) = pattern.id.as_deref() else {
        // A pattern with no id cannot be activated by any phase at all.
        lints.push(Lint::new(
            LintKind::PatternInNoPhase,
            location,
            "this pattern has no @id, so no phase can activate it",
            "give it an @id and list it in a phase, or run with phase #ALL.",
        ));
        return;
    };
    if model
        .phases
        .iter()
        .any(|phase| phase.actives.iter().any(|active| active == id))
    {
        return;
    }
    lints.push(Lint::new(
        LintKind::PatternInNoPhase,
        location,
        format!("no phase activates the pattern {id:?}"),
        "it runs only under phase #ALL. Add an <active pattern=\"…\"/> to a phase, \
         or remove the pattern.",
    ));
}

/// Reports a phase that activates nothing.
fn lint_phases(schema: &Schema, lints: &mut Vec<Lint>) {
    for phase in &schema.model().phases {
        if phase.actives.is_empty() {
            lints.push(Lint::new(
                LintKind::PhaseWithNoPatterns,
                format!("phase[@id='{}']", phase.id),
                "this phase activates no pattern, so selecting it validates nothing",
                "add an <active pattern=\"…\"/>, or delete the phase.",
            ));
        }
    }
}

/// The first non-element node kind selected by any branch of a rule context.
fn non_element_context_kind(expr: &Expr) -> Option<&'static str> {
    let mut paths = Vec::new();
    context_paths(expr, &mut paths);
    paths
        .into_iter()
        .find_map(|path| match path.steps.last()?.node_test {
            NodeTest::Text => Some("text()"),
            NodeTest::Comment => Some("comment()"),
            NodeTest::ProcessingInstruction(_) => Some("processing-instruction()"),
            _ => None,
        })
}

/// Extracts every branch path from a match-pattern expression, splitting unions.
fn context_paths<'a>(expr: &'a Expr, out: &mut Vec<&'a crate::xpath::PathExpr>) {
    match expr {
        Expr::Binary(crate::xpath::BinaryOp::Union, left, right) => {
            context_paths(left, out);
            context_paths(right, out);
        }
        Expr::Path(path) => out.push(path),
        _ => {}
    }
}

/// Only the self part of these axes can retain an incoming attribute.
/// In particular, `self::*` tests for an element, whereas `self::node()`
/// and the implicit step in `//` include attributes.
fn attribute_step(attribute: bool, step: &Step) -> bool {
    step.axis == Axis::Attribute
        || (attribute
            && matches!(
                step.axis,
                Axis::SelfAxis | Axis::DescendantOrSelf | Axis::AncestorOrSelf
            )
            && matches!(
                step.node_test,
                NodeTest::AnyNode
                    | NodeTest::ContextItem
                    | NodeTest::Kind {
                        kind: crate::xml::NodeKind::Attribute,
                        ..
                    }
            ))
}

/// A rule or a parenthesized filter can select attributes on any branch that
/// can yield nodes.
fn selects_attribute(expr: &Expr, attribute: bool) -> bool {
    match expr {
        Expr::Binary(BinaryOp::Union, left, right) => {
            selects_attribute(left, attribute) || selects_attribute(right, attribute)
        }
        Expr::Binary(BinaryOp::Intersect, left, right) => {
            selects_attribute(left, attribute) && selects_attribute(right, attribute)
        }
        Expr::Binary(BinaryOp::Except, left, _) => selects_attribute(left, attribute),
        Expr::Binary(BinaryOp::SimpleMap | BinaryOp::PathStep, left, right) => {
            selects_attribute(right, selects_attribute(left, attribute))
        }
        Expr::Chain(first, rest) => {
            let mut focus = selects_attribute(first, attribute);
            for (op, operand) in rest {
                focus = match op {
                    BinaryOp::SimpleMap => selects_attribute(operand, focus),
                    BinaryOp::Intersect => focus && selects_attribute(operand, attribute),
                    BinaryOp::Except => focus,
                    _ => return false,
                };
            }
            focus
        }
        Expr::Path(path) => {
            let start = match &path.start {
                PathStart::Root => false,
                PathStart::Context => attribute,
                PathStart::Expr(inner, _) => selects_attribute(inner, attribute),
            };
            path.steps.iter().fold(start, attribute_step)
        }
        Expr::Sequence(items) => items.iter().any(|item| selects_attribute(item, attribute)),
        Expr::If {
            then_branch,
            else_branch,
            ..
        } => selects_attribute(then_branch, attribute) || selects_attribute(else_branch, attribute),
        Expr::TypeOp {
            op: crate::xpath::TypeOp::TreatAs,
            value,
            ..
        } => selects_attribute(value, attribute),
        _ => false,
    }
}

/// Whether an expression takes the `following` axis from an attribute node.
fn following_from_an_attribute(expr: &Expr, attribute: bool) -> bool {
    let check = |inner: &Expr| following_from_an_attribute(inner, attribute);
    match expr {
        Expr::Literal(_)
        | Expr::Number(_, _)
        | Expr::Variable(_)
        | Expr::NamedFunctionRef { .. } => false,
        Expr::Path(path) => {
            let mut focus = match &path.start {
                PathStart::Root => false,
                PathStart::Context => attribute,
                PathStart::Expr(inner, predicates) => {
                    let selected = selects_attribute(inner, attribute);
                    if check(inner)
                        || predicates
                            .iter()
                            .any(|p| following_from_an_attribute(p, selected))
                    {
                        return true;
                    }
                    selected
                }
            };
            for step in &path.steps {
                if focus && step.axis == Axis::Following {
                    return true;
                }
                focus = attribute_step(focus, step);
                if step
                    .predicates
                    .iter()
                    .any(|p| following_from_an_attribute(p, focus))
                {
                    return true;
                }
            }
            false
        }
        Expr::Binary(BinaryOp::SimpleMap | BinaryOp::PathStep, left, right) => {
            check(left) || following_from_an_attribute(right, selects_attribute(left, attribute))
        }
        Expr::Binary(_, left, right) => check(left) || check(right),
        Expr::Chain(first, rest) => {
            if check(first) {
                return true;
            }
            let mut previous = first.as_ref();
            let mut focus = attribute;
            for (op, operand) in rest {
                if op.is_simple_map() {
                    focus = selects_attribute(previous, focus);
                }
                if following_from_an_attribute(operand, focus) {
                    return true;
                }
                previous = operand;
            }
            false
        }
        Expr::Negate(inner) => check(inner),
        Expr::Function { args, .. } => args.iter().any(check),
        Expr::TypeOp { value, .. } => check(value),
        Expr::Sequence(items) => items.iter().any(check),
        Expr::Range(from, to) => check(from) || check(to),
        Expr::For { input, body, .. } => check(input) || check(body),
        Expr::Let { value, body, .. } => check(value) || check(body),
        Expr::Quantified { input, test, .. } => check(input) || check(test),
        Expr::If {
            condition,
            then_branch,
            else_branch,
        } => check(condition) || check(then_branch) || check(else_branch),
        Expr::InlineFunction { body, .. } => check(body),
        Expr::DynamicCall { function, args } => check(function) || args.iter().any(check),
        Expr::Arrow(called) => check(called),
    }
}

/// Whether a message holds whitespace-only text between two elements.
///
/// Only *between*: leading and trailing whitespace belongs to a text node
/// that has other content, and every implementation keeps that.
fn space_between_inline_elements(content: &[Content]) -> bool {
    let inline = |item: &Content| !matches!(item, Content::Text(_));
    content.windows(3).any(|window| {
        inline(&window[0])
            && matches!(&window[1], Content::Text(text) if !text.is_empty() && text.trim().is_empty())
            && inline(&window[2])
    })
}

/// Reports a binding that redeclares a name from an enclosing scope.
///
/// Nested scopes only. Two sibling rules each binding `$qty` is ordinary and
/// portable: the reference compiles each rule into its own template, so their
/// variables never meet.
fn shadowing(
    outer: &[(&str, &str)],
    binding: &crate::schema::Let,
    location: &str,
    lints: &mut Vec<Lint>,
) {
    let Some((_, where_)) = outer.iter().find(|(name, _)| *name == binding.name) else {
        return;
    };
    lints.push(Lint::new(
        LintKind::VariableShadowsAnOuterScope,
        format!("{location}/let[@name='{}']", binding.name),
        format!("${} is already bound at {where_} level", binding.name),
        "this crate uses nested scopes. Some libxslt releases reject the \
         variable redeclaration in the ISO reference implementation's output. \
         Rename one of them to be portable.",
    ));
}

/// Reports a binding only if its name is unused across all scopes.
fn lint_variables(schema: &Schema, lints: &mut Vec<Lint>) {
    let model = schema.model();

    let referenced = |name: &str| {
        schema
            .expressions
            .values()
            .any(|expr| references_variable(expr, name))
    };

    let mut report = |name: &str, location: String| {
        if referenced(name) {
            return;
        }
        lints.push(Lint::new(
            LintKind::UnreferencedVariable,
            location,
            format!("no expression mentions ${name}"),
            "its value is computed anyway — once per node, for a rule-level \
             binding. Reference it, or delete it.",
        ));
    };

    for binding in &model.lets {
        report(&binding.name, format!("let[@name='{}']", binding.name));
    }
    for phase in &model.phases {
        for binding in &phase.lets {
            report(
                &binding.name,
                format!("phase[@id='{}']/let[@name='{}']", phase.id, binding.name),
            );
        }
    }
    for (index, pattern) in model.patterns.iter().enumerate() {
        let where_ = pattern_location(pattern, index);
        for binding in &pattern.lets {
            report(
                &binding.name,
                format!("{where_}/let[@name='{}']", binding.name),
            );
        }
        for (rule_index, rule) in pattern.rules.iter().enumerate() {
            for binding in &rule.lets {
                report(
                    &binding.name,
                    format!(
                        "{where_}/{}/let[@name='{}']",
                        rule_step(rule_index),
                        binding.name
                    ),
                );
            }
        }
    }
}

/// Whether an expression mentions `$name` anywhere inside it.
fn references_variable(expr: &Expr, name: &str) -> bool {
    match expr {
        Expr::Variable(variable) => variable.to_string() == name,
        Expr::Literal(_) | Expr::Number(_, _) | Expr::NamedFunctionRef { .. } => false,
        Expr::Negate(inner) => references_variable(inner, name),
        Expr::Binary(_, left, right) => {
            references_variable(left, name) || references_variable(right, name)
        }
        Expr::Chain(first, rest) => {
            references_variable(first, name)
                || rest
                    .iter()
                    .any(|(_, operand)| references_variable(operand, name))
        }
        Expr::Function { args, .. } => args.iter().any(|a| references_variable(a, name)),
        Expr::TypeOp { value, .. } => references_variable(value, name),
        Expr::Sequence(members) => members.iter().any(|m| references_variable(m, name)),
        Expr::Range(from, to) => references_variable(from, name) || references_variable(to, name),
        Expr::For { input, body, .. } => {
            references_variable(input, name) || references_variable(body, name)
        }
        Expr::Let { value, body, .. } => {
            references_variable(value, name) || references_variable(body, name)
        }
        Expr::Quantified { input, test, .. } => {
            references_variable(input, name) || references_variable(test, name)
        }
        Expr::If {
            condition,
            then_branch,
            else_branch,
        } => {
            references_variable(condition, name)
                || references_variable(then_branch, name)
                || references_variable(else_branch, name)
        }
        // A parameter of the same name would shadow `$name` inside the
        // body, but this is a lint heuristic scanning for a mention, not a
        // scope resolver — a false positive here just means a diagnostic
        // considers a shadowed reference too, which is the safe direction.
        Expr::InlineFunction { body, .. } => references_variable(body, name),
        Expr::DynamicCall { function, args } => {
            references_variable(function, name) || args.iter().any(|a| references_variable(a, name))
        }
        Expr::Arrow(called) => references_variable(called, name),
        Expr::Path(path) => {
            let start = match &path.start {
                PathStart::Expr(expr, predicates) => {
                    references_variable(expr, name)
                        || predicates.iter().any(|p| references_variable(p, name))
                }
                PathStart::Root | PathStart::Context => false,
            };
            start
                || path
                    .steps
                    .iter()
                    .any(|step| step.predicates.iter().any(|p| references_variable(p, name)))
        }
    }
}

fn lint_unreferenced(schema: &Schema, lints: &mut Vec<Lint>) {
    let model = schema.model();
    let assertions = || {
        model
            .patterns
            .iter()
            .flat_map(|pattern| pattern.rules.iter())
            .flat_map(Rule::assertions)
    };

    for diagnostic in &model.diagnostics {
        if !assertions().any(|a| a.diagnostics.contains(&diagnostic.id)) {
            lints.push(Lint::new(
                LintKind::UnreferencedDiagnostic,
                format!("diagnostic[@id='{}']", diagnostic.id),
                "no assertion references this diagnostic",
                "reference it with diagnostics=\"…\" on an assert or report, or \
                 delete it.",
            ));
        }
    }

    // A key's index is built eagerly, so one nothing looks up is work done
    // for nothing on every validation. See spec/keys/.
    for key in &model.keys {
        let looked_up = schema
            .expressions
            .values()
            .any(|expr| looks_up_key(expr, &key.name));
        if !looked_up {
            lints.push(Lint::new(
                LintKind::UnreferencedKey,
                format!("key[@name='{}']", key.name),
                "no expression looks this key up",
                "its index is built on every validation whether or not anything \
                 uses it. Reference it with key('…', …), or delete it.",
            ));
        }
    }

    for property in &model.properties {
        if !assertions().any(|a| a.properties.contains(&property.id)) {
            lints.push(Lint::new(
                LintKind::UnreferencedProperty,
                format!("property[@id='{}']", property.id),
                "no assertion references this property",
                "reference it with properties=\"…\" on an assert or report, or \
                 delete it.",
            ));
        }
    }
}

fn pattern_location(pattern: &Pattern, index: usize) -> String {
    pattern.id.as_ref().map_or_else(
        || format!("pattern[{}]", index + 1),
        |id| format!("pattern[@id='{id}']"),
    )
}

/// A rule's position within its pattern.
///
/// Positional rather than by `@context`, because two rules in one pattern can
/// share a context — which is itself one of the things being reported, and
/// would give two lints identical, indistinguishable locations.
fn rule_step(index: usize) -> String {
    format!("rule[{}]", index + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lints_of(body: &str) -> Vec<Lint> {
        let source =
            format!(r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">{body}</schema>"#);
        Schema::from_str(&source)
            .expect("schema should compile")
            .lint()
    }

    fn kinds(body: &str) -> Vec<LintKind> {
        lints_of(body).into_iter().map(|lint| lint.kind).collect()
    }

    #[test]
    fn a_later_operand_of_a_chain_is_read_by_every_lint() {
        // The first operand says nothing; everything that matters sits in a
        // later one, past an operator chain's first operand.
        let found = kinds(
            r#"<let name="v" value="1"/>
               <key name="k" match="a" use="@id"/>
               <pattern><rule context="a">
                 <assert test="1 + 1 + $v + count(key('k', 'x')) = 4">m</assert>
               </rule></pattern>"#,
        );
        assert!(
            !found.contains(&LintKind::UnreferencedVariable),
            "{found:?}"
        );
        assert!(!found.contains(&LintKind::UnreferencedKey), "{found:?}");

        // And an unprefixed name in a schema with prefixes, in a later operand.
        let found = kinds(
            r#"<ns prefix="p" uri="urn:p"/>
               <pattern><rule context="p:a">
                 <assert test="1 + 1 + count(b) = 2">m</assert>
               </rule></pattern>"#,
        );
        assert!(
            found.contains(&LintKind::UnprefixedNameInNamespacedSchema),
            "{found:?}"
        );

        let source = r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern><rule context="a">
               <assert test="1 + 1 + count(@x/following::y) = 1">m</assert>
             </rule></pattern>
           </schema>"#;
        let portability = Schema::from_str(source).unwrap().portability();
        assert!(
            portability
                .iter()
                .any(|lint| lint.kind == LintKind::FollowingFromAnAttribute),
            "{portability:?}"
        );
    }

    #[test]
    fn only_the_key_function_counts_as_a_key_lookup() {
        // `string('k')` names the key's string but is not a lookup, so the
        // key is still unreferenced; `key('k', …)` is, wherever it sits.
        let source = |test: &str| {
            format!(
                r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                     <key name="k" match="a" use="@id"/>
                     <pattern><rule context="a"><assert test="{test}">m</assert></rule></pattern>
                   </schema>"#
            )
        };
        let unreferenced = |test: &str| {
            Schema::from_str(&source(test))
                .unwrap()
                .lint()
                .iter()
                .any(|lint| lint.kind == LintKind::UnreferencedKey)
        };
        assert!(unreferenced("string('k') = 'k'"));
        assert!(!unreferenced("count(key('k', 'x')) = 0"));
        assert!(!unreferenced("1 + 1 + count(key('k', 'x')) = 2"));
    }

    #[test]
    fn following_tracks_the_focus_of_each_rule_expression() {
        let flagged = |context: &str, body: &str| {
            let source = format!(
                r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                     <pattern><rule context="{context}">{body}</rule></pattern>
                   </schema>"#
            );
            Schema::from_str(&source)
                .unwrap()
                .portability()
                .into_iter()
                .filter(|lint| lint.kind == LintKind::FollowingFromAnAttribute)
                .map(|lint| lint.location)
                .collect::<Vec<_>>()
        };
        let test = |context: &str, expr: &str| {
            !flagged(context, &format!(r#"<assert test="{expr}">m</assert>"#)).is_empty()
        };
        assert!(test("@x", "count(following::a) = 3"));
        assert!(test("other | item/@x", "self::node()/following::a"));
        assert!(test("@*", "./following::a"));
        assert!(test("item", "@x//following::a"));
        assert!(test("item", "@x[following::a]"));
        assert!(test("item", "(@x)[following::a]"));
        assert!(test("item", "((@x)[1])/following::a"));
        assert!(test("item", "(@x | @y)/following::a"));
        assert!(test("item/@x[following::a]", "true()"));
        assert!(!test("item[@x]", "following::a"));
        for expr in [
            "/following::a",
            "../following::a",
            "self::*/following::a",
            "../item[following::a]",
            "(../item)[following::a]",
            "(@x/..)/following::a",
        ] {
            assert!(!test("@x", expr), "{expr}");
        }
        let locations = flagged(
            "@x",
            r#"<let name="n" value="following::a"/>
            <assert test="following::b">m</assert>"#,
        );
        assert_eq!(locations, ["pattern[1]/rule[@context='@x']/let[@name='n']"]);
        let locations = flagged(
            "@x",
            r#"<report test="true()">
            <emph><value-of select="following::a"/></emph></report>"#,
        );
        assert_eq!(
            locations,
            ["pattern[1]/rule[@context='@x']/report[1]/value-of/@select"]
        );
    }

    #[test]
    fn following_tracks_nested_expressions_and_changes_of_focus() {
        for source in [
            "-(@x/following::*)",
            "(@x/following::*) + 1",
            "1 + (@x/following::*)",
            "@x/following::* instance of node()*",
            "(1, @x/following::*)",
            "1 to count(@x/following::*)",
            "count(@x/following::*) to 1",
            "for $y in @x/following::* return $y",
            "for $y in 1 return @x/following::*",
            "let $y := @x/following::* return $y",
            "let $y := 1 return @x/following::*",
            "some $y in @x/following::* satisfies true()",
            "some $y in 1 satisfies @x/following::*",
            "if (@x/following::*) then 1 else 0",
            "if (false()) then @x/following::* else 0",
            "if (false()) then 0 else @x/following::*",
            "function($y) { @x/following::* }",
            "(function($y) { $y }) (@x/following::*)",
            "(@x/following::*) => count()",
            "(@x/following::*)[true()]/a",
            "(1)[@x/following::*]/a",
            "(1)[false()]/a[@x/following::*]",
        ] {
            assert!(
                following_from_an_attribute(&crate::xpath::parse(source).unwrap(), false),
                "{source}"
            );
        }

        for source in [
            "@x/following::a ! . ! .",
            "@x ! following::a",
            "@x ! . ! following::a",
            "@x/(following::a)",
            "@x/self::attribute()/following::a",
        ] {
            assert!(
                following_from_an_attribute(&crate::xpath::parse(source).unwrap(), false),
                "{source}"
            );
        }
        for source in [".. ! following::a", ".. ! . ! following::a", "1 + 2 + 3"] {
            assert!(
                !following_from_an_attribute(&crate::xpath::parse(source).unwrap(), true),
                "{source}"
            );
        }
    }

    #[test]
    fn following_after_an_explicit_attribute_step() {
        let flagged = |test: &str| {
            let source = format!(
                r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                     <pattern><rule context="a"><assert test="{test}">m</assert></rule></pattern>
                   </schema>"#
            );
            Schema::from_str(&source)
                .unwrap()
                .portability()
                .iter()
                .any(|lint| lint.kind == LintKind::FollowingFromAnAttribute)
        };
        assert!(flagged("@x/following::y"));
        assert!(flagged("b/@x/following::y"));
        // An attribute step not followed by `following`, and `following`
        // not preceded by an attribute step, are both fine.
        assert!(!flagged("@x/child::y"));
        assert!(!flagged("b/following::y"));
        assert!(!flagged("@x"));
        assert!(!flagged("following::y/@x"));
    }

    #[test]
    fn a_clean_schema_has_no_lints() {
        assert!(kinds(
            r#"<pattern><rule context="a"><assert test="b">needs b</assert></rule></pattern>"#
        )
        .is_empty());
    }

    #[test]
    fn a_rule_after_a_wildcard_rule_is_unreachable() {
        let found = kinds(
            r#"<pattern>
                 <rule context="*"><assert test="@id">m</assert></rule>
                 <rule context="invoice"><assert test="total">m</assert></rule>
               </pattern>"#,
        );
        assert_eq!(found, vec![LintKind::UnreachableRule]);
    }

    #[test]
    fn a_node_test_claims_every_kind_of_node() {
        let found = kinds(
            r#"<pattern>
                 <rule context="node()"><assert test="@id">m</assert></rule>
                 <rule context="a"><assert test="b">m</assert></rule>
               </pattern>"#,
        );
        assert!(found.contains(&LintKind::UnreachableRule), "{found:?}");
    }

    #[test]
    fn an_attribute_wildcard_does_not_shadow_an_element_rule() {
        // `@*` claims attributes; an element rule after it still fires, as
        // running the validator confirms. Reporting it was a false positive,
        // which is how a linter loses its reader.
        let found = kinds(
            r#"<pattern>
                 <rule context="@*"><assert test="true()">m</assert></rule>
                 <rule context="a"><assert test="b">m</assert></rule>
               </pattern>"#,
        );
        assert!(!found.contains(&LintKind::UnreachableRule), "{found:?}");
    }

    #[test]
    fn an_attribute_wildcard_does_shadow_a_named_attribute_rule() {
        let found = kinds(
            r#"<pattern>
                 <rule context="@*"><assert test="true()">m</assert></rule>
                 <rule context="@x"><assert test="true()">m</assert></rule>
               </pattern>"#,
        );
        assert!(found.contains(&LintKind::UnreachableRule), "{found:?}");
    }

    #[test]
    fn a_predicate_only_narrows_so_the_bare_context_shadows_it() {
        let found = kinds(
            r#"<pattern>
                 <rule context="a"><assert test="b">m</assert></rule>
                 <rule context="a[@x]"><assert test="c">m</assert></rule>
               </pattern>"#,
        );
        assert!(found.contains(&LintKind::UnreachableRule), "{found:?}");
    }

    #[test]
    fn a_longer_path_only_narrows_so_the_shorter_one_shadows_it() {
        let found = kinds(
            r#"<pattern>
                 <rule context="b"><assert test="@id">m</assert></rule>
                 <rule context="a/b"><assert test="@id">m</assert></rule>
               </pattern>"#,
        );
        assert!(found.contains(&LintKind::UnreachableRule), "{found:?}");
    }

    #[test]
    fn the_narrower_rule_placed_first_is_the_idiomatic_ordering() {
        // The else-branch idiom must never be reported.
        for body in [
            r#"<pattern>
                 <rule context="a[@x]"><assert test="c">m</assert></rule>
                 <rule context="a"><assert test="b">m</assert></rule>
               </pattern>"#,
            r#"<pattern>
                 <rule context="a/b"><assert test="@id">m</assert></rule>
                 <rule context="b"><assert test="@id">m</assert></rule>
               </pattern>"#,
        ] {
            let found = kinds(body);
            assert!(
                !found.contains(&LintKind::UnreachableRule),
                "{body} -> {found:?}"
            );
        }
    }

    #[test]
    fn unrelated_contexts_do_not_shadow_each_other() {
        let found = kinds(
            r#"<pattern>
                 <rule context="a"><assert test="@id">m</assert></rule>
                 <rule context="b"><assert test="@id">m</assert></rule>
                 <rule context="c/d"><assert test="@id">m</assert></rule>
               </pattern>"#,
        );
        assert!(!found.contains(&LintKind::UnreachableRule), "{found:?}");
    }

    #[test]
    fn a_wildcard_rule_last_is_fine() {
        // The idiomatic catch-all ordering must not be reported.
        let found = kinds(
            r#"<pattern>
                 <rule context="invoice"><assert test="total">m</assert></rule>
                 <rule context="*"><assert test="@id">m</assert></rule>
               </pattern>"#,
        );
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn a_wildcard_with_a_predicate_is_not_universal() {
        // `*[@x]` does not claim every element, so nothing is shadowed.
        let found = kinds(
            r#"<pattern>
                 <rule context="*[@x]"><assert test="true()">m</assert></rule>
                 <rule context="a"><assert test="b">m</assert></rule>
               </pattern>"#,
        );
        assert!(!found.contains(&LintKind::UnreachableRule), "{found:?}");
    }

    #[test]
    fn wildcards_in_separate_patterns_do_not_shadow() {
        let found = kinds(
            r#"<pattern><rule context="*"><assert test="@id">m</assert></rule></pattern>
               <pattern><rule context="a"><assert test="b">m</assert></rule></pattern>"#,
        );
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn duplicate_contexts_are_reported() {
        let found = kinds(
            r#"<pattern>
                 <rule context="a"><assert test="b">m</assert></rule>
                 <rule context="a"><assert test="c">m</assert></rule>
               </pattern>"#,
        );
        assert_eq!(found, vec![LintKind::DuplicateRuleContext]);
    }

    #[test]
    fn unprefixed_names_are_reported_only_when_prefixes_are_declared() {
        // No prefixes declared: nothing to suspect.
        assert!(kinds(
            r#"<pattern><rule context="invoice"><assert test="total">m</assert></rule></pattern>"#
        )
        .is_empty());

        // Prefixes declared, and an unprefixed context.
        let found = kinds(
            r#"<ns prefix="inv" uri="urn:inv"/>
               <pattern><rule context="invoice"><assert test="inv:total">m</assert></rule></pattern>"#,
        );
        assert_eq!(found, vec![LintKind::UnprefixedNameInNamespacedSchema]);
    }

    #[test]
    fn prefixed_names_are_not_reported() {
        let found = kinds(
            r#"<ns prefix="inv" uri="urn:inv"/>
               <pattern>
                 <rule context="inv:invoice"><assert test="inv:total">m</assert></rule>
               </pattern>"#,
        );
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn attribute_names_and_wildcards_are_not_namespace_mistakes() {
        // An unprefixed attribute really is in no namespace, and `*` is not a
        // name at all.
        let found = kinds(
            r#"<ns prefix="inv" uri="urn:inv"/>
               <pattern>
                 <rule context="inv:invoice"><assert test="@id">m</assert></rule>
                 <rule context="*"><assert test="count(*) > 0">m</assert></rule>
               </pattern>"#,
        );
        assert!(
            !found.contains(&LintKind::UnprefixedNameInNamespacedSchema),
            "{found:?}"
        );
    }

    #[test]
    fn empty_messages_are_reported() {
        let found =
            kinds(r#"<pattern><rule context="a"><assert test="b">   </assert></rule></pattern>"#);
        assert_eq!(found, vec![LintKind::EmptyMessage]);
    }

    #[test]
    fn a_message_made_only_of_value_of_is_not_empty() {
        let found = kinds(
            r#"<pattern><rule context="a">
                 <assert test="b"><value-of select="@x"/></assert>
               </rule></pattern>"#,
        );
        assert!(!found.contains(&LintKind::EmptyMessage), "{found:?}");
    }

    #[test]
    fn constant_tests_are_reported() {
        let found = kinds(
            r#"<pattern><rule context="a"><assert test="true()">m</assert></rule></pattern>"#,
        );
        assert_eq!(found, vec![LintKind::ConstantTest]);

        let found = kinds(
            r#"<pattern><rule context="a"><assert test="false()">m</assert></rule></pattern>"#,
        );
        assert_eq!(found, vec![LintKind::ConstantTest]);
    }

    #[test]
    fn unreferenced_diagnostics_are_reported() {
        let found = kinds(
            r#"<pattern><rule context="a"><assert test="b">m</assert></rule></pattern>
               <diagnostics><diagnostic id="unused">text</diagnostic></diagnostics>"#,
        );
        assert_eq!(found, vec![LintKind::UnreferencedDiagnostic]);
    }

    #[test]
    fn referenced_diagnostics_are_not_reported() {
        let found = kinds(
            r#"<pattern><rule context="a">
                 <assert test="b" diagnostics="used">m</assert>
               </rule></pattern>
               <diagnostics><diagnostic id="used">text</diagnostic></diagnostics>"#,
        );
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn patterns_no_phase_activates_are_reported() {
        let found = kinds(
            r#"<phase id="quick"><active pattern="one"/></phase>
               <pattern id="one"><rule context="a"><assert test="b">m</assert></rule></pattern>
               <pattern id="two"><rule context="c"><assert test="d">m</assert></rule></pattern>"#,
        );
        assert_eq!(found, vec![LintKind::PatternInNoPhase]);
    }

    #[test]
    fn phases_are_only_considered_when_the_schema_declares_them() {
        let found = kinds(
            r#"<pattern id="one"><rule context="a"><assert test="b">m</assert></rule></pattern>"#,
        );
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn a_rule_with_no_assertions_is_reported() {
        // It still claims its nodes, so a later rule in the pattern will not
        // see them — which makes an empty rule worse than useless.
        let found = kinds(r#"<pattern><rule context="a"/></pattern>"#);
        assert_eq!(found, vec![LintKind::RuleWithNoAssertions]);
    }

    #[test]
    fn a_pattern_with_no_rules_is_reported() {
        let found = kinds(r#"<pattern id="empty"/>"#);
        assert_eq!(found, vec![LintKind::PatternWithNoRules]);
    }

    #[test]
    fn two_assertions_testing_the_same_thing_are_reported() {
        let found = kinds(
            r#"<pattern><rule context="a">
                 <assert test="b">one</assert>
                 <assert test="b">two</assert>
               </rule></pattern>"#,
        );
        assert_eq!(found, vec![LintKind::DuplicateAssertionTest]);
    }

    #[test]
    fn different_tests_in_one_rule_are_not_reported() {
        let found = kinds(
            r#"<pattern><rule context="a">
                 <assert test="b">one</assert>
                 <assert test="c">two</assert>
               </rule></pattern>"#,
        );
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn the_same_test_in_different_rules_is_not_reported() {
        // Two rules may legitimately check the same thing about different
        // contexts.
        let found = kinds(
            r#"<pattern>
                 <rule context="a"><assert test="@id">m</assert></rule>
                 <rule context="b"><assert test="@id">m</assert></rule>
               </pattern>"#,
        );
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn a_phase_that_activates_nothing_is_reported() {
        let found = kinds(
            r#"<phase id="empty"/>
               <pattern id="p"><rule context="a"><assert test="b">m</assert></rule></pattern>"#,
        );
        // The pattern is in no phase either, which is its own lint.
        assert!(found.contains(&LintKind::PhaseWithNoPatterns), "{found:?}");
    }

    #[test]
    fn a_variable_nothing_mentions_is_reported() {
        let found = kinds(
            r#"<let name="unused" value="1"/>
               <pattern><rule context="a"><assert test="b">m</assert></rule></pattern>"#,
        );
        assert_eq!(found, vec![LintKind::UnreferencedVariable]);
    }

    #[test]
    fn a_variable_that_is_used_is_not_reported() {
        for body in [
            // Schema scope, used in a test.
            r#"<let name="v" value="1"/>
               <pattern><rule context="a"><assert test="$v">m</assert></rule></pattern>"#,
            // Rule scope, used in a message.
            r#"<pattern><rule context="a">
                 <let name="v" value="1"/>
                 <assert test="b"><value-of select="$v"/></assert>
               </rule></pattern>"#,
            // Used only inside a predicate.
            r#"<let name="v" value="1"/>
               <pattern><rule context="a"><assert test="b[c = $v]">m</assert></rule></pattern>"#,
            // Used only by another `let`.
            r#"<let name="v" value="1"/>
               <let name="w" value="$v + 1"/>
               <pattern><rule context="a"><assert test="$w">m</assert></rule></pattern>"#,
        ] {
            let found = kinds(body);
            assert!(
                !found.contains(&LintKind::UnreferencedVariable),
                "{body} -> {found:?}"
            );
        }
    }

    #[test]
    fn every_lint_carries_a_location_and_help() {
        let lints = lints_of(
            r#"<pattern>
                 <rule context="*"><assert test="true()">   </assert></rule>
                 <rule context="a"><assert test="b">m</assert></rule>
               </pattern>"#,
        );
        assert!(!lints.is_empty());
        for lint in &lints {
            assert!(!lint.location.is_empty(), "{lint:?}");
            assert!(lint.help.is_some(), "{lint:?}");
            assert!(!lint.kind.as_str().is_empty());
        }
    }

    #[test]
    fn lint_kind_identifiers_and_display_are_stable() {
        let kinds = [
            LintKind::VariableShadowsAnOuterScope,
            LintKind::FollowingFromAnAttribute,
            LintKind::CollidingAttributeContexts,
            LintKind::SpaceBetweenInlineElements,
            LintKind::ContextSelectsANonElementKind,
            LintKind::FlagOrRoleOnTheRule,
            LintKind::SubjectMovesTheLocation,
            LintKind::UnreachableRule,
            LintKind::DuplicateRuleContext,
            LintKind::UnprefixedNameInNamespacedSchema,
            LintKind::UnreferencedDiagnostic,
            LintKind::UnreferencedProperty,
            LintKind::EmptyMessage,
            LintKind::ConstantTest,
            LintKind::PatternInNoPhase,
            LintKind::UnreferencedKey,
            LintKind::UnreferencedVariable,
            LintKind::RuleWithNoAssertions,
            LintKind::PatternWithNoRules,
            LintKind::DuplicateAssertionTest,
            LintKind::PhaseWithNoPatterns,
        ];
        for kind in kinds {
            assert!(!kind.as_str().is_empty());
        }
        let lint = Lint::new(LintKind::ConstantTest, "pattern[1]", "fixed", "change it");
        assert_eq!(lint.to_string(), "pattern[1]: fixed");
    }

    #[test]
    fn unreferenced_keys_properties_and_every_variable_scope_are_reported() {
        let found = lints_of(
            r#"<let name="schema-unused" value="1"/>
               <phase id="p"><let name="phase-unused" value="1"/><active pattern="used"/></phase>
               <key name="unused-key" match="a" use="@id"/>
               <pattern id="used"><let name="pattern-unused" value="1"/><rule context="a">
                 <let name="rule-unused" value="1"/><assert test="b" properties="used-property">m</assert>
               </rule></pattern>
               <properties>
                 <property id="unused-property">p</property>
                 <property id="used-property">p</property>
               </properties>"#,
        );
        assert!(found
            .iter()
            .any(|lint| lint.kind == LintKind::UnreferencedKey));
        assert!(found
            .iter()
            .any(|lint| lint.kind == LintKind::UnreferencedProperty));
        let variables: Vec<&Lint> = found
            .iter()
            .filter(|lint| lint.kind == LintKind::UnreferencedVariable)
            .collect();
        assert_eq!(variables.len(), 4, "{found:?}");
        assert!(variables
            .iter()
            .any(|lint| lint.location.contains("phase[@id='p']")));
        assert!(variables
            .iter()
            .any(|lint| lint.location.contains("pattern[@id='used']")));
        assert!(variables
            .iter()
            .any(|lint| lint.location.contains("rule[1]")));
    }

    #[test]
    fn an_unnamed_pattern_cannot_be_activated_by_a_phase() {
        let found = kinds(
            r#"<phase id="p"/>
               <pattern><rule context="a"><assert test="b">m</assert></rule></pattern>"#,
        );
        assert!(found.contains(&LintKind::PatternInNoPhase), "{found:?}");
    }

    #[test]
    fn numeric_and_string_literals_are_constant_tests() {
        for test in ["1", "'fixed'"] {
            let found = kinds(&format!(
                r#"<pattern><rule context="a"><assert test="{test}">m</assert></rule></pattern>"#
            ));
            assert!(found.contains(&LintKind::ConstantTest), "{test}: {found:?}");
        }
    }

    #[test]
    fn expression_walkers_reach_every_nested_xpath_shape() {
        let expressions = [
            "-key('k', 'x')",
            "key('k', 'x') + 1",
            "key('k', 'x') instance of node()*",
            "(1, key('k', 'x'))",
            "1 to count(key('k', 'x'))",
            "for $x in key('k', 'x') return $x",
            "let $x := key('k', 'x') return $x",
            "some $x in key('k', 'x') satisfies true()",
            "if (key('k', 'x')) then 1 else 0",
            "function($x) { key('k', $x) }",
            "(function($x) { $x }) (key('k', 'x'))",
            "key('k', 'x') => count()",
            "(key('k', 'x'))[true()]/a[key('k', 'x')]",
        ];
        for source in expressions {
            let expression = crate::xpath::parse(source).expect("expression should parse");
            assert!(looks_up_key(&expression, "k"), "{source}");
        }

        for source in [
            "-$v",
            "$v + 1",
            "$v instance of xs:integer",
            "(1, $v)",
            "1 to $v",
            "for $x in $v return $x",
            "let $x := $v return $x",
            "some $x in $v satisfies true()",
            "if ($v) then 1 else 0",
            "function($x) { $v }",
            "(function($x) { $x }) ($v)",
            "$v => string()",
            "($v)[true()]/a[$v]",
        ] {
            let expression = crate::xpath::parse(source).expect("expression should parse");
            assert!(references_variable(&expression, "v"), "{source}");
        }

        for source in [
            "-a",
            "1 + a",
            "a instance of node()*",
            "(1, a)",
            "1 to count(a)",
            "for $x in a return $x",
            "let $x := a return $x",
            "some $x in a satisfies true()",
            "if (a) then 1 else 0",
            "function($x) { a }",
            "(function($x) { $x }) (a)",
            "a => count()",
            "(a)[b]/c[d]",
        ] {
            let expression = crate::xpath::parse(source).expect("expression should parse");
            assert!(
                first_unprefixed_element_name(&expression).is_some(),
                "{source}"
            );
        }
    }

    #[test]
    fn defensive_expression_walkers_cover_false_and_late_branches() {
        let computed_key = crate::xpath::parse("key(concat('k', ''), 'x')").unwrap();
        assert!(looks_up_key(&computed_key, "anything"));
        let nested_key = crate::xpath::parse("key('outer', key('inner', @id))").unwrap();
        assert!(looks_up_key(&nested_key, "inner"));
        let key_ref = crate::xpath::parse("key#2").unwrap();
        assert!(looks_up_key(&key_ref, "any"));
        let no_argument_key = Expr::Function {
            name: "key".into(),
            args: Vec::new(),
        };
        assert!(!looks_up_key(&no_argument_key, "k"));

        let late_key = crate::xpath::parse("if (false()) then 0 else key('k', 'x')").unwrap();
        assert!(looks_up_key(&late_key, "k"));
        let late_variable = crate::xpath::parse("if (false()) then 0 else $v").unwrap();
        assert!(references_variable(&late_variable, "v"));
        for source in [
            "1 + count(key('k', 'x'))",
            "for $x in 1 return key('k', 'x')",
            "let $x := 1 return key('k', 'x')",
            "some $x in 1 satisfies key('k', 'x')",
            "(1)[key('k', 'x')]/a",
            "(1)[false()]/a[key('k', 'x')]",
        ] {
            assert!(looks_up_key(&crate::xpath::parse(source).unwrap(), "k"));
        }
        for source in [
            "1 + $v",
            "1 to $v",
            "for $x in 1 return $v",
            "let $x := 1 return $v",
            "some $x in 1 satisfies $v",
            "(1)[$v]/a",
            "(1)[false()]/a[$v]",
        ] {
            assert!(references_variable(
                &crate::xpath::parse(source).unwrap(),
                "v"
            ));
        }
        let predicate_name = crate::xpath::parse("(1)[a]/b").unwrap();
        assert_eq!(
            first_unprefixed_element_name(&predicate_name).as_deref(),
            Some("a")
        );

        assert!(is_message_empty(&[Content::Dir {
            value: None,
            content: vec![Content::Text("  ".into())],
        }]));

        let literal = Expr::Literal("x".into());
        let mut paths = Vec::new();
        context_paths(&literal, &mut paths);
        assert!(paths.is_empty());

        let schema = Schema::from_str(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern>
                   <rule context="a | b"><assert test="true()">m</assert></rule>
                   <rule context="/"><assert test="true()">m</assert></rule>
                 </pattern>
               </schema>"#,
        )
        .unwrap();
        let _ = schema.portability();
        assert!(constant_test(&schema, "not compiled").is_none());
    }

    #[test]
    fn portability_audit_reaches_every_rule_level_check() {
        let schema = Schema::from_str(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <ns prefix="p" uri="urn:p"/>
                 <pattern>
                   <rule context="text()"><assert test="true()">m</assert></rule>
                   <rule context="comment()"><assert test="true()">m</assert></rule>
                   <rule context="processing-instruction()"><assert test="true()">m</assert></rule>
                   <rule context="element"><assert test="child">m</assert></rule>
                   <rule context="@*"><assert test="true()">m</assert></rule>
                 </pattern>
                 <pattern>
                   <rule context="@x" flag="warning">
                     <let name="content">text</let>
                     <let name="next" value="@x/following::*"/>
                     <assert test="true()"><emph>a</emph> <span>b</span></assert>
                   </rule>
                   <rule context="@p:x"><assert test="true()">m</assert></rule>
                 </pattern>
               </schema>"#,
        )
        .unwrap();
        let kinds: Vec<LintKind> = schema
            .portability()
            .into_iter()
            .map(|lint| lint.kind)
            .collect();
        for expected in [
            LintKind::ContextSelectsANonElementKind,
            LintKind::FlagOrRoleOnTheRule,
            LintKind::FollowingFromAnAttribute,
            LintKind::SpaceBetweenInlineElements,
            LintKind::CollidingAttributeContexts,
        ] {
            assert!(kinds.contains(&expected), "{expected:?}: {kinds:?}");
        }
    }

    #[test]
    fn lint_walkers_cover_nonmatching_path_and_reference_shapes() {
        let schema = Schema::from_str(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern>
                   <rule context="/a"><assert test="b">m</assert></rule>
                   <rule context="a"><assert test="b">m</assert></rule>
                 </pattern>
                 <properties><property id="used">p</property></properties>
               </schema>"#,
        )
        .unwrap();
        assert!(!schema.subsumes("(", "a"));
        assert!(!schema.subsumes("/a", "a"));
        assert_eq!(
            first_unprefixed_element_name(&crate::xpath::parse("(1)[true()]/a").unwrap())
                .as_deref(),
            Some("a")
        );
        assert_eq!(
            first_unprefixed_element_name(&crate::xpath::parse("@x[a]").unwrap()).as_deref(),
            Some("a")
        );
        assert!(references_variable(
            &crate::xpath::parse("(1)[$v]/a").unwrap(),
            "v"
        ));
    }

    #[test]
    fn following_from_an_attribute_tracks_xpath_two_and_three_expression_steps() {
        for source in [
            "item/(@x)/following::a",
            "(item ! @x)/following::a",
            "(@x ! . ! .)/following::a",
            "(@x intersect @*)/following::a",
            "(@x intersect @* intersect @y)/following::a",
            "(@* except @y)/following::a",
            "(@* except @y except @z)/following::a",
            "(a, @x)/following::a",
            "(if (true()) then @x else a)/following::a",
            "(if (true()) then a else @x)/following::a",
            "(@x treat as attribute())/following::a",
        ] {
            let expr = crate::xpath::parse(source).unwrap();
            assert!(following_from_an_attribute(&expr, false), "{source}");
        }
        for source in [
            "item/(a)/following::a",
            "(a intersect @*)/following::a",
            "(1 + 2 + 3)/following::a",
            "(a, b)/following::a",
            "(if (true()) then a else b)/following::a",
        ] {
            let expr = crate::xpath::parse(source).unwrap();
            assert!(!following_from_an_attribute(&expr, false), "{source}");
        }
    }
}
