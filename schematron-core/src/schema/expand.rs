//! Pass 4 of schema compilation: expanding abstractions.
//!
//! Two independent expansions, in this order: abstract rules, then abstract
//! patterns. Both happen on the model while expressions are still source
//! text, because abstract-pattern parameter substitution is textual — that is
//! how the standard defines it, and it is why `$parent` can stand for an
//! element name rather than only for a value.

use std::collections::{HashMap, HashSet};

use super::model::{Assertion, Content, Let, LetValue, Pattern, Rule, RuleChild, SchemaModel};
use crate::error::{Error, Result};

/// The maximum depth of `extends` chains, as a runaway guard.
const MAX_EXTENDS_DEPTH: usize = 64;

/// How many rules, assertions, variables and `extends` elements a whole schema
/// may copy out of its abstract rules and patterns.
///
/// Bounding depth alone does not stop a DAG of abstract rules whose repeated
/// `<extends rule="..."/>` references multiply exponentially, and a bound on
/// each rule alone does not stop many rules from each reaching it. What the
/// author wrote out in full is not counted.
const MAX_EXPANDED_ITEMS: usize = 100_000;

/// What expansion removed from the model and the linter still asks about.
#[derive(Debug, Clone, Default)]
pub(crate) struct Expansion {
    /// The ids of the abstract patterns that no `is-a` names.
    pub(crate) unused_patterns: Vec<String>,
    /// The positions, in the expanded model, of the patterns left without a
    /// rule because they only hold abstract rules that other patterns extend.
    pub(crate) rule_libraries: Vec<usize>,
}

/// Expands abstract rules and abstract patterns, leaving only runnable ones.
pub(crate) fn expand(model: &mut SchemaModel) -> Result<Expansion> {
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
    let mut count = 0;
    let extended_elsewhere = expand_rules(model, &mut count)?;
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
    let unused_patterns = expand_patterns(model, &extended_elsewhere, &mut count)?;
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
    by_pattern: Vec<HashMap<String, Rule>>,
    /// The one pattern that declares each id, or `None` where several do.
    declared_in: HashMap<String, Option<usize>>,
}

impl AbstractRules {
    /// Takes the abstract rules out of the model. They exist only to be
    /// spliced, and never fire.
    fn take_from(model: &mut SchemaModel) -> Self {
        let mut declared_in = HashMap::new();
        let mut by_pattern = Vec::with_capacity(model.patterns.len());
        for (index, pattern) in model.patterns.iter_mut().enumerate() {
            let (abstracts, concrete): (Vec<Rule>, Vec<Rule>) = std::mem::take(&mut pattern.rules)
                .into_iter()
                .partition(|rule| rule.is_abstract);
            pattern.rules = concrete;
            let abstracts: HashMap<String, Rule> = abstracts
                .into_iter()
                .filter_map(|rule| rule.id.clone().map(|id| (id, rule)))
                .collect();
            for id in abstracts.keys() {
                declared_in
                    .entry(id.clone())
                    .and_modify(|owner| *owner = None)
                    .or_insert(Some(index));
            }
            by_pattern.push(abstracts);
        }
        Self {
            by_pattern,
            declared_in,
        }
    }

    /// The rule that `target` names in an `extends` written in pattern
    /// `from`, and the pattern that holds it: a rule of the same pattern, or
    /// else the only one in the schema.
    fn find(
        &self,
        target: &str,
        from: usize,
        extending: Option<&String>,
    ) -> Result<(usize, &Rule)> {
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
    count: &'a mut usize,
    /// The patterns whose abstract rules were extended from another pattern.
    extended_elsewhere: HashSet<usize>,
}

/// Splices each `<extends rule="ID"/>` into the rule that references it, and
/// returns the patterns whose abstract rules another pattern used.
///
/// The splice happens at the position of the `extends` element, so report
/// order matches document order in the schema.
fn expand_rules(model: &mut SchemaModel, count: &mut usize) -> Result<HashSet<usize>> {
    let abstracts = AbstractRules::take_from(model);
    let mut splicing = Splicing {
        chain: Vec::new(),
        count,
        extended_elsewhere: HashSet::new(),
    };
    for (index, pattern) in model.patterns.iter_mut().enumerate() {
        for rule in &mut pattern.rules {
            let (lets, assertions) = splice_parts(rule, index, &abstracts, &mut splicing)?;
            rule.lets = lets;
            rule.body = assertions.into_iter().map(RuleChild::Assertion).collect();
        }
    }
    Ok(splicing.extended_elsewhere)
}

/// Accounts for a copy of `rules` and `lets`, before it is made.
fn charge_copy(
    count: &mut usize,
    rules: &[Rule],
    lets: &[Let],
    element: &str,
    id: Option<&String>,
) -> Result<()> {
    let items = rules.iter().fold(lets.len(), |total, rule| {
        total
            .saturating_add(1)
            .saturating_add(rule.body.len())
            .saturating_add(rule.lets.len())
            .saturating_add(rule.paragraphs.len())
    });
    *count = count.saturating_add(items);
    if *count > MAX_EXPANDED_ITEMS {
        return Err(Error::schema(
            element,
            id.cloned(),
            format!(
                "expanding the schema's abstract rules and patterns exceeds the limit of \
                 {MAX_EXPANDED_ITEMS} items"
            ),
        ));
    }
    Ok(())
}

/// Recursively expands the body of `rule`, which is written in pattern
/// `written_in`, into concrete `(lets, assertions)`.
fn splice_parts(
    rule: &mut Rule,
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

    for child in std::mem::take(&mut rule.body) {
        match child {
            RuleChild::Assertion(assertion) => {
                assertions.push(assertion);
            }
            RuleChild::Extends(target) => {
                let (owner, base) = abstracts.find(&target, written_in, rule.id.as_ref())?;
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
                if owner != written_in {
                    splicing.extended_elsewhere.insert(owner);
                }
                charge_copy(
                    splicing.count,
                    std::slice::from_ref(base),
                    &[],
                    "extends",
                    rule.id.as_ref(),
                )?;
                let mut base = base.clone();

                splicing.chain.push(link);
                let (base_lets, base_assertions) =
                    splice_parts(&mut base, owner, abstracts, splicing)?;
                splicing.chain.pop();

                // The extended rule's own variables come first, so the
                // extending rule can shadow them. Assertions spliced from an
                // abstract rule inherit any @flag/@role/@subject declared on
                // that abstract rule when they do not set their own.
                lets.extend(base_lets);
                for mut assertion in base_assertions {
                    if assertion.flag.is_none() {
                        assertion.flag.clone_from(&base.flag);
                    }
                    if assertion.role.is_none() {
                        assertion.role.clone_from(&base.role);
                    }
                    if assertion.subject.is_none() {
                        assertion.subject.clone_from(&base.subject);
                    }
                    assertions.push(assertion);
                }
            }
        }
    }

    lets.extend(std::mem::take(&mut rule.lets));
    Ok((lets, assertions))
}

/// Replaces each `is-a` pattern with a copy of its abstract pattern's rules,
/// with `$param` placeholders substituted. Returns the ids of the abstract
/// patterns that nothing used, neither whole nor for one of their rules.
fn expand_patterns(
    model: &mut SchemaModel,
    extended_elsewhere: &HashSet<usize>,
    count: &mut usize,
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

        charge_copy(
            count,
            &base.rules,
            &base.lets,
            "pattern",
            model.patterns[index].id.as_ref(),
        )?;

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
            .map(|rule| substitute_rule(rule, &parameters))
            .collect();
        let mut combined_lets: Vec<Let> = base
            .lets
            .iter()
            .cloned()
            .map(|binding| substitute_let(binding, &parameters))
            .collect();
        combined_lets.extend(std::mem::take(&mut instance.lets));
        instance.lets = combined_lets;
        if instance.title.is_none() {
            instance.title.clone_from(&base.title);
        }
        if instance.documents.is_none() {
            instance.documents = base.documents.as_ref().map(|d| substitute(d, &parameters));
        }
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

fn substitute_rule(mut rule: Rule, parameters: &HashMap<String, String>) -> Rule {
    rule.context = rule.context.map(|c| substitute(&c, parameters));
    rule.subject = rule.subject.map(|s| substitute(&s, parameters));
    rule.lets = rule
        .lets
        .into_iter()
        .map(|binding| substitute_let(binding, parameters))
        .collect();
    rule.body = rule
        .body
        .into_iter()
        .map(|child| match child {
            RuleChild::Assertion(assertion) => {
                RuleChild::Assertion(substitute_assertion(assertion, parameters))
            }
            RuleChild::Extends(target) => RuleChild::Extends(target),
        })
        .collect();
    rule
}

fn substitute_let(mut binding: Let, parameters: &HashMap<String, String>) -> Let {
    binding.value = match binding.value {
        LetValue::Expression(expression) => {
            LetValue::Expression(substitute(&expression, parameters))
        }
        LetValue::Content(content) => LetValue::Content(substitute_content(content, parameters)),
    };
    binding
}

fn substitute_assertion(
    mut assertion: Assertion,
    parameters: &HashMap<String, String>,
) -> Assertion {
    assertion.test = substitute(&assertion.test, parameters);
    assertion.subject = assertion.subject.map(|s| substitute(&s, parameters));
    assertion.content = substitute_content(assertion.content, parameters);
    assertion
}

fn substitute_content(content: Vec<Content>, parameters: &HashMap<String, String>) -> Vec<Content> {
    content
        .into_iter()
        .map(|fragment| match fragment {
            Content::ValueOf { select } => Content::ValueOf {
                select: substitute(&select, parameters),
            },
            Content::Name { path } => Content::Name {
                path: path.map(|p| substitute(&p, parameters)),
            },
            Content::Emph(inner) => Content::Emph(substitute_content(inner, parameters)),
            Content::Span { class, content } => Content::Span {
                class,
                content: substitute_content(content, parameters),
            },
            Content::Dir { value, content } => Content::Dir {
                value,
                content: substitute_content(content, parameters),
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
fn substitute(expression: &str, parameters: &HashMap<String, String>) -> String {
    if parameters.is_empty() || !expression.contains('$') {
        return expression.to_string();
    }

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
        let mut model = parse_schema(&document).unwrap();
        expand(&mut model).unwrap();
        model
    }

    fn expansion_error(source: &str) -> String {
        let document = Document::from_str(source).unwrap();
        let mut model = parse_schema(&document).unwrap();
        expand(&mut model).unwrap_err().to_string()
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
        let substituted = substitute_rule(rule, &p);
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
