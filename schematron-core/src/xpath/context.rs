//! Evaluation context: variables, namespace bindings, and the context node.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

#[cfg(test)]
use super::value::NumericType;
use super::value::{FunctionItem, Item, Value};
use super::version::XPathVersion;
use crate::xml::{Document, NodeId};

/// The documents XPath `document()` can reach, and a record of what it asked
/// for and did not find.
///
/// The validator holds the document tree immutably while evaluating, so a
/// `document()` call cannot load anything on the spot. Instead a miss is
/// *recorded*: the validator loads whatever was requested, merges it into the
/// arena, and runs again. Two passes suffice unless one loaded document names
/// another. See `spec/xpath/`.
///
/// # Examples
///
/// ```
/// use schematron_core::xml::Document;
/// use schematron_core::xpath::Documents;
///
/// let doc = Document::from_str("<a/>").unwrap();
/// let mut documents = Documents::new();
/// documents.insert("parts.xml", None, "/data/parts.xml", doc.root());
///
/// assert_eq!(documents.lookup("parts.xml", None), Some(doc.root()));
/// assert_eq!(documents.lookup("missing.xml", None), None);
/// assert_eq!(
///     documents.missing(),
///     vec![("missing.xml".to_string(), None)]
/// );
///
/// // The same name asked for relative to a different base is a different
/// // request: it may well be a different file.
/// assert_eq!(documents.lookup("parts.xml", Some("/other/cat.xml")), None);
///
/// // And a loaded root remembers what it was called, so a node in it can
/// // serve as the base for a further `document()` call.
/// assert_eq!(documents.origin_of(doc.root()), Some("/data/parts.xml"));
/// ```
#[derive(Debug, Default)]
pub struct Documents {
    /// Keyed by the pair actually asked for: the URI as written, and the base
    /// it is to be resolved against. `document('a.xml')` from the instance and
    /// `document('a.xml', $node)` where `$node` came from another document are
    /// different requests that may name different files, so they cannot share
    /// a key.
    loaded: HashMap<Request, NodeId>,
    /// The URI each loaded root came from, so that a node in it can serve as
    /// the base for a further `document()` call.
    origins: HashMap<NodeId, String>,
    /// Only a resolver-supplied origin and identical source establish that
    /// two loads, including a pattern target, share the same nodes.
    sources: HashMap<String, HashMap<String, NodeId>>,
    /// URIs asked for that are not in `loaded`, in a deterministic order so
    /// that a validation run is reproducible.
    ///
    /// A `Mutex` rather than a `RefCell` because a registry is shared across
    /// worker threads when patterns are evaluated in parallel, and a `RefCell`
    /// is not `Sync`. The lock is taken only on a miss, which happens once per
    /// URI per pass and never on the hot path.
    missing: Mutex<BTreeSet<Request>>,
}

/// A request for a document: the URI as written, and what to resolve it
/// against.
pub type Request = (String, Option<String>);

impl Documents {
    /// An empty registry, which makes every `document()` call a miss.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records that the document asked for as `uri` relative to `base` is
    /// rooted at `root`, and that `root`'s own URI is `origin`.
    pub fn insert(
        &mut self,
        uri: impl Into<String>,
        base: Option<String>,
        origin: impl Into<String>,
        root: NodeId,
    ) {
        self.loaded.insert((uri.into(), base), root);
        self.origins.insert(root, origin.into());
    }

    /// Looks up a URI resolved against `base`, recording a miss when absent.
    #[must_use]
    pub fn lookup(&self, uri: &str, base: Option<&str>) -> Option<NodeId> {
        let request = (uri.to_string(), base.map(ToString::to_string));
        if let Some(root) = self.loaded.get(&request) {
            return Some(*root);
        }
        self.record_missing(request);
        None
    }

    /// The URI a loaded root came from, for use as a base URI.
    #[must_use]
    pub fn origin_of(&self, root: NodeId) -> Option<&str> {
        self.origins.get(&root).map(String::as_str)
    }

    pub(crate) fn remember_source(&mut self, origin: String, text: String, root: NodeId) {
        self.sources.entry(origin).or_default().insert(text, root);
    }

    pub(crate) fn root_for_source(&self, origin: &str, text: &str) -> Option<NodeId> {
        self.sources.get(origin)?.get(text).copied()
    }

    /// Records a request that was not found.
    ///
    /// A poisoned lock cannot lose correctness here: the worst outcome is a
    /// request that is not recorded, which the next pass rediscovers.
    fn record_missing(&self, request: Request) {
        if let Ok(mut missing) = self.missing.lock() {
            missing.insert(request);
        }
    }

    /// The requests made but not satisfied, sorted.
    #[must_use]
    pub fn missing(&self) -> Vec<Request> {
        self.missing
            .lock()
            .map_or_default(|missing| missing.iter().cloned().collect())
    }

    /// Forgets the recorded misses, before another pass.
    pub fn clear_missing(&self) {
        if let Ok(mut missing) = self.missing.lock() {
            missing.clear();
        }
    }

    /// How many documents are loaded.
    #[must_use]
    pub fn len(&self) -> usize {
        self.loaded.len()
    }

    /// Whether no document is loaded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.loaded.is_empty()
    }
}

/// Namespace prefix bindings for XPath expressions.
///
/// In Schematron these come from the schema's `ns` elements, and from nowhere
/// else: an XPath expression does *not* inherit the prefixes declared on the
/// schema document's own elements. An unprefixed name matches no namespace,
/// per XPath 1.0, so there is deliberately no default-namespace fallback.
///
/// # Examples
///
/// ```
/// use schematron_core::xpath::Namespaces;
///
/// let mut ns = Namespaces::new();
/// ns.insert("inv", "http://example.com/invoice");
/// assert_eq!(ns.resolve("inv"), Some("http://example.com/invoice"));
/// assert_eq!(ns.resolve("nope"), None);
/// ```
#[derive(Debug, Clone, Default)]
pub struct Namespaces {
    bindings: HashMap<String, String>,
}

impl Namespaces {
    /// An empty set of bindings.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Binds a prefix to a namespace URI, replacing any previous binding.
    pub fn insert(&mut self, prefix: impl Into<String>, uri: impl Into<String>) {
        self.bindings.insert(prefix.into(), uri.into());
    }

    /// Looks up a prefix.
    #[must_use]
    pub fn resolve(&self, prefix: &str) -> Option<&str> {
        // The `xml` prefix is bound everywhere, without being declared.
        if prefix == "xml" {
            return Some(crate::xml::XML_NAMESPACE);
        }
        self.bindings.get(prefix).map(String::as_str)
    }

    /// Every binding, for reporting in SVRL output.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.bindings.iter().map(|(k, v)| (k.as_str(), v.as_str()))
    }

    /// Whether any prefix is bound.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bindings.is_empty()
    }
}

/// The named indexes that XPath `key()` looks up.
///
/// Built once per document per validation run, before any pattern runs. See
/// `spec/keys/`.
///
/// # Examples
///
/// ```
/// use schematron_core::xml::Document;
/// use schematron_core::xpath::Keys;
///
/// let doc = Document::from_str("<a><b id='x'/></a>").unwrap();
/// let b = doc.children(doc.document_element().unwrap())[0];
///
/// let mut keys = Keys::new();
/// keys.insert("parts", "x", b);
///
/// assert_eq!(keys.lookup("parts", "x"), vec![b]);
/// assert!(keys.lookup("parts", "missing").is_empty());
/// assert!(keys.is_declared("parts"));
/// ```
#[derive(Debug, Clone, Default)]
pub struct Keys {
    /// key name -> key value -> the nodes indexed under it.
    indexes: HashMap<String, HashMap<String, Vec<NodeId>>>,
    /// Indexes of the documents already in the arena, looked up as well.
    others: Option<Arc<Keys>>,
}

impl Keys {
    /// An empty set of indexes.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// These indexes, with `others` looked up after them.
    pub(crate) fn over(self, others: Arc<Self>) -> Self {
        Self {
            others: Some(others),
            ..self
        }
    }

    /// Declares a key with no entries yet.
    ///
    /// Needed so that a key matching nothing is still *declared*, which is
    /// what distinguishes "no such node" from "no such key".
    pub fn declare(&mut self, name: impl Into<String>) {
        self.indexes.entry(name.into()).or_default();
    }

    /// Indexes `node` under `value` for the key called `name`.
    pub fn insert(&mut self, name: impl Into<String>, value: impl Into<String>, node: NodeId) {
        self.indexes
            .entry(name.into())
            .or_default()
            .entry(value.into())
            .or_default()
            .push(node);
    }

    /// The nodes indexed under `value`, or empty when there are none.
    #[must_use]
    pub fn lookup(&self, name: &str, value: &str) -> Vec<NodeId> {
        let mut nodes = self
            .indexes
            .get(name)
            .and_then(|index| index.get(value))
            .cloned()
            .unwrap_or_default();
        if let Some(others) = &self.others {
            nodes.extend(others.lookup(name, value));
        }
        nodes
    }

    /// Whether a key of this name was declared.
    #[must_use]
    pub fn is_declared(&self, name: &str) -> bool {
        self.indexes.contains_key(name)
    }

    /// Stable order for seeded generation. The run's base index can also
    /// contain nodes appended by document(), which are not local targets.
    pub(crate) fn primary_values(&self, name: &str, document: &Document) -> Vec<&str> {
        let mut values: Vec<_> = self
            .indexes
            .get(name)
            .into_iter()
            .flatten()
            .filter(|(_, nodes)| {
                nodes
                    .iter()
                    .any(|&n| document.root_of(n) == document.root())
            })
            .map(|(value, _)| value.as_str())
            .collect();
        values.sort_unstable();
        values
    }

    /// How many keys are declared.
    #[must_use]
    pub fn len(&self) -> usize {
        self.indexes.len()
    }

    /// Whether no key is declared.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.indexes.is_empty()
    }
}

/// A stack of variable bindings, innermost last.
///
/// Schematron nests four scopes — schema, phase, pattern, rule — and an inner
/// `let` shadows an outer one of the same name. A stack with reverse lookup
/// gives that for free, and [`Variables::mark`] and [`Variables::truncate`]
/// let a scope be unwound without rebuilding the outer ones.
///
/// # Examples
///
/// ```
/// use schematron_core::xpath::{NumericType, Value, Variables};
///
/// let mut vars = Variables::new();
/// vars.bind("x", Value::Number(1.0, NumericType::default()));
/// let mark = vars.mark();
/// vars.bind("x", Value::Number(2.0, NumericType::default()));
/// assert_eq!(vars.lookup("x"), Some(&Value::Number(2.0, NumericType::default())));
/// vars.truncate(mark);
/// assert_eq!(vars.lookup("x"), Some(&Value::Number(1.0, NumericType::default())));
/// ```
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Variables {
    entries: Vec<(String, std::sync::Arc<Value>)>,
    /// For each entry, how deeply closures nest in it and those before it.
    /// Kept so that building a closure need not walk what it captures.
    closure_depths: Vec<usize>,
}

impl Variables {
    /// An empty scope.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Binds a name, shadowing any existing binding of that name.
    pub fn bind(&mut self, name: impl Into<String>, value: Value) {
        let depth = value.as_sequence().map_or(0, |items| {
            items
                .iter()
                .map(|item| match item {
                    Item::Function(FunctionItem::Inline { captured, .. }) => {
                        captured.closure_depth().saturating_add(1)
                    }
                    _ => 0,
                })
                .max()
                .unwrap_or(0)
        });
        self.closure_depths.push(depth.max(self.closure_depth()));
        self.entries.push((name.into(), std::sync::Arc::new(value)));
    }

    /// How deeply closures nest in the values bound: 0 when none is a
    /// closure, 1 when one is that captures no other.
    pub(super) fn closure_depth(&self) -> usize {
        self.closure_depths.last().copied().unwrap_or(0)
    }

    /// Looks up a name, innermost binding first.
    #[must_use]
    pub fn lookup(&self, name: &str) -> Option<&Value> {
        self.entries
            .iter()
            .rev()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_ref())
    }

    /// Records the current depth, so a scope can be unwound later.
    #[must_use]
    pub fn mark(&self) -> usize {
        self.entries.len()
    }

    /// Discards every binding made since `mark`.
    pub fn truncate(&mut self, mark: usize) {
        self.entries.truncate(mark);
        self.closure_depths.truncate(mark);
    }

    /// The names bound, outermost first.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|(n, _)| n.as_str())
    }
}

/// Everything an expression needs in order to be evaluated.
///
/// Built fresh for each evaluation; the parts that are expensive to build —
/// variables, namespaces — are borrowed rather than cloned.
// Fields will be added: a configurable implicit timezone is on the roadmap.
// Marking it non-exhaustive now means that will not be a breaking change.
// `new`, `focus`, and the `with_*` builders cover every field.
#[non_exhaustive]
#[derive(Debug, Clone)]
pub struct EvalContext<'a> {
    /// The document the context node lives in.
    pub document: &'a Document,
    /// The context node.
    pub node: NodeId,
    /// The context position, one-based.
    pub position: usize,
    /// The context size.
    pub size: usize,
    /// Variables in scope.
    pub variables: &'a Variables,
    /// Namespace prefix bindings.
    pub namespaces: &'a Namespaces,
    /// The node the enclosing rule fired on, which `current()` returns.
    ///
    /// Unlike [`EvalContext::node`], this does not change inside predicates,
    /// which is the whole point of the function.
    pub current: NodeId,
    /// The XPath version expressions are evaluated as.
    ///
    /// Defaults to [`XPathVersion::V1`]; the validator sets it from the
    /// schema's query binding.
    pub version: XPathVersion,
    /// The instant `current-date()` and its companions report, in seconds
    /// since the Unix epoch.
    ///
    /// Read once per validation run rather than per call, which XPath 2.0
    /// requires and which also stops one rule contradicting another halfway
    /// down a document. `None` makes the three functions an error, so a
    /// caller evaluating XPath directly cannot silently get an arbitrary
    /// instant.
    pub current_time: Option<f64>,
    /// The timezone a date or time with no offset is read as being in,
    /// in minutes from UTC.
    ///
    /// Defaults to zero, which keeps a validation run reproducible on any
    /// machine. See `spec/xpath2/`.
    pub implicit_timezone: i32,
    /// The named indexes `key()` looks up, when the caller supplies any.
    ///
    /// `None` makes `key()` an error rather than an empty node-set, because
    /// an empty result would turn a missing index into a passing assertion.
    pub keys: Option<&'a Keys>,
    /// The documents `document()` can reach, when the caller supplies any.
    ///
    /// `None` — the default from [`EvalContext::new`] — makes `document()` an
    /// error rather than an empty node-set, because silently returning
    /// nothing would turn a misconfigured lookup into a passing assertion.
    pub documents: Option<&'a Documents>,
    /// The context item, when it is **not** a node.
    ///
    /// `None` in every context this crate builds except one: XPath 3.0's
    /// simple map operator, `E1 ! E2`, evaluating `E2` for an item of `E1`
    /// that isn't a node. [`EvalContext::node`] can't represent that — it
    /// is always a real node in the document arena — so this field carries
    /// the item instead, and [`EvalContext::focus`] is what clears it: any
    /// genuine node-based context (an axis step, a predicate, `!` mapping
    /// over a node) goes through `focus`, which sets this back to `None`
    /// so a stale atomic item from an *enclosing* `!` can never leak into
    /// ordinary node evaluation. The one place this field is read is the
    /// `Expr::Path` arm of `evaluate` in `eval.rs`; see `spec/xpath3/` for
    /// why the field has to exist at all rather than `!` being written
    /// like `for-each()`.
    ///
    /// Present in `EvalContext` — the type every expression evaluates
    /// against — rather than threaded through as a separate parameter,
    /// the same way `node` itself is: adding a parameter to `evaluate`
    /// would touch every call site in the crate, while this is read in
    /// exactly one.
    pub context_item: Option<Item>,
}

/// The `current` node of a match pattern's context, which has none: the
/// pattern is evaluated once from the root, not once for each node it might
/// match. `current()` is an error there rather than the root, which would make
/// a rule or key silently match nothing. The compiler refuses the direct call;
/// this catches a function item made elsewhere and called from a pattern.
pub(crate) const NO_CURRENT: NodeId = NodeId(usize::MAX);

impl<'a> EvalContext<'a> {
    /// Builds a context for a single node, with position and size 1.
    #[must_use]
    pub fn new(
        document: &'a Document,
        node: NodeId,
        variables: &'a Variables,
        namespaces: &'a Namespaces,
    ) -> Self {
        Self {
            document,
            node,
            position: 1,
            size: 1,
            variables,
            namespaces,
            current: node,
            version: XPathVersion::V1,
            current_time: None,
            implicit_timezone: 0,
            keys: None,
            documents: None,
            context_item: None,
        }
    }

    /// The same context, with the indexes `key()` looks up.
    #[must_use]
    pub fn with_keys(mut self, keys: &'a Keys) -> Self {
        self.keys = Some(keys);
        self
    }

    /// The same context, with the timezone that a date or time carrying no
    /// offset is read as being in.
    #[must_use]
    pub fn with_implicit_timezone(mut self, minutes: i32) -> Self {
        self.implicit_timezone = minutes;
        self
    }

    /// The same context, with the instant the clock functions report.
    #[must_use]
    pub fn with_current_time(mut self, seconds: f64) -> Self {
        self.current_time = Some(seconds);
        self
    }

    /// The same context, evaluating as a particular XPath version.
    #[must_use]
    pub fn with_version(mut self, version: XPathVersion) -> Self {
        self.version = version;
        self
    }

    /// The same context, with a registry for XPath `document()`.
    #[must_use]
    pub fn with_documents(mut self, documents: &'a Documents) -> Self {
        self.documents = Some(documents);
        self
    }

    /// The same context, focused on a different node with a new position.
    ///
    /// Always clears [`EvalContext::context_item`] — this is a genuine node
    /// context, so any atomic item an *enclosing* `!` left active is stale
    /// here and must not be read instead of `node`.
    #[must_use]
    pub fn focus(&self, node: NodeId, position: usize, size: usize) -> Self {
        Self {
            document: self.document,
            node,
            position,
            size,
            variables: self.variables,
            namespaces: self.namespaces,
            current: self.current,
            version: self.version,
            current_time: self.current_time,
            implicit_timezone: self.implicit_timezone,
            keys: self.keys,
            documents: self.documents,
            context_item: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_document_registry_counts_what_it_holds() {
        let mut documents = Documents::new();
        assert!(documents.is_empty());
        assert_eq!(documents.len(), 0);
        documents.insert("a.xml", None, "a.xml", NodeId(1));
        documents.insert("b.xml", None, "b.xml", NodeId(2));
        assert!(!documents.is_empty());
        assert_eq!(documents.len(), 2);
    }

    #[test]
    fn inner_binding_shadows_outer() {
        let mut vars = Variables::new();
        vars.bind("x", Value::Number(1.0, NumericType::default()));
        vars.bind("x", Value::Number(2.0, NumericType::default()));
        assert_eq!(
            vars.lookup("x"),
            Some(&Value::Number(2.0, NumericType::default()))
        );
    }

    #[test]
    fn truncate_restores_the_outer_scope() {
        let mut vars = Variables::new();
        vars.bind("x", Value::Number(1.0, NumericType::default()));
        let mark = vars.mark();
        vars.bind("x", Value::Number(2.0, NumericType::default()));
        vars.truncate(mark);
        assert_eq!(
            vars.lookup("x"),
            Some(&Value::Number(1.0, NumericType::default()))
        );
    }

    #[test]
    fn unbound_lookup_returns_none() {
        assert!(Variables::new().lookup("x").is_none());
    }

    #[test]
    fn xml_prefix_is_bound_without_declaration() {
        assert_eq!(
            Namespaces::new().resolve("xml"),
            Some(crate::xml::XML_NAMESPACE)
        );
    }

    #[test]
    fn registries_report_size_iteration_and_clear_misses() {
        let document = Document::from_str("<a><b/></a>").unwrap();
        let b = document.children(document.document_element().unwrap())[0];

        let documents = Documents::new();
        assert!(documents.is_empty());
        assert_eq!(documents.len(), 0);
        assert_eq!(documents.lookup("missing.xml", None), None);
        assert_eq!(documents.missing().len(), 1);
        documents.clear_missing();
        assert!(documents.missing().is_empty());

        let mut namespaces = Namespaces::new();
        assert!(namespaces.is_empty());
        namespaces.insert("p", "urn:p");
        assert_eq!(namespaces.iter().collect::<Vec<_>>(), vec![("p", "urn:p")]);

        let mut keys = Keys::new();
        assert!(keys.is_empty());
        assert_eq!(keys.len(), 0);
        keys.declare("empty");
        keys.insert("parts", "x", b);
        assert_eq!(keys.len(), 2);
        assert!(!keys.is_empty());
        assert!(keys.is_declared("empty"));
        assert_eq!(keys.lookup("parts", "x"), vec![b]);
    }

    #[test]
    fn variable_names_and_poisoned_document_miss_tracking_are_total() {
        let mut variables = Variables::new();
        variables.bind("outer", Value::String("x".into()));
        variables.bind("inner", Value::String("y".into()));
        assert_eq!(
            variables.names().collect::<Vec<_>>(),
            vec!["outer", "inner"]
        );

        let documents = Documents::new();
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = documents.missing.lock().unwrap();
            panic!("poison the miss registry for its recovery contract");
        }));
        assert_eq!(documents.lookup("missing.xml", None), None);
        assert!(documents.missing().is_empty());
        documents.clear_missing();
    }
}
