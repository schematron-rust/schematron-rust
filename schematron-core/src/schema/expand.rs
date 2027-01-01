//! Pass 4 of schema compilation: expanding abstractions.
//!
//! Two independent expansions, in this order: abstract rules, then abstract
//! patterns. Both happen on the model while expressions are still source
//! text, because abstract-pattern parameter substitution is textual — that is
//! how the standard defines it, and it is why `$parent` can stand for an
//! element name rather than only for a value.

use std::collections::{HashMap, HashSet};

use super::compile::pattern_location;
use super::model::{Assertion, Content, Let, LetValue, Pattern, Rule, RuleChild, SchemaModel};
use crate::error::{Error, Result};

/// The maximum depth of `extends` chains, as a runaway guard.
const MAX_EXTENDS_DEPTH: usize = 64;

/// How many rules, assertions, variables, annotation fragments and `extends`
/// elements a whole schema may copy out of its abstract rules and patterns.
///
/// Bounding depth alone does not stop a DAG of abstract rules whose repeated
/// `<extends rule="..."/>` references multiply exponentially, and a bound on
/// each rule alone does not stop many rules from each reaching it. What the
/// author wrote out in full is not counted.
const MAX_EXPANDED_ITEMS: usize = 100_000;

/// How many bytes of text those copies may hold. One long message can be copied
/// many times within the limit on items.
const MAX_EXPANDED_BYTES: usize = 16 * 1024 * 1024;

/// How many bytes the expressions may hold that parameters were substituted in.
///
/// Lower than [`MAX_EXPANDED_BYTES`], because a parsed expression can take 100
/// times the memory of its text. Expressions without a parameter are left out:
/// their copies are the same, and are parsed once.
const MAX_SUBSTITUTED_BYTES: usize = 4 * 1024 * 1024;

/// What a schema has copied out of its abstract rules and patterns so far.
#[derive(Debug, Default)]
struct Budget {
    items: usize,
    bytes: usize,
    substituted: usize,
}

impl Budget {
    /// Counts `bytes` about to go into an expression that has parameters, and
    /// says whether they fit.
    fn take_substituted(&mut self, bytes: usize) -> bool {
        self.substituted = self.substituted.saturating_add(bytes);
        self.substituted <= MAX_SUBSTITUTED_BYTES
    }

    /// Counts `bytes` of text about to be copied, and says whether they fit.
    fn take(&mut self, bytes: usize) -> bool {
        self.bytes = self.bytes.saturating_add(bytes);
        self.bytes <= MAX_EXPANDED_BYTES
    }

    /// Accounts for a copy of `rules` and `lets`, before it is made.
    fn take_copy(&mut self, rules: &[Rule], lets: &[Let]) {
        let items = rules.iter().fold(lets.len(), |total, rule| {
            total
                .saturating_add(1)
                .saturating_add(rule.body.len())
                .saturating_add(rule.lets.len())
                .saturating_add(rule.paragraphs.len())
        });
        self.items = self.items.saturating_add(items);
        for rule in rules {
            for paragraph in &rule.paragraphs {
                self.take_annotation(&paragraph.content);
            }
        }
        self.take(total(rules.iter().map(rule_bytes)).saturating_add(lets_bytes(lets)));
    }

    // Empty markup still allocates one fragment per copy.
    fn take_annotation(&mut self, content: &[Content]) {
        self.items = self.items.saturating_add(content.len());
        for fragment in content {
            match fragment {
                Content::Emph(inner)
                | Content::Dir { content: inner, .. }
                | Content::Span { content: inner, .. } => self.take_annotation(inner),
                _ => {}
            }
        }
    }

    /// An error once either limit is passed.
    fn check(&self, element: &str, id: Option<&String>) -> Result<()> {
        let limit = if self.items > MAX_EXPANDED_ITEMS {
            format!("{MAX_EXPANDED_ITEMS} items")
        } else if self.bytes > MAX_EXPANDED_BYTES {
            format!("{MAX_EXPANDED_BYTES} bytes of text")
        } else if self.substituted > MAX_SUBSTITUTED_BYTES {
            format!("{MAX_SUBSTITUTED_BYTES} bytes in expressions with a parameter")
        } else {
            return Ok(());
        };
        Err(Error::schema(
            element,
            id.cloned(),
            format!(
                "expanding the schema's abstract rules and patterns exceeds the limit of {limit}"
            ),
        ))
    }
}

fn total(sizes: impl Iterator<Item = usize>) -> usize {
    sizes.fold(0, usize::saturating_add)
}

/// The bytes of text in those of `texts` that are present.
fn bytes_of(texts: &[&Option<String>]) -> usize {
    total(texts.iter().copied().flatten().map(String::len))
}

fn rule_bytes(rule: &Rule) -> usize {
    let body = rule.body.iter().map(|child| match child {
        RuleChild::Assertion(assertion) => assertion_bytes(assertion),
        RuleChild::Extends(target) => target.len(),
    });
    let paragraphs = rule
        .paragraphs
        .iter()
        .map(|p| bytes_of(&[&p.id, &p.class, &p.icon]).saturating_add(content_bytes(&p.content)));
    let own = [
        &rule.context,
        &rule.id,
        &rule.flag,
        &rule.role,
        &rule.subject,
    ];
    let rest = [bytes_of(&own), lets_bytes(&rule.lets)];
    total(body.chain(paragraphs).chain(rest))
}

fn assertion_bytes(assertion: &Assertion) -> usize {
    let own = [
        &assertion.id,
        &assertion.flag,
        &assertion.role,
        &assertion.subject,
        &assertion.see,
        &assertion.icon,
        &assertion.fpi,
    ];
    let references = assertion.diagnostics.iter().chain(&assertion.properties);
    let rest = [
        assertion.test.len(),
        bytes_of(&own),
        content_bytes(&assertion.content),
    ];
    total(references.map(String::len).chain(rest))
}

fn lets_bytes(lets: &[Let]) -> usize {
    total(lets.iter().map(|binding| {
        let value = match &binding.value {
            LetValue::Expression(expression) => expression.len(),
            LetValue::Content(content) => content_bytes(content),
        };
        value.saturating_add(binding.name.len())
    }))
}

fn content_bytes(content: &[Content]) -> usize {
    total(content.iter().map(|fragment| match fragment {
        Content::Text(text) => text.len(),
        Content::ValueOf { select } => select.len(),
        Content::Name { path } => bytes_of(&[path]),
        Content::Emph(inner) => content_bytes(inner),
        Content::Span {
            class: own,
            content,
        }
        | Content::Dir {
            value: own,
            content,
        } => bytes_of(&[own]).saturating_add(content_bytes(content)),
    }))
}

/// For each rule that binds variables ahead of an `extends`, how many of its
/// own `let`s come before each `extends`. Keyed by the positions of the pattern
/// and of the rule in it, both as written.
pub(crate) type LetOrder = HashMap<(usize, usize), Vec<usize>>;

/// An abstract rule, with the location of the pattern it is written in.
pub(crate) type LocatedRule = (String, Rule);

/// What expansion removed from the model and the linter still asks about.
#[derive(Debug, Clone, Default)]
pub(crate) struct Expansion {
    /// The ids of the abstract patterns that no `is-a` names.
    pub(crate) unused_patterns: Vec<String>,
    /// The positions, in the expanded model, of the patterns left without a
    /// rule because they only hold abstract rules that other patterns extend.
    pub(crate) rule_libraries: Vec<usize>,
    /// The abstract rules that no rule extends.
    pub(crate) unused_rules: Vec<LocatedRule>,
}

/// Expands abstract rules and abstract patterns, leaving only runnable ones.
pub(crate) fn expand(model: &mut SchemaModel, order: &LetOrder) -> Result<Expansion> {
    // Checked on the source model: collecting into a map below would keep
    // only the last declaration and silently drop the others' checks.
    unique_abstract_ids(
        "pattern",
        model
            .patterns
            .iter()
            .filter(|pattern| pattern.is_abstract)
            .filter_map(|pattern| pattern.id.as_deref()),
    )?;
    for pattern in &model.patterns {
        unique_abstract_ids(
            "rule",
            pattern
                .rules
                .iter()
                .filter(|rule| rule.is_abstract)
                .filter_map(|rule| rule.id.as_deref()),
        )?;
    }
    let mut budget = Budget::default();
    let (extended_elsewhere, unused_rules) = expand_rules(model, order, &mut budget)?;
    let rule_libraries = model
        .patterns
        .iter()
        .enumerate()
        .filter(|(_, pattern)| !pattern.is_abstract)
        .enumerate()
        .filter(|(_, (index, pattern))| {
            pattern.rules.is_empty() && extended_elsewhere.contains(index)
        })
        .map(|(position, _)| position)
        .collect();
    let unused_patterns = expand_patterns(model, &extended_elsewhere, &mut budget)?;
    if model.patterns.is_empty() {
        return Err(Error::schema(
            "schema",
            None,
            "every <pattern> in this schema is abstract, so it would check nothing; \
             add a <pattern is-a=\"...\"> that uses one",
        ));
    }
    Ok(Expansion {
        unused_patterns,
        rule_libraries,
        unused_rules,
    })
}

/// Refuses two abstract declarations that a reference could not tell apart.
fn unique_abstract_ids<'a>(element: &str, ids: impl Iterator<Item = &'a str>) -> Result<()> {
    let mut seen = std::collections::HashSet::new();
    for id in ids {
        if !seen.insert(id) {
            return Err(Error::schema(
                element,
                Some(id.to_string()),
                format!("the abstract {element} @id={id:?} is declared more than once"),
            ));
        }
    }
    Ok(())
}

/// The abstract rules of a schema, by the pattern each is written in.
struct AbstractRules {
    by_pattern: Vec<HashMap<String, (Rule, Vec<usize>)>>,
    /// The one pattern that declares each id, or `None` where several do.
    declared_in: HashMap<String, Option<usize>>,
}

impl AbstractRules {
    /// Takes the abstract rules out of the model. They exist only to be
    /// spliced, and never fire.
    ///
    /// The second value holds, for each rule left in the model, its entry in
    /// `order`: removing the abstract ones moves the others.
    fn take_from(model: &mut SchemaModel, order: &LetOrder) -> (Self, Vec<Vec<Vec<usize>>>) {
        let mut declared_in = HashMap::new();
        let mut by_pattern = Vec::with_capacity(model.patterns.len());
        let mut concrete_order = Vec::with_capacity(model.patterns.len());
        for (index, pattern) in model.patterns.iter_mut().enumerate() {
            let (abstracts, concrete): (Vec<_>, Vec<_>) = std::mem::take(&mut pattern.rules)
                .into_iter()
                .enumerate()
                .map(|(position, rule)| {
                    let before = order.get(&(index, position)).cloned().unwrap_or_default();
                    (rule, before)
                })
                .partition(|(rule, _)| rule.is_abstract);
            let (concrete, before): (Vec<Rule>, Vec<Vec<usize>>) = concrete.into_iter().unzip();
            pattern.rules = concrete;
            concrete_order.push(before);
            let abstracts: HashMap<String, (Rule, Vec<usize>)> = abstracts
                .into_iter()
                .filter_map(|(rule, before)| rule.id.clone().map(|id| (id, (rule, before))))
                .collect();
            for id in abstracts.keys() {
                declared_in
                    .entry(id.clone())
                    .and_modify(|owner| *owner = None)
                    .or_insert(Some(index));
            }
            by_pattern.push(abstracts);
        }
        let abstracts = Self {
            by_pattern,
            declared_in,
        };
        (abstracts, concrete_order)
    }

    /// The rules that nothing extended, in a fixed order, each with the location
    /// of its pattern. Those in an abstract pattern are left out: their
    /// expressions are incomplete until its parameters are substituted.
    fn unused(self, patterns: &[Pattern], extended: &HashSet<(usize, String)>) -> Vec<LocatedRule> {
        let mut unused = Vec::new();
        for (index, (rules, pattern)) in self.by_pattern.into_iter().zip(patterns).enumerate() {
            if pattern.is_abstract {
                continue;
            }
            let location = pattern_location(pattern, index);
            let first = unused.len();
            unused.extend(
                rules
                    .into_iter()
                    .filter(|(id, _)| !extended.contains(&(index, id.clone())))
                    .map(|(_, (rule, _))| (location.clone(), rule)),
            );
            unused[first..].sort_by(|(_, a), (_, b)| a.id.cmp(&b.id));
        }
        unused
    }

    /// The rule that `target` names in an `extends` written in pattern
    /// `from`, and the pattern that holds it: a rule of the same pattern, or
    /// else the only one in the schema.
    fn find(
        &self,
        target: &str,
        from: usize,
        extending: Option<&String>,
    ) -> Result<(usize, &(Rule, Vec<usize>))> {
        let owner = if self.by_pattern[from].contains_key(target) {
            Some(from)
        } else {
            let declared = self.declared_in.get(target).ok_or_else(|| {
                Error::schema(
                    "extends",
                    extending.cloned(),
                    format!("no abstract rule with @id={target:?} in this schema"),
                )
            })?;
            *declared
        };
        owner
            .map(|owner| (owner, &self.by_pattern[owner][target]))
            .ok_or_else(|| {
                Error::schema(
                    "extends",
                    extending.cloned(),
                    format!(
                        "several patterns declare an abstract rule with @id={target:?}, and \
                         this pattern is not one of them; give each rule its own @id"
                    ),
                )
            })
    }
}

/// The state of splicing abstract rules into the rules that extend them.
struct Splicing<'a> {
    /// The abstract rules being spliced, outermost first, for finding a cycle.
    /// An id alone does not identify one: two patterns may use the same id.
    chain: Vec<(usize, String)>,
    budget: &'a mut Budget,
    /// The patterns whose abstract rules were extended from another pattern.
    extended_elsewhere: HashSet<usize>,
    /// Every abstract rule that was extended.
    extended: HashSet<(usize, String)>,
    attached: Attached<'a>,
}

/// Splices each `<extends rule="ID"/>` into the rule that references it, and
/// returns the patterns whose abstract rules another pattern used, and the
/// abstract rules that nothing used.
///
/// The splice happens at the position of the `extends` element, so report
/// order matches document order in the schema.
fn expand_rules(
    model: &mut SchemaModel,
    order: &LetOrder,
    budget: &mut Budget,
) -> Result<(HashSet<usize>, Vec<LocatedRule>)> {
    let (abstracts, concrete_order) = AbstractRules::take_from(model, order);
    let mut splicing = Splicing {
        chain: Vec::new(),
        budget,
        extended_elsewhere: HashSet::new(),
        extended: HashSet::new(),
        attached: Attached {
            diagnostics: model
                .diagnostics
                .iter()
                .map(|diagnostic| (diagnostic.id.as_str(), diagnostic.content.as_slice()))
                .collect(),
            properties: model
                .properties
                .iter()
                .map(|property| (property.id.as_str(), property.content.as_slice()))
                .collect(),
        },
    };
    for (index, pattern) in model.patterns.iter_mut().enumerate() {
        let location = pattern_location(pattern, index);
        for (rule, before) in pattern.rules.iter_mut().zip(&concrete_order[index]) {
            let (lets, assertions) = splice_parts(rule, before, index, &abstracts, &mut splicing)?;
            refuse_rebinding(&lets, rule, &location)?;
            rule.lets = lets;
            rule.body = assertions.into_iter().map(RuleChild::Assertion).collect();
        }
    }
    let unused = abstracts.unused(&model.patterns, &splicing.extended);
    Ok((splicing.extended_elsewhere, unused))
}

/// Refuses one variable name bound twice in an expanded rule.
///
/// Every `let` of a rule, inherited or not, is bound before its first
/// assertion, so the later binding would replace the earlier one under the
/// assertions written against it, and they would check the wrong value.
fn refuse_rebinding(lets: &[Let], rule: &Rule, pattern_location: &str) -> Result<()> {
    let mut seen = HashSet::new();
    let Some(binding) = lets
        .iter()
        .find(|binding| !seen.insert(binding.name.as_str()))
    else {
        return Ok(());
    };
    let context = rule.context.as_deref().unwrap_or_default();
    Err(Error::schema(
        "let",
        Some(format!("{pattern_location}/rule[@context='{context}']")),
        format!(
            "${} is bound twice in this rule, counting the rules it extends; \
             give one of the variables another name",
            binding.name
        ),
    ))
}

/// Refuses an assertion that reads a name which an `extends` below it binds.
///
/// ISO binds the `let`s of an extended rule where its `extends` is, so above
/// it the name means an outer variable. Every `let` is bound before the first
/// assertion here, which would give it the extended rule's value. A name already
/// bound in the rule is left to [`refuse_rebinding`].
fn refuse_early_reading(
    inherited: &[Let],
    bound: &[Let],
    mentioned: &HashSet<String>,
    rule: Option<&String>,
) -> Result<()> {
    let Some(binding) = inherited
        .iter()
        .find(|binding| mentioned.contains(&binding.name))
        .filter(|binding| bound.iter().all(|earlier| earlier.name != binding.name))
    else {
        return Ok(());
    };
    Err(Error::schema(
        "extends",
        rule.cloned(),
        format!(
            "${} is read above the `extends` that binds it; move the `extends` \
             above that assertion, or give one of the variables another name",
            binding.name
        ),
    ))
}

/// The content of every diagnostic and property, by the id that attaches it to
/// an assertion.
struct Attached<'a> {
    diagnostics: HashMap<&'a str, &'a [Content]>,
    properties: HashMap<&'a str, &'a [Content]>,
}

/// Adds the names of the variables that `assertion` reads to `names`, its
/// diagnostics and properties included. `seen` keeps each of those to one scan.
fn mention_variables(
    assertion: &Assertion,
    attached: &Attached<'_>,
    seen: &mut HashSet<*const Content>,
    names: &mut HashSet<String>,
) {
    scan_variables(&assertion.test, names);
    if let Some(subject) = &assertion.subject {
        scan_variables(subject, names);
    }
    mention_in_content(&assertion.content, names);
    let diagnostics = assertion
        .diagnostics
        .iter()
        .filter_map(|id| attached.diagnostics.get(id.as_str()));
    let properties = assertion
        .properties
        .iter()
        .filter_map(|id| attached.properties.get(id.as_str()));
    for content in diagnostics.chain(properties) {
        if seen.insert(content.as_ptr()) {
            mention_in_content(content, names);
        }
    }
}

fn mention_in_content(content: &[Content], names: &mut HashSet<String>) {
    for fragment in content {
        match fragment {
            Content::Text(_) | Content::Name { path: None } => {}
            Content::ValueOf { select } => scan_variables(select, names),
            Content::Name { path: Some(path) } => scan_variables(path, names),
            Content::Emph(inner)
            | Content::Span { content: inner, .. }
            | Content::Dir { content: inner, .. } => mention_in_content(inner, names),
        }
    }
}

/// Adds each `$name` of `expression` outside its string literals to `names`.
fn scan_variables(expression: &str, names: &mut HashSet<String>) {
    let mut quote = None;
    for (index, character) in expression.char_indices() {
        match (quote, character) {
            (None, '\'' | '"') => quote = Some(character),
            (Some(open), _) if open == character => quote = None,
            (None, '$') => {
                let rest = &expression[index + 1..];
                let name = &rest[..scan_qname(rest)];
                names.insert(name.to_string());
            }
            _ => {}
        }
    }
}

/// Recursively expands the body of `rule`, which is written in pattern
/// `written_in`, into concrete `(lets, assertions)`. The variables are in
/// body order: those of an extended rule where its `extends` is, which
/// `lets_before` says among the rule's own.
fn splice_parts(
    rule: &mut Rule,
    lets_before: &[usize],
    written_in: usize,
    abstracts: &AbstractRules,
    splicing: &mut Splicing<'_>,
) -> Result<(Vec<Let>, Vec<Assertion>)> {
    if splicing.chain.len() > MAX_EXTENDS_DEPTH {
        return Err(Error::schema(
            "extends",
            rule.id.clone(),
            format!("extends chains nested deeper than the limit of {MAX_EXTENDS_DEPTH}"),
        ));
    }

    let mut assertions = Vec::with_capacity(rule.body.len());
    let mut lets = Vec::new();
    let mut own = std::mem::take(&mut rule.lets).into_iter();
    let mut moved = 0;
    let mut extensions = 0;
    // The variables that the assertions above the current `extends` mention,
    // collected from the first `read` of them.
    let mut mentioned = HashSet::new();
    let mut scanned = HashSet::new();
    let mut read = 0;

    for child in std::mem::take(&mut rule.body) {
        match child {
            RuleChild::Assertion(assertion) => {
                assertions.push(assertion);
            }
            RuleChild::Extends(target) => {
                // No entry means that no `let` comes before any `extends`.
                let before = lets_before.get(extensions).copied().unwrap_or(0);
                extensions += 1;
                lets.extend(own.by_ref().take(before.saturating_sub(moved)));
                moved = moved.max(before);

                let (owner, (base, base_before)) =
                    abstracts.find(&target, written_in, rule.id.as_ref())?;
                let link = (owner, target);
                if splicing.chain.contains(&link) {
                    let mut ids: Vec<&str> =
                        splicing.chain.iter().map(|(_, id)| id.as_str()).collect();
                    ids.push(&link.1);
                    return Err(Error::schema(
                        "extends",
                        rule.id.clone(),
                        format!("extends cycle: {}", ids.join(" -> ")),
                    ));
                }
                splicing.extended.insert(link.clone());
                if owner != written_in {
                    splicing.extended_elsewhere.insert(owner);
                }
                splicing.budget.take_copy(std::slice::from_ref(base), &[]);
                splicing.budget.check("extends", rule.id.as_ref())?;
                let mut base = base.clone();

                splicing.chain.push(link);
                let (base_lets, base_assertions) =
                    splice_parts(&mut base, base_before, owner, abstracts, splicing)?;
                splicing.chain.pop();

                if !base_lets.is_empty() {
                    for assertion in &assertions[read..] {
                        mention_variables(
                            assertion,
                            &splicing.attached,
                            &mut scanned,
                            &mut mentioned,
                        );
                    }
                    read = assertions.len();
                    refuse_early_reading(&base_lets, &lets, &mentioned, rule.id.as_ref())?;
                }

                // Assertions spliced from an abstract rule inherit any
                // @flag/@role/@subject declared on that abstract rule when they
                // do not set their own.
                lets.extend(base_lets);
                for mut assertion in base_assertions {
                    for (own, inherited) in [
                        (&mut assertion.flag, &base.flag),
                        (&mut assertion.role, &base.role),
                        (&mut assertion.subject, &base.subject),
                    ] {
                        if own.is_none() && splicing.budget.take(bytes_of(&[inherited])) {
                            own.clone_from(inherited);
                        }
                    }
                    assertions.push(assertion);
                }
                splicing.budget.check("extends", rule.id.as_ref())?;
            }
        }
    }

    lets.extend(own);
    Ok((lets, assertions))
}

/// Replaces each `is-a` pattern with a copy of its abstract pattern's rules,
/// with `$param` placeholders substituted. Returns the ids of the abstract
/// patterns that nothing used, neither whole nor for one of their rules.
fn expand_patterns(
    model: &mut SchemaModel,
    extended_elsewhere: &HashSet<usize>,
    budget: &mut Budget,
) -> Result<Vec<String>> {
    let abstracts: HashMap<String, Pattern> = model
        .patterns
        .iter()
        .filter(|pattern| pattern.is_abstract)
        .filter_map(|pattern| pattern.id.clone().map(|id| (id, pattern.clone())))
        .collect();

    for index in 0..model.patterns.len() {
        let Some(target) = model.patterns[index].is_a.clone() else {
            continue;
        };
        let base = abstracts.get(&target).ok_or_else(|| {
            Error::schema(
                "pattern",
                model.patterns[index].id.clone(),
                format!("no abstract pattern with @id={target:?} to instantiate"),
            )
        })?;

        budget.take_copy(&base.rules, &base.lets);
        budget.take(bytes_of(&[&base.title, &base.documents]));
        budget.take_annotation(&base.title_content);
        budget.take(content_bytes(&base.title_content));
        budget.items = budget.items.saturating_add(base.paragraphs.len());
        for paragraph in &base.paragraphs {
            budget.take(bytes_of(&[
                &paragraph.id,
                &paragraph.class,
                &paragraph.icon,
            ]));
            budget.take_annotation(&paragraph.content);
            budget.take(content_bytes(&paragraph.content));
        }
        budget.check("pattern", model.patterns[index].id.as_ref())?;

        let parameters: HashMap<String, String> = model.patterns[index]
            .params
            .iter()
            .map(|param| (param.name.clone(), param.value.clone()))
            .collect();

        let instance = &mut model.patterns[index];
        instance.rules = base
            .rules
            .iter()
            .cloned()
            .map(|rule| substitute_rule(rule, &parameters, budget))
            .collect();
        let mut combined_lets: Vec<Let> = base
            .lets
            .iter()
            .cloned()
            .map(|binding| substitute_let(binding, &parameters, budget))
            .collect();
        combined_lets.extend(std::mem::take(&mut instance.lets));
        instance.lets = combined_lets;
        if instance.title.is_none() {
            instance.title.clone_from(&base.title);
            instance.title_content =
                substitute_content(base.title_content.clone(), &parameters, budget);
        }
        let mut paragraphs = base.paragraphs.clone();
        for paragraph in &mut paragraphs {
            paragraph.content =
                substitute_content(std::mem::take(&mut paragraph.content), &parameters, budget);
        }
        paragraphs.append(&mut instance.paragraphs);
        instance.paragraphs = paragraphs;
        if instance.documents.is_none() {
            instance.documents = base
                .documents
                .as_ref()
                .map(|d| substitute(d, &parameters, budget));
        }
        budget.check("pattern", instance.id.as_ref())?;
    }

    let used: HashSet<&str> = model
        .patterns
        .iter()
        .filter_map(|pattern| pattern.is_a.as_deref())
        .collect();
    let unused = model
        .patterns
        .iter()
        .enumerate()
        .filter(|(index, pattern)| pattern.is_abstract && !extended_elsewhere.contains(index))
        .filter_map(|(_, pattern)| pattern.id.clone())
        .filter(|id| !used.contains(id.as_str()))
        .collect();

    // Abstract patterns are templates; they never run.
    model.patterns.retain(|pattern| !pattern.is_abstract);
    Ok(unused)
}

fn substitute_rule(
    mut rule: Rule,
    parameters: &HashMap<String, String>,
    budget: &mut Budget,
) -> Rule {
    rule.context = rule.context.map(|c| substitute(&c, parameters, budget));
    rule.subject = rule.subject.map(|s| substitute(&s, parameters, budget));
    rule.lets = rule
        .lets
        .into_iter()
        .map(|binding| substitute_let(binding, parameters, budget))
        .collect();
    for paragraph in &mut rule.paragraphs {
        paragraph.content =
            substitute_content(std::mem::take(&mut paragraph.content), parameters, budget);
    }
    rule.body = rule
        .body
        .into_iter()
        .map(|child| match child {
            RuleChild::Assertion(assertion) => {
                RuleChild::Assertion(substitute_assertion(assertion, parameters, budget))
            }
            RuleChild::Extends(target) => RuleChild::Extends(target),
        })
        .collect();
    rule
}

fn substitute_let(
    mut binding: Let,
    parameters: &HashMap<String, String>,
    budget: &mut Budget,
) -> Let {
    binding.value = match binding.value {
        LetValue::Expression(expression) => {
            LetValue::Expression(substitute(&expression, parameters, budget))
        }
        LetValue::Content(content) => {
            LetValue::Content(substitute_content(content, parameters, budget))
        }
    };
    binding
}

fn substitute_assertion(
    mut assertion: Assertion,
    parameters: &HashMap<String, String>,
    budget: &mut Budget,
) -> Assertion {
    assertion.test = substitute(&assertion.test, parameters, budget);
    assertion.subject = assertion
        .subject
        .map(|s| substitute(&s, parameters, budget));
    assertion.content = substitute_content(assertion.content, parameters, budget);
    assertion
}

fn substitute_content(
    content: Vec<Content>,
    parameters: &HashMap<String, String>,
    budget: &mut Budget,
) -> Vec<Content> {
    content
        .into_iter()
        .map(|fragment| match fragment {
            Content::ValueOf { select } => Content::ValueOf {
                select: substitute(&select, parameters, budget),
            },
            Content::Name { path } => Content::Name {
                path: path.map(|p| substitute(&p, parameters, budget)),
            },
            Content::Emph(inner) => Content::Emph(substitute_content(inner, parameters, budget)),
            Content::Span { class, content } => Content::Span {
                class,
                content: substitute_content(content, parameters, budget),
            },
            Content::Dir { value, content } => Content::Dir {
                value,
                content: substitute_content(content, parameters, budget),
            },
            // Literal text is not substituted: the standard substitutes in
            // expressions, and a `$` in prose should stay a `$`.
            Content::Text(text) => Content::Text(text),
        })
        .collect()
}

/// Replaces `$name` with its parameter value, textually.
///
/// Deliberately narrow, matching the reference implementation: a `$` followed
/// by a name that is a *declared* parameter. A `$` followed by anything else
/// is left alone, so it can still resolve as a `let` variable. Substitution
/// is single-pass, so a value containing `$x` does not expand again.
fn substitute(
    expression: &str,
    parameters: &HashMap<String, String>,
    budget: &mut Budget,
) -> String {
    if parameters.is_empty() || !expression.contains('$') {
        return expression.to_string();
    }

    budget.take_substituted(expression.len());
    let bytes = expression.as_bytes();
    let mut out = String::with_capacity(expression.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] != b'$' {
            // Multi-byte characters copy whole, because slicing is by byte.
            let start = index;
            index += 1;
            while index < bytes.len() && !expression.is_char_boundary(index) {
                index += 1;
            }
            out.push_str(&expression[start..index]);
            continue;
        }

        let name_start = index + 1;
        let name_end = name_start + scan_qname(&expression[name_start..]);
        let name = &expression[name_start..name_end];
        if let Some(value) = parameters.get(name) {
            // The caller refuses the schema once the budget is spent, so what
            // is returned then is never used.
            if !budget.take_substituted(value.len()) {
                return out;
            }
            out.push_str(value);
            index = name_end;
        } else {
            out.push('$');
            index += 1;
        }
    }
    out
}

/// Length in bytes of an XML lexical `QName` (`NCName (':' NCName)?`) at the
/// start of `text`, or `0` if `text` does not begin with one.
fn scan_qname(text: &str) -> usize {
    let mut chars = text.chars();
    let Some(first) = chars.next().filter(|&ch| crate::xml::is_name_start(ch)) else {
        return 0;
    };
    let mut end = first.len_utf8();
    while let Some(ch) = chars.next().filter(|&ch| crate::xml::is_name_char(ch)) {
        end += ch.len_utf8();
    }
    if let Some(rest) = text[end..].strip_prefix(':') {
        let mut local = rest.chars();
        if let Some(local_first) = local.next().filter(|&ch| crate::xml::is_name_start(ch)) {
            end += 1 + local_first.len_utf8();
            for ch in local {
                if crate::xml::is_name_char(ch) {
                    end += ch.len_utf8();
                } else {
                    break;
                }
            }
        }
    }
    end
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::model::AssertionKind;
    use crate::schema::parse::parse_schema;
    use crate::xml::Document;

    fn expanded(source: &str) -> SchemaModel {
        let document = Document::from_str(source).unwrap();
        let (mut model, order) = parse_schema(&document).unwrap();
        expand(&mut model, &order).unwrap();
        model
    }

    fn expansion_error(source: &str) -> String {
        let document = Document::from_str(source).unwrap();
        let (mut model, order) = parse_schema(&document).unwrap();
        expand(&mut model, &order).unwrap_err().to_string()
    }

    fn substitute(expression: &str, parameters: &HashMap<String, String>) -> String {
        super::substitute(expression, parameters, &mut Budget::default())
    }

    fn parameters(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect()
    }

    #[test]
    fn substitutes_declared_parameters_only() {
        let p = parameters(&[("parent", "invoice")]);
        assert_eq!(substitute("$parent/total", &p), "invoice/total");
        assert_eq!(substitute("$other/total", &p), "$other/total");
    }

    #[test]
    fn substitution_is_single_pass() {
        let p = parameters(&[("a", "$b"), ("b", "final")]);
        assert_eq!(substitute("$a", &p), "$b");
    }

    #[test]
    fn substitution_reaches_inside_string_literals() {
        // Textual substitution is what the standard specifies, and schemas
        // rely on it to build messages.
        let p = parameters(&[("x", "total")]);
        assert_eq!(substitute("concat('$x')", &p), "concat('total')");
    }

    #[test]
    fn substitution_stops_at_the_end_of_a_name() {
        let p = parameters(&[("a", "X")]);
        assert_eq!(substitute("$a/b", &p), "X/b");
        assert_eq!(substitute("$a", &p), "X");
        assert_eq!(substitute("count($a)", &p), "count(X)");
    }

    #[test]
    fn abstract_patterns_are_instantiated_and_removed() {
        let model = expanded(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern abstract="true" id="required">
                   <rule context="$parent">
                     <assert test="$child">missing</assert>
                   </rule>
                 </pattern>
                 <pattern is-a="required" id="invoice-total">
                   <param name="parent" value="invoice"/>
                   <param name="child" value="total"/>
                 </pattern>
               </schema>"#,
        );
        assert_eq!(model.patterns.len(), 1);
        let rule = &model.patterns[0].rules[0];
        assert_eq!(rule.context.as_deref(), Some("invoice"));
        assert_eq!(rule.assertions().next().unwrap().test, "total");
    }

    #[test]
    fn one_abstract_pattern_serves_several_instances() {
        let model = expanded(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern abstract="true" id="required">
                   <rule context="$parent"><assert test="$child">missing</assert></rule>
                 </pattern>
                 <pattern is-a="required" id="one">
                   <param name="parent" value="invoice"/><param name="child" value="total"/>
                 </pattern>
                 <pattern is-a="required" id="two">
                   <param name="parent" value="order"/><param name="child" value="date"/>
                 </pattern>
               </schema>"#,
        );
        assert_eq!(model.patterns.len(), 2);
        assert_eq!(
            model.patterns[0].rules[0].context.as_deref(),
            Some("invoice")
        );
        assert_eq!(model.patterns[1].rules[0].context.as_deref(), Some("order"));
    }

    #[test]
    fn missing_abstract_pattern_is_an_error() {
        let message = expansion_error(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern is-a="nope" id="p"><param name="a" value="b"/></pattern>
               </schema>"#,
        );
        assert!(message.contains("no abstract pattern"), "{message}");
    }

    #[test]
    fn abstract_rules_splice_in_at_their_position() {
        let model = expanded(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern>
                   <rule abstract="true" id="base">
                     <assert test="mid">middle</assert>
                   </rule>
                   <rule context="a">
                     <assert test="one">first</assert>
                     <extends rule="base"/>
                     <assert test="two">last</assert>
                   </rule>
                 </pattern>
               </schema>"#,
        );
        assert_eq!(model.patterns[0].rules.len(), 1);
        let tests: Vec<&str> = model.patterns[0].rules[0]
            .assertions()
            .map(|a| a.test.as_str())
            .collect();
        assert_eq!(tests, vec!["one", "mid", "two"]);
    }

    #[test]
    fn abstract_rules_extend_transitively() {
        let model = expanded(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern>
                   <rule abstract="true" id="inner"><assert test="i">i</assert></rule>
                   <rule abstract="true" id="outer">
                     <extends rule="inner"/>
                     <assert test="o">o</assert>
                   </rule>
                   <rule context="a"><extends rule="outer"/></rule>
                 </pattern>
               </schema>"#,
        );
        let tests: Vec<&str> = model.patterns[0].rules[0]
            .assertions()
            .map(|a| a.test.as_str())
            .collect();
        assert_eq!(tests, vec!["i", "o"]);
    }

    #[test]
    fn extends_cycles_are_reported() {
        let message = expansion_error(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern>
                   <rule abstract="true" id="a"><extends rule="b"/></rule>
                   <rule abstract="true" id="b"><extends rule="a"/></rule>
                   <rule context="x"><extends rule="a"/></rule>
                 </pattern>
               </schema>"#,
        );
        assert!(message.contains("cycle"), "{message}");
    }

    #[test]
    fn missing_extends_target_is_an_error() {
        let message = expansion_error(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern><rule context="x"><extends rule="nope"/></rule></pattern>
               </schema>"#,
        );
        assert!(message.contains("no abstract rule"), "{message}");
    }

    #[test]
    fn abstract_pattern_parameters_reach_assertion_content() {
        let model = expanded(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern abstract="true" id="t">
                   <rule context="$parent">
                     <assert test="$child">see <value-of select="$child"/></assert>
                   </rule>
                 </pattern>
                 <pattern is-a="t" id="i">
                   <param name="parent" value="a"/><param name="child" value="b"/>
                 </pattern>
               </schema>"#,
        );
        let assertion = model.patterns[0].rules[0].assertions().next().unwrap();
        assert_eq!(assertion.kind, AssertionKind::Assert);
        assert!(matches!(
            &assertion.content[1],
            Content::ValueOf { select } if select == "b"
        ));
    }

    #[test]
    fn depth_limit_and_direct_substitution_helpers_cover_defensive_edges() {
        // Abstract rules that each extend the next, the last extending none.
        let chain_of = |length: usize| {
            let mut rules = format!(r#"<rule abstract="true" id="r{length}"/>"#);
            for n in 1..length {
                rules += &format!(
                    r#"<rule abstract="true" id="r{n}"><extends rule="r{}"/></rule>"#,
                    n + 1
                );
            }
            format!(
                r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron"><pattern>{rules}
                     <rule context="a"><extends rule="r1"/></rule></pattern></schema>"#
            )
        };
        assert_eq!(expanded(&chain_of(MAX_EXTENDS_DEPTH)).patterns.len(), 1);
        assert!(expansion_error(&chain_of(MAX_EXTENDS_DEPTH + 1)).contains("deeper"));

        let p = parameters(&[("x", "node")]);
        assert_eq!(substitute("plain", &p), "plain");
        assert_eq!(substitute("$x", &HashMap::new()), "$x");
        assert_eq!(substitute("é$x", &p), "énode");

        let rule = Rule {
            body: vec![RuleChild::Extends("base".into())],
            lets: vec![Let {
                name: "expression".into(),
                value: LetValue::Expression("$x".into()),
            }],
            ..Rule::default()
        };
        let substituted = substitute_rule(rule, &p, &mut Budget::default());
        assert!(matches!(&substituted.body[0], RuleChild::Extends(id) if id == "base"));
        assert!(
            matches!(&substituted.lets[0].value, LetValue::Expression(value) if value == "node")
        );
    }

    #[test]
    fn abstract_pattern_substitution_reaches_metadata_lets_and_rich_content() {
        let model = expanded(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern abstract="true" id="template" documents="$doc">
                   <title>Inherited title</title>
                   <let name="expression" value="$value"/>
                   <rule context="$parent" subject="$subject">
                     <let name="content"><emph><value-of select="$value"/></emph><span><name path="$subject"/></span><dir>literal $value</dir></let>
                     <assert test="$value" subject="$subject">m</assert>
                   </rule>
                 </pattern>
                 <pattern is-a="template" id="instance">
                   <param name="doc" value="catalog.xml"/>
                   <param name="value" value="@id"/>
                   <param name="parent" value="item"/>
                   <param name="subject" value="."/>
                 </pattern>
               </schema>"#,
        );
        let pattern = &model.patterns[0];
        assert_eq!(pattern.title.as_deref(), Some("Inherited title"));
        assert_eq!(pattern.documents.as_deref(), Some("catalog.xml"));
        assert!(matches!(&pattern.lets[0].value, LetValue::Expression(value) if value == "@id"));
        let rule = &pattern.rules[0];
        assert_eq!(rule.subject.as_deref(), Some("."));
        assert!(
            matches!(&rule.lets[0].value, LetValue::Content(content) if matches!(&content[0], Content::Emph(_)) && matches!(&content[1], Content::Span { .. }) && matches!(&content[2], Content::Dir { .. }))
        );
        assert_eq!(
            rule.assertions().next().unwrap().subject.as_deref(),
            Some(".")
        );
    }

    #[test]
    fn concrete_pattern_metadata_overrides_abstract_defaults() {
        let model = expanded(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern abstract="true" id="template" documents="base.xml">
                   <title>Base</title><rule context="a"><assert test="true()">m</assert></rule>
                 </pattern>
                 <pattern is-a="template" id="instance" documents="own.xml">
                   <title>Own</title>
                 </pattern>
               </schema>"#,
        );
        assert_eq!(model.patterns[0].title.as_deref(), Some("Own"));
        assert_eq!(model.patterns[0].documents.as_deref(), Some("own.xml"));
    }

    #[test]
    fn extends_preserves_own_metadata_and_caps_assertion_and_let_expansion_dags() {
        let model = expanded(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern>
                   <rule abstract="true" id="base" flag="base-flag" role="base-role" subject="base-sub">
                     <assert test="true()" flag="own-flag" role="own-role" subject="own-sub">m</assert>
                   </rule>
                   <rule context="a"><extends rule="base"/></rule>
                 </pattern>
               </schema>"#,
        );
        let a = model.patterns[0].rules[0].assertions().next().unwrap();
        assert_eq!(a.flag.as_deref(), Some("own-flag"));
        assert_eq!(a.role.as_deref(), Some("own-role"));
        assert_eq!(a.subject.as_deref(), Some("own-sub"));

        for leaf in [
            "<assert test='true()'>m</assert>",
            "<let name='v' value='1'/>",
        ] {
            let mut rules = format!("<rule abstract='true' id='r0'>{leaf}</rule>");
            for i in 1..=18 {
                rules.push_str(&format!(
                    "<rule abstract='true' id='r{i}'><extends rule='r{p}'/><extends rule='r{p}'/></rule>",
                    p = i - 1
                ));
            }
            let src = format!(
                r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                     <pattern>{rules}<rule context="a"><extends rule="r18"/></rule></pattern>
                   </schema>"#
            );
            let _ = expansion_error(&src);
        }
    }
}
