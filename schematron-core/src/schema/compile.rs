//! Pass 5 of schema compilation, and the public [`Schema`] type.
//!
//! Every XPath expression in the schema is parsed **once**, here, and cached.
//! Two things follow. A syntax error, an unknown function, or an undeclared
//! namespace prefix is reported when the schema loads, naming the element it
//! is in — not silently at validation time on somebody else's document. And
//! validating a thousand documents parses each expression once, not a
//! thousand times.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use super::expand::{expand, Expansion, LocatedRule};
use super::include::resolve_includes;
use super::model::{
    Assertion, Content, Let, LetValue, Paragraph, Pattern, QueryBinding, Rule, SchemaModel,
};
use super::parse::parse_schema;
use super::resolver::{FileResolver, SharedResolver};
use crate::error::{Error, Result};
use crate::xml::Document;
use crate::xpath::types::{check_atomic_type, XML_SCHEMA_NAMESPACE, XPATH_FUNCTIONS_NAMESPACE};
use crate::xpath::{
    check_function, Axis, BinaryOp, Expr, ItemType, NameTest, Namespaces, NodeTest, PathStart,
    TypeOp, XPathVersion,
};

/// How to load a schema.
///
/// # Examples
///
/// ```
/// use std::sync::Arc;
/// use schematron_core::schema::{MemoryResolver, SchemaOptions};
///
/// let options = SchemaOptions::new()
///     .with_resolver(Arc::new(MemoryResolver::new().with("common.sch", "<p/>")))
///     .with_max_include_depth(8);
/// assert_eq!(options.max_include_depth, 8);
/// ```
#[derive(Clone)]
pub struct SchemaOptions {
    /// The base URI that relative `include` hrefs resolve against.
    pub base_uri: Option<String>,
    /// How `include` and `extends href` fetch their targets.
    pub resolver: SharedResolver,
    /// How deeply includes may nest before it is treated as a runaway.
    pub max_include_depth: usize,
    /// Compile a schema whose `queryBinding` this crate does not implement.
    ///
    /// Off by default: running an `xslt2` schema through an XPath 1.0 engine
    /// gives wrong answers quietly. Turn it on for the common case of a
    /// schema that declares `xslt2` but only uses XPath 1.0 constructs — any
    /// construct that really is XPath 2.0 will still fail to compile, with a
    /// message naming it.
    pub allow_unknown_query_binding: bool,
}

impl std::fmt::Debug for SchemaOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SchemaOptions")
            .field("base_uri", &self.base_uri)
            .field("max_include_depth", &self.max_include_depth)
            .field(
                "allow_unknown_query_binding",
                &self.allow_unknown_query_binding,
            )
            .finish_non_exhaustive()
    }
}

impl Default for SchemaOptions {
    fn default() -> Self {
        Self {
            base_uri: None,
            resolver: Arc::new(FileResolver::new()),
            max_include_depth: 64,
            allow_unknown_query_binding: false,
        }
    }
}

impl SchemaOptions {
    /// Default options: filesystem resolution, strict query binding.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the base URI for relative includes.
    #[must_use]
    pub fn with_base_uri(mut self, uri: impl Into<String>) -> Self {
        self.base_uri = Some(uri.into());
        self
    }

    /// Sets the resolver.
    #[must_use]
    pub fn with_resolver(mut self, resolver: SharedResolver) -> Self {
        self.resolver = resolver;
        self
    }

    /// Sets the include depth limit.
    #[must_use]
    pub fn with_max_include_depth(mut self, depth: usize) -> Self {
        self.max_include_depth = depth;
        self
    }

    /// Allows an unsupported `queryBinding` to compile anyway.
    #[must_use]
    pub fn with_allow_unknown_query_binding(mut self, allow: bool) -> Self {
        self.allow_unknown_query_binding = allow;
        self
    }
}

/// A compiled Schematron schema, ready to validate documents.
///
/// Compiling is the expensive part; validating is not. Compile once and reuse.
/// `Schema` is immutable and `Send + Sync`, so one schema can validate
/// documents on many threads at the same time.
///
/// # Examples
///
/// ```
/// use schematron_core::{Document, Schema};
///
/// let schema = Schema::from_str(r#"
///     <schema xmlns="http://purl.oclc.org/dsdl/schematron">
///       <pattern>
///         <rule context="line">
///           <assert test="number(@qty) &gt; 0">Quantity must be positive.</assert>
///         </rule>
///       </pattern>
///     </schema>
/// "#)?;
///
/// let document = Document::from_str("<order><line qty='-1'/></order>")?;
/// let report = schema.validate(&document)?;
/// assert_eq!(report.count_failures(), 1);
/// # Ok::<(), schematron_core::Error>(())
/// ```
#[derive(Debug, Clone)]
pub struct Schema {
    pub(crate) model: SchemaModel,
    pub(crate) expressions: HashMap<String, Expr>,
    pub(crate) namespaces: Namespaces,
    /// Kept for `pattern/@documents` and XPath `document()`, both of which
    /// fetch documents at validation time rather than at compile time.
    pub(crate) resolver: SharedResolver,
    /// The XPath version every expression in this schema is compiled and
    /// evaluated as, taken from the query binding.
    pub(crate) version: XPathVersion,
    /// Whether any expression calls XPath `document()`.
    ///
    /// Recorded at compile time so that the overwhelmingly common case — a
    /// schema that does not — pays nothing for the machinery that supports
    /// it. See `spec/xpath/`.
    pub(crate) uses_document_function: bool,
    /// Why streaming validation refuses this schema, or `None` when it
    /// qualifies. Computed once at compile time — same reasoning as
    /// `uses_document_function` — so `--stream`/`validate_streaming` can
    /// fail immediately, naming the reason, rather than partway through a
    /// large document. See `spec/streaming/`.
    pub(crate) streaming_ineligible_reason: Option<String>,
    /// What the linter needs to know about the abstractions that are gone.
    pub(crate) expansion: Expansion,
}

impl Schema {
    /// Compiles a schema from source text.
    ///
    /// Named `from_str` rather than implementing [`std::str::FromStr`]
    /// deliberately: the trait's signature has no room for
    /// [`SchemaOptions`], and a schema that cannot resolve its includes is
    /// not much use.
    ///
    /// # Errors
    ///
    /// Returns [`Error::XmlParse`] if the schema is not well-formed XML,
    /// [`Error::Schema`] if it is not a valid Schematron schema, and
    /// [`Error::XPathSyntax`] if any expression in it does not compile.
    #[allow(clippy::should_implement_trait)] // See the note above.
    pub fn from_str(source: &str) -> Result<Schema> {
        Schema::from_str_with(source, &SchemaOptions::default())
    }

    /// Compiles a schema from source text, with options.
    ///
    /// # Errors
    ///
    /// As [`Schema::from_str`], plus [`Error::Resolve`],
    /// [`Error::IncludeCycle`], and [`Error::IncludeDepth`] from include
    /// resolution.
    pub fn from_str_with(source: &str, options: &SchemaOptions) -> Result<Schema> {
        let mut document = Document::from_str(source)?;
        if let Some(base) = &options.base_uri {
            document.set_base_uri(base.clone());
        }
        Schema::from_document(&document, options)
    }

    /// Reads and compiles a schema from a file.
    ///
    /// The file's path becomes the base URI, so relative includes resolve
    /// against the directory the schema lives in.
    ///
    /// # Errors
    ///
    /// As [`Schema::from_str_with`], plus [`Error::Io`] if the file cannot be
    /// read.
    pub fn from_path<P: AsRef<Path>>(path: P) -> Result<Schema> {
        Schema::from_document(&Document::from_path(path)?, &SchemaOptions::default())
    }

    /// Compiles a schema from an already-parsed XML document.
    ///
    /// # Errors
    ///
    /// As [`Schema::from_str_with`].
    pub fn from_document(document: &Document, options: &SchemaOptions) -> Result<Schema> {
        let resolved = resolve_includes(
            document,
            options.resolver.as_ref(),
            options.max_include_depth,
        )?;
        let (mut model, let_order) = parse_schema(&resolved)?;

        if !model.query_binding.is_supported() && !options.allow_unknown_query_binding {
            return Err(Error::UnsupportedQueryBinding {
                binding: model.query_binding.as_str().unwrap_or_default().to_string(),
            });
        }

        let version = model.query_binding.version();
        let has_parameters = model.patterns.iter().any(|pattern| pattern.is_abstract);
        let mut expansion = expand(&mut model, &let_order)?;
        let unused_rules = std::mem::take(&mut expansion.unused_rules);

        let mut namespaces = Namespaces::new();
        for ns in &model.namespaces {
            namespaces.insert(ns.prefix.clone(), ns.uri.clone());
        }

        let mut schema = Schema {
            model,
            expressions: HashMap::new(),
            namespaces,
            resolver: Arc::clone(&options.resolver),
            version,
            uses_document_function: false,
            streaming_ineligible_reason: None,
            expansion,
        };
        schema.streaming_ineligible_reason = streaming_ineligibility_reason(&schema);
        schema.compile_expressions()?;
        check_unused_rules(&unused_rules, has_parameters)?;
        schema.check_references()?;
        Ok(schema)
    }

    /// Parses every expression in the schema, once.
    fn compile_expressions(&mut self) -> Result<()> {
        let mut work: Vec<(String, String, bool)> = Vec::new();

        for binding in &self.model.lets {
            collect_let(binding, "schema", &mut work);
        }
        for phase in &self.model.phases {
            let location = format!("phase[@id='{}']", phase.id);
            for binding in &phase.lets {
                collect_let(binding, &location, &mut work);
            }
        }
        for (index, pattern) in self.model.patterns.iter().enumerate() {
            collect_pattern(pattern, index, &mut work);
        }
        for key in &self.model.keys {
            let location = format!("key[@name='{}']", key.name);
            work.push((
                key.match_pattern.clone(),
                format!("{location}/@match"),
                true,
            ));
            work.push((
                key.use_expression.clone(),
                format!("{location}/@use"),
                false,
            ));
        }
        for diagnostic in &self.model.diagnostics {
            let location = format!("diagnostic[@id='{}']", diagnostic.id);
            collect_content(&diagnostic.content, &location, &mut work);
        }
        for property in &self.model.properties {
            let location = format!("property[@id='{}']", property.id);
            collect_content(&property.content, &location, &mut work);
        }

        // Every name any `let` binds, at any scope. Checking against the
        // union rather than the exact scope keeps the check free of false
        // positives; see `spec/parsing/`.
        let bindable = self.bindable_names();

        // An annotation must compile, but cannot force document loading
        // or disqualify a record-local schema from streaming.
        let executable = work.len();
        collect_annotations(&self.model, &mut work);
        for (index, (source, location, is_pattern)) in work.into_iter().enumerate() {
            // Generated and expanded schemas repeat expressions. Parsing, and
            // the checks that depend only on the source, run once. Those that
            // depend on the use run every time.
            if !self.expressions.contains_key(&source) {
                let expr = self.compile_one(&source, &location)?;
                Schema::check_variables(&expr, &source, &location, &bindable, &mut Vec::new())?;
                if index < executable && calls_document_function(&expr) {
                    self.uses_document_function = true;
                }
                self.expressions.insert(source.clone(), expr);
            }
            let expr = &self.expressions[&source];
            if is_pattern {
                check_match_pattern(expr, &source, &location)?;
                refuse_current(expr, &source, &location)?;
            }
            if index < executable && self.streaming_ineligible_reason.is_none() {
                let reason = if is_pattern {
                    streaming_context_reason(expr)
                } else {
                    streaming_unsafe_construct(expr)
                };
                if let Some(reason) = reason {
                    self.streaming_ineligible_reason =
                        Some(format!("{location} uses {reason} in {source:?}"));
                }
            }
        }
        Ok(())
    }

    /// Every name a `let` binds anywhere in the schema, at any scope.
    fn bindable_names(&self) -> std::collections::HashSet<String> {
        let model = &self.model;
        let mut names: std::collections::HashSet<String> = std::collections::HashSet::new();

        let mut add = |lets: &[Let]| {
            for binding in lets {
                names.insert(binding.name.clone());
            }
        };
        add(&model.lets);
        for phase in &model.phases {
            add(&phase.lets);
        }
        for pattern in &model.patterns {
            add(&pattern.lets);
            for rule in &pattern.rules {
                add(&rule.lets);
            }
        }
        names
    }

    /// Reports a `$name` that nothing anywhere could bind.
    ///
    /// `enclosing` carries the variables an XPath 2.0 `for`, `some` or
    /// `every` binds around this point, which are scoped to the expression
    /// rather than to the schema.
    // Keeping the exhaustive expression walk together makes new AST variants
    // fail compilation here instead of silently escaping scope validation.
    #[allow(clippy::too_many_lines)]
    fn check_variables(
        expr: &Expr,
        source: &str,
        location: &str,
        bindable: &std::collections::HashSet<String>,
        enclosing: &mut Vec<String>,
    ) -> Result<()> {
        match expr {
            Expr::Literal(_) | Expr::Number(_, _) | Expr::NamedFunctionRef { .. } => {}

            Expr::Variable(name) => {
                let name = name.to_string();
                if bindable.contains(&name) || enclosing.contains(&name) {
                    return Ok(());
                }
                let mut known: Vec<&str> = bindable.iter().map(String::as_str).collect();
                known.extend(enclosing.iter().map(String::as_str));
                known.sort_unstable();
                return Err(Error::xpath_syntax(
                    location,
                    source,
                    0,
                    format!(
                        "no <let> anywhere in this schema binds ${name}{}",
                        if known.is_empty() {
                            "; the schema declares no variables".to_string()
                        } else {
                            format!("; it declares: {}", known.join(", "))
                        }
                    ),
                ));
            }

            Expr::Negate(inner) => {
                Schema::check_variables(inner, source, location, bindable, enclosing)?;
            }
            Expr::Binary(_, left, right) => {
                Schema::check_variables(left, source, location, bindable, enclosing)?;
                Schema::check_variables(right, source, location, bindable, enclosing)?;
            }
            Expr::Chain(first, rest) => {
                Schema::check_variables(first, source, location, bindable, enclosing)?;
                for (_, operand) in rest {
                    Schema::check_variables(operand, source, location, bindable, enclosing)?;
                }
            }
            Expr::Function { args, .. } => {
                for arg in args {
                    Schema::check_variables(arg, source, location, bindable, enclosing)?;
                }
            }
            Expr::TypeOp { value, .. } => {
                Schema::check_variables(value, source, location, bindable, enclosing)?;
            }
            Expr::Sequence(members) => {
                for member in members {
                    Schema::check_variables(member, source, location, bindable, enclosing)?;
                }
            }
            Expr::Range(from, to) => {
                Schema::check_variables(from, source, location, bindable, enclosing)?;
                Schema::check_variables(to, source, location, bindable, enclosing)?;
            }
            Expr::If {
                condition,
                then_branch,
                else_branch,
            } => {
                Schema::check_variables(condition, source, location, bindable, enclosing)?;
                Schema::check_variables(then_branch, source, location, bindable, enclosing)?;
                Schema::check_variables(else_branch, source, location, bindable, enclosing)?;
            }

            // These each bind one variable for part of themselves — `for`'s
            // `body`, `let`'s `body`, a quantifier's `test` — so share the
            // push/check/pop shape via `check_binding`.
            Expr::For {
                variable,
                input,
                body,
            } => {
                Schema::check_binding(
                    input, variable, body, source, location, bindable, enclosing,
                )?;
            }
            Expr::Let {
                variable,
                value,
                body,
            } => {
                Schema::check_binding(
                    value, variable, body, source, location, bindable, enclosing,
                )?;
            }
            Expr::Quantified {
                variable,
                input,
                test,
                ..
            } => {
                Schema::check_binding(
                    input, variable, test, source, location, bindable, enclosing,
                )?;
            }

            Expr::InlineFunction { .. } | Expr::DynamicCall { .. } | Expr::Arrow(_) => {
                Schema::check_variables_v3(expr, source, location, bindable, enclosing)?;
            }

            Expr::Path(path) => {
                if let PathStart::Expr(start, predicates) = &path.start {
                    Schema::check_variables(start, source, location, bindable, enclosing)?;
                    for predicate in predicates {
                        Schema::check_variables(predicate, source, location, bindable, enclosing)?;
                    }
                }
                for step in &path.steps {
                    for predicate in &step.predicates {
                        Schema::check_variables(predicate, source, location, bindable, enclosing)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// `Expr::InlineFunction` and `Expr::DynamicCall`'s own check, split out
    /// of `check_variables` to keep that function under the line-count
    /// lint. An inline function's parameters bind new variables for its
    /// body, same as `for`'s and the quantifiers' bound variable above; a
    /// dynamic call's target and arguments are ordinary sub-expressions.
    fn check_variables_v3(
        expr: &Expr,
        source: &str,
        location: &str,
        bindable: &std::collections::HashSet<String>,
        enclosing: &mut Vec<String>,
    ) -> Result<()> {
        match expr {
            Expr::InlineFunction { params, body } => {
                let pushed = params.len();
                enclosing.extend(params.iter().cloned());
                let checked = Schema::check_variables(body, source, location, bindable, enclosing);
                enclosing.truncate(enclosing.len() - pushed);
                checked
            }
            Expr::DynamicCall { function, args } => {
                Schema::check_variables(function, source, location, bindable, enclosing)?;
                for arg in args {
                    Schema::check_variables(arg, source, location, bindable, enclosing)?;
                }
                Ok(())
            }
            // Pure sugar around the `Function` or `DynamicCall` above that
            // the parser already built — see `Expr::Arrow`'s doc comment —
            // so checking its variables is exactly checking the call it
            // holds.
            Expr::Arrow(called) => {
                Schema::check_variables(called, source, location, bindable, enclosing)
            }
            _ => unreachable!("caller matches only these three XPath 3.0 variants"),
        }
    }

    /// Checks a construct that binds one variable for part of itself:
    /// `for`'s `body`, `let`'s `body`, and a quantifier's `test` — `outer`
    /// is checked without the binding in scope, `inner` with `variable`
    /// pushed onto `enclosing`, popped again whatever `inner`'s check
    /// returns. Split out of `check_variables` to keep it under the
    /// line-count lint; three call sites share it instead of each
    /// duplicating the push/check/pop.
    fn check_binding(
        outer: &Expr,
        variable: &NameTest,
        inner: &Expr,
        source: &str,
        location: &str,
        bindable: &std::collections::HashSet<String>,
        enclosing: &mut Vec<String>,
    ) -> Result<()> {
        Schema::check_variables(outer, source, location, bindable, enclosing)?;
        enclosing.push(variable.to_string());
        let checked = Schema::check_variables(inner, source, location, bindable, enclosing);
        enclosing.pop();
        checked
    }

    /// The name this crate knows a function by: `exists` for `fn:exists`, and
    /// `xs:date` for `xsd:date` where `xsd` is bound to the XML Schema
    /// namespace. `fn` needs no declaration, as `xs` does not. XPath 1.0 has
    /// neither namespace.
    fn canonical_function(&self, name: &str) -> Option<String> {
        if !self.version.is_v2() {
            return None;
        }
        let (prefix, local) = name.split_once(':')?;
        match self.namespaces.resolve(prefix) {
            Some(XPATH_FUNCTIONS_NAMESPACE) => Some(local.to_string()),
            Some(XML_SCHEMA_NAMESPACE) => Some(format!("xs:{local}")),
            None if prefix == "fn" => Some(local.to_string()),
            _ => None,
        }
    }

    fn compile_one(&self, source: &str, location: &str) -> Result<Expr> {
        let (expr, v2_spelling) =
            crate::xpath::parse_with_flags(source, &|name| self.canonical_function(name)).map_err(
                |error| Error::xpath_syntax(location, source, error.position, error.message),
            )?;
        if let Some(spelling) = v2_spelling {
            self.require_v2(spelling, source, location)?;
        }
        self.check_expression(&expr, source, location)?;
        Ok(expr)
    }

    /// Walks an expression, checking what can be checked without a document:
    /// function names and arities, and namespace prefixes.
    fn check_expression(&self, expr: &Expr, source: &str, location: &str) -> Result<()> {
        match expr {
            // Literals need no checking. Variable references are checked
            // separately, by `check_variables`, which needs the set of names
            // the schema binds.
            Expr::Literal(_) | Expr::Number(_, _) | Expr::Variable(_) => {}
            Expr::Negate(inner) => self.check_expression(inner, source, location)?,
            Expr::Binary(op, left, right) => {
                self.check_binary_op_version(*op, source, location)?;
                self.check_expression(left, source, location)?;
                self.check_expression(right, source, location)?;
            }
            Expr::Chain(first, rest) => {
                self.check_expression(first, source, location)?;
                // Every operator in the chain is gated by the query binding,
                // not only the first.
                for (op, operand) in rest {
                    self.check_binary_op_version(*op, source, location)?;
                    self.check_expression(operand, source, location)?;
                }
            }
            Expr::Function { name, args } => {
                self.check_call(name, args, source, location)?;
                for arg in args {
                    self.check_expression(arg, source, location)?;
                }
            }
            Expr::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.require_v2("`if (…) then … else …`", source, location)?;
                self.check_expression(condition, source, location)?;
                self.check_expression(then_branch, source, location)?;
                self.check_expression(else_branch, source, location)?;
            }
            Expr::TypeOp {
                op,
                value,
                sequence_type,
            } => {
                self.check_type_operator(*op, &sequence_type.item_type, source, location)?;
                self.check_expression(value, source, location)?;
            }
            Expr::Sequence(members) => {
                self.require_v2("a sequence written with `,`", source, location)?;
                for member in members {
                    self.check_expression(member, source, location)?;
                }
            }
            Expr::Range(from, to) => {
                self.require_v2("the `to` range operator", source, location)?;
                self.check_expression(from, source, location)?;
                self.check_expression(to, source, location)?;
            }
            Expr::For { input, body, .. } => {
                self.require_v2("`for … in … return …`", source, location)?;
                self.check_expression(input, source, location)?;
                self.check_expression(body, source, location)?;
            }
            Expr::Let { value, body, .. } => {
                self.require_v3("`let $v := … return …`", source, location)?;
                self.check_expression(value, source, location)?;
                self.check_expression(body, source, location)?;
            }
            Expr::Quantified {
                quantifier,
                input,
                test,
                ..
            } => {
                self.require_v2(
                    &format!("`{} … in … satisfies …`", quantifier.as_str()),
                    source,
                    location,
                )?;
                self.check_expression(input, source, location)?;
                self.check_expression(test, source, location)?;
            }
            Expr::InlineFunction { .. }
            | Expr::NamedFunctionRef { .. }
            | Expr::DynamicCall { .. } => {
                self.check_v3_expression(expr, source, location)?;
            }
            // The wrapper's own gate, checked before recursing into the
            // `Function` or `DynamicCall` it holds — so `X => f()` under a
            // 1.0/2.0 binding is refused as the arrow operator, not
            // whatever `f()` on its own would have been.
            Expr::Arrow(called) => {
                self.require_v3("the arrow operator `=>`", source, location)?;
                self.check_expression(called, source, location)?;
            }

            Expr::Path(path) => {
                if let PathStart::Expr(start, predicates) = &path.start {
                    self.check_expression(start, source, location)?;
                    for predicate in predicates {
                        self.check_expression(predicate, source, location)?;
                    }
                }
                for step in &path.steps {
                    self.check_node_test(&step.node_test, source, location)?;
                    for predicate in &step.predicates {
                        self.check_expression(predicate, source, location)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// The XPath 3.0 constructs' own check, split out of `check_expression`
    /// to keep that function under the line-count lint — each still needs a
    /// 3.0 binding, and a named function reference additionally needs to
    /// name a real function at the arity written.
    fn check_v3_expression(&self, expr: &Expr, source: &str, location: &str) -> Result<()> {
        match expr {
            Expr::InlineFunction { body, .. } => {
                self.require_v3("an inline function expression", source, location)?;
                self.check_expression(body, source, location)?;
            }
            Expr::NamedFunctionRef { name, arity } => {
                self.require_v3("a named function reference", source, location)?;
                check_function(name, *arity, self.version)
                    .map_err(|message| Error::xpath_syntax(location, source, 0, message))?;
            }
            Expr::DynamicCall { function, args } => {
                self.require_v3("a dynamic function call", source, location)?;
                self.check_expression(function, source, location)?;
                for arg in args {
                    self.check_expression(arg, source, location)?;
                }
            }
            _ => unreachable!("caller matches only the three XPath 3.0 variants"),
        }
        Ok(())
    }

    /// Checks a function call's name, arity and any literal regular expression.
    fn check_call(&self, name: &str, args: &[Expr], source: &str, location: &str) -> Result<()> {
        check_function(name, args.len(), self.version)
            .map_err(|message| Error::xpath_syntax(location, source, 0, message))?;
        check_literal_regex(name, args, source, location)
    }

    /// Checks the type a type operator names: its prefix must be declared, and
    /// an atomic type must be one this crate can answer for.
    ///
    /// `xs` needs no declaration, as for the `xs:date()` constructors, but
    /// one that binds it to something else is respected.
    fn check_type_operator(
        &self,
        op: TypeOp,
        item_type: &ItemType,
        source: &str,
        location: &str,
    ) -> Result<()> {
        self.require_v2(&format!("`{}`", op.as_str()), source, location)?;
        let syntax = |message: String| Error::xpath_syntax(location, source, 0, message);
        match item_type {
            ItemType::Atomic(written) => {
                let local = match written.split_once(':') {
                    Some((prefix, local)) => {
                        if prefix != "xs" || self.namespaces.resolve(prefix).is_some() {
                            self.check_prefix(prefix, source, location)?;
                            if self.namespaces.resolve(prefix) != Some(XML_SCHEMA_NAMESPACE) {
                                return Err(syntax(format!(
                                    "{written} is not an XML Schema type: the prefix {prefix:?} \
                                     is not bound to {XML_SCHEMA_NAMESPACE}"
                                )));
                            }
                        }
                        local
                    }
                    None => written,
                };
                check_atomic_type(local, op.takes_single_type()).map_err(syntax)
            }
            ItemType::Node {
                name:
                    Some(NameTest {
                        prefix: Some(prefix),
                        ..
                    }),
                ..
            } => self.check_prefix(prefix, source, location),
            _ => Ok(()),
        }
    }

    /// Checks one step's node test: prefixes must be declared, and a kind
    /// test needs an XPath 2.0 binding.
    fn check_node_test(&self, test: &NodeTest, source: &str, location: &str) -> Result<()> {
        match test {
            // An EQName carries its namespace URI outright — nothing to
            // resolve, so no `check_prefix` call, only the version gate.
            NodeTest::Name(NameTest { uri: Some(_), .. }) => {
                self.require_v3("an EQName (Q{uri}local)", source, location)
            }
            NodeTest::Name(NameTest {
                prefix: Some(prefix),
                ..
            })
            | NodeTest::NamespaceWildcard(prefix) => self.check_prefix(prefix, source, location),
            // A kind test as a node test is XPath 2.0. The lexer recognises
            // it whatever the binding, so that a 1.0 schema is told what it
            // wrote rather than being told `element` is an unknown function.
            NodeTest::Kind { kind, name } => {
                let written = match kind {
                    crate::xml::NodeKind::Element => "element",
                    crate::xml::NodeKind::Attribute => "attribute",
                    _ => "document-node",
                };
                self.require_v2(&format!("the {written}() kind test"), source, location)?;
                if let Some(NameTest {
                    prefix: Some(prefix),
                    ..
                }) = name
                {
                    self.check_prefix(prefix, source, location)?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Rejects an XPath 2.0 construct under an XPath 1.0 query binding.
    ///
    /// Keeping this in one place means every 2.0 construct refuses the same
    /// way and says the same thing about how to enable it.
    fn require_v2(&self, construct: &str, source: &str, location: &str) -> Result<()> {
        if self.version.is_v2() {
            return Ok(());
        }
        Err(Error::xpath_syntax(
            location,
            source,
            0,
            format!(
                "{construct} is XPath 2.0 syntax; this schema's query binding is \
                 XPath 1.0. Set queryBinding=\"xslt2\" to use it, and see \
                 spec/xpath2/ for what that enables."
            ),
        ))
    }

    /// Rejects an XPath 3.0 construct under an XPath 1.0 or 2.0 query
    /// binding. See [`Schema::require_v2`], which this mirrors.
    fn require_v3(&self, construct: &str, source: &str, location: &str) -> Result<()> {
        if self.version.is_v3() {
            return Ok(());
        }
        Err(Error::xpath_syntax(
            location,
            source,
            0,
            format!(
                "{construct} is XPath 3.0 syntax; this schema's query binding is \
                 {}. Set queryBinding=\"xslt3\" to use it, and see spec/xpath3/ \
                 for what that enables.",
                self.version.as_str()
            ),
        ))
    }

    /// The version gate for one [`Expr::Binary`] operator, split out of
    /// `check_expression` to keep that function under the line-count lint.
    /// Every operator with a version requirement is a single `require_v2`
    /// or `require_v3` call; the ordinary 1.0 operators (`+`, `=`, `|`, …)
    /// need none and fall through.
    fn check_binary_op_version(&self, op: BinaryOp, source: &str, location: &str) -> Result<()> {
        if op.is_value_comparison() {
            self.require_v2(
                &format!("the `{}` value comparison", op.as_str()),
                source,
                location,
            )?;
        }
        if op.is_node_comparison() {
            self.require_v2(
                &format!("the `{}` node comparison", op.as_str()),
                source,
                location,
            )?;
        }
        if matches!(
            op,
            BinaryOp::IntegerDivide | BinaryOp::Intersect | BinaryOp::Except
        ) {
            self.require_v2(&format!("the `{}` operator", op.as_str()), source, location)?;
        }
        if op == BinaryOp::PathStep {
            self.require_v2(
                "a function call or an expression in parentheses as a step of a path",
                source,
                location,
            )?;
        }
        if op.is_string_concat() {
            self.require_v3("the `||` string concatenation operator", source, location)?;
        }
        if op.is_simple_map() {
            self.require_v3("the `!` simple map operator", source, location)?;
        }
        Ok(())
    }

    fn check_prefix(&self, prefix: &str, source: &str, location: &str) -> Result<()> {
        if self.namespaces.resolve(prefix).is_some() {
            return Ok(());
        }
        let declared: Vec<&str> = self
            .model
            .namespaces
            .iter()
            .map(|n| n.prefix.as_str())
            .collect();
        Err(Error::xpath_syntax(
            location,
            source,
            0,
            format!(
                "namespace prefix {prefix:?} is not declared; add <ns prefix=\"{prefix}\" uri=\"…\"/> \
                 to the schema{}",
                if declared.is_empty() {
                    ", which currently declares none".to_string()
                } else {
                    format!(", which declares: {}", declared.join(", "))
                }
            ),
        ))
    }

    /// Checks that every id an assertion references actually exists.
    fn check_references(&self) -> Result<()> {
        for pattern in &self.model.patterns {
            for rule in &pattern.rules {
                for assertion in rule.assertions() {
                    for id in &assertion.diagnostics {
                        if self.model.diagnostic(id).is_none() {
                            return Err(Error::schema(
                                assertion.kind.as_str(),
                                pattern.id.clone(),
                                format!("no <diagnostic> with @id={id:?}"),
                            ));
                        }
                    }
                    for id in &assertion.properties {
                        if self.model.property(id).is_none() {
                            return Err(Error::schema(
                                assertion.kind.as_str(),
                                pattern.id.clone(),
                                format!("no <property> with @id={id:?}"),
                            ));
                        }
                    }
                }
            }
        }
        for phase in &self.model.phases {
            for active in &phase.actives {
                if self.model.pattern(active).is_none() {
                    return Err(Error::schema(
                        "active",
                        Some(format!("phase[@id='{}']", phase.id)),
                        format!(
                            "no <pattern> with @id={active:?}; an abstract pattern \
                             cannot be activated either, since it never runs"
                        ),
                    ));
                }
            }
        }
        // Identifiers must be unique so references and lookups are unambiguous.
        check_unique_id(
            self.model.keys.iter().map(|k| k.name.as_str()),
            "key",
            "name",
            "two keys share this name; a lookup would be ambiguous",
        )?;
        check_unique_id(
            self.model.phases.iter().map(|p| p.id.as_str()),
            "phase",
            "id",
            "two phases share this @id",
        )?;
        check_unique_id(
            self.model.diagnostics.iter().map(|d| d.id.as_str()),
            "diagnostic",
            "id",
            "two diagnostics share this @id",
        )?;
        check_unique_id(
            self.model.properties.iter().map(|p| p.id.as_str()),
            "property",
            "id",
            "two properties share this @id",
        )?;
        for (index, ns) in self.model.namespaces.iter().enumerate() {
            if self.model.namespaces[..index]
                .iter()
                .any(|earlier| earlier.prefix == ns.prefix && earlier.uri != ns.uri)
            {
                return Err(Error::schema(
                    "ns",
                    Some(format!("ns[@prefix='{}']", ns.prefix)),
                    "two <ns> declarations bind this prefix to different URIs",
                ));
            }
        }
        if let Some(default) = &self.model.default_phase {
            if self.model.phase(default).is_none() {
                return Err(Error::schema(
                    "schema",
                    None,
                    format!("@defaultPhase names {default:?}, which is not a declared <phase>"),
                ));
            }
        }
        Ok(())
    }

    /// Validates a document against this schema, using default options.
    ///
    /// # Errors
    ///
    /// Returns [`Error::XPathEval`] if an expression fails at runtime, and
    /// [`Error::UnknownPhase`] if a phase was named that does not exist. A
    /// document that simply breaks the rules is *not* an error: that is a
    /// [`Report`](crate::Report) with failures in it.
    pub fn validate(&self, document: &Document) -> Result<crate::Report> {
        self.validate_with(document, &crate::ValidateOptions::new())
    }

    /// Validates a document against this schema, with options.
    ///
    /// # Errors
    ///
    /// As [`Schema::validate`].
    pub fn validate_with(
        &self,
        document: &Document,
        options: &crate::ValidateOptions,
    ) -> Result<crate::Report> {
        crate::validate::validate(self, document, options, None)
    }

    /// Validates and returns the zero-based active pattern index of each
    /// entry in [`Report::patterns`](crate::Report::patterns). A pattern
    /// with `@documents` may contribute zero or several entries, even when
    /// it has no ID. Indices follow schema order within the selected phase.
    ///
    /// # Errors
    ///
    /// As [`Schema::validate_with`].
    pub fn validate_with_pattern_indices(
        &self,
        document: &Document,
        options: &crate::ValidateOptions,
    ) -> Result<(crate::Report, Vec<usize>)> {
        let mut indices = Vec::new();
        let report = crate::validate::validate(self, document, options, Some(&mut indices))?;
        Ok((report, indices))
    }

    /// Validates a document read from `source` one record at a time, never
    /// materialising the whole document in memory.
    ///
    /// Use this for record-local rules and wrapper attribute checks.
    /// [`Schema::streaming_eligible`] checks the schema before reading.
    /// When a rule fires on the wrapper, a test or message that needs
    /// its children raises [`Error::Streaming`].
    ///
    /// Deliberately a hard error rather than a silent fallback to
    /// [`Schema::validate_with`] when a schema does not qualify: someone
    /// reaching for this specifically needed bounded memory, and a silent
    /// fallback could exhaust it instead of failing cleanly.
    ///
    /// # Errors
    ///
    /// [`Error::Streaming`] if this schema is not streaming-eligible, or if
    /// `options` asks for parallel pattern evaluation (the arena streaming
    /// reuses across records is not safe to share across threads). As
    /// [`Schema::validate_with`] otherwise, plus [`Error::XmlParse`] and
    /// [`Error::Io`] from reading `source`.
    pub fn validate_streaming<R: std::io::Read>(
        &self,
        source: R,
        options: &crate::ValidateOptions,
    ) -> Result<crate::Report> {
        crate::validate::validate_streaming(self, source, options)
    }

    /// Whether [`Schema::validate_streaming`] can validate a document
    /// against this schema at all, and why not when it can't.
    ///
    /// Checked once at compile time, not per call — see `spec/streaming/`
    /// for the exact list of disqualifying constructs.
    ///
    /// # Errors
    ///
    /// The reason streaming is refused, as plain text naming the construct
    /// or declaration responsible.
    pub fn streaming_eligible(&self) -> std::result::Result<(), &str> {
        match &self.streaming_ineligible_reason {
            None => Ok(()),
            Some(reason) => Err(reason.as_str()),
        }
    }

    /// The resolver used for `pattern/@documents`.
    pub(crate) fn resolver(&self) -> &dyn super::resolver::Resolver {
        self.resolver.as_ref()
    }

    /// A compiled expression, by its source text.
    pub(crate) fn expression(&self, source: &str) -> Result<&Expr> {
        self.expressions.get(source).ok_or_else(|| {
            Error::xpath_eval(
                source,
                "this expression was not compiled; this is a bug in the crate",
            )
        })
    }

    pub(crate) fn streaming_wrapper_expression(
        &self,
        source: &str,
        on_attribute: bool,
    ) -> Result<&Expr> {
        let expr = self.expression(source)?;
        if wrapper_expression(expr, on_attribute) {
            Ok(expr)
        } else {
            Err(Error::streaming(format!(
                "cannot evaluate {source:?} on the document wrapper before its children arrive"
            )))
        }
    }

    /// Whether any expression in this schema calls XPath `document()`.
    ///
    /// A schema that does not is validated against the caller's document
    /// directly; one that does needs a working copy of the tree that loaded
    /// documents can be merged into.
    #[must_use]
    pub fn uses_document_function(&self) -> bool {
        self.uses_document_function
    }

    /// The parsed model, after includes and abstractions are expanded.
    #[must_use]
    pub fn model(&self) -> &SchemaModel {
        &self.model
    }

    /// The namespace bindings every expression is evaluated against.
    #[must_use]
    pub fn namespaces(&self) -> &Namespaces {
        &self.namespaces
    }

    /// The schema's `@id`.
    #[must_use]
    pub fn id(&self) -> Option<&str> {
        self.model.id.as_deref()
    }

    /// The schema's title.
    #[must_use]
    pub fn title(&self) -> Option<&str> {
        self.model.title.as_deref()
    }

    /// The schema's `@schemaVersion`.
    #[must_use]
    pub fn schema_version(&self) -> Option<&str> {
        self.model.schema_version.as_deref()
    }

    /// The XPath version this schema's expressions use.
    #[must_use]
    pub fn version(&self) -> XPathVersion {
        self.version
    }

    /// The query language binding the schema declares.
    #[must_use]
    pub fn query_binding(&self) -> &QueryBinding {
        &self.model.query_binding
    }

    /// The identifiers of the schema's phases, in document order.
    pub fn phases(&self) -> impl Iterator<Item = &str> {
        self.model.phases.iter().map(|p| p.id.as_str())
    }

    /// The schema's `@defaultPhase`.
    #[must_use]
    pub fn default_phase(&self) -> Option<&str> {
        self.model.default_phase.as_deref()
    }

    /// The keys, indexed before any pattern runs.
    #[must_use]
    pub fn keys(&self) -> &[crate::schema::Key] {
        &self.model.keys
    }

    /// The patterns that will run, in order.
    #[must_use]
    pub fn patterns(&self) -> &[Pattern] {
        &self.model.patterns
    }
}

fn collect_let(binding: &Let, location: &str, work: &mut Vec<(String, String, bool)>) {
    match &binding.value {
        LetValue::Expression(expression) => work.push((
            expression.clone(),
            format!("{location}/let[@name='{}']", binding.name),
            false,
        )),
        LetValue::Content(content) => collect_content(
            content,
            &format!("{location}/let[@name='{}']", binding.name),
            work,
        ),
    }
}

/// Refuses a syntax error in an abstract rule that no rule extends.
///
/// Only syntax is checked. The variables, prefixes and functions such a rule
/// names may belong to a schema that shares this library and does extend it.
/// With `has_parameters`, a `$name` may be a parameter of an abstract pattern,
/// which can stand for any text.
fn check_unused_rules(rules: &[LocatedRule], has_parameters: bool) -> Result<()> {
    let mut work = Vec::new();
    for (location, rule) in rules {
        collect_rule(rule, location, &mut work);
    }
    for (source, location, _) in work {
        if has_parameters && source.contains('$') {
            continue;
        }
        crate::xpath::parse(&source).map_err(|error| {
            Error::xpath_syntax(&location, &source, error.position, error.message)
        })?;
    }
    Ok(())
}

/// Where a pattern is, for a message.
pub(super) fn pattern_location(pattern: &Pattern, index: usize) -> String {
    pattern.id.as_ref().map_or_else(
        || format!("pattern[{}]", index + 1),
        |id| format!("pattern[@id='{id}']"),
    )
}

fn collect_annotations(model: &SchemaModel, work: &mut Vec<(String, String, bool)>) {
    collect_content(&model.title_content, "schema/title", work);
    collect_paragraphs(&model.paragraphs, "schema", work);
    for phase in &model.phases {
        collect_paragraphs(
            &phase.paragraphs,
            &format!("phase[@id='{}']", phase.id),
            work,
        );
    }
    for (index, pattern) in model.patterns.iter().enumerate() {
        let location = pattern_location(pattern, index);
        collect_content(&pattern.title_content, &format!("{location}/title"), work);
        collect_paragraphs(&pattern.paragraphs, &location, work);
        for (i, rule) in pattern.rules.iter().enumerate() {
            collect_paragraphs(
                &rule.paragraphs,
                &format!("{location}/rule[{}]", i + 1),
                work,
            );
        }
    }
}

fn collect_paragraphs(
    paragraphs: &[Paragraph],
    location: &str,
    work: &mut Vec<(String, String, bool)>,
) {
    for (index, paragraph) in paragraphs.iter().enumerate() {
        collect_content(
            &paragraph.content,
            &format!("{location}/p[{}]", index + 1),
            work,
        );
    }
}

fn collect_pattern(pattern: &Pattern, index: usize, work: &mut Vec<(String, String, bool)>) {
    let location = pattern_location(pattern, index);
    if let Some(documents) = &pattern.documents {
        work.push((documents.clone(), format!("{location}/@documents"), false));
    }
    for binding in &pattern.lets {
        collect_let(binding, &location, work);
    }
    for rule in &pattern.rules {
        collect_rule(rule, &location, work);
    }
}

pub(crate) fn collect_rule(
    rule: &Rule,
    pattern_location: &str,
    work: &mut Vec<(String, String, bool)>,
) {
    let location = match (&rule.context, &rule.id) {
        (Some(context), _) => format!("{pattern_location}/rule[@context='{context}']"),
        (None, Some(id)) => format!("{pattern_location}/rule[@id='{id}']"),
        (None, None) => format!("{pattern_location}/rule"),
    };
    if let Some(context) = &rule.context {
        work.push((context.clone(), format!("{location}/@context"), true));
    }
    if let Some(subject) = &rule.subject {
        work.push((subject.clone(), format!("{location}/@subject"), false));
    }
    for binding in &rule.lets {
        collect_let(binding, &location, work);
    }
    for (index, assertion) in rule.assertions().enumerate() {
        collect_assertion(assertion, &location, index, work);
    }
}

fn collect_assertion(
    assertion: &Assertion,
    rule_location: &str,
    index: usize,
    work: &mut Vec<(String, String, bool)>,
) {
    let location = format!("{rule_location}/{}[{}]", assertion.kind.as_str(), index + 1);
    work.push((assertion.test.clone(), format!("{location}/@test"), false));
    if let Some(subject) = &assertion.subject {
        work.push((subject.clone(), format!("{location}/@subject"), false));
    }
    collect_content(&assertion.content, &location, work);
}

fn collect_content(content: &[Content], location: &str, work: &mut Vec<(String, String, bool)>) {
    for fragment in content {
        match fragment {
            // Literal text and a bare `<name/>` hold no expression to compile.
            Content::Text(_) | Content::Name { path: None } => {}
            Content::ValueOf { select } => {
                work.push((
                    select.clone(),
                    format!("{location}/value-of/@select"),
                    false,
                ));
            }
            Content::Name { path: Some(path) } => {
                work.push((path.clone(), format!("{location}/name/@path"), false));
            }
            Content::Emph(inner)
            | Content::Span { content: inner, .. }
            | Content::Dir { content: inner, .. } => collect_content(inner, location, work),
        }
    }
}

/// Compiles a literal regular expression argument, so that a malformed
/// pattern written into the schema fails when the schema loads rather than
/// part-way through validating somebody's document.
///
/// A pattern computed at runtime cannot be checked here, and is validated
/// when it is evaluated.
fn check_literal_regex(name: &str, args: &[Expr], source: &str, location: &str) -> Result<()> {
    let flags_index = match name {
        "matches" | "tokenize" => 2,
        "replace" => 3,
        _ => return Ok(()),
    };

    let Some(Expr::Literal(pattern)) = args.get(1) else {
        return Ok(());
    };
    // Only check flags that are literal too; a computed flag string is left
    // to evaluation time.
    let flags = match args.get(flags_index) {
        Some(Expr::Literal(flags)) => Some(flags.as_str()),
        Some(_) => return Ok(()),
        None => None,
    };

    crate::xpath::check_regex(pattern, flags)
        .map_err(|message| Error::xpath_syntax(location, source, 0, message))
}

/// Whether an expression calls `document()` anywhere inside it.
fn calls_document_function(expr: &Expr) -> bool {
    any_call(expr, &|name, _| {
        matches!(name, "document" | "doc" | "function-lookup")
    })
}

/// Refuses `current()` in a `rule/@context` or `key/@match`.
///
/// A match pattern is evaluated once from the root of the document, so
/// `current()` inside it would be that root and not the node being matched,
/// and the rule or key would silently match nothing. A lookup by name can
/// reach `current()` too, unless it names another function outright.
fn refuse_current(expr: &Expr, source: &str, location: &str) -> Result<()> {
    let reaches_current = any_call(expr, &|name, args| match name {
        "current" => true,
        // A computed name is left to the call, which fails if it is this one.
        "function-lookup" => {
            matches!(args.first(), Some(Expr::Literal(wanted)) if wanted == "current")
        }
        _ => false,
    });
    if reaches_current {
        return Err(Error::xpath_syntax(
            location,
            source,
            0,
            "current() is not allowed in a rule context or key/@match, where it would name \
             the document root rather than the node being matched; write the predicate \
             relative to the node, such as `a[@b = 1]`",
        ));
    }
    Ok(())
}

/// Whether any function that `expr` calls or names is one that `wanted`
/// picks, given the name and the arguments written for it.
fn any_call(expr: &Expr, wanted: &impl Fn(&str, &[Expr]) -> bool) -> bool {
    let walk = |expr| any_call(expr, wanted);
    match expr {
        Expr::Literal(_) | Expr::Number(_, _) | Expr::Variable(_) => false,
        Expr::Negate(inner) => walk(inner),
        Expr::Binary(_, left, right) => walk(left) || walk(right),
        Expr::Chain(first, rest) => walk(first) || rest.iter().any(|(_, operand)| walk(operand)),
        Expr::Function { name, args } => wanted(name, args) || args.iter().any(walk),
        Expr::If {
            condition,
            then_branch,
            else_branch,
        } => walk(condition) || walk(then_branch) || walk(else_branch),
        Expr::TypeOp { value, .. } => walk(value),
        Expr::Sequence(members) => members.iter().any(walk),
        Expr::Range(from, to) => walk(from) || walk(to),
        Expr::For { input, body, .. } => walk(input) || walk(body),
        Expr::Let { value, body, .. } => walk(value) || walk(body),
        Expr::Quantified { input, test, .. } => walk(input) || walk(test),
        Expr::InlineFunction { body, .. } => walk(body),
        Expr::NamedFunctionRef { name, .. } => wanted(name, &[]),
        Expr::DynamicCall { function, args } => walk(function) || args.iter().any(walk),
        Expr::Arrow(called) => walk(called),
        Expr::Path(path) => {
            let start = match &path.start {
                PathStart::Expr(expr, predicates) => walk(expr) || predicates.iter().any(walk),
                PathStart::Root | PathStart::Context => false,
            };
            start
                || path
                    .steps
                    .iter()
                    .any(|step| step.predicates.iter().any(walk))
        }
    }
}

/// Whether streaming validation can validate documents against this
/// schema, and why not when it can't. See [`Schema::validate_streaming`]
/// and `spec/streaming/`.
///
/// Deliberately schema-wide, not scoped to one phase's active patterns —
/// the same choice `uses_document_function` already made. An inactive
/// pattern can therefore disqualify a schema.
fn streaming_ineligibility_reason(schema: &Schema) -> Option<String> {
    if !schema.model.keys.is_empty() {
        return Some(
            "the schema declares <key>; a key indexes the whole document, and a \
             per-record index would silently answer key() differently than a real \
             one would"
                .to_string(),
        );
    }
    if !schema.model.lets.is_empty() {
        return Some(
            "the schema declares a schema-scoped <let>, which is evaluated once \
             against the document root before any record has been parsed"
                .to_string(),
        );
    }
    if let Some(phase) = schema.model.phases.iter().find(|p| !p.lets.is_empty()) {
        return Some(format!(
            "phase {:?} declares a phase-scoped <let>, which is evaluated once \
             against the document root before any record has been parsed",
            phase.id
        ));
    }
    for pattern in &schema.model.patterns {
        if pattern.documents.is_some() {
            return Some(format!(
                "pattern {} declares @documents, which validates other whole \
                 documents against the same pattern rather than the streamed one",
                pattern_label(pattern)
            ));
        }
        if !pattern.lets.is_empty() {
            return Some(format!(
                "pattern {} declares a pattern-scoped <let>, which is evaluated \
                 once against the document root before any record has been parsed",
                pattern_label(pattern)
            ));
        }
    }
    None
}

fn check_unique_id<'a>(
    ids: impl Iterator<Item = &'a str>,
    element: &str,
    attribute: &str,
    message: &str,
) -> Result<()> {
    let mut seen = std::collections::HashSet::new();
    for id in ids {
        if !seen.insert(id) {
            return Err(Error::schema(
                element,
                Some(format!("{element}[@{attribute}='{id}']")),
                message,
            ));
        }
    }
    Ok(())
}

fn pattern_label(pattern: &Pattern) -> String {
    match &pattern.id {
        Some(id) => format!("{id:?}"),
        None => "(unnamed)".to_string(),
    }
}

/// Wrapper children and record positions are unavailable when matching the
/// skeleton. Only attribute tests whose truth is independent of position
/// may filter the match path.
fn streaming_context_reason(expr: &Expr) -> Option<&'static str> {
    match expr {
        Expr::Binary(BinaryOp::Union, left, right) => {
            streaming_context_reason(left).or_else(|| streaming_context_reason(right))
        }
        Expr::Path(path) => {
            if matches!(path.start, PathStart::Expr(..)) {
                return Some("a filtered context expression");
            }
            for step in &path.steps {
                for predicate in &step.predicates {
                    if let Some(reason) = streaming_unsafe_construct(predicate) {
                        return Some(reason);
                    }
                    // A numeric predicate implicitly selects by position even
                    // when it never calls position() or last().
                    if !attribute_predicate(predicate) {
                        return Some("a positional or non-attribute rule context predicate");
                    }
                }
            }
            // Text, comments and PIs between records are outside the record
            // subtrees. They are not candidates for streamed rule dispatch.
            if path.steps.last().is_some_and(|step| {
                step.axis != Axis::Attribute
                    && !matches!(
                        step.node_test,
                        NodeTest::Name(_)
                            | NodeTest::Wildcard
                            | NodeTest::NamespaceWildcard(_)
                            | NodeTest::LocalNameWildcard(_)
                            | NodeTest::Kind {
                                kind: crate::xml::NodeKind::Element,
                                ..
                            }
                    )
            }) {
                return Some("a rule context that can select nodes outside record elements");
            }
            None
        }
        _ => Some("a non-path rule context"),
    }
}

fn attribute_predicate(expr: &Expr) -> bool {
    match expr {
        Expr::Path(_)
        | Expr::Binary(
            BinaryOp::Equal
            | BinaryOp::NotEqual
            | BinaryOp::Less
            | BinaryOp::LessEqual
            | BinaryOp::Greater
            | BinaryOp::GreaterEqual
            | BinaryOp::And
            | BinaryOp::Or,
            _,
            _,
        ) => wrapper_expression(expr, false),
        // A chain of comparisons is a predicate on the same terms as one.
        Expr::Chain(_, rest)
            if rest.iter().all(|(op, _)| {
                matches!(
                    op,
                    BinaryOp::Equal
                        | BinaryOp::NotEqual
                        | BinaryOp::Less
                        | BinaryOp::LessEqual
                        | BinaryOp::Greater
                        | BinaryOp::GreaterEqual
                )
            }) =>
        {
            wrapper_expression(expr, false)
        }
        Expr::Function { name, .. }
            if matches!(
                name.as_str(),
                "boolean" | "not" | "true" | "false" | "exists" | "empty"
            ) =>
        {
            wrapper_expression(expr, false)
        }
        _ => false,
    }
}

/// An expression evaluable before the wrapper's children arrive. Restrict
/// the leaf inputs as well as the operations: string() with no argument
/// reads the wrapper's string value, while string(@id) is already complete.
/// When `on_attribute` is true, the context node is one of the wrapper's own
/// attributes, so bare `.` reads only that attribute's value.
fn wrapper_expression(expr: &Expr, on_attribute: bool) -> bool {
    match expr {
        Expr::Literal(_) | Expr::Number(..) | Expr::Variable(_) => true,
        Expr::Path(path) => {
            matches!(path.start, PathStart::Context)
                && matches!(
                    path.steps.as_slice(),
                    [step] if step.predicates.is_empty()
                        && (step.axis == Axis::Attribute
                            || (on_attribute
                                && step.axis == Axis::SelfAxis
                                && matches!(
                                    step.node_test,
                                    NodeTest::AnyNode | NodeTest::ContextItem
                                )))
                )
        }
        Expr::Negate(inner) => wrapper_expression(inner, on_attribute),
        Expr::Binary(_, left, right) => {
            wrapper_expression(left, on_attribute) && wrapper_expression(right, on_attribute)
        }
        Expr::Chain(first, rest) => {
            wrapper_expression(first, on_attribute)
                && rest
                    .iter()
                    .all(|(_, operand)| wrapper_expression(operand, on_attribute))
        }
        Expr::Function { name, args } => {
            let safe_call = match name.as_str() {
                "true" | "false" | "name" | "local-name" | "namespace-uri" => true,
                "not" | "boolean" | "string" | "number" | "count" | "exists" | "empty"
                | "normalize-space" | "string-length" | "contains" | "starts-with"
                | "ends-with" | "concat" => !args.is_empty(),
                _ => false,
            };
            safe_call && args.iter().all(|arg| wrapper_expression(arg, on_attribute))
        }
        _ => false,
    }
}

/// The first construct anywhere in `expr` that needs more of the document
/// than one record's own subtree, if any — see
/// [`streaming_ineligibility_reason`].
///
/// `following::`, `preceding::`, and both sibling axes can need
/// either the whole document or a record's *parent's* full child list
/// (`collect_axis`, `src/xpath/eval.rs`); `document()`, `id()`, and
/// `key()` each need the whole document too, the same reasoning
/// [`calls_document_function`] already applies to `document()` alone.
fn streaming_unsafe_construct(expr: &Expr) -> Option<&'static str> {
    const UNSAFE_FUNCTIONS: [&str; 9] = [
        "document",
        "doc",
        "id",
        "key",
        "function-lookup",
        "root",
        "base-uri",
        "document-uri",
        "generate-id",
    ];

    match expr {
        Expr::Literal(_) | Expr::Number(_, _) | Expr::Variable(_) => None,
        Expr::Function { name, args } if name == "resolve-uri" && args.len() == 1 => {
            Some("resolve-uri() without an explicit base URI")
        }
        Expr::NamedFunctionRef { name, arity: 1 } if name == "resolve-uri" => {
            Some("resolve-uri#1 without an explicit base URI")
        }
        Expr::Negate(inner) => streaming_unsafe_construct(inner),
        Expr::Binary(_, left, right) => {
            streaming_unsafe_construct(left).or_else(|| streaming_unsafe_construct(right))
        }
        Expr::Chain(first, rest) => streaming_unsafe_construct(first).or_else(|| {
            rest.iter()
                .find_map(|(_, operand)| streaming_unsafe_construct(operand))
        }),
        Expr::Function { name, args } => UNSAFE_FUNCTIONS
            .iter()
            .find(|&&f| f == name)
            .map(|&f| function_reason(f))
            .or_else(|| args.iter().find_map(streaming_unsafe_construct)),
        Expr::If {
            condition,
            then_branch,
            else_branch,
        } => streaming_unsafe_construct(condition)
            .or_else(|| streaming_unsafe_construct(then_branch))
            .or_else(|| streaming_unsafe_construct(else_branch)),
        Expr::TypeOp { value, .. } => streaming_unsafe_construct(value),
        Expr::Sequence(members) => members.iter().find_map(streaming_unsafe_construct),
        Expr::Range(from, to) => {
            streaming_unsafe_construct(from).or_else(|| streaming_unsafe_construct(to))
        }
        Expr::For { input, body, .. } => {
            streaming_unsafe_construct(input).or_else(|| streaming_unsafe_construct(body))
        }
        Expr::Let { value, body, .. } => {
            streaming_unsafe_construct(value).or_else(|| streaming_unsafe_construct(body))
        }
        Expr::Quantified { input, test, .. } => {
            streaming_unsafe_construct(input).or_else(|| streaming_unsafe_construct(test))
        }
        Expr::InlineFunction { body, .. } => streaming_unsafe_construct(body),
        Expr::NamedFunctionRef { name, .. } => UNSAFE_FUNCTIONS
            .iter()
            .find(|&&f| f == name)
            .map(|&f| function_reason(f)),
        Expr::DynamicCall { function, args } => streaming_unsafe_construct(function)
            .or_else(|| args.iter().find_map(streaming_unsafe_construct)),
        Expr::Arrow(called) => streaming_unsafe_construct(called),
        Expr::Path(path) => {
            let start = match &path.start {
                PathStart::Root => Some("an absolute path outside a rule context"),
                PathStart::Expr(expr, predicates) => streaming_unsafe_construct(expr)
                    .or_else(|| predicates.iter().find_map(streaming_unsafe_construct)),
                PathStart::Context => None,
            };
            start.or_else(|| {
                path.steps.iter().find_map(|step| {
                    axis_reason(step.axis)
                        .or_else(|| step.predicates.iter().find_map(streaming_unsafe_construct))
                })
            })
        }
    }
}

fn axis_reason(axis: Axis) -> Option<&'static str> {
    match axis {
        Axis::Parent => Some("the parent:: axis"),
        Axis::Ancestor => Some("the ancestor:: axis"),
        Axis::AncestorOrSelf => Some("the ancestor-or-self:: axis"),
        Axis::Following => Some("the following:: axis"),
        Axis::Preceding => Some("the preceding:: axis"),
        Axis::FollowingSibling => Some("the following-sibling:: axis"),
        Axis::PrecedingSibling => Some("the preceding-sibling:: axis"),
        _ => None,
    }
}

fn function_reason(name: &'static str) -> &'static str {
    match name {
        "document" => "document()",
        "doc" => "doc()",
        "root" => "root()",
        "base-uri" => "base-uri()",
        "document-uri" => "document-uri()",
        "generate-id" => "generate-id()",
        "id" => "id()",
        "key" => "key()",
        "function-lookup" => {
            "function-lookup(), which can select document-wide functions dynamically"
        }
        _ => unreachable!("only called with a name from UNSAFE_FUNCTIONS"),
    }
}

/// Rejects a `rule/@context` that is not a legal XSLT match pattern.
///
/// A match pattern selects downwards from an ancestor; a leading reverse axis
/// has no meaning in that reduction. Rejecting it beats guessing, because a
/// guess would produce a rule that silently never fires.
fn check_match_pattern(expr: &Expr, source: &str, location: &str) -> Result<()> {
    match expr {
        Expr::Binary(crate::xpath::BinaryOp::Union, left, right) => {
            check_match_pattern(left, source, location)?;
            check_match_pattern(right, source, location)
        }
        Expr::Path(path) => {
            if matches!(path.start, PathStart::Expr(_, _)) {
                return Err(Error::xpath_syntax(
                    location,
                    source,
                    0,
                    "a rule context must be a location path, not a parenthesised or \
                     computed expression",
                ));
            }
            for step in &path.steps {
                let allowed = matches!(
                    step.axis,
                    Axis::Child | Axis::Attribute | Axis::DescendantOrSelf | Axis::SelfAxis
                );
                if !allowed {
                    return Err(Error::xpath_syntax(
                        location,
                        source,
                        0,
                        format!(
                            "the {}:: axis is not allowed in a rule context, which must be an \
                             XSLT match pattern; express the constraint as a predicate instead, \
                             such as `a[ancestor::b]`",
                            step.axis.as_str()
                        ),
                    ));
                }
            }
            Ok(())
        }
        _ => Err(Error::xpath_syntax(
            location,
            source,
            0,
            "a rule context must be a location path or a union of location paths",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL: &str = r#"
        <schema xmlns="http://purl.oclc.org/dsdl/schematron">
          <pattern><rule context="a"><assert test="b">m</assert></rule></pattern>
        </schema>
    "#;

    fn error(source: &str) -> String {
        Schema::from_str(source).unwrap_err().to_string()
    }

    #[test]
    fn compiles_a_minimal_schema() {
        let schema = Schema::from_str(MINIMAL).unwrap();
        assert_eq!(schema.patterns().len(), 1);
        assert!(schema.expression("a").is_ok());
        assert!(schema.expression("b").is_ok());
    }

    #[test]
    fn reports_syntax_errors_at_compile_time_with_a_location() {
        assert!(Schema::from_str("<").is_err());
        assert!(Schema::from_str(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern is-a="missing" id="instance"/>
               </schema>"#,
        )
        .is_err());

        let message = error(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern><rule context="a"><assert test="count(b">m</assert></rule></pattern>
               </schema>"#,
        );
        assert!(message.contains("XPath syntax error"), "{message}");
        assert!(message.contains("@test"), "{message}");
    }

    #[test]
    fn reports_unknown_functions_at_compile_time() {
        let message = error(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern><rule context="a"><assert test="nonsense()">m</assert></rule></pattern>
               </schema>"#,
        );
        assert!(message.contains("unknown function"), "{message}");
    }

    #[test]
    fn names_xpath_two_functions_as_such() {
        let message = error(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern><rule context="a">
                   <assert test="matches(., 'x')">m</assert>
                 </rule></pattern>
               </schema>"#,
        );
        assert!(message.contains("XPath 2.0"), "{message}");
    }

    #[test]
    fn reports_undeclared_prefixes_at_compile_time() {
        let message = error(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern><rule context="p:a"><assert test="b">m</assert></rule></pattern>
               </schema>"#,
        );
        assert!(message.contains("is not declared"), "{message}");
    }

    #[test]
    fn accepts_declared_prefixes() {
        let schema = Schema::from_str(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <ns prefix="p" uri="urn:p"/>
                 <pattern><rule context="p:a"><assert test="p:b">m</assert></rule></pattern>
               </schema>"#,
        )
        .unwrap();
        assert_eq!(schema.namespaces().resolve("p"), Some("urn:p"));
    }

    #[test]
    fn rejects_query_bindings_above_xpath_three() {
        let source = r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xpath31">
                          <pattern><rule context="a"><assert test="b">m</assert></rule></pattern>
                        </schema>"#;
        assert!(matches!(
            Schema::from_str(source).unwrap_err(),
            Error::UnsupportedQueryBinding { .. }
        ));

        let options = SchemaOptions::new().with_allow_unknown_query_binding(true);
        assert!(Schema::from_str_with(source, &options).is_ok());
    }

    #[test]
    fn accepts_the_xpath_two_bindings() {
        for binding in ["xslt2", "xpath2"] {
            let source = format!(
                r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="{binding}">
                     <pattern><rule context="a"><assert test="b">m</assert></rule></pattern>
                   </schema>"#
            );
            let schema = Schema::from_str(&source).expect("XPath 2.0 binding should compile");
            assert_eq!(schema.version(), crate::xpath::XPathVersion::V2);
        }
    }

    #[test]
    fn accepts_the_xpath_three_bindings() {
        for binding in ["xslt3", "xpath3"] {
            let source = format!(
                r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="{binding}">
                     <pattern><rule context="a"><assert test="b">m</assert></rule></pattern>
                   </schema>"#
            );
            let schema = Schema::from_str(&source).expect("XPath 3.0 binding should compile");
            assert_eq!(schema.version(), crate::xpath::XPathVersion::V3);
        }
    }

    #[test]
    fn a_forced_unknown_binding_is_treated_as_xpath_one() {
        // `allow_unknown_query_binding` must not quietly grant later-version
        // features.
        let source = r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xpath31">
                          <pattern><rule context="a"><assert test="b">m</assert></rule></pattern>
                        </schema>"#;
        let options = SchemaOptions::new().with_allow_unknown_query_binding(true);
        let schema = Schema::from_str_with(source, &options).unwrap();
        assert_eq!(schema.version(), crate::xpath::XPathVersion::V1);
    }

    #[test]
    fn rejects_reverse_axes_in_a_rule_context() {
        for context in ["ancestor::a", "ancestor::a | b", "a | ancestor::b"] {
            let message = error(&format!(
                r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                     <pattern><rule context="{context}"><assert test="b">m</assert></rule></pattern>
                   </schema>"#,
            ));
            assert!(
                message.contains("not allowed in a rule context"),
                "{message}"
            );
        }
        assert!(error(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern><rule context="(a)/b"><assert test="true()">m</assert></rule></pattern>
               </schema>"#
        )
        .contains("location path"));
        assert!(error(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <ns prefix="p" uri="urn:1"/><ns prefix="p" uri="urn:2"/>
                 <pattern><rule context="p:a"><assert test="true()">m</assert></rule></pattern>
               </schema>"#
        )
        .contains("different URIs"));
        assert!(error(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <phase id="p"><active pattern="pat"/></phase>
                 <phase id="p"><active pattern="pat"/></phase>
                 <pattern id="pat"><rule context="a"><assert test="true()">m</assert></rule></pattern>
               </schema>"#
        )
        .contains("two phases"));
        assert!(error(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern><rule context="a"><assert test="true()">m</assert></rule></pattern>
                 <diagnostics><diagnostic id="d">1</diagnostic><diagnostic id="d">2</diagnostic></diagnostics>
               </schema>"#
        )
        .contains("two diagnostics"));
        assert!(error(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern><rule context="a"><assert test="true()">m</assert></rule></pattern>
                 <properties><property id="p">1</property><property id="p">2</property></properties>
               </schema>"#
        )
        .contains("two properties"));
        for bad_v1_test in [
            "1 eq 1",
            "unknown() + 1 + 2",
            "1 + 2 + unknown()",
            "1 || 2 || 3",
            "if (true()) then 1 else 2",
            "1 instance of xs:integer",
            "(1, 2)",
            "1 to 2",
            "for $x in a return $x",
        ] {
            let s = format!(
                r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                     <pattern><rule context="a"><assert test="{bad_v1_test}">m</assert></rule></pattern>
                   </schema>"#
            );
            assert!(Schema::from_str(&s).is_err(), "{bad_v1_test}");
        }
        assert!(Schema::from_str(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
                 <pattern><rule context="a"><assert test="matches('a', '[')">m</assert></rule></pattern>
               </schema>"#,
        )
        .is_err());
    }

    #[test]
    fn accepts_the_usual_match_pattern_shapes() {
        for context in [
            "a", "a/b", "//a", "/a", "@x", "a[@x]", "a | b", "*", "text()",
        ] {
            let source = format!(
                r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                     <pattern><rule context="{context}"><assert test="true()">m</assert></rule></pattern>
                   </schema>"#
            );
            assert!(
                Schema::from_str(&source).is_ok(),
                "rejected context {context:?}"
            );
        }
    }

    #[test]
    fn rejects_references_to_missing_diagnostics() {
        let message = error(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern><rule context="a">
                   <assert test="b" diagnostics="nope">m</assert>
                 </rule></pattern>
               </schema>"#,
        );
        assert!(message.contains("no <diagnostic>"), "{message}");
    }

    #[test]
    fn rejects_phases_that_activate_missing_patterns() {
        let message = error(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <phase id="p"><active pattern="nope"/></phase>
                 <pattern id="q"><rule context="a"><assert test="b">m</assert></rule></pattern>
               </schema>"#,
        );
        assert!(message.contains("no <pattern>"), "{message}");
    }

    #[test]
    fn rejects_a_default_phase_that_does_not_exist() {
        let message = error(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" defaultPhase="nope">
                 <pattern><rule context="a"><assert test="b">m</assert></rule></pattern>
               </schema>"#,
        );
        assert!(message.contains("defaultPhase"), "{message}");
    }

    #[test]
    fn identical_expressions_compile_once() {
        let schema = Schema::from_str(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern>
                   <rule context="a"><assert test="b">one</assert></rule>
                   <rule context="c"><assert test="b">two</assert></rule>
                 </pattern>
               </schema>"#,
        )
        .unwrap();
        // "a", "b", "c" — three distinct sources, not four expressions.
        assert_eq!(schema.expressions.len(), 3);
    }

    #[test]
    fn schema_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Schema>();
    }

    #[test]
    fn schema_options_builders_debug_and_base_uri_path_are_observable() {
        let options = SchemaOptions::new()
            .with_base_uri("/schemas/main.sch")
            .with_max_include_depth(7);
        assert_eq!(options.base_uri.as_deref(), Some("/schemas/main.sch"));
        assert_eq!(options.max_include_depth, 7);
        let debug = format!("{options:?}");
        assert!(debug.contains("/schemas/main.sch"));
        assert!(debug.contains("max_include_depth"));
        assert!(Schema::from_str_with(MINIMAL, &options).is_ok());
    }

    #[test]
    fn compile_reports_missing_properties_and_non_path_contexts() {
        let missing_property = error(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern><rule context="a"><assert test="b" properties="nope">m</assert></rule></pattern>
               </schema>"#,
        );
        assert!(missing_property.contains("no <property>"));

        let bad_context = error(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern><rule context="true()"><assert test="b">m</assert></rule></pattern>
               </schema>"#,
        );
        assert!(bad_context.contains("location path or a union"));
    }

    #[test]
    fn compile_checks_named_references_kind_prefixes_and_declared_prefix_lists() {
        let unknown_reference = error(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt3">
                 <pattern><rule context="a"><assert test="unknown#1">m</assert></rule></pattern>
               </schema>"#,
        );
        assert!(unknown_reference.contains("unknown function"));

        let kind_prefix = error(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
                 <ns prefix="q" uri="urn:q"/>
                 <pattern><rule context="a"><assert test="b/element(p:x)">m</assert></rule></pattern>
               </schema>"#,
        );
        assert!(kind_prefix.contains("which declares: q"));
    }

    #[test]
    fn compile_collects_content_lets_and_computed_regex_flags() {
        let source = r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
            <let name="message">hello <value-of select="'world'"/></let>
            <let name="flags" value="'i'"/>
            <pattern><rule context="a">
              <assert test="matches('X', 'x', $flags) and string($message)">m</assert>
            </rule></pattern>
          </schema>"#;
        assert!(Schema::from_str(source).is_ok());
    }

    #[test]
    fn internal_expression_and_streaming_helpers_cover_every_shape() {
        let schema = Schema::from_str(MINIMAL).unwrap();
        assert!(schema
            .expression("not compiled")
            .unwrap_err()
            .to_string()
            .contains("bug"));
        assert!(schema
            .streaming_wrapper_expression("not compiled", false)
            .is_err());

        let parse = crate::xpath::parse;
        assert_eq!(
            streaming_context_reason(&parse("true()").unwrap()),
            Some("a non-path rule context")
        );
        assert_eq!(
            streaming_context_reason(&parse("(a)[1]/b").unwrap()),
            Some("a filtered context expression")
        );
        assert!(streaming_context_reason(&parse("a[following::x]").unwrap()).is_some());
        assert!(streaming_context_reason(&parse("a[1]").unwrap()).is_some());
        assert!(attribute_predicate(&parse("boolean(@id)").unwrap()));
        assert!(attribute_predicate(&parse("@a = @b = @c").unwrap()));
        assert!(!attribute_predicate(&parse("@a + @b + @c").unwrap()));
        assert!(!attribute_predicate(&parse("concat('a', 'b')").unwrap()));
        assert!(wrapper_expression(&parse("-1 + @id").unwrap(), false));
        assert!(wrapper_expression(&parse("@a + @b + @c").unwrap(), false));
        assert!(!wrapper_expression(
            &parse("@a + child::b + @c").unwrap(),
            false
        ));
        assert!(attribute_predicate(&parse("@a = 1 or @b = 2").unwrap()));
        assert!(wrapper_expression(&parse("string(@id)").unwrap(), false));
        assert!(wrapper_expression(&parse("true()").unwrap(), false));
        assert!(wrapper_expression(&parse(".").unwrap(), true));
        assert!(!wrapper_expression(&parse(".").unwrap(), false));
        assert!(!wrapper_expression(&parse("child::a").unwrap(), false));
        assert!(!wrapper_expression(&parse("unknown(@id)").unwrap(), false));
        assert!(!wrapper_expression(&Expr::Sequence(Vec::new()), false));
        assert_eq!(
            streaming_unsafe_construct(&parse("resolve-uri#1").unwrap()),
            Some("resolve-uri#1 without an explicit base URI")
        );
        assert!(streaming_unsafe_construct(&parse("string#1").unwrap()).is_none());
        assert_eq!(
            streaming_unsafe_construct(&Expr::NamedFunctionRef {
                name: "document".into(),
                arity: 1,
            }),
            Some("document()")
        );
        assert_eq!(
            streaming_unsafe_construct(&parse("/a").unwrap()),
            Some("an absolute path outside a rule context")
        );
        assert!(streaming_unsafe_construct(&parse("(a)[/b]/c").unwrap()).is_some());

        let bindable = std::collections::HashSet::new();
        let variables_panic = std::panic::catch_unwind(|| {
            let mut enclosing = Vec::new();
            let _ = Schema::check_variables_v3(
                &Expr::Literal("x".into()),
                "'x'",
                "test",
                &bindable,
                &mut enclosing,
            );
        });
        assert!(variables_panic.is_err());
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = schema.check_v3_expression(&Expr::Literal("x".into()), "'x'", "test");
        }))
        .is_err());

        for axis in [
            Axis::Parent,
            Axis::Ancestor,
            Axis::AncestorOrSelf,
            Axis::Following,
            Axis::Preceding,
            Axis::FollowingSibling,
            Axis::PrecedingSibling,
        ] {
            assert!(axis_reason(axis).is_some());
        }
        assert!(axis_reason(Axis::Child).is_none());
        for name in ["document", "id", "key", "function-lookup"] {
            assert!(!function_reason(name).is_empty());
        }
        assert!(std::panic::catch_unwind(|| function_reason("unknown")).is_err());
    }

    #[test]
    fn collect_rule_and_streaming_wrapper_expression_cover_subject_and_missing_paths() {
        let mut work = Vec::new();
        collect_rule(&Rule::default(), "pattern[1]", &mut work);
        assert!(work.is_empty());
        let with_subject = Rule {
            context: Some("a".into()),
            subject: Some("b".into()),
            ..Rule::default()
        };
        collect_rule(&with_subject, "pattern[1]", &mut work);
        assert_eq!(work.len(), 2);

        let wrapper_schema = Schema::from_str(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern><rule context="a">
                   <assert test="@id">id</assert>
                   <assert test="child::a">child</assert>
                 </rule></pattern>
               </schema>"#,
        )
        .unwrap();
        assert!(wrapper_schema
            .streaming_wrapper_expression("@id", false)
            .is_ok());
        assert!(wrapper_schema
            .streaming_wrapper_expression("child::a", false)
            .is_err());
        assert!(wrapper_schema
            .streaming_wrapper_expression("not_compiled", false)
            .is_err());
    }

    #[test]
    fn filtered_path_starts_validate_predicate_variables_and_versions() {
        let unbound = error(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern><rule context="a"><assert test="(.)[$missing]/b">m</assert></rule></pattern>
               </schema>"#,
        );
        assert!(unbound.contains("$missing"), "{unbound}");

        let wrong_version = error(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
                 <pattern><rule context="a"><assert test="(.)[function($x) { $x }]/b">m</assert></rule></pattern>
               </schema>"#,
        );
        assert!(wrong_version.contains("XPath 3.0"), "{wrong_version}");
    }
    #[test]
    fn nested_variable_errors_propagate_from_every_expression_position() {
        let bindable = std::collections::HashSet::new();
        let expressions = [
            "-$missing",
            "$missing + 1",
            "1 + $missing",
            "$missing + 1 + 2",
            "1 + 2 + $missing",
            "string($missing)",
            "$missing instance of item()",
            "(1, $missing)",
            "$missing to 2",
            "1 to $missing",
            "if ($missing) then 1 else 2",
            "if (true()) then $missing else 2",
            "if (true()) then 1 else $missing",
            "for $v in $missing return $v",
            "for $v in 1 return $missing",
            "let $v := $missing return $v",
            "let $v := 1 return $missing",
            "some $v in $missing satisfies true()",
            "some $v in 1 satisfies $missing",
            "function($v) { $missing }",
            "$missing(1)",
            "function($v) { $v }($missing)",
            "$missing => string()",
            "($missing)/a",
            "('x')[$missing]/a",
            "a[$missing]",
        ];

        for source in expressions {
            let expr = crate::xpath::parse(source).expect("coverage expression must parse");
            let mut enclosing = Vec::new();
            let error = Schema::check_variables(&expr, source, "test", &bindable, &mut enclosing)
                .expect_err(source);
            assert!(error.to_string().contains("$missing"), "{source}: {error}");
            assert!(enclosing.is_empty(), "scope leaked while checking {source}");
        }
        let mut enclosing = Vec::new();
        assert!(Schema::check_variables(
            &crate::xpath::parse("(function($x) { $x })(1)").unwrap(),
            "(function($x) { $x })(1)",
            "test",
            &bindable,
            &mut enclosing,
        )
        .is_ok());
    }

    #[test]
    fn nested_compile_errors_propagate_from_every_expression_position() {
        let schema = Schema::from_str(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xpath3">
                 <pattern><rule context="a"><assert test="true()">m</assert></rule></pattern>
               </schema>"#,
        )
        .unwrap();
        let expressions = [
            "-unknown()",
            "unknown() + 1",
            "1 + unknown()",
            "boolean(unknown())",
            "if (unknown()) then 1 else 2",
            "if (true()) then unknown() else 2",
            "if (true()) then 1 else unknown()",
            "unknown() instance of item()",
            "(1, unknown())",
            "unknown() to 2",
            "1 to unknown()",
            "for $v in unknown() return $v",
            "for $v in 1 return unknown()",
            "let $v := unknown() return $v",
            "let $v := 1 return unknown()",
            "some $v in unknown() satisfies true()",
            "some $v in 1 satisfies unknown()",
            "function($v) { unknown() }",
            "unknown()(1)",
            "function($v) { $v }(unknown())",
            "unknown() => string()",
            "(unknown())/a",
            "('x')[unknown()]/a",
            "a[unknown()]",
        ];

        for source in expressions {
            let expr = crate::xpath::parse(source).expect("coverage expression must parse");
            let error = schema
                .check_expression(&expr, source, "test")
                .expect_err(source);
            assert!(
                error.to_string().contains("unknown function"),
                "{source}: {error}"
            );
        }

        let v1 = Schema::from_str(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <pattern><rule context="a"><assert test="true()">m</assert></rule></pattern>
               </schema>"#,
        )
        .unwrap();
        let v2 = Schema::from_str(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="xslt2">
                 <pattern><rule context="a"><assert test="true()">m</assert></rule></pattern>
               </schema>"#,
        )
        .unwrap();

        for source in [
            "1 eq 1",
            "some $x in a satisfies true()",
            "for $x in a return $x",
            "if (true()) then 1 else 2",
        ] {
            let expr = crate::xpath::parse(source).unwrap();
            assert!(
                v1.check_expression(&expr, source, "test").is_err(),
                "{source}"
            );
        }
        assert!(Schema::from_str(
            r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
                 <key name="k" match="a" use="@id"/>
                 <key name="k" match="b" use="@id"/>
                 <pattern><rule context="a"><assert test="true()">m</assert></rule></pattern>
               </schema>"#,
        )
        .is_err());
        for source in [
            "let $x := 1 return $x",
            "1 => string()",
            "true#0",
            "(function($x) { $x })(1)",
            "element(p:a)",
        ] {
            let expr = crate::xpath::parse(source).unwrap();
            assert!(
                v2.check_expression(&expr, source, "test").is_err(),
                "{source}"
            );
        }
        assert!(v2
            .check_expression(
                &Expr::Chain(
                    Box::new(Expr::Literal("a".into())),
                    vec![(crate::xpath::BinaryOp::Concat, Expr::Literal("b".into()))],
                ),
                "'a' || 'b'",
                "test",
            )
            .is_err());
    }
}
