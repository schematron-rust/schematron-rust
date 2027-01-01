//! The XML document tree: an arena of nodes with XPath 1.0 accessors.

use std::collections::HashMap;
use std::sync::OnceLock;

use super::node::{NodeData, NodeId, NodeKind, QName, XML_NAMESPACE};

/// The elements of one tree by the value of `id` or `xml:id`, in document order.
type IdIndex = HashMap<String, Vec<NodeId>>;

/// A parsed XML document, stored as an arena of nodes.
///
/// Construct one with [`Document::from_str`], [`Document::from_bytes`], or
/// [`Document::from_path`]. Every accessor takes a [`NodeId`] obtained from
/// this same document.
///
/// # Examples
///
/// ```
/// use schematron_core::xml::Document;
///
/// let doc = Document::from_str("<a x='1'>hello</a>").unwrap();
/// let a = doc.document_element().unwrap();
/// assert_eq!(doc.name(a).unwrap().local, "a");
/// assert_eq!(doc.string_value(a), "hello");
/// ```
#[derive(Debug, Clone)]
pub struct Document {
    pub(crate) nodes: Vec<NodeData>,
    pub(crate) root: NodeId,
    pub(crate) base_uri: Option<String>,
    /// Roots of further documents merged into this arena.
    ///
    /// XPath `document()` returns nodes of another document, but a node-set
    /// is a list of indices into one arena — so the other document is copied
    /// in beside the first rather than living in an arena of its own. Each
    /// merged document keeps its own `Root` node with no parent, so the two
    /// trees never become each other's ancestors.
    ///
    /// Empty for an ordinary parsed document, which is the case that must
    /// stay free of any cost. See `spec/xpath/`.
    pub(crate) extra_roots: Vec<NodeId>,
    /// Roots whose base URI differs from `base_uri`. Empty except while a
    /// `pattern/@documents` target shares the arena with the instance.
    root_bases: Vec<(NodeId, Option<String>)>,
    /// The IDs in the primary tree, then in each of `extra_roots`, built when
    /// `id()` first asks. A tree does not change once it is evaluated against,
    /// except in streaming validation, which refuses `id()`.
    ids: Vec<OnceLock<IdIndex>>,
}

/// The size of an arena at one moment, from [`Document::mark`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct ArenaMark {
    nodes: usize,
    extra_roots: usize,
    root_bases: usize,
}

/// The capacity hint of "no pre-sizing": a vector that grows on demand.
const NO_CAPACITY_HINT: usize = 0;

impl Document {
    /// Creates an empty document containing only a root node.
    #[must_use]
    pub(crate) fn empty() -> Self {
        let root = NodeData::new(NodeKind::Root, None, 0);
        Self {
            nodes: vec![root],
            root: NodeId(0),
            base_uri: None,
            extra_roots: Vec::new(),
            root_bases: Vec::new(),
            ids: vec![OnceLock::new()],
        }
    }

    /// The root node, which is the parent of the document element.
    ///
    /// This is XPath's `/`, and it is not the document element itself. When
    /// other documents have been merged in, this is the root of the
    /// *primary* one — use [`Document::root_of`] to get the root that a
    /// particular node belongs to.
    #[must_use]
    pub const fn root(&self) -> NodeId {
        self.root
    }

    /// The root of the document that `node` belongs to.
    ///
    /// Identical to [`Document::root`] unless other documents have been
    /// merged in by XPath `document()`. It is what an absolute path such as
    /// `/invoice` must start from: inside a merged document, `/` means *that*
    /// document's root, not the primary one's.
    ///
    /// # Examples
    ///
    /// ```
    /// use schematron_core::xml::Document;
    ///
    /// let doc = Document::from_str("<a><b/></a>").unwrap();
    /// let b = doc.children(doc.document_element().unwrap())[0];
    /// assert_eq!(doc.root_of(b), doc.root());
    /// ```
    #[must_use]
    pub fn root_of(&self, node: NodeId) -> NodeId {
        // The overwhelmingly common case is a document with nothing merged
        // in, where every node belongs to the one root.
        if self.extra_roots.is_empty() {
            return self.root;
        }
        let mut current = node;
        while let Some(parent) = self.parent(current) {
            current = parent;
        }
        current
    }

    /// The elements, in the same tree as `node`, whose `id` or `xml:id` is
    /// `value`, in document order.
    ///
    /// Looking through the tree on every call made a rule that follows
    /// references quadratic, so the first call builds an index.
    pub(crate) fn elements_by_id(&self, node: NodeId, value: &str) -> &[NodeId] {
        self.id_index(node).get(value).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn id_index(&self, node: NodeId) -> &IdIndex {
        let root = self.root_of(node);
        // The primary tree's index comes first, and the others in order.
        let mut trees = self.extra_roots.iter().zip(self.ids.iter().skip(1));
        let index = trees
            .find(|(&extra, _)| extra == root)
            .map_or(&self.ids[0], |(_, index)| index);
        index.get_or_init(|| self.index_ids(root))
    }

    fn index_ids(&self, root: NodeId) -> IdIndex {
        let mut index = IdIndex::new();
        for element in self.descendants_or_self(root) {
            for &attribute in self.attributes(element) {
                // With no DTD there is no attribute typed ID, so `id` and
                // `xml:id` are what every DTD-less processor treats as one.
                let is_id = self.name(attribute).is_some_and(|name| {
                    name.local == "id" && matches!(name.uri.as_deref(), None | Some(XML_NAMESPACE))
                });
                if is_id {
                    let value = self.value(attribute).to_string();
                    index.entry(value).or_default().push(element);
                }
            }
        }
        index
    }

    /// The roots of every document in this arena, primary first.
    #[must_use]
    pub fn roots(&self) -> Vec<NodeId> {
        let mut roots = vec![self.root];
        roots.extend_from_slice(&self.extra_roots);
        roots
    }

    /// Copies `other` into this arena as a further document, and returns its
    /// new root.
    ///
    /// Used by XPath `document()`. Document order continues across the merge,
    /// so a node-set spanning two documents still sorts deterministically —
    /// XPath 1.0 leaves the relative order of nodes in different documents
    /// implementation-defined, requiring only that it be consistent.
    pub(crate) fn append_document(&mut self, other: &Document) -> NodeId {
        // Each tree's last order is on its root, so there is no need to read
        // every node to number the next one.
        let ends = self.roots().into_iter().map(|root| self.data(root));
        let mut order = ends.map(|root| root.subtree_end).max().unwrap_or(0);
        let root = self.copy_from(other, other.root(), &mut order);
        self.extra_roots.push(root);
        self.ids.push(OnceLock::new());
        // The copied tree needs its own subtree ranges and sibling positions.
        self.finalize_subtree(root);
        root
    }

    /// Deep-copies the subtree at `node` out of `source` into this arena.
    ///
    /// A loop, not a recursion: a document may be nested
    /// [`MAX_DEPTH`](super::MAX_DEPTH) deep, and is copied on worker threads,
    /// whose stacks are small.
    fn copy_from(&mut self, source: &Document, node: NodeId, order: &mut usize) -> NodeId {
        let root = NodeId(self.nodes.len());
        let mut pending: Vec<(NodeId, Option<NodeId>)> = vec![(node, None)];
        while let Some((node, parent)) = pending.pop() {
            let id = self.push_copy(source, node, parent, order);
            if let Some(parent) = parent {
                self.nodes[parent.0].children.push(id);
            }
            // Namespace and attribute nodes are numbered before children,
            // which is the document order XPath specifies.
            for &namespace in source.namespaces(node) {
                let copy = self.push_copy(source, namespace, Some(id), order);
                self.nodes[id.0].namespaces.push(copy);
            }
            for &attribute in source.attributes(node) {
                let copy = self.push_copy(source, attribute, Some(id), order);
                self.nodes[id.0].attributes.push(copy);
            }
            // Last child first, so that the first is copied next, with all
            // under it before its sibling.
            let children = source.children(node).iter().rev();
            pending.extend(children.map(|&child| (child, Some(id))));
        }
        root
    }

    /// Appends a copy of one node to the arena, not yet listed by its parent.
    fn push_copy(
        &mut self,
        source: &Document,
        node: NodeId,
        parent: Option<NodeId>,
        order: &mut usize,
    ) -> NodeId {
        *order += 1;
        let id = NodeId(self.nodes.len());
        let mut data = NodeData::new(source.kind(node), parent, *order);
        data.name = source.name(node).cloned();
        data.value = source.data(node).value.clone();
        self.nodes.push(data);
        id
    }

    /// The document element: the single element child of the root.
    ///
    /// Returns `None` only for a document with no element, which the parser
    /// rejects, so in practice this is always `Some` for a parsed document.
    #[must_use]
    pub fn document_element(&self) -> Option<NodeId> {
        self.children(self.root)
            .iter()
            .copied()
            .find(|&n| self.kind(n) == NodeKind::Element)
    }

    /// The base URI used to resolve relative references from this document.
    #[must_use]
    pub fn base_uri(&self) -> Option<&str> {
        self.base_uri.as_deref()
    }

    /// Sets the base URI.
    pub fn set_base_uri(&mut self, uri: impl Into<String>) {
        self.base_uri = Some(uri.into());
    }

    /// Where this arena ends now, for [`Document::rewind`].
    pub(crate) fn mark(&self) -> ArenaMark {
        ArenaMark {
            nodes: self.nodes.len(),
            extra_roots: self.extra_roots.len(),
            root_bases: self.root_bases.len(),
        }
    }

    /// Removes every document appended since `mark`.
    pub(crate) fn rewind(&mut self, mark: ArenaMark) {
        self.nodes.truncate(mark.nodes);
        self.extra_roots.truncate(mark.extra_roots);
        self.ids.truncate(mark.extra_roots.saturating_add(1));
        self.root_bases.truncate(mark.root_bases);
    }

    /// Gives the document rooted at `root` its own base URI.
    pub(crate) fn set_root_base(&mut self, root: NodeId, base: Option<String>) {
        self.root_bases.push((root, base));
    }

    /// The base URI of the document rooted at `root`.
    pub(crate) fn root_base(&self, root: NodeId) -> Option<&str> {
        self.root_bases
            .iter()
            .find(|(known, _)| *known == root)
            .map_or_else(|| self.base_uri(), |(_, base)| base.as_deref())
    }

    /// The number of nodes in the document, all kinds included.
    #[must_use]
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Whether the document holds nothing but its root node.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.len() <= 1
    }

    pub(crate) fn data(&self, id: NodeId) -> &NodeData {
        &self.nodes[id.0]
    }

    /// The kind of a node.
    #[must_use]
    pub fn kind(&self, id: NodeId) -> NodeKind {
        self.data(id).kind
    }

    /// The expanded name of a node, for the kinds that have one.
    ///
    /// Elements, attributes, and processing instructions have names; the
    /// other kinds return `None`. A namespace node's "name" is its prefix,
    /// which is what XPath's `name()` returns for it, so it is reported here
    /// as a local name.
    #[must_use]
    pub fn name(&self, id: NodeId) -> Option<&QName> {
        self.data(id).name.as_ref()
    }

    /// The parent of a node, or `None` for the root.
    ///
    /// Attribute and namespace nodes report their element as their parent,
    /// which is what the `parent` axis requires, even though they are not in
    /// that element's child list.
    #[must_use]
    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.data(id).parent
    }

    /// The children of a node, excluding attribute and namespace nodes.
    #[must_use]
    pub fn children(&self, id: NodeId) -> &[NodeId] {
        &self.data(id).children
    }

    /// The attribute nodes of an element, excluding namespace declarations.
    #[must_use]
    pub fn attributes(&self, id: NodeId) -> &[NodeId] {
        &self.data(id).attributes
    }

    /// The namespace nodes in scope on an element.
    ///
    /// Per XPath, this includes bindings inherited from ancestors and the
    /// implicit binding of the `xml` prefix, and excludes any binding that a
    /// nearer ancestor has overridden or undeclared.
    #[must_use]
    pub fn namespaces(&self, id: NodeId) -> &[NodeId] {
        &self.data(id).namespaces
    }

    /// The position of a node in document order.
    ///
    /// Node-set ordering, `position()`, and the "first node in document
    /// order" rule all reduce to comparing this value.
    #[must_use]
    pub fn order(&self, id: NodeId) -> usize {
        self.data(id).order
    }

    /// The raw stored value of a node.
    ///
    /// For text, comments, and processing instructions this is the content;
    /// for attributes the normalised value; for namespace nodes the URI. For
    /// elements and the root it is empty — use [`Document::string_value`],
    /// which computes the XPath string value.
    #[must_use]
    pub fn value(&self, id: NodeId) -> &str {
        &self.data(id).value
    }

    /// The XPath 1.0 string value of a node.
    ///
    /// For the root and for elements this is the concatenation of every
    /// descendant text node in document order; for every other kind it is the
    /// node's own content.
    ///
    /// # Examples
    ///
    /// ```
    /// use schematron_core::xml::Document;
    ///
    /// let doc = Document::from_str("<a>one<b>two</b>three</a>").unwrap();
    /// let a = doc.document_element().unwrap();
    /// assert_eq!(doc.string_value(a), "onetwothree");
    /// ```
    #[must_use]
    pub fn string_value(&self, id: NodeId) -> String {
        match self.kind(id) {
            NodeKind::Root | NodeKind::Element => {
                let mut out = String::new();
                self.collect_text(id, &mut out);
                out
            }
            _ => self.value(id).to_string(),
        }
    }

    fn collect_text(&self, id: NodeId, out: &mut String) {
        for &child in self.children(id) {
            match self.kind(child) {
                NodeKind::Text => out.push_str(&self.data(child).value),
                NodeKind::Element => self.collect_text(child, out),
                _ => {}
            }
        }
    }

    /// The ancestors of a node, nearest first, ending at the root.
    #[must_use]
    pub fn ancestors(&self, id: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut current = self.parent(id);
        while let Some(node) = current {
            out.push(node);
            current = self.parent(node);
        }
        out
    }

    /// Every node in the subtree rooted at `id`, in document order.
    ///
    /// Includes `id` itself. Excludes attribute and namespace nodes, matching
    /// the `descendant-or-self` axis.
    #[must_use]
    pub fn descendants_or_self(&self, id: NodeId) -> Vec<NodeId> {
        let mut out = Vec::with_capacity(self.subtree_capacity(id));
        self.push_descendants_or_self(id, &mut out);
        out
    }

    /// Every node in the subtree rooted at `id` **except** `id`.
    ///
    /// Separate from [`Document::descendants_or_self`] rather than that
    /// result with its first element removed: `Vec::remove(0)` shifts every
    /// remaining element, and this axis is evaluated against the whole
    /// document once per rule.
    #[must_use]
    pub fn descendants(&self, id: NodeId) -> Vec<NodeId> {
        let mut out = Vec::with_capacity(self.subtree_capacity(id));
        for &child in self.children(id) {
            self.push_descendants_or_self(child, &mut out);
        }
        out
    }

    /// An upper bound on the nodes in a subtree, for sizing a vector once
    /// instead of growing it.
    ///
    /// Document order numbers attribute and namespace nodes too, so this
    /// over-counts for the axes that exclude them — which is what an upper
    /// bound is for.
    fn subtree_capacity(&self, id: NodeId) -> usize {
        // Fallback: `NO_CAPACITY_HINT` (0) — the number is only a capacity hint,
        // so when it cannot be computed the vector is simply not pre-sized and
        // grows on demand, which gives the same result.
        self.subtree_end(id)
            .checked_sub(self.order(id))
            .and_then(|nodes_after| nodes_after.checked_add(1))
            .unwrap_or(NO_CAPACITY_HINT)
    }

    fn push_descendants_or_self(&self, id: NodeId, out: &mut Vec<NodeId>) {
        out.push(id);
        for &child in self.children(id) {
            self.push_descendants_or_self(child, out);
        }
    }

    /// Every node of the document in document order, attribute and namespace
    /// nodes included.
    ///
    /// This is the visiting order Schematron rules are offered nodes in: an
    /// element, then its namespace nodes, then its attribute nodes, then its
    /// children. See `spec/validation/`.
    #[must_use]
    pub fn all_nodes_in_document_order(&self) -> Vec<NodeId> {
        let mut out = Vec::with_capacity(self.nodes.len());
        self.push_all(self.root, &mut out);
        out
    }

    /// Every node in `start`'s own subtree, `start` itself included, in
    /// document order — the same walk [`Document::all_nodes_in_document_order`]
    /// does from the true root, but scoped to one node.
    ///
    /// Used by streaming validation (`src/validate/engine.rs`) to fire rules
    /// within one record's subtree without re-walking the whole document —
    /// see `spec/streaming/`.
    pub(crate) fn nodes_in_subtree_order(&self, start: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        self.push_all(start, &mut out);
        out
    }

    fn push_all(&self, id: NodeId, out: &mut Vec<NodeId>) {
        out.push(id);
        out.extend_from_slice(self.namespaces(id));
        out.extend_from_slice(self.attributes(id));
        for &child in self.children(id) {
            self.push_all(child, out);
        }
    }

    /// The highest document-order value in this node's subtree.
    ///
    /// With [`Document::order`], this gives an O(1) descendant test: `x` is a
    /// descendant of `y` exactly when `order(y) < order(x) <= subtree_end(y)`.
    #[must_use]
    pub fn subtree_end(&self, id: NodeId) -> usize {
        self.data(id).subtree_end
    }

    /// Whether `descendant` lies inside the subtree rooted at `ancestor`.
    ///
    /// Excludes the node itself.
    #[must_use]
    pub fn is_descendant_of(&self, descendant: NodeId, ancestor: NodeId) -> bool {
        let order = self.order(descendant);
        order > self.order(ancestor) && order <= self.subtree_end(ancestor)
    }

    /// The index of `id` among its siblings of the same expanded name,
    /// one-based, as XPath positional predicates count them.
    fn position_among_siblings(&self, id: NodeId) -> usize {
        self.data(id).sibling_position
    }

    /// Overrides `id`'s own `sibling_position`, computed by
    /// [`Document::finalize_subtree`] only for its *children*.
    ///
    /// Streaming validation reuses one arena slot across many records
    /// (`src/xml/streaming.rs`), so a record's parent only ever has *one*
    /// child attached at finalize time — `finalize_subtree` would number
    /// every record `[1]`, which is wrong for a location such as
    /// `/orders/order[42]`. The streaming reader tracks the true
    /// cumulative count itself and calls this once per record, after
    /// `finalize_subtree`, to correct it.
    pub(crate) fn set_sibling_position(&mut self, id: NodeId, position: usize) {
        self.nodes[id.0].sibling_position = position;
    }

    /// Computes `subtree_end` and `sibling_position` for every node.
    ///
    /// Run once after a tree is built, in a single pass. Both values are
    /// derived from structure that never changes afterwards, so computing
    /// them here removes a rescan from every later query.
    pub(crate) fn finalize(&mut self) {
        for root in self.roots() {
            self.finalize_subtree(root);
        }
    }

    /// Computes `subtree_end` and `sibling_position` for one subtree,
    /// independent of the rest of the tree.
    ///
    /// [`Document::append_document`] already relies on this working on an
    /// arbitrary subtree, not just from a document's true root; streaming
    /// validation (`src/xml/streaming.rs`) reuses the same primitive once
    /// per record. `id`'s own `sibling_position` is not touched here — only
    /// its *children's* — so a caller numbering `id` itself among siblings
    /// spanning more than what is currently attached to its parent (as
    /// streaming does, since only one record is ever attached at a time)
    /// must set it separately; see [`Document::set_sibling_position`].
    ///
    /// A loop, not a recursion: an included file is finalized while the copy
    /// of the files around it is still on the stack.
    pub(crate) fn finalize_subtree(&mut self, id: NodeId) -> usize {
        // Every node after its parent, so that the reverse is children first.
        let mut nodes = vec![id];
        let mut next = 0;
        while let Some(&node) = nodes.get(next) {
            self.number_children(node);
            nodes.extend_from_slice(&self.data(node).children);
            next += 1;
        }
        for &node in nodes.iter().rev() {
            let data = self.data(node);
            // Attributes and namespace nodes are numbered before children, so
            // the highest order may be one of theirs.
            let own = data.namespaces.iter().chain(&data.attributes);
            let end = own
                .map(|&n| self.data(n).order)
                .chain(data.children.iter().map(|&n| self.data(n).subtree_end))
                .fold(data.order, usize::max);
            self.nodes[node.0].subtree_end = end;
        }
        self.data(id).subtree_end
    }

    /// Sets `sibling_position` on each child of `id`, with one counter per
    /// kind and expanded name.
    fn number_children(&mut self, id: NodeId) {
        let mut counts: std::collections::HashMap<(NodeKind, Option<String>, String), usize> =
            std::collections::HashMap::new();
        for child in self.data(id).children.clone() {
            let data = self.data(child);
            let (uri, local) = data
                .name
                .as_ref()
                .map_or((None, String::new()), |n| (n.uri.clone(), n.local.clone()));
            let counter = counts.entry((data.kind, uri, local)).or_insert(0);
            *counter += 1;
            let position = *counter;
            self.nodes[child.0].sibling_position = position;
        }
    }

    /// An absolute XPath expression that unambiguously identifies `id`.
    ///
    /// Names are written in the `*:local` wildcard form so that the result is
    /// usable without knowing the consumer's prefix bindings, which is what
    /// SVRL `@location` requires. See `spec/validation/`.
    ///
    /// # Examples
    ///
    /// ```
    /// use schematron_core::xml::Document;
    ///
    /// let doc = Document::from_str("<a><b/><b id='x'/></a>").unwrap();
    /// let second = doc.children(doc.document_element().unwrap())[1];
    /// assert_eq!(doc.location(second), "/a[1]/b[2]");
    /// ```
    #[must_use]
    pub fn location(&self, id: NodeId) -> String {
        self.location_within(id, usize::MAX).unwrap_or_default()
    }

    /// [`Document::location`], or `None` once it is longer than `room` bytes.
    /// A deep node under a long namespace URI has a location far longer than
    /// its document, so this stops instead of writing all of it.
    pub(crate) fn location_within(&self, id: NodeId, room: usize) -> Option<String> {
        // Walk up once, collecting the chain, then write the steps in a
        // single pass. Recursing and formatting `{parent}/{step}` per level
        // copies the whole ancestor prefix again at every level, which is
        // quadratic in depth — and a finding pays it once per location, so a
        // document nested a few hundred deep pays it thousands of times.
        if self.kind(id) == NodeKind::Root {
            return (room > 0).then(|| "/".to_string());
        }
        let mut chain = Vec::new();
        let mut current = Some(id);
        while let Some(node) = current {
            if self.kind(node) == NodeKind::Root {
                break;
            }
            chain.push(node);
            current = self.parent(node);
        }

        let mut out = String::new();
        for &node in chain.iter().rev() {
            out.push('/');
            self.push_location_step(node, &mut out);
            if out.len() > room {
                return None;
            }
        }
        Some(out)
    }

    /// One step of a location, without its leading `/`.
    fn push_location_step(&self, id: NodeId, out: &mut String) {
        match self.kind(id) {
            NodeKind::Root => out.push('/'),
            NodeKind::Attribute => {
                out.push('@');
                match self.name(id) {
                    Some(name) => match name.uri.as_deref() {
                        Some(uri) => {
                            out.push_str("*[");
                            out.push_str(&name_predicate(&name.local, uri));
                            out.push(']');
                        }
                        None => out.push_str(&name.local),
                    },
                    None => out.push('*'),
                }
            }
            NodeKind::Namespace => {
                let local = self.name(id).map_or("", |name| name.local.as_str());
                if local.is_empty() {
                    out.push_str("namespace::*[local-name()='']");
                } else {
                    out.push_str("namespace::");
                    out.push_str(local);
                }
            }
            NodeKind::Element => {
                match self.name(id) {
                    Some(name) => match name.uri.as_deref() {
                        Some(uri) => {
                            out.push_str("*[");
                            out.push_str(&name_predicate(&name.local, uri));
                            out.push(']');
                        }
                        None => out.push_str(&name.local),
                    },
                    None => out.push('*'),
                }
                out.push('[');
                out.push_str(itoa(self.position_among_siblings(id)).as_str());
                out.push(']');
            }
            NodeKind::Text => self.push_positional_location_step(id, "text()", out),
            NodeKind::Comment => self.push_positional_location_step(id, "comment()", out),
            // Processing instructions are counted per target, as an element
            // is per name (`finalize_subtree`), so the step must name the
            // target. Without it, `<?a?><?b?>` gives both the location
            // `processing-instruction()[1]`. A target is an XML name, so it
            // can never contain the quote.
            NodeKind::ProcessingInstruction => {
                out.push_str("processing-instruction('");
                out.push_str(self.name(id).map_or("", |name| name.local.as_str()));
                out.push_str("')[");
                out.push_str(itoa(self.position_among_siblings(id)).as_str());
                out.push(']');
            }
        }
    }

    fn push_positional_location_step(&self, id: NodeId, name: &str, out: &mut String) {
        out.push_str(name);
        out.push('[');
        out.push_str(itoa(self.position_among_siblings(id)).as_str());
        out.push(']');
    }
}

/// A positive integer as a string.
///
/// `usize::to_string` writes the digits without a hand-sized buffer, so there is
/// no index to underflow however wide `usize` is.
fn itoa(value: usize) -> String {
    value.to_string()
}

/// The predicate that identifies a namespaced name in XPath 1.0.
///
/// XPath 1.0 has no `*:local` wildcard — that is XPath 2.0 — and no default
/// namespace, so a name in a namespace cannot be written as a plain name test
/// unless the consumer happens to have bound the same prefix. `local-name()`
/// and `namespace-uri()` need nothing bound, which is why the ISO reference
/// implementation writes locations this way too.
fn name_predicate(local: &str, uri: &str) -> String {
    format!(
        "local-name()={} and namespace-uri()={}",
        xpath_literal(local),
        xpath_literal(uri)
    )
}

/// An XPath 1.0 string literal (or `concat(…)` when `value` contains both
/// single and double quotes).
fn xpath_literal(value: &str) -> String {
    if !value.contains('\'') {
        format!("'{value}'")
    } else if !value.contains('"') {
        format!("\"{value}\"")
    } else {
        let parts: Vec<String> = value
            .split('\'')
            .map(|piece| format!("'{piece}'"))
            .collect();
        format!("concat({})", parts.join(", \"'\", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(source: &str) -> Document {
        Document::from_str(source).unwrap()
    }

    #[test]
    fn root_is_not_document_element() {
        let d = doc("<a/>");
        assert_ne!(d.root(), d.document_element().unwrap());
        assert_eq!(d.kind(d.root()), NodeKind::Root);
    }

    #[test]
    fn string_value_concatenates_descendant_text() {
        let d = doc("<a>one<!-- ignored --><?also ignored?><b>two</b>three</a>");
        assert_eq!(d.string_value(d.document_element().unwrap()), "onetwothree");
    }

    #[test]
    fn string_value_of_attribute_is_its_value() {
        let d = doc("<a x='1'/>");
        let a = d.document_element().unwrap();
        let attr = d.attributes(a)[0];
        assert_eq!(d.string_value(attr), "1");
    }

    #[test]
    fn attributes_are_not_children() {
        let d = doc("<a x='1'><b/></a>");
        let a = d.document_element().unwrap();
        assert_eq!(d.children(a).len(), 1);
        assert_eq!(d.attributes(a).len(), 1);
    }

    #[test]
    fn document_order_puts_attributes_before_children() {
        let d = doc("<a x='1'><b/></a>");
        let a = d.document_element().unwrap();
        let attr = d.attributes(a)[0];
        let b = d.children(a)[0];
        assert!(d.order(attr) < d.order(b));
    }

    #[test]
    fn location_uses_positional_predicates() {
        let d = doc("<a><b/><b/></a>");
        let a = d.document_element().unwrap();
        assert_eq!(d.location(d.children(a)[1]), "/a[1]/b[2]");
    }

    #[test]
    fn appending_a_document_keeps_the_two_trees_separate() {
        let mut primary = doc("<a><b/></a>");
        let before = primary.all_nodes_in_document_order().len();
        let root = primary.append_document(&doc("<x><y/></x>"));

        // A second root, with no parent, so neither tree is inside the other.
        assert_eq!(primary.kind(root), NodeKind::Root);
        assert_eq!(primary.parent(root), None);
        assert_eq!(primary.roots().len(), 2);

        // A walk of the primary document must not stray into the merged one,
        // or rules would fire on nodes of a document they never matched.
        let a = primary.document_element().unwrap();
        assert_eq!(primary.name(a).unwrap().local, "a");
        assert_eq!(primary.all_nodes_in_document_order().len(), before);
    }

    #[test]
    fn root_of_finds_the_document_a_node_belongs_to() {
        let mut primary = doc("<a><b/></a>");
        let a = primary.document_element().unwrap();
        let b = primary.children(a)[0];
        let root = primary.append_document(&doc("<x><y/></x>"));

        let x = primary.children(root)[0];
        let y = primary.children(x)[0];

        assert_eq!(primary.root_of(b), primary.root());
        assert_eq!(primary.root_of(y), root);
        assert_ne!(primary.root_of(y), primary.root_of(b));
    }

    #[test]
    fn appended_documents_keep_document_order_increasing() {
        let mut primary = doc("<a/>");
        let highest = primary
            .all_nodes_in_document_order()
            .iter()
            .map(|&n| primary.order(n))
            .max()
            .unwrap();
        let root = primary.append_document(&doc("<x/>"));
        // A cross-document node-set must still sort deterministically.
        assert!(primary.order(root) > highest);
    }

    #[test]
    fn appended_documents_are_finalized() {
        let mut primary = doc("<a/>");
        let root = primary.append_document(&doc("<x><y/><y/></x>"));
        let x = primary.children(root)[0];
        let second = primary.children(x)[1];

        // Sibling positions and subtree ranges must be computed for the copy,
        // or locations and the axes silently misbehave.
        assert_eq!(primary.location(second), "/x[1]/y[2]");
        assert!(primary.is_descendant_of(second, root));
        assert!(!primary.is_descendant_of(second, primary.root()));
        // A node is not its own descendant.
        assert!(!primary.is_descendant_of(root, root));
        assert!(!primary.is_descendant_of(second, second));
    }

    #[test]
    fn appending_copies_attributes_and_namespaces() {
        let mut primary = doc("<a/>");
        let root = primary.append_document(&doc(r#"<x xmlns:p="urn:p" p:q="1"/>"#));
        let x = primary.children(root)[0];

        assert_eq!(primary.attributes(x).len(), 1);
        let attribute = primary.attributes(x)[0];
        assert_eq!(primary.value(attribute), "1");
        assert_eq!(
            primary.name(attribute).unwrap().uri.as_deref(),
            Some("urn:p")
        );
        assert!(!primary.namespaces(x).is_empty());
    }

    #[test]
    fn location_of_attribute() {
        let d = doc("<a><b q='2'/></a>");
        let a = d.document_element().unwrap();
        let b = d.children(a)[0];
        let attr = d.attributes(b)[0];
        assert_eq!(d.location(attr), "/a[1]/b[1]/@q");
    }

    #[test]
    fn size_base_uri_and_all_location_node_kinds_are_observable() {
        let empty = Document::empty();
        assert!(empty.is_empty());
        assert_eq!(empty.len(), 1);

        let mut d = doc(r#"<p:a xmlns:p="urn:p" p:q="1">text<!--c--><?go now?><b/></p:a>"#);
        assert!(!d.is_empty());
        assert!(d.len() > 1);
        assert_eq!(d.base_uri(), None);
        d.set_base_uri("file:///data.xml");
        assert_eq!(d.base_uri(), Some("file:///data.xml"));

        let element = d.document_element().unwrap();
        let attribute = d.attributes(element)[0];
        assert!(d.location(element).contains("local-name()='a'"));
        assert!(d.location(attribute).contains("local-name()='q'"));
        for &namespace in d.namespaces(element) {
            assert!(d.location(namespace).contains("namespace::"));
        }
        for &child in d.children(element) {
            let location = d.location(child);
            if d.kind(child) == NodeKind::Text {
                assert!(location.contains("text()"));
            } else if d.kind(child) == NodeKind::Comment {
                assert!(location.contains("comment()"));
            } else if d.kind(child) == NodeKind::ProcessingInstruction {
                assert!(location.contains("processing-instruction('"));
            }
        }
    }

    #[test]
    fn defensive_location_steps_cover_unnamed_nodes_and_root() {
        let mut d = Document::empty();
        d.nodes.push(NodeData::new(NodeKind::Attribute, None, 1));
        d.nodes.push(NodeData::new(NodeKind::Element, None, 2));
        d.nodes.push(NodeData::new(NodeKind::Namespace, None, 3));

        let mut out = String::new();
        d.push_location_step(d.root(), &mut out);
        assert_eq!(out, "/");

        out.clear();
        d.push_location_step(NodeId(1), &mut out);
        assert_eq!(out, "@*");

        out.clear();
        d.push_location_step(NodeId(2), &mut out);
        assert_eq!(out, "*[1]");

        out.clear();
        d.push_location_step(NodeId(3), &mut out);
        assert_eq!(out, "namespace::*[local-name()='']");
        assert_eq!(xpath_literal("it's"), "\"it's\"");
    }
}
