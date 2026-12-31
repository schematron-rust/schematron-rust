//! Pass 3 of schema compilation: XML tree to [`SchemaModel`].
//!
//! This is also where the schema's own content model is checked — required
//! attributes, mutually exclusive attributes, unknown Schematron elements —
//! so that later passes can assume a well-formed model. Elements from foreign
//! namespaces are ignored, which the standard requires so that schemas can
//! carry annotations from other vocabularies.

use super::expand::LetOrder;
use super::model::{
    Assertion, AssertionKind, Content, Diagnostic, Key, Let, LetValue, Ns, Paragraph, Param,
    Pattern, Phase, Property, QueryBinding, Rule, RuleChild, SchemaModel, SCHEMATRON_1_5_NAMESPACE,
    SCHEMATRON_NAMESPACE,
};
use crate::error::{Error, Result};
use crate::xml::{Document, NodeId, NodeKind};

/// Parses a Schematron schema document into a model.
///
/// The document must already have had its `include` elements resolved.
pub(crate) fn parse_schema(document: &Document) -> Result<(SchemaModel, LetOrder)> {
    let root = document
        .document_element()
        .expect("the XML parser accepts only documents with a root element");

    let parser = Parser { document };
    if !parser.is_schematron(root) {
        let name = document
            .name(root)
            .map_or_else(String::new, crate::xml::QName::display_name);
        return Err(Error::schema(
            "schema",
            None,
            format!(
                "the root element is <{name}>, not a Schematron <schema> in namespace \
                 {SCHEMATRON_NAMESPACE}"
            ),
        ));
    }
    if parser.local_name(root) != "schema" {
        return Err(Error::schema(
            parser.local_name(root),
            None,
            "the root element of a schema must be <schema>",
        ));
    }
    let mut order = LetOrder::new();
    let model = parser.schema(root, &mut order)?;
    Ok((model, order))
}

/// Every element name this parser knows in the Schematron namespaces.
const SCHEMATRON_ELEMENTS: &[&str] = &[
    "active",
    "assert",
    "diagnostic",
    "diagnostics",
    "dir",
    "emph",
    "extends",
    "include",
    "key",
    "let",
    "name",
    "ns",
    "p",
    "param",
    "pattern",
    "phase",
    "properties",
    "property",
    "report",
    "rule",
    "schema",
    "span",
    "title",
    "value-of",
];

struct Parser<'a> {
    document: &'a Document,
}

impl Parser<'_> {
    /// Whether a node is a Schematron element, in either namespace.
    fn is_schematron(&self, node: NodeId) -> bool {
        self.document.kind(node) == NodeKind::Element
            && self.document.name(node).is_some_and(|n| {
                matches!(
                    n.uri.as_deref(),
                    Some(SCHEMATRON_NAMESPACE | SCHEMATRON_1_5_NAMESPACE)
                )
            })
    }

    fn local_name(&self, node: NodeId) -> String {
        self.document
            .name(node)
            .map_or_else(String::new, |n| n.local.clone())
    }

    /// The Schematron element children of a node, in document order.
    fn elements(&self, node: NodeId) -> Vec<NodeId> {
        self.document
            .children(node)
            .iter()
            .copied()
            .filter(|&child| self.is_schematron(child))
            .collect()
    }

    /// An attribute in no namespace, which is how Schematron spells all of
    /// its own attributes.
    fn attribute(&self, node: NodeId, name: &str) -> Option<String> {
        self.document
            .attributes(node)
            .iter()
            .copied()
            .find(|&a| {
                self.document
                    .name(a)
                    .is_some_and(|n| n.uri.is_none() && n.local == name)
            })
            .map(|a| self.document.value(a).to_string())
    }

    /// An attribute in the XML namespace, such as `xml:lang`.
    fn xml_attribute(&self, node: NodeId, name: &str) -> Option<String> {
        self.document
            .attributes(node)
            .iter()
            .copied()
            .find(|&a| {
                self.document.name(a).is_some_and(|n| {
                    n.uri.as_deref() == Some(crate::xml::XML_NAMESPACE) && n.local == name
                })
            })
            .map(|a| self.document.value(a).to_string())
    }

    fn required_attribute(&self, node: NodeId, name: &str, location: &str) -> Result<String> {
        self.attribute(node, name).ok_or_else(|| {
            Error::schema(
                self.local_name(node),
                Some(location.to_string()),
                format!("the @{name} attribute is required"),
            )
        })
    }

    /// A boolean attribute; Schematron spells true as the literal `"true"`.
    fn boolean_attribute(&self, node: NodeId, name: &str) -> bool {
        self.attribute(node, name).as_deref() == Some("true")
    }

    /// Splits a whitespace-separated list of identifiers.
    fn id_list(&self, node: NodeId, name: &str) -> Vec<String> {
        self.attribute(node, name)
            .map_or_default(|value| value.split_whitespace().map(ToString::to_string).collect())
    }

    fn schema(&self, node: NodeId, order: &mut LetOrder) -> Result<SchemaModel> {
        let mut model = SchemaModel {
            id: self.attribute(node, "id"),
            schema_version: self.attribute(node, "schemaVersion"),
            default_phase: self.attribute(node, "defaultPhase"),
            query_binding: self
                .attribute(node, "queryBinding")
                .map_or(QueryBinding::Default, |v| QueryBinding::parse(&v)),
            lang: self.xml_attribute(node, "lang"),
            ..SchemaModel::default()
        };

        for child in self.elements(node) {
            let name = self.local_name(child);
            match name.as_str() {
                "title" => {
                    model.title = Some(self.plain_text(child, "schema/title")?);
                    model.title_content = self.content(child)?;
                }
                "ns" => model.namespaces.push(self.ns(child)?),
                "let" => model.lets.push(self.binding(child, "schema")?),
                "phase" => model.phases.push(self.phase(child)?),
                "key" => {
                    self.reject_schematron_children(child, "key", "schema/key")?;
                    model.keys.push(Key {
                        name: self.required_attribute(child, "name", "schema/key")?,
                        match_pattern: self.required_attribute(child, "match", "schema/key")?,
                        use_expression: self.required_attribute(child, "use", "schema/key")?,
                    });
                }
                "pattern" => {
                    let index = model.patterns.len();
                    model.patterns.push(self.pattern(child, index, order)?);
                }
                "diagnostics" => {
                    for diagnostic in self.elements(child) {
                        match self.local_name(diagnostic).as_str() {
                            "diagnostic" => model.diagnostics.push(self.diagnostic(diagnostic)?),
                            other => {
                                return Err(Error::schema(
                                    other,
                                    Some("diagnostics".into()),
                                    format!("<{other}> is not allowed inside <diagnostics>"),
                                ))
                            }
                        }
                    }
                }
                "properties" => {
                    for property in self.elements(child) {
                        match self.local_name(property).as_str() {
                            "property" => model.properties.push(self.property(property)?),
                            other => {
                                return Err(Error::schema(
                                    other,
                                    Some("properties".into()),
                                    format!("<{other}> is not allowed inside <properties>"),
                                ))
                            }
                        }
                    }
                }
                "p" => model.paragraphs.push(self.paragraph(child)?),
                // `include` is resolved before this pass; reaching one here
                // means resolution was skipped, which is a caller error.
                "include" => {
                    return Err(Error::schema(
                        "include",
                        Some("schema".into()),
                        "an include survived resolution; this is a bug in the caller",
                    ))
                }
                other => {
                    return Err(Error::schema(
                        other,
                        Some("schema".into()),
                        format!("<{other}> is not a Schematron element"),
                    ))
                }
            }
        }

        if model.patterns.is_empty() {
            return Err(Error::schema(
                "schema",
                None,
                "a schema must contain at least one <pattern>",
            ));
        }
        Ok(model)
    }

    fn ns(&self, node: NodeId) -> Result<Ns> {
        self.reject_schematron_children(node, "ns", "schema/ns")?;
        Ok(Ns {
            prefix: self.required_attribute(node, "prefix", "schema/ns")?,
            uri: self.required_attribute(node, "uri", "schema/ns")?,
        })
    }

    fn binding(&self, node: NodeId, location: &str) -> Result<Let> {
        let let_location = format!("{location}/let");
        let name = self.required_attribute(node, "name", &let_location)?;
        let value = match self.attribute(node, "value") {
            Some(expression) => {
                self.reject_schematron_children(node, "let", &let_location)?;
                LetValue::Expression(expression)
            }
            None => LetValue::Content(self.content(node)?),
        };
        Ok(Let { name, value })
    }

    fn phase(&self, node: NodeId) -> Result<Phase> {
        let id = self.required_attribute(node, "id", "schema/phase")?;
        let location = format!("phase[@id='{id}']");
        let mut phase = Phase {
            id,
            ..Phase::default()
        };
        for child in self.elements(node) {
            match self.local_name(child).as_str() {
                "active" => {
                    // The standard allows a note here. It is checked, and not
                    // kept: a phase holds the ids of its patterns.
                    self.check_inline(child, "active", &["dir", "emph", "span"], &location)?;
                    phase
                        .actives
                        .push(self.required_attribute(child, "pattern", &location)?);
                }
                "let" => phase.lets.push(self.binding(child, &location)?),
                "p" => phase.paragraphs.push(self.paragraph(child)?),
                other => {
                    return Err(Error::schema(
                        other,
                        Some(location),
                        format!("<{other}> is not allowed inside <phase>"),
                    ))
                }
            }
        }
        Ok(phase)
    }

    fn pattern(&self, node: NodeId, index: usize, order: &mut LetOrder) -> Result<Pattern> {
        let id = self.attribute(node, "id");
        let location = id.as_ref().map_or_else(
            || format!("pattern[{}]", index + 1),
            |id| format!("pattern[@id='{id}']"),
        );

        let mut pattern = Pattern {
            id: id.clone(),
            is_abstract: self.boolean_attribute(node, "abstract"),
            is_a: self.attribute(node, "is-a"),
            documents: self.attribute(node, "documents"),
            ..Pattern::default()
        };

        if pattern.is_abstract && pattern.is_a.is_some() {
            return Err(Error::schema(
                "pattern",
                Some(location),
                "a pattern cannot be both abstract and an instance of one; \
                 drop either @abstract or @is-a",
            ));
        }
        if pattern.is_abstract && pattern.id.is_none() {
            return Err(Error::schema(
                "pattern",
                Some(location),
                "an abstract pattern needs an @id so that @is-a can reference it",
            ));
        }

        for child in self.elements(node) {
            match self.local_name(child).as_str() {
                "title" => {
                    pattern.title = Some(self.plain_text(child, &format!("{location}/title"))?);
                    pattern.title_content = self.content(child)?;
                }
                "let" => pattern.lets.push(self.binding(child, &location)?),
                "rule" => {
                    let rule_index = pattern.rules.len();
                    let (rule, lets_before) = self.rule(child, &location, rule_index)?;
                    if lets_before.iter().any(|&count| count > 0) {
                        order.insert((index, rule_index), lets_before);
                    }
                    pattern.rules.push(rule);
                }
                "param" => {
                    self.reject_schematron_children(child, "param", &location)?;
                    let name = self.required_attribute(child, "name", &location)?;
                    if name.is_empty() {
                        return Err(Error::schema(
                            "param",
                            Some(location),
                            "<param> @name cannot be empty",
                        ));
                    }
                    if pattern.params.iter().any(|param| param.name == name) {
                        return Err(Error::schema(
                            "param",
                            Some(location),
                            format!("<param name={name:?}> is given more than once"),
                        ));
                    }
                    pattern.params.push(Param {
                        name,
                        value: self.required_attribute(child, "value", &location)?,
                    });
                }
                "p" => pattern.paragraphs.push(self.paragraph(child)?),
                other => {
                    return Err(Error::schema(
                        other,
                        Some(location),
                        format!("<{other}> is not allowed inside <pattern>"),
                    ))
                }
            }
        }

        if pattern.is_a.is_some() && !pattern.rules.is_empty() {
            return Err(Error::schema(
                "pattern",
                Some(location),
                "an @is-a pattern takes its rules from the abstract pattern, \
                 so it may contain only <param> children",
            ));
        }
        Ok(pattern)
    }

    /// A rule, and how many of its own `let`s come before each of its
    /// `extends`, which the model's two separate lists do not say.
    fn rule(
        &self,
        node: NodeId,
        pattern_location: &str,
        index: usize,
    ) -> Result<(Rule, Vec<usize>)> {
        let context = self.attribute(node, "context");
        let id = self.attribute(node, "id");
        let location = match (&context, &id) {
            (Some(context), _) => format!("{pattern_location}/rule[@context='{context}']"),
            (None, Some(id)) => format!("{pattern_location}/rule[@id='{id}']"),
            (None, None) => format!("{pattern_location}/rule[{}]", index + 1),
        };

        let is_abstract = self.boolean_attribute(node, "abstract");
        if is_abstract && context.is_some() {
            return Err(Error::schema(
                "rule",
                Some(location),
                "an abstract rule must not have a @context; it is spliced into \
                 the rule that extends it",
            ));
        }
        if is_abstract && id.is_none() {
            return Err(Error::schema(
                "rule",
                Some(location),
                "an abstract rule needs an @id so that <extends> can reference it",
            ));
        }
        if !is_abstract && context.is_none() {
            return Err(Error::schema(
                "rule",
                Some(location),
                "a rule needs a @context, unless it is abstract",
            ));
        }

        let mut rule = Rule {
            context,
            id,
            is_abstract,
            flag: self.attribute(node, "flag"),
            role: self.attribute(node, "role"),
            subject: self.attribute(node, "subject"),
            ..Rule::default()
        };

        let mut lets_before = Vec::new();
        for child in self.elements(node) {
            match self.local_name(child).as_str() {
                "let" => rule.lets.push(self.binding(child, &location)?),
                "assert" => rule.body.push(RuleChild::Assertion(self.assertion(
                    child,
                    AssertionKind::Assert,
                    &location,
                )?)),
                "report" => rule.body.push(RuleChild::Assertion(self.assertion(
                    child,
                    AssertionKind::Report,
                    &location,
                )?)),
                "extends" => {
                    self.reject_schematron_children(child, "extends", &location)?;
                    let target = self.attribute(child, "rule").ok_or_else(|| {
                        Error::schema(
                            "extends",
                            Some(location.clone()),
                            "an <extends> needs @rule or @href; an @href is \
                             spliced in earlier, when includes are resolved, \
                             so reaching here means neither was present",
                        )
                    })?;
                    rule.body.push(RuleChild::Extends(target));
                    lets_before.push(rule.lets.len());
                }
                "p" => rule.paragraphs.push(self.paragraph(child)?),
                other => {
                    return Err(Error::schema(
                        other,
                        Some(location),
                        format!("<{other}> is not allowed inside <rule>"),
                    ))
                }
            }
        }
        Ok((rule, lets_before))
    }

    fn assertion(
        &self,
        node: NodeId,
        kind: AssertionKind,
        rule_location: &str,
    ) -> Result<Assertion> {
        let location = format!("{rule_location}/{}", kind.as_str());
        Ok(Assertion {
            kind,
            test: self.required_attribute(node, "test", &location)?,
            id: self.attribute(node, "id"),
            flag: self.attribute(node, "flag"),
            role: self.attribute(node, "role"),
            subject: self.attribute(node, "subject"),
            diagnostics: self.id_list(node, "diagnostics"),
            properties: self.id_list(node, "properties"),
            see: self.attribute(node, "see"),
            icon: self.attribute(node, "icon"),
            fpi: self.attribute(node, "fpi"),
            content: self.content(node)?,
        })
    }

    fn diagnostic(&self, node: NodeId) -> Result<Diagnostic> {
        Ok(Diagnostic {
            id: self.required_attribute(node, "id", "schema/diagnostics/diagnostic")?,
            lang: self.xml_attribute(node, "lang"),
            content: self.content(node)?,
        })
    }

    fn property(&self, node: NodeId) -> Result<Property> {
        Ok(Property {
            id: self.required_attribute(node, "id", "schema/properties/property")?,
            role: self.attribute(node, "role"),
            scheme: self.attribute(node, "scheme"),
            content: self.content(node)?,
        })
    }

    fn paragraph(&self, node: NodeId) -> Result<Paragraph> {
        Ok(Paragraph {
            id: self.attribute(node, "id"),
            class: self.attribute(node, "class"),
            icon: self.attribute(node, "icon"),
            content: self.content(node)?,
        })
    }

    /// Reads mixed content into a sequence of [`Content`] fragments.
    ///
    /// Foreign child elements contribute their text but not their markup,
    /// which keeps a schema annotated with, say, XHTML from losing its
    /// message text. An element that Schematron does not define, in its own
    /// namespace, is an error.
    fn content(&self, node: NodeId) -> Result<Vec<Content>> {
        let mut out = Vec::new();
        for &child in self.document.children(node) {
            match self.document.kind(child) {
                NodeKind::Text => {
                    let text = self.document.value(child);
                    // The XML parser never creates empty text nodes.
                    out.push(Content::Text(text.to_string()));
                }
                NodeKind::Element if self.is_schematron(child) => {
                    match self.local_name(child).as_str() {
                        "value-of" => {
                            let container = self.local_name(node);
                            self.reject_schematron_children(
                                child,
                                "value-of",
                                &format!("<{container}>/value-of"),
                            )?;
                            out.push(Content::ValueOf {
                                select: self.attribute(child, "select").unwrap_or_default(),
                            });
                        }
                        "name" => {
                            let container = self.local_name(node);
                            self.reject_schematron_children(
                                child,
                                "name",
                                &format!("<{container}>/name"),
                            )?;
                            out.push(Content::Name {
                                path: self.attribute(child, "path"),
                            });
                        }
                        "emph" => out.push(Content::Emph(self.content(child)?)),
                        "span" => out.push(Content::Span {
                            class: self.attribute(child, "class"),
                            content: self.content(child)?,
                        }),
                        "dir" => out.push(Content::Dir {
                            value: self.attribute(child, "value"),
                            content: self.content(child)?,
                        }),
                        // A known element that is merely out of place keeps
                        // its text and loses its markup.
                        other if SCHEMATRON_ELEMENTS.contains(&other) => {
                            out.extend(self.content(child)?);
                        }
                        // A misspelled `value-of` would otherwise drop its
                        // value from every message without a word.
                        other => {
                            let container = self.local_name(node);
                            return Err(Error::schema(
                                other,
                                Some(format!("<{container}>")),
                                format!(
                                    "<{other}> inside <{container}> is not a Schematron element"
                                ),
                            ));
                        }
                    }
                }
                NodeKind::Element => out.extend(self.content(child)?),
                _ => {}
            }
        }
        Ok(out)
    }

    /// Rejects any Schematron-namespace child element inside a leaf element.
    fn reject_schematron_children(
        &self,
        node: NodeId,
        element: &str,
        location: &str,
    ) -> Result<()> {
        if let Some(child) = self.elements(node).into_iter().next() {
            let other = self.local_name(child);
            return Err(Error::schema(
                other.clone(),
                Some(location.to_string()),
                format!("<{other}> is not allowed inside <{element}>"),
            ));
        }
        Ok(())
    }

    /// Ensures an `element` contains, at any depth, only text, foreign
    /// elements and the Schematron elements `allowed`.
    fn check_inline(
        &self,
        node: NodeId,
        element: &str,
        allowed: &[&str],
        location: &str,
    ) -> Result<()> {
        for child in self.elements(node) {
            let name = self.local_name(child);
            if !allowed.contains(&name.as_str()) {
                return Err(Error::schema(
                    name.clone(),
                    Some(location.to_string()),
                    format!("<{name}> is not allowed inside <{element}>"),
                ));
            }
            self.check_inline(child, element, allowed, location)?;
        }
        Ok(())
    }

    /// The plain text of a `<title>` element.
    fn plain_text(&self, node: NodeId, location: &str) -> Result<String> {
        self.check_inline(
            node,
            "title",
            &["dir", "emph", "span", "value-of", "name"],
            location,
        )?;
        Ok(self.document.string_value(node).trim().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(source: &str) -> SchemaModel {
        let document = Document::from_str(source).unwrap();
        parse_schema(&document).unwrap().0
    }

    fn error(source: &str) -> String {
        let document = Document::from_str(source).unwrap();
        parse_schema(&document).unwrap_err().to_string()
    }

    const MINIMAL: &str = r#"
        <schema xmlns="http://purl.oclc.org/dsdl/schematron">
          <pattern><rule context="a"><assert test="b">m</assert></rule></pattern>
        </schema>
    "#;

    #[test]
    fn parses_a_minimal_schema() {
        let m = model(MINIMAL);
        assert_eq!(m.patterns.len(), 1);
        assert_eq!(m.patterns[0].rules.len(), 1);
        assert_eq!(m.patterns[0].rules[0].context.as_deref(), Some("a"));
        let assertion = m.patterns[0].rules[0].assertions().next().unwrap();
        assert_eq!(assertion.test, "b");
        assert_eq!(assertion.kind, AssertionKind::Assert);
    }

    #[test]
    fn parses_schema_attributes() {
        let m = model(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron"
                       id="s" schemaVersion="2" defaultPhase="p" queryBinding="xslt" xml:lang="en">
                 <title>T</title>
                 <ns prefix="x" uri="urn:x"/>
                 <phase id="p"><active pattern="q"/></phase>
                 <pattern id="q"><rule context="a"><assert test="b">m</assert></rule></pattern>
               </schema>"#,
        );
        assert_eq!(m.id.as_deref(), Some("s"));
        assert_eq!(m.schema_version.as_deref(), Some("2"));
        assert_eq!(m.default_phase.as_deref(), Some("p"));
        assert_eq!(m.query_binding, QueryBinding::Xslt);
        assert_eq!(m.lang.as_deref(), Some("en"));
        assert_eq!(m.title.as_deref(), Some("T"));
        // `lang` in no namespace is not `xml:lang`.
        let plain = model(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" lang="de">
                 <pattern><rule context="a"><assert test="b">m</assert></rule></pattern>
               </schema>"#,
        );
        assert_eq!(plain.lang, None);
        assert_eq!(m.namespaces[0].prefix, "x");
        assert_eq!(m.phases[0].actives, vec!["q".to_string()]);
    }

    #[test]
    fn accepts_the_legacy_namespace() {
        let m = model(
            r#"<schema xmlns="http://www.ascc.net/xml/schematron">
                 <pattern><rule context="a"><assert test="b">m</assert></rule></pattern>
               </schema>"#,
        );
        assert_eq!(m.patterns.len(), 1);
    }

    #[test]
    fn rejects_a_non_schematron_root() {
        let message = error("<schema><pattern/></schema>");
        assert!(message.contains("not a Schematron"), "{message}");
    }

    #[test]
    fn rejects_a_schema_with_no_patterns() {
        let message = error(r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron"/>"#);
        assert!(message.contains("at least one"), "{message}");
    }

    #[test]
    fn requires_a_test_on_an_assertion() {
        let message = error(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern><rule context="a"><assert>m</assert></rule></pattern>
               </schema>"#,
        );
        assert!(message.contains("@test"), "{message}");
    }

    #[test]
    fn requires_a_context_on_a_concrete_rule() {
        let message = error(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern><rule><assert test="b">m</assert></rule></pattern>
               </schema>"#,
        );
        assert!(message.contains("@context"), "{message}");
    }

    #[test]
    fn rejects_an_abstract_rule_with_a_context() {
        let message = error(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern><rule abstract="true" id="r" context="a"/></pattern>
               </schema>"#,
        );
        assert!(message.contains("must not have a @context"), "{message}");
    }

    #[test]
    fn rejects_a_pattern_that_is_both_abstract_and_an_instance() {
        let message = error(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern id="p" abstract="true" is-a="q"/>
               </schema>"#,
        );
        assert!(message.contains("cannot be both"), "{message}");
    }

    #[test]
    fn rejects_unknown_schematron_elements() {
        let message = error(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <nonsense/>
                 <pattern><rule context="a"><assert test="b">m</assert></rule></pattern>
               </schema>"#,
        );
        assert!(message.contains("not a Schematron element"), "{message}");
    }

    #[test]
    fn parses_rich_content() {
        let m = model(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern><rule context="a">
                   <assert test="b">Value <value-of select="@x"/> of <name/> is wrong.</assert>
                 </rule></pattern>
               </schema>"#,
        );
        let content = &m.patterns[0].rules[0].assertions().next().unwrap().content;
        assert_eq!(content.len(), 5);
        assert!(matches!(content[1], Content::ValueOf { .. }));
        assert!(matches!(content[3], Content::Name { path: None }));
    }

    #[test]
    fn parses_diagnostics_and_references_to_them() {
        let m = model(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern><rule context="a">
                   <assert test="b" diagnostics="d1 d2">m</assert>
                 </rule></pattern>
                 <diagnostics>
                   <diagnostic id="d1">one</diagnostic>
                   <diagnostic id="d2">two</diagnostic>
                 </diagnostics>
               </schema>"#,
        );
        let assertion = m.patterns[0].rules[0].assertions().next().unwrap();
        assert_eq!(assertion.diagnostics, vec!["d1", "d2"]);
        assert_eq!(m.diagnostics.len(), 2);
        assert!(m.diagnostic("d1").is_some());
    }

    #[test]
    fn parses_both_let_forms() {
        let m = model(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <let name="a" value="1"/>
                 <let name="b">text</let>
                 <pattern><rule context="a"><assert test="b">m</assert></rule></pattern>
               </schema>"#,
        );
        assert!(matches!(m.lets[0].value, LetValue::Expression(_)));
        assert!(matches!(m.lets[1].value, LetValue::Content(_)));
    }

    #[test]
    fn ignores_foreign_namespace_elements() {
        let m = model(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" xmlns:h="urn:h">
                 <h:note>ignored</h:note>
                 <pattern><rule context="a"><assert test="b">m</assert></rule></pattern>
               </schema>"#,
        );
        assert_eq!(m.patterns.len(), 1);
    }

    #[test]
    fn keeps_rule_body_order_for_extends() {
        let m = model(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern>
                   <rule abstract="true" id="base"><assert test="x">base</assert></rule>
                   <rule context="a">
                     <assert test="one">1</assert>
                     <extends rule="base"/>
                     <assert test="two">2</assert>
                   </rule>
                 </pattern>
               </schema>"#,
        );
        let body = &m.patterns[0].rules[1].body;
        assert!(matches!(body[0], RuleChild::Assertion(_)));
        assert!(matches!(body[1], RuleChild::Extends(_)));
        assert!(matches!(body[2], RuleChild::Assertion(_)));
    }

    #[test]
    fn parses_all_metadata_and_mixed_content_forms() {
        let m = model(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" xmlns:h="urn:h">
                 <p id="intro" class="lead" icon="i">A <emph>bold</emph> <span class="x">span</span> <dir value="rtl">right</dir></p>
                 <phase id="quick"><let name="limit" value="1"/><p>phase note</p><active pattern="p"/></phase>
                 <key name="by-id" match="item" use="@id"/>
                 <pattern id="p" documents="catalog.xml"><title>Products</title><let name="x" value="1"/><p>pattern note</p>
                   <rule context="item" id="r" flag="warning" role="business" subject="@id">
                     <let name="y">text</let>
                     <report test="true()" id="a" flag="error" role="fatal" subject="." diagnostics="d" properties="prop">Before <h:b>foreign</h:b> <title>nested</title><!-- note --><?check now?> <emph>bold</emph> <span class="s">span</span> <dir value="ltr">left</dir> <name path="@id"/> <value-of/>.</report>
                   </rule>
                 </pattern>
                 <diagnostics><h:note>ignored</h:note><diagnostic id="d" xml:lang="fr" role="detail">detail</diagnostic></diagnostics>
                 <properties><h:note>ignored</h:note><property id="prop" role="r" scheme="urn:s">value</property></properties>
               </schema>"#,
        );
        assert_eq!(m.paragraphs[0].id.as_deref(), Some("intro"));
        assert_eq!(m.paragraphs[0].class.as_deref(), Some("lead"));
        assert_eq!(m.paragraphs[0].icon.as_deref(), Some("i"));
        assert_eq!(m.phases[0].lets.len(), 1);
        assert_eq!(m.phases[0].paragraphs.len(), 1);
        assert_eq!(m.keys[0].name, "by-id");
        assert_eq!(m.patterns[0].documents.as_deref(), Some("catalog.xml"));
        assert_eq!(m.patterns[0].title.as_deref(), Some("Products"));
        assert_eq!(m.patterns[0].lets.len(), 1);
        assert_eq!(m.patterns[0].paragraphs.len(), 1);
        let rule = &m.patterns[0].rules[0];
        assert_eq!(rule.id.as_deref(), Some("r"));
        assert_eq!(rule.flag.as_deref(), Some("warning"));
        assert_eq!(rule.role.as_deref(), Some("business"));
        assert_eq!(rule.subject.as_deref(), Some("@id"));
        let assertion = rule.assertions().next().unwrap();
        assert_eq!(assertion.kind, AssertionKind::Report);
        assert_eq!(assertion.id.as_deref(), Some("a"));
        assert_eq!(assertion.diagnostics, ["d"]);
        assert_eq!(assertion.properties, ["prop"]);
        assert!(assertion
            .content
            .iter()
            .any(|part| matches!(part, Content::Emph(_))));
        assert!(assertion
            .content
            .iter()
            .any(|part| matches!(part, Content::Span { .. })));
        assert!(assertion
            .content
            .iter()
            .any(|part| matches!(part, Content::Dir { .. })));
        assert!(assertion
            .content
            .iter()
            .any(|part| { matches!(part, Content::Text(text) if text.contains("nested")) }));
        assert_eq!(m.diagnostics[0].lang.as_deref(), Some("fr"));
        assert_eq!(m.properties[0].role.as_deref(), Some("r"));
        assert_eq!(m.properties[0].scheme.as_deref(), Some("urn:s"));
    }

    #[test]
    fn rejects_invalid_children_at_each_schema_level() {
        for (container, expected) in [
            ("<phase id='x'><title/></phase>", "inside <phase>"),
            ("<pattern><diagnostics/></pattern>", "inside <pattern>"),
            (
                "<pattern><rule context='a'><title/></rule></pattern>",
                "inside <rule>",
            ),
        ] {
            let message = error(&format!(
                r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">{container}<pattern><rule context="fallback"><assert test="true()">m</assert></rule></pattern></schema>"#
            ));
            assert!(message.contains(expected), "{message}");
        }
    }

    #[test]
    fn rejects_incomplete_abstract_constructs_and_unresolved_includes() {
        for (body, expected) in [
            ("<ns uri='urn:x'/>", "@prefix"),
            ("<ns prefix='x'/>", "@uri"),
            ("<let value='1'/>", "@name"),
            ("<phase><active pattern='p'/></phase>", "@id"),
            ("<phase id='p'><active/></phase>", "@pattern"),
            ("<phase id='p'><let value='1'/></phase>", "@name"),
            (
                "<pattern abstract='true'/>",
                "abstract pattern needs an @id",
            ),
            ("<pattern is-a='base'><param value='x'/></pattern>", "@name"),
            (
                "<pattern is-a='base'><param name='' value='x'/></pattern>",
                "empty",
            ),
            ("<pattern is-a='base'><param name='x'/></pattern>", "@value"),
            ("<key match='a' use='@id'/>", "@name"),
            ("<key name='k' use='@id'/>", "@match"),
            ("<key name='k' match='a'/>", "@use"),
            (
                "<pattern is-a='base'><rule context='a'/></pattern>",
                "may contain only <param>",
            ),
            ("<pattern><let value='1'/></pattern>", "@name"),
            (
                "<pattern><rule abstract='true'/></pattern>",
                "abstract rule needs an @id",
            ),
            (
                "<pattern><rule context='a'><let value='1'/></rule></pattern>",
                "@name",
            ),
            (
                "<pattern><rule context='a'><report/></rule></pattern>",
                "@test",
            ),
            (
                "<pattern><rule context='a'><extends/></rule></pattern>",
                "needs @rule or @href",
            ),
            ("<include href='x.sch'/>", "survived resolution"),
            ("<diagnostics><diagnostic/></diagnostics>", "@id"),
            ("<properties><property/></properties>", "@id"),
        ] {
            let message = error(&format!(
                r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">{body}</schema>"#
            ));
            assert!(message.contains(expected), "{message}");
        }
    }

    #[test]
    fn schematron_root_must_actually_be_schema() {
        let message = error(
            r#"<pattern xmlns="http://purl.oclc.org/dsdl/schematron"><rule context="a"/></pattern>"#,
        );
        assert!(message.contains("root element of a schema"), "{message}");
    }
}
