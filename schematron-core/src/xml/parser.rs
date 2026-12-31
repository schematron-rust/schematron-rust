//! Byte input to document tree.
//!
//! `quick-xml` supplies the low-level tokenizer; everything above it —
//! namespace scoping, entity policy, node identity, document order — is here,
//! because the XPath data model needs decisions that a pull parser does not
//! make for you.

use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use super::document::Document;
use super::lexical::{
    check_declaration, check_declared_encoding, check_doctype, check_doctype_keyword, is_name,
    is_ncname, is_xml_char, ExpectedEncoding,
};
use super::node::{NodeData, NodeId, NodeKind, NodeValue, QName, XMLNS_NAMESPACE, XML_NAMESPACE};
use crate::error::{Error, Result};

/// How many names are compared one by one before a set is built.
const LINEAR_LIMIT: usize = 16;

/// The names seen so far, for duplicate detection.
///
/// Almost every tag has a handful of attributes, where a scan is far cheaper
/// than hashing and allocating. A hostile tag with thousands must not cost
/// quadratic time, so past [`LINEAR_LIMIT`] the names move into a set.
enum Seen<T> {
    Few(Vec<T>),
    Many(HashSet<T>),
}

impl<T: Eq + std::hash::Hash> Seen<T> {
    fn new() -> Self {
        Seen::Few(Vec::new())
    }

    /// Records `item`; `false` if it was already there.
    fn insert(&mut self, item: T) -> bool {
        match self {
            Seen::Few(items) => {
                if items.contains(&item) {
                    return false;
                }
                items.push(item);
                if items.len() > LINEAR_LIMIT {
                    *self = Seen::Many(items.drain(..).collect());
                }
                true
            }
            Seen::Many(items) => items.insert(item),
        }
    }
}

/// The maximum element nesting depth accepted.
///
/// Tree construction is iterative, but the recursive accessors — string
/// values, descendant walks — are not, so a hostile document with a million
/// nested elements would exhaust the stack later even though it parsed. The
/// cap turns that into an error at parse time.
pub const MAX_DEPTH: usize = 1024;

/// The namespace nodes every document may have, before its length is added.
///
/// Each element has its own node for every binding in scope, so a short
/// document with many declarations on its root would otherwise ask for memory
/// in proportion to declarations times elements. A whole document may hold
/// this many plus one per byte of its source; streaming, which does not know
/// the length, holds at most this many at once.
pub const MAX_NAMESPACE_NODES: usize = 1_000_000;

/// The bytes of namespace names every document may copy, before its length is
/// taken into account.
///
/// Each element and attribute name holds its own copy of its namespace URI, and
/// each namespace node its own copy of its prefix, so a short document with a
/// long URI or prefix would otherwise ask for memory in proportion to its length
/// times the number of elements. A whole document may copy this many plus
/// [`NAMESPACE_BYTES_PER_SOURCE_BYTE`] for each byte of its source; streaming
/// holds at most this many at once. A namespace node's URI is shared, and does
/// not count.
const MAX_NAMESPACE_NAME_BYTES: usize = 64 * 1024 * 1024;

/// Far above what ordinary markup copies: a URI of 100 bytes on every element
/// of a document of nothing but `<a/>` is 25.
const NAMESPACE_BYTES_PER_SOURCE_BYTE: usize = 32;

/// One namespace declaration.
struct NsFrame {
    /// Prefix, or the empty string for the default namespace.
    prefix: String,
    /// URI, or the empty string for an undeclaration such as `xmlns=""`.
    /// Shared with the namespace node of every element it is in scope on.
    uri: Arc<str>,
}

/// The declarations visible at one point of the document.
///
/// A declaration that a nearer one hides is set aside until that one goes out
/// of scope. Finding a prefix, or listing what is in scope, therefore never
/// reads hidden declarations: with those in the way, a document that redeclares
/// the same prefixes at every level takes quadratic time.
#[derive(Default)]
struct Scope {
    /// Keyed by order of declaration, which is the order of namespace nodes.
    visible: BTreeMap<usize, NsFrame>,
    /// The key in `visible` of each visible prefix.
    by_prefix: BTreeMap<String, usize>,
    /// Every declaration still open, oldest first, with the one it hides.
    open: Vec<(usize, Option<(usize, NsFrame)>)>,
    /// How many declarations have been made, to key the next one.
    declared: usize,
}

impl Scope {
    fn declare(&mut self, frame: NsFrame) {
        self.declared += 1;
        let hidden = self
            .by_prefix
            .insert(frame.prefix.clone(), self.declared)
            .and_then(|key| self.visible.remove(&key).map(|frame| (key, frame)));
        self.open.push((self.declared, hidden));
        self.visible.insert(self.declared, frame);
    }

    /// Ends every declaration after the first `mark`, newest first.
    fn close_to(&mut self, mark: usize) {
        for (key, hidden) in self.open.drain(mark..).rev() {
            let ended = self.visible.remove(&key);
            let ended = ended.expect("a declaration is visible once every later one has ended");
            self.by_prefix.remove(&ended.prefix);
            if let Some((key, frame)) = hidden {
                self.by_prefix.insert(frame.prefix.clone(), key);
                self.visible.insert(key, frame);
            }
        }
    }

    /// The URI bound to `prefix`; `None` when it is undeclared.
    fn uri(&self, prefix: &str) -> Option<&str> {
        self.by_prefix
            .get(prefix)
            .and_then(|key| self.visible.get(key))
            .map(|frame| &*frame.uri)
            .filter(|uri| !uri.is_empty())
    }

    /// Each prefix and URI in scope, oldest declaration first.
    fn bindings(&self) -> Vec<(String, Arc<str>)> {
        self.visible
            .values()
            .filter(|frame| !frame.uri.is_empty())
            .map(|frame| (frame.prefix.clone(), frame.uri.clone()))
            .collect()
    }
}

/// What a [`Builder`] is building from.
#[derive(Clone, Copy)]
pub(crate) enum Input<'a> {
    WholeDocument(&'a str),
    /// The source is never all in memory. That is the point of streaming.
    Streaming,
}

/// A line and a column, from 1. A column counts characters.
pub(crate) type LineColumn = (usize, usize);

/// Where the text read next starts.
#[derive(Clone, Copy)]
enum Start {
    /// A byte offset in [`Input::WholeDocument`].
    Offset(usize),
    At(LineColumn),
}

/// A place in the source: a start, and the text between it and the place.
///
/// Its line and column take time to work out, and only an error needs them, so
/// that waits for [`Builder::error`].
#[derive(Clone, Copy)]
pub(crate) struct Place<'t> {
    start: Start,
    /// The markup that opens the construct, such as `<!--`.
    markup: &'static str,
    before: &'t str,
}

impl<'t> Place<'t> {
    pub(crate) const fn offset(offset: usize) -> Self {
        Self::new(Start::Offset(offset))
    }

    pub(crate) const fn at(line_column: LineColumn) -> Self {
        Self::new(Start::At(line_column))
    }

    const fn new(start: Start) -> Self {
        Self {
            start,
            markup: "",
            before: "",
        }
    }

    /// The place after `before`, in the content that `markup` opens here.
    pub(crate) const fn inside(self, markup: &'static str, before: &'t str) -> Self {
        Self {
            start: self.start,
            markup,
            before,
        }
    }

    /// The place of `part`, a slice of `tag`, the start tag that begins here.
    fn in_tag(self, tag: &'t str, part: &str) -> Self {
        let offset = part.as_ptr().addr().wrapping_sub(tag.as_ptr().addr());
        self.inside("<", tag.get(..offset).unwrap_or_default())
    }
}

/// The line and column that `text` leads to from `start`.
pub(crate) fn advance(start: LineColumn, text: &[u8]) -> LineColumn {
    text.iter().fold(start, |(line, column), &byte| match byte {
        b'\n' => (line.saturating_add(1), 1),
        // The later bytes of a character that UTF-8 writes in several.
        0x80..=0xBF => (line, column),
        _ => (line, column.saturating_add(1)),
    })
}

pub(crate) struct Builder<'a> {
    pub(crate) doc: Document,
    order: usize,
    scope: Scope,
    /// How many declarations were open before each open element's own.
    ns_marks: Vec<usize>,
    input: Input<'a>,
    /// Whether any event has been seen yet (XMLDecl must come first).
    prolog_started: bool,
    /// Whether a `<!DOCTYPE ...>` declaration has already been seen.
    saw_doctype: bool,
    /// Namespace nodes now in the arena, against `namespace_limit`.
    pub(crate) namespace_nodes: usize,
    namespace_limit: usize,
    /// Bytes of namespace names now in the arena, against
    /// `namespace_byte_limit`.
    pub(crate) namespace_bytes: usize,
    namespace_byte_limit: usize,
}

impl<'a> Builder<'a> {
    pub(crate) fn new(input: Input<'a>) -> Self {
        let length = match input {
            Input::WholeDocument(text) => text.len(),
            Input::Streaming => 0,
        };
        let namespace_limit = MAX_NAMESPACE_NODES.saturating_add(length);
        let namespace_byte_limit = MAX_NAMESPACE_NAME_BYTES
            .saturating_add(length.saturating_mul(NAMESPACE_BYTES_PER_SOURCE_BYTE));
        let mut scope = Scope::default();
        scope.declare(NsFrame {
            prefix: "xml".to_string(),
            uri: XML_NAMESPACE.into(),
        });
        Self {
            doc: Document::empty(),
            order: 0,
            scope,
            ns_marks: Vec::new(),
            input,
            prolog_started: false,
            saw_doctype: false,
            namespace_nodes: 0,
            namespace_limit,
            namespace_bytes: 0,
            namespace_byte_limit,
        }
    }

    fn next_order(&mut self) -> usize {
        self.order += 1;
        self.order
    }

    pub(crate) fn push_node(&mut self, kind: NodeKind, parent: NodeId) -> NodeId {
        let order = self.next_order();
        let id = NodeId(self.doc.nodes.len());
        self.doc
            .nodes
            .push(NodeData::new(kind, Some(parent), order));
        self.doc.nodes[parent.0].children.push(id);
        id
    }

    /// Resolves a prefix against the current scope.
    ///
    /// Returns `None` for a prefix bound to the empty URI, which is how
    /// `xmlns=""` undeclares the default namespace.
    fn lookup(&self, prefix: &str) -> Option<&str> {
        self.scope.uri(prefix)
    }

    /// Splits `prefix:local` and resolves the prefix.
    fn qname(&self, raw: &str, is_attribute: bool, position: Place<'_>) -> Result<QName> {
        if raw.is_empty() {
            return Err(self.error(position, "element or attribute name cannot be empty"));
        }
        if !raw.contains(':') && !is_ncname(raw) {
            return Err(self.error(position, format!("{raw:?} is not an XML name")));
        }
        match raw.split_once(':') {
            Some((prefix, local)) => {
                if !is_ncname(prefix) || !is_ncname(local) {
                    return Err(self.error(
                        position,
                        format!("invalid qualified name {raw:?}: prefix and local name must be non-empty NCNames"),
                    ));
                }
                let uri = self.lookup(prefix).map(ToString::to_string);
                if uri.is_none() {
                    return Err(self.error(
                        position,
                        format!("namespace prefix {prefix:?} is not declared"),
                    ));
                }
                Ok(QName::new(Some(prefix), local, uri))
            }
            // An unprefixed attribute is in no namespace, even when a default
            // namespace is in scope. An unprefixed element takes the default.
            None if is_attribute => Ok(QName::local(raw)),
            None => Ok(QName::new(
                None::<String>,
                raw,
                self.lookup("").map(ToString::to_string),
            )),
        }
    }

    /// Counts `bytes` of namespace names about to be held, and refuses past
    /// the limit.
    fn take_namespace_bytes(&mut self, bytes: usize, position: Place<'_>) -> Result<()> {
        self.namespace_bytes = self.namespace_bytes.saturating_add(bytes);
        if self.namespace_bytes <= self.namespace_byte_limit {
            return Ok(());
        }
        Err(self.error(
            position,
            format!(
                "more than {} bytes of namespace names: each element and attribute \
                 name holds its own copy of its namespace URI, and each element \
                 its own copy of every prefix in scope on it",
                self.namespace_byte_limit
            ),
        ))
    }

    /// The source from `place` on; `None` when there is no source to read.
    fn markup_at(&self, place: Place<'_>) -> Option<&'a str> {
        match (place.start, self.input) {
            (Start::Offset(offset), Input::WholeDocument(source)) => source.get(offset..),
            _ => None,
        }
    }

    pub(crate) fn error(&self, place: Place<'_>, message: impl Into<String>) -> Error {
        let start = match (place.start, self.input) {
            (Start::At(start), _) => start,
            (Start::Offset(offset), Input::WholeDocument(source)) => line_column(source, offset),
            // Streaming has no source to find an offset in. The one it gives is 0.
            (Start::Offset(_), Input::Streaming) => FIRST,
        };
        let opened = advance(start, place.markup.as_bytes());
        let (line, column) = advance(opened, place.before.as_bytes());
        Error::XmlParse {
            line,
            column,
            message: message.into(),
        }
    }

    /// Pushes the namespace declarations of a start tag, returning nothing;
    /// the caller has already recorded the stack mark.
    fn declare_namespaces(&mut self, start: &BytesStart<'_>, position: Place<'_>) -> Result<()> {
        if !attributes_are_separated(start) {
            return Err(self.error(
                position,
                "malformed attribute: white space is required between attributes",
            ));
        }
        // XML 1.0 WFC "Unique Att Spec": no attribute name, namespace
        // declarations included, may appear twice in one tag. quick-xml's own
        // check is off (`with_checks(false)`), so it is made here with a set
        // to stay linear in the number of attributes.
        let mut names: Seen<&str> = Seen::new();
        for attribute in start.attributes().with_checks(false) {
            let attribute =
                attribute.map_err(|e| self.error(position, format!("malformed attribute: {e}")))?;
            let key = attribute.key.0;
            let position = position.in_tag(start, key);
            if !names.insert(key) {
                return Err(self.error(
                    position,
                    format!("duplicate attribute {key}: an attribute name may appear only once in a tag"),
                ));
            }
            let prefix = if key == "xmlns" {
                ""
            } else if let Some(rest) = key.strip_prefix("xmlns:") {
                if !is_ncname(rest) {
                    return Err(self.error(
                        position,
                        format!("invalid namespace declaration {key:?}: prefix must be a non-empty NCName"),
                    ));
                }
                rest
            } else {
                continue;
            };
            let uri =
                decode_value(&attribute.value).map_err(|message| self.error(position, message))?;
            validate_namespace_binding(prefix, &uri)
                .map_err(|message| self.error(position, message))?;
            self.scope.declare(NsFrame {
                prefix: prefix.to_string(),
                uri: uri.into(),
            });
        }
        Ok(())
    }

    /// Builds the namespace nodes in scope on an element.
    ///
    /// XPath wants one node per *visible* binding: nearest declaration wins,
    /// and an undeclared prefix contributes nothing.
    fn attach_namespace_nodes(&mut self, element: NodeId, position: Place<'_>) -> Result<()> {
        let visible = self.scope.bindings();
        // Checked before any node is built.
        self.namespace_nodes = self.namespace_nodes.saturating_add(visible.len());
        if self.namespace_nodes > self.namespace_limit {
            return Err(self.error(
                position,
                format!(
                    "more than {} namespace nodes: each element has one for every \
                     namespace in scope on it",
                    self.namespace_limit
                ),
            ));
        }
        let prefixes = visible.iter().map(|(prefix, _)| prefix.len());
        self.take_namespace_bytes(prefixes.fold(0, usize::saturating_add), position)?;
        for (prefix, uri) in visible {
            let order = self.next_order();
            let id = NodeId(self.doc.nodes.len());
            let mut data = NodeData::new(NodeKind::Namespace, Some(element), order);
            data.name = Some(QName::local(prefix));
            data.value = NodeValue::Shared(uri);
            self.doc.nodes.push(data);
            self.doc.nodes[element.0].namespaces.push(id);
        }
        Ok(())
    }

    fn attach_attributes(
        &mut self,
        element: NodeId,
        start: &BytesStart<'_>,
        position: Place<'_>,
    ) -> Result<()> {
        // Built only past `LINEAR_LIMIT`; until then the nodes already attached
        // are compared directly, which clones nothing.
        let mut expanded: Option<HashSet<(Option<String>, String)>> = None;
        for attribute in start.attributes().with_checks(false) {
            let attribute =
                attribute.map_err(|e| self.error(position, format!("malformed attribute: {e}")))?;
            let key = attribute.key.as_ref().to_string();
            if key == "xmlns" || key.starts_with("xmlns:") {
                continue;
            }
            let position = position.in_tag(start, attribute.key.0);
            let name = self.qname(&key, true, position)?;
            self.take_namespace_bytes(name.uri.as_ref().map_or(0, String::len), position)?;
            // Namespaces in XML 1.0 section 6.3: two attributes with
            // different prefixes bound to the same URI are the same
            // attribute.
            let attached = &self.doc.nodes[element.0].attributes;
            if expanded.is_none() && attached.len() >= LINEAR_LIMIT {
                expanded = Some(
                    attached
                        .iter()
                        .filter_map(|&other| self.doc.nodes[other.0].name.as_ref())
                        .map(|seen| (seen.uri.clone(), seen.local.clone()))
                        .collect(),
                );
            }
            let duplicate = match &mut expanded {
                Some(set) => !set.insert((name.uri.clone(), name.local.clone())),
                None => attached.iter().any(|&other| {
                    self.doc.nodes[other.0]
                        .name
                        .as_ref()
                        .is_some_and(|seen| seen.local == name.local && seen.uri == name.uri)
                }),
            };
            if duplicate {
                return Err(self.error(
                    position,
                    format!(
                        "duplicate attribute {key}: it has the same namespace and local name \
                         as another attribute on this element"
                    ),
                ));
            }
            let value =
                decode_value(&attribute.value).map_err(|message| self.error(position, message))?;
            let order = self.next_order();
            let id = NodeId(self.doc.nodes.len());
            let mut data = NodeData::new(NodeKind::Attribute, Some(element), order);
            data.name = Some(name);
            data.value = value.into();
            self.doc.nodes.push(data);
            self.doc.nodes[element.0].attributes.push(id);
        }
        Ok(())
    }

    /// Appends character data, merging with a preceding text node so that
    /// CDATA boundaries and entity references do not fragment the tree.
    pub(crate) fn push_text(&mut self, parent: NodeId, text: &str) {
        if text.is_empty() {
            return;
        }
        if let Some(&last) = self.doc.nodes[parent.0].children.last() {
            if self.doc.nodes[last.0].kind == NodeKind::Text {
                self.doc.nodes[last.0].value.push_str(text);
                return;
            }
        }
        let id = self.push_node(NodeKind::Text, parent);
        self.doc.nodes[id.0].value = text.to_string().into();
    }
}

/// Whether white space follows every attribute value but the last, as XML 1.0
/// productions [40] and [44] require. quick-xml accepts `a='1'b='2'`.
///
/// A quote can only delimit a value here: anything else holding one is
/// refused when the attributes are read.
fn attributes_are_separated(tag: &str) -> bool {
    let mut open_quote = None;
    let mut after_value = false;
    // Every character that matters here is ASCII, so bytes are enough.
    for c in tag.bytes() {
        if let Some(quote) = open_quote {
            if c == quote {
                open_quote = None;
                after_value = true;
            }
            continue;
        }
        if after_value && !crate::xml::is_xml_space(char::from(c)) {
            return false;
        }
        after_value = false;
        if matches!(c, b'"' | b'\'') {
            open_quote = Some(c);
        }
    }
    true
}

/// Decodes an attribute value: line ends, then attribute-value
/// normalization, then references.
///
/// XML 1.0 section 3.3.3 turns each literal tab, line feed and carriage
/// return in an attribute value into a space, but a character reference
/// such as `&#9;` is kept as the character it names. That is why the
/// replacement runs on the raw text, before references are expanded.
fn decode_value(raw: &str) -> std::result::Result<String, String> {
    if raw.contains('<') {
        return Err("attribute value cannot contain an unescaped '<'".to_string());
    }
    let normalized: String = normalize_line_ends(raw)
        .chars()
        .map(|c| if c == '\t' || c == '\n' { ' ' } else { c })
        .collect();
    unescape(&normalized)
}

/// XML 1.0 section 2.11: a CR LF pair, or a CR on its own, becomes a single
/// LF before any other processing. Applied to literal text only. A
/// reference such as `&#13;` still yields a carriage return.
pub(crate) fn normalize_line_ends(raw: &str) -> std::borrow::Cow<'_, str> {
    if !raw.contains('\r') {
        return std::borrow::Cow::Borrowed(raw);
    }
    std::borrow::Cow::Owned(raw.replace("\r\n", "\n").replace('\r', "\n"))
}

/// Expands the five predefined entities and numeric character references.
///
/// A reference to any other entity is an error rather than a silent pass
/// through: DTD-defined entities are not resolved, and pretending an
/// unresolved entity is literal text would corrupt the data model.
fn unescape(input: &str) -> std::result::Result<String, String> {
    if !input.contains('&') {
        return Ok(input.to_string());
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find(';') else {
            return Err("unterminated entity reference: no ';' after '&'".to_string());
        };
        out.push(resolve_entity(&after[..end])?);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

/// Enforces Namespaces in XML 1.0 §§2–3 reserved prefix and URI constraints.
fn validate_namespace_binding(prefix: &str, uri: &str) -> std::result::Result<(), String> {
    if prefix == "xmlns" {
        return Err("the reserved prefix \"xmlns\" cannot be declared".to_string());
    }
    if uri == XMLNS_NAMESPACE {
        return Err(format!(
            "the reserved namespace {XMLNS_NAMESPACE:?} cannot be bound"
        ));
    }
    if prefix == "xml" && uri != XML_NAMESPACE {
        return Err(format!(
            "the reserved prefix \"xml\" may only be bound to {XML_NAMESPACE:?}"
        ));
    }
    if prefix != "xml" && uri == XML_NAMESPACE {
        return Err(format!(
            "the reserved namespace {XML_NAMESPACE:?} may only be bound to prefix \"xml\""
        ));
    }
    if !prefix.is_empty() && uri.is_empty() {
        return Err(format!(
            "namespace prefix {prefix:?} cannot be bound to an empty URI in XML 1.0"
        ));
    }
    Ok(())
}

/// Resolves one entity reference's name — the text between `&` and `;`,
/// e.g. `"amp"` or `"#65"` — to the character it denotes. Shared by
/// [`unescape`], for attribute values (still delivered as one raw,
/// escaped string), and the `Event::GeneralRef` arm in [`build`], for
/// text content (where quick-xml 0.38+ reports each reference as its own
/// event rather than leaving it embedded in `Text`).
fn resolve_entity(name: &str) -> std::result::Result<char, String> {
    match name {
        "lt" => Ok('<'),
        "gt" => Ok('>'),
        "amp" => Ok('&'),
        "quot" => Ok('"'),
        "apos" => Ok('\''),
        _ => {
            // XML 1.0 §4.1 [66] CharRef: lowercase `#x` + hex digits, or `#` + decimal digits.
            let code = if let Some(hex) = name.strip_prefix("#x") {
                (!hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit()))
                    .then(|| u32::from_str_radix(hex, 16).ok())
                    .flatten()
            } else if let Some(dec) = name.strip_prefix('#') {
                (!dec.is_empty() && dec.bytes().all(|b| b.is_ascii_digit()))
                    .then(|| dec.parse::<u32>().ok())
                    .flatten()
            } else {
                None
            };
            code.and_then(char::from_u32)
                .filter(|&ch| is_xml_char(ch))
                .ok_or_else(|| {
                    format!(
                        "invalid or unknown entity reference &{name};: only predefined entities \
                         and legal XML 1.0 numeric character references are expanded, because DTD \
                         entity declarations are not processed"
                    )
                })
        }
    }
}

/// The start of a document.
pub(crate) const FIRST: LineColumn = (1, 1);

fn line_column(source: &str, offset: usize) -> LineColumn {
    // Bounded by the length too. An offset from quick-xml has been seen inside
    // a character; it counts as the character's start.
    let end = source.floor_char_boundary(offset);
    advance(FIRST, &source.as_bytes()[..end])
}

impl Document {
    /// Parses a document from a string.
    ///
    /// Named `from_str` rather than implementing [`std::str::FromStr`]
    /// deliberately, to match [`Document::from_bytes`] and
    /// [`Document::from_path`], which the trait cannot express.
    ///
    /// # Errors
    ///
    /// Returns [`Error::XmlParse`] if the input is not well-formed, if a
    /// namespace prefix is used without being declared, or if it references
    /// an entity that is not predefined.
    ///
    /// # Examples
    ///
    /// ```
    /// use schematron_core::xml::Document;
    ///
    /// let doc = Document::from_str("<a><b/></a>").unwrap();
    /// assert!(doc.document_element().is_some());
    /// assert!(Document::from_str("<a>").is_err());
    /// ```
    #[allow(clippy::should_implement_trait)] // See the note above.
    pub fn from_str(source: &str) -> Result<Document> {
        parse(source)
    }

    /// Parses a document from bytes, transcoding UTF-16 to UTF-8 if needed.
    ///
    /// # Errors
    ///
    /// As [`Document::from_str`], plus an error if the bytes are not valid in
    /// any encoding the crate understands.
    pub fn from_bytes(bytes: &[u8]) -> Result<Document> {
        let source = decode_bytes(bytes)?;
        parse(&source)
    }

    /// Reads and parses a document from a file, recording its path as the
    /// base URI for relative reference resolution.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] if the file cannot be read, or a parse error as
    /// [`Document::from_str`].
    pub fn from_path<P: AsRef<Path>>(path: P) -> Result<Document> {
        let path = path.as_ref();
        let bytes = std::fs::read(path).map_err(|source| Error::Io {
            path: path.display().to_string(),
            source,
        })?;
        let mut doc = Document::from_bytes(&bytes).map_err(|error| add_path(error, path))?;
        doc.set_base_uri(path.display().to_string());
        Ok(doc)
    }
}

fn add_path(error: Error, path: &Path) -> Error {
    match error {
        Error::XmlParse {
            line,
            column,
            message,
        } => Error::XmlParse {
            line,
            column,
            message: format!("{}: {message}", path.display()),
        },
        other => other,
    }
}

/// Extracts the interior of a leading `<?xml ...?>` declaration, if one is
/// present at byte 0 of decoded text.
fn leading_declaration(source: &str) -> Option<&str> {
    let rest = source.strip_prefix("<?")?;
    let (raw, _) = rest.split_once("?>")?;
    let tail = raw.strip_prefix("xml")?;
    (tail.is_empty() || tail.starts_with(super::is_xml_space)).then_some(raw)
}

/// Transcodes input bytes into a UTF-8 string.
///
/// Only UTF-8 and UTF-16 are recognised, by byte order mark, and any leading
/// `<?xml ... encoding="..."?>` declaration must match the detected encoding.
pub(crate) fn decode_bytes(bytes: &[u8]) -> Result<String> {
    let error_after = |valid: &[u8], message: String| {
        let (line, column) = advance(FIRST, valid);
        Error::XmlParse {
            line,
            column,
            message,
        }
    };
    let parse_error = |message: String| error_after(&[], message);
    let check_encoding = |text: &str, detected| match leading_declaration(text) {
        Some(raw) => check_declaration(raw)
            .and_then(|declared| check_declared_encoding(declared, detected))
            .map_err(parse_error),
        None => Ok(()),
    };
    let decode_utf8 = |bytes: &[u8]| match std::str::from_utf8(bytes) {
        Ok(text) => Ok(text.to_string()),
        Err(e) => {
            let valid = &bytes[..e.valid_up_to()];
            // An encoding that the document declares explains the bytes better.
            check_encoding(&String::from_utf8_lossy(valid), ExpectedEncoding::Utf8)?;
            Err(error_after(valid, format!("invalid UTF-8: {e}")))
        }
    };
    let (decoded, detected) = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        let rest = &bytes[3..];
        if rest.starts_with(&[0xEF, 0xBB, 0xBF]) {
            return Err(parse_error(
                "document has a duplicate UTF-8 byte-order mark".to_string(),
            ));
        }
        (decode_utf8(rest)?, ExpectedEncoding::Utf8)
    } else if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        let big_endian = bytes[0] == 0xFE;
        let body = &bytes[2..];
        if !body.len().is_multiple_of(2) {
            return Err(parse_error("truncated UTF-16 input".to_string()));
        }
        // `as_chunks` gives fixed-size arrays, so the code unit conversions
        // below need no indexing and no bounds checks.
        let units: Vec<u16> = body
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&pair| {
                if big_endian {
                    u16::from_be_bytes(pair)
                } else {
                    u16::from_le_bytes(pair)
                }
            })
            .collect();
        let expected = if big_endian {
            ExpectedEncoding::Utf16Be
        } else {
            ExpectedEncoding::Utf16Le
        };
        (
            String::from_utf16(&units).map_err(|e| {
                let valid: String = char::decode_utf16(units.iter().copied())
                    .map_while(std::result::Result::ok)
                    .collect();
                error_after(valid.as_bytes(), format!("invalid UTF-16: {e}"))
            })?,
            expected,
        )
    } else {
        (decode_utf8(bytes)?, ExpectedEncoding::Utf8)
    };
    // quick-xml strips a leading UTF-8 BOM from the transcoded string.
    // A second UTF-16 mark would otherwise hide the declaration below.
    if decoded.starts_with('\u{feff}') {
        return Err(parse_error(
            "document has a duplicate UTF-16 byte-order mark".to_string(),
        ));
    }
    check_encoding(&decoded, detected)?;
    Ok(decoded)
}

/// What the tokenizer says is wrong, with its causes: `quick-xml` 0.43 names
/// only the kind of error, and leaves the reason to the error's source.
pub(super) fn describe(error: &quick_xml::Error) -> String {
    std::iter::successors(Some(error as &dyn std::error::Error), |e| e.source())
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(": ")
}

/// Opens an element: declares its namespaces, creates the node, then attaches
/// its namespace nodes and attribute nodes in document order.
pub(crate) fn open_element(
    builder: &mut Builder<'_>,
    open: &mut Vec<NodeId>,
    parent: NodeId,
    start: &BytesStart<'_>,
    position: Place<'_>,
    empty: bool,
) -> Result<()> {
    if open.len() > MAX_DEPTH {
        return Err(builder.error(
            position,
            format!("element nesting deeper than the limit of {MAX_DEPTH}"),
        ));
    }
    let element = start_element(builder, parent, start, position)?;
    if empty {
        end_element(builder);
    } else {
        open.push(element);
    }
    Ok(())
}

fn start_element(
    builder: &mut Builder<'_>,
    parent: NodeId,
    start: &BytesStart<'_>,
    position: Place<'_>,
) -> Result<NodeId> {
    builder.ns_marks.push(builder.scope.open.len());
    builder.declare_namespaces(start, position)?;

    let raw = start.name().as_ref().to_string();

    let element = builder.push_node(NodeKind::Element, parent);
    let name = builder.qname(&raw, false, position)?;
    builder.take_namespace_bytes(name.uri.as_ref().map_or(0, String::len), position)?;
    builder.doc.nodes[element.0].name = Some(name);

    builder.attach_namespace_nodes(element, position)?;
    builder.attach_attributes(element, start, position)?;
    Ok(element)
}

/// Closes an element by discarding the namespace declarations it introduced.
pub(crate) fn end_element(builder: &mut Builder<'_>) {
    if let Some(mark) = builder.ns_marks.pop() {
        builder.scope.close_to(mark);
    }
}

/// One iteration's outcome from [`handle_event`]: whether the caller should
/// keep reading, or this was `Event::Eof`.
pub(crate) enum EventOutcome {
    Continue,
    Eof,
}

/// Literal characters, in whatever construct they appear. References are
/// checked where they are resolved.
fn check_characters(builder: &Builder<'_>, event: &Event<'_>, position: Place<'_>) -> Result<()> {
    let content: &str = event;
    let Some((index, character)) = content.char_indices().find(|&(_, c)| !is_xml_char(c)) else {
        return Ok(());
    };
    let markup = match event {
        Event::Start(_) | Event::Empty(_) => "<",
        Event::CData(_) => "<![CDATA[",
        Event::Comment(_) => "<!--",
        Event::Decl(_) | Event::PI(_) => "<?",
        Event::GeneralRef(_) => "&",
        // An end tag's name matches a start tag's, which has been checked.
        Event::Text(_) | Event::DocType(_) | Event::End(_) | Event::Eof => "",
    };
    let place = match event {
        // quick-xml drops the white space after `<!DOCTYPE`, so only its start
        // is known.
        Event::DocType(_) => position,
        _ => position.inside(markup, &content[..index]),
    };
    Err(builder.error(
        place,
        format!(
            "the character U+{:04X} is not allowed in XML",
            u32::from(character)
        ),
    ))
}

/// Handles one quick-xml event against `builder`'s tree, advancing `open`
/// and `saw_element` accordingly.
///
/// Shared verbatim between whole-document parsing ([`parse`], below) and
/// streaming parsing (`src/xml/streaming.rs`), so entity/CDATA/comment/PI/
/// depth handling can never drift between the two — a streamed document is
/// still an ordinary [`Document`], just built and torn down one record at a
/// time; see `spec/streaming/`.
pub(crate) fn handle_event(
    builder: &mut Builder<'_>,
    open: &mut Vec<NodeId>,
    saw_element: &mut bool,
    position: Place<'_>,
    event: Event<'_>,
) -> Result<EventOutcome> {
    // The parent is always the innermost open element, or the root.
    let parent = *open.last().expect("the root is never popped");

    check_characters(builder, &event, position)?;

    match event {
        Event::Eof => return Ok(EventOutcome::Eof),

        Event::Start(_) | Event::Empty(_) if parent == builder.doc.root && *saw_element => {
            return Err(builder.error(position, "document has more than one document element"));
        }
        Event::Decl(_) if builder.prolog_started => {
            return Err(builder.error(
                position,
                "XML declaration must appear first at the start of the document",
            ));
        }
        Event::DocType(_) if *saw_element || builder.saw_doctype => {
            return Err(builder.error(position, "duplicate or misplaced DOCTYPE declaration"));
        }

        // The XML declaration carries no node. A DOCTYPE is checked for form
        // and then skipped: the crate does no DTD processing, and says so
        // plainly rather than half-honouring it. See spec/conformance/.
        Event::Decl(declaration) => {
            let declared =
                check_declaration(&declaration).map_err(|m| builder.error(position, m))?;
            let expected = match builder.input {
                Input::WholeDocument(_) => ExpectedEncoding::DecodedStr,
                Input::Streaming => ExpectedEncoding::Utf8,
            };
            check_declared_encoding(declared, expected).map_err(|m| builder.error(position, m))?;
            builder.prolog_started = true;
        }
        Event::DocType(declaration) => {
            // Streaming checks the keyword itself, having no source to point
            // into.
            if let Some(markup) = builder.markup_at(position) {
                check_doctype_keyword(markup.as_bytes()).map_err(|m| builder.error(position, m))?;
            }
            check_doctype(&declaration).map_err(|m| builder.error(position, m))?;
            builder.saw_doctype = true;
            builder.prolog_started = true;
        }

        Event::Start(start) => {
            builder.prolog_started = true;
            open_element(builder, open, parent, &start, position, false)?;
            *saw_element = true;
        }

        Event::Empty(start) => {
            builder.prolog_started = true;
            open_element(builder, open, parent, &start, position, true)?;
            *saw_element = true;
        }

        Event::End(_) => {
            // quick-xml has already checked that the name matches.
            open.pop();
            end_element(builder);
        }

        Event::Text(text) => {
            builder.prolog_started = true;
            let literal: &str = &text;
            if let Some(index) = literal.find("]]>") {
                let place = position.inside("", &literal[..index]);
                return Err(builder.error(place, "character data cannot contain ']]>'"));
            }
            let raw = normalize_line_ends(literal);
            let decoded = unescape(&raw).map_err(|m| builder.error(position, m))?;
            // Whitespace outside the document element is not a text node.
            if parent == builder.doc.root {
                if let Some(index) = literal.find(|c| !super::is_xml_space(c)) {
                    let place = position.inside("", &literal[..index]);
                    return Err(builder.error(place, "character data outside the document element"));
                }
            } else {
                builder.push_text(parent, &decoded);
            }
        }

        Event::CData(cdata) => {
            builder.prolog_started = true;
            let raw = normalize_line_ends(cdata.as_ref()).into_owned();
            if parent == builder.doc.root {
                return Err(builder.error(position, "CDATA outside the document element"));
            }
            builder.push_text(parent, &raw);
        }

        Event::Comment(comment) => {
            builder.prolog_started = true;
            let raw = normalize_line_ends(comment.as_ref()).into_owned();
            let id = builder.push_node(NodeKind::Comment, parent);
            builder.doc.nodes[id.0].value = raw.into();
        }

        Event::PI(pi) => {
            builder.prolog_started = true;
            let raw = normalize_line_ends(pi.as_ref()).into_owned();
            push_processing_instruction(builder, parent, position, &raw)?;
        }

        // quick-xml 0.38+ reports every entity/character reference in
        // character data as its own event rather than leaving it embedded
        // in Text, so this is where `&amp;`, `&#65;`, and any other
        // reference in element content now actually get resolved — see
        // resolve_entity's doc comment.
        Event::GeneralRef(byteref) => {
            let c = resolve_entity(&byteref).map_err(|m| builder.error(position, m))?;
            // Mirrors Event::Text: character data, including a reference
            // to it, cannot appear outside the document element.
            if parent == builder.doc.root {
                return Err(builder.error(position, "character data outside the document element"));
            }
            let mut buf = [0u8; 4];
            builder.push_text(parent, c.encode_utf8(&mut buf));
        }
    }
    Ok(EventOutcome::Continue)
}

/// Adds a processing instruction, given its text between `<?` and `?>`,
/// after checking its target.
fn push_processing_instruction(
    builder: &mut Builder<'_>,
    parent: NodeId,
    position: Place<'_>,
    raw: &str,
) -> Result<()> {
    let (target, content) = match raw.find(super::is_xml_space) {
        Some(i) => (
            raw[..i].to_string(),
            raw[i..].trim_start_matches(super::is_xml_space).to_string(),
        ),
        None => (raw.to_string(), String::new()),
    };
    if !is_name(&target) || target.eq_ignore_ascii_case("xml") {
        return Err(builder.error(
            position,
            format!("invalid processing instruction target {target:?}"),
        ));
    }
    let id = builder.push_node(NodeKind::ProcessingInstruction, parent);
    builder.doc.nodes[id.0].name = Some(QName::local(target));
    builder.doc.nodes[id.0].value = content.into();
    Ok(())
}

fn parse(source: &str) -> Result<Document> {
    let mut reader = Reader::from_str(source);
    let config = reader.config_mut();
    config.trim_text(false);
    config.expand_empty_elements = false;
    config.check_end_names = true;
    // XML 1.0 section 2.5 forbids `--` inside a comment, and quick-xml does
    // not check for it unless asked. Left off, `<!-- a -- b -->` parses here
    // and is rejected by every other XML tool — and a validator that reports
    // a document valid when its parser is the only one that would read it is
    // worse than one that refuses.
    config.check_comments = true;

    // quick-xml skips a byte order mark without counting it.
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let mut builder = Builder::new(Input::WholeDocument(source));
    let mut open: Vec<NodeId> = vec![builder.doc.root];
    let mut saw_element = false;

    loop {
        // The buffer position cannot exceed the source length, which is
        // already a usize, so this conversion cannot fail. Fallback: `usize::MAX`,
        // the end of the source — the position only locates an error, and
        // `line_column` bounds it by the source length.
        let position =
            Place::offset(usize::try_from(reader.buffer_position()).unwrap_or(usize::MAX));
        let event = reader
            .read_event()
            .map_err(|e| builder.error(position, describe(&e)))?;

        if let EventOutcome::Eof =
            handle_event(&mut builder, &mut open, &mut saw_element, position, event)?
        {
            break;
        }
    }

    if open.len() != 1 {
        return Err(builder.error(
            Place::offset(source.len()),
            "unclosed element at end of input",
        ));
    }
    if !saw_element {
        return Err(builder.error(Place::offset(0), "document has no element"));
    }
    let mut document = builder.doc;
    document.finalize();
    Ok(document)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml::NodeKind;

    fn doc(source: &str) -> Document {
        Document::from_str(source).unwrap()
    }

    #[test]
    fn parses_nested_elements() {
        let d = doc("<a><b><c/></b></a>");
        let a = d.document_element().unwrap();
        let b = d.children(a)[0];
        assert_eq!(d.name(b).unwrap().local, "b");
        assert_eq!(d.children(b).len(), 1);
    }

    #[test]
    fn resolves_default_namespace_for_elements_only() {
        let d = doc(r#"<a xmlns="urn:n" x="1"/>"#);
        let a = d.document_element().unwrap();
        assert_eq!(d.name(a).unwrap().uri.as_deref(), Some("urn:n"));
        let attr = d.attributes(a)[0];
        // An unprefixed attribute is in no namespace even under a default.
        assert_eq!(d.name(attr).unwrap().uri, None);
    }

    #[test]
    fn resolves_prefixed_names() {
        let d = doc(r#"<p:a xmlns:p="urn:n" p:x="1"/>"#);
        let a = d.document_element().unwrap();
        assert_eq!(d.name(a).unwrap().uri.as_deref(), Some("urn:n"));
        let attr = d.attributes(a)[0];
        assert_eq!(d.name(attr).unwrap().uri.as_deref(), Some("urn:n"));
    }

    #[test]
    fn undeclares_default_namespace() {
        let d = doc(r#"<a xmlns="urn:n"><b xmlns=""/></a>"#);
        let a = d.document_element().unwrap();
        let b = d.children(a)[0];
        assert_eq!(d.name(b).unwrap().uri, None);
    }

    #[test]
    fn undeclared_prefix_is_an_error() {
        assert!(Document::from_str("<p:a/>").is_err());
    }

    #[test]
    fn namespace_nodes_include_inherited_and_xml() {
        let d = doc(r#"<a xmlns:p="urn:n"><b/></a>"#);
        let a = d.document_element().unwrap();
        let b = d.children(a)[0];
        let prefixes: Vec<String> = d
            .namespaces(b)
            .iter()
            .map(|&n| d.name(n).unwrap().local.clone())
            .collect();
        assert!(prefixes.contains(&"p".to_string()));
        assert!(prefixes.contains(&"xml".to_string()));
    }

    #[test]
    fn expands_predefined_entities() {
        let d = doc("<a>&lt;&amp;&gt;&quot;&apos;&#65;&#x42;&#x63;</a>");
        assert_eq!(d.string_value(d.document_element().unwrap()), "<&>\"'ABc");
    }

    #[test]
    fn rejects_unknown_entity() {
        assert!(Document::from_str("<a>&nbsp;</a>").is_err());
    }

    #[test]
    fn merges_cdata_with_adjacent_text() {
        let d = doc("<a>one<![CDATA[<two>]]>three</a>");
        let a = d.document_element().unwrap();
        assert_eq!(d.children(a).len(), 1);
        assert_eq!(d.string_value(a), "one<two>three");
    }

    #[test]
    fn keeps_comments_and_processing_instructions() {
        let d = doc("<a><!--c--><?target \t\u{a0}data?><?empty?></a>");
        let a = d.document_element().unwrap();
        assert_eq!(d.kind(d.children(a)[0]), NodeKind::Comment);
        assert_eq!(d.value(d.children(a)[0]), "c");
        let pi = d.children(a)[1];
        assert_eq!(d.kind(pi), NodeKind::ProcessingInstruction);
        assert_eq!(d.name(pi).unwrap().local, "target");
        assert_eq!(d.value(pi), "\u{a0}data");
        let empty = d.children(a)[2];
        assert_eq!(d.value(empty), "");
    }

    #[test]
    fn preserves_whitespace_in_text() {
        let d = doc("<a>  <b/>  </a>");
        let a = d.document_element().unwrap();
        assert_eq!(d.children(a).len(), 3);
    }

    #[test]
    fn rejects_unclosed_element() {
        assert!(Document::from_str("<a><b></a>").is_err());
    }

    #[test]
    fn rejects_a_double_hyphen_inside_a_comment() {
        // XML 1.0 section 2.5: "For compatibility, the string `--` MUST NOT
        // occur within comments." A comment may also not end `--->`, which is
        // the same rule seen from the other end.
        assert!(Document::from_str("<a><!-- x-- y --></a>").is_err());
        assert!(Document::from_str("<a><!-- x ---></a>").is_err());
        assert!(Document::from_str("<a><!--- x ---></a>").is_err());
        assert!(Document::from_str("<a><!---></a>").is_err());

        // The legal neighbours, including the empty comment.
        assert!(Document::from_str("<a><!-- x --></a>").is_ok());
        assert!(Document::from_str("<a><!----></a>").is_ok());
        assert!(Document::from_str("<a><!-- - --></a>").is_ok());
    }

    #[test]
    fn rejects_text_outside_document_element() {
        assert!(Document::from_str("junk<a/>").is_err());
    }

    #[test]
    fn skips_doctype_without_failing() {
        let d = doc("<!DOCTYPE a><a/>");
        assert_eq!(d.name(d.document_element().unwrap()).unwrap().local, "a");
    }

    #[test]
    fn decodes_utf16_with_byte_order_mark() {
        let text = "<a>x</a>";
        let mut bytes = vec![0xFF, 0xFE];
        for unit in text.encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        let d = Document::from_bytes(&bytes).unwrap();
        assert_eq!(d.string_value(d.document_element().unwrap()), "x");
    }

    #[test]
    fn line_column_counts_from_one() {
        assert_eq!(line_column("abc\ndef", 5), (2, 2));
        assert_eq!(line_column("abc", 0), (1, 1));
    }

    #[test]
    fn line_column_does_not_panic_on_a_position_inside_a_multi_byte_character() {
        // Found by fuzzing (fuzz_xml): quick-xml's own byte offset does not
        // promise to land on a char boundary, and a naive `&source[..position]`
        // panics rather than erroring when it doesn't — U+0085 (NEL) is two
        // bytes in UTF-8; a position of 1, landing between them, used to
        // panic instead of rounding down to the boundary at 0.
        let source = "\u{85}x";
        assert_eq!(line_column(source, 1), (1, 1));
    }

    #[test]
    fn byte_decoding_reports_each_encoding_failure() {
        assert!(decode_bytes(&[0xEF, 0xBB, 0xBF, 0xFF]).is_err());
        assert!(decode_bytes(&[0xFF]).is_err());
        assert!(decode_bytes(&[0xFF, 0xFE, 0x00]).is_err());
        assert!(decode_bytes(&[0xFF, 0xFE, 0x00, 0xD8]).is_err());

        let text = "<a>z</a>";
        let mut big_endian = vec![0xFE, 0xFF];
        for unit in text.encode_utf16() {
            big_endian.extend_from_slice(&unit.to_be_bytes());
        }
        let document = Document::from_bytes(&big_endian).unwrap();
        assert_eq!(
            document.string_value(document.document_element().unwrap()),
            "z"
        );

        let encode_utf16 = |s: &str, big: bool| {
            let mut out = if big {
                vec![0xFE, 0xFF]
            } else {
                vec![0xFF, 0xFE]
            };
            for unit in s.encode_utf16() {
                out.extend_from_slice(&if big {
                    unit.to_be_bytes()
                } else {
                    unit.to_le_bytes()
                });
            }
            out
        };
        assert!(decode_bytes(&encode_utf16(
            "<?xml version='1.0' encoding='UTF-16'?><r/>",
            false
        ))
        .is_ok());
        assert!(decode_bytes(&encode_utf16(
            "<?xml version='1.0' encoding='UTF-16LE'?><r/>",
            false
        ))
        .is_ok());
        assert!(decode_bytes(&encode_utf16(
            "<?xml version='1.0' encoding='UTF-16BE'?><r/>",
            true
        ))
        .is_ok());
        assert!(decode_bytes(&encode_utf16(
            "<?xml version='1.0' encoding='UTF-8'?><r/>",
            false
        ))
        .is_err());
        assert!(decode_bytes(&encode_utf16(
            "<?xml version='1.0' encoding='UTF-16BE'?><r/>",
            false
        ))
        .is_err());
        assert!(decode_bytes(&encode_utf16(
            "<?xml version='1.0' encoding='UTF-16LE'?><r/>",
            true
        ))
        .is_err());
        assert!(decode_bytes(b"<?xml version='1.0' encoding='UTF-8'?><r/>").is_ok());
        assert!(decode_bytes(b"<?xml version='1.0' encoding='UTF-16'?><r/>").is_err());
        assert!(decode_bytes(b"<?xml version='1.0' encoding='ISO-8859-1'?><r/>").is_err());
        assert!(decode_bytes(b"<?xml?><r/>").is_err());
        assert!(Document::from_str("<?xml version='1.0' encoding='ISO-8859-1'?><r/>").is_err());
        assert!(Document::from_str("<?xml-stylesheet href='s.xsl'?><r/>").is_ok());
        assert!(Document::from_str("<?xml?><r/>").is_err());
    }

    #[test]
    fn path_context_preserves_non_parse_errors_defensively() {
        let error = Error::Resolve {
            href: "x".into(),
            message: "failed".into(),
        };
        assert!(matches!(
            add_path(error, Path::new("input.xml")),
            Error::Resolve { .. }
        ));
        let parse = add_path(
            Error::XmlParse {
                line: 2,
                column: 3,
                message: "bad".into(),
            },
            Path::new("input.xml"),
        );
        assert!(parse.to_string().contains("input.xml"));
    }

    #[test]
    fn entity_and_attribute_failures_are_contextual() {
        assert!(unescape("before &amp")
            .unwrap_err()
            .contains("unterminated"));
        for entity in ["#", "#x", "#x110000", "#not-a-number", "unknown"] {
            assert!(resolve_entity(entity).is_err(), "{entity}");
        }
        assert!(Document::from_str(r#"<a x="&unknown;"/>"#).is_err());
        assert!(Document::from_str(r#"<a xmlns:p="&unknown;"><p:b/></a>"#).is_err());
        assert!(Document::from_str("<a broken></a>").is_err());
        assert!(Document::from_str("<a broken/>").is_err());
        assert!(Document::from_str("<a p:x='1'/>").is_err());
        assert!(Document::from_str("<a x='1' x='2'/>").is_err());
        assert!(Document::from_str("<a xmlns:='urn:a'/>").is_err());
        assert!(Document::from_str("<a xmlns:p='http://www.w3.org/2000/xmlns/'/>").is_err());
        assert!(
            Document::from_str("<a xmlns:p='urn:a' xmlns:q='urn:a' p:x='1' q:x='2'/>").is_err()
        );
        assert!(Document::from_str("<a>]]></a>").is_err());
        assert!(Document::from_str("<a><?xMl foo?></a>").is_err());
        assert!(Document::from_str("<a>before &amp</a>").is_err());

        let start = quick_xml::events::BytesStart::from_content("a broken", 1);
        let mut builder = Builder::new(Input::WholeDocument("<a broken/>"));
        let root = builder.doc.root();
        let element = builder.push_node(NodeKind::Element, root);
        assert!(builder
            .attach_attributes(element, &start, Place::offset(0))
            .is_err());

        let mut open = vec![root];
        let mut saw_element = true;
        assert!(handle_event(
            &mut builder,
            &mut open,
            &mut saw_element,
            Place::offset(0),
            quick_xml::events::Event::Text(quick_xml::events::BytesText::from_escaped(
                "before &amp"
            )),
        )
        .is_err());
    }

    #[test]
    fn document_level_structure_errors_are_rejected() {
        assert!(Document::from_str("<a/><b/>").is_err());
        assert!(Document::from_str("<a/><?xml version='1.0'?>").is_err());
        assert!(Document::from_str("<a/><!DOCTYPE b>").is_err());
        assert!(Document::from_str("<![CDATA[x]]><a/>").is_err());
        assert!(Document::from_str("&amp;<a/>").is_err());
        assert!(Document::from_str("<!-- only a comment -->").is_err());
        assert!(Document::from_bytes(b"\xEF\xBB\xBF\xEF\xBB\xBF<a/>").is_err());
    }

    /// Duplicate detection switches from a scan to a set on wide tags; both
    /// sides of the switch have to reject.
    #[test]
    fn duplicates_are_found_on_tags_of_any_width() {
        for width in [2, LINEAR_LIMIT, LINEAR_LIMIT + 1, 3 * LINEAR_LIMIT] {
            let list = |f: &dyn Fn(usize) -> String| (0..width).map(f).collect::<String>();
            let attributes = list(&|i| format!(" a{i}='v'"));
            let prefixed = list(&|i| format!(" p:a{i}='v'"));
            let declarations = list(&|i| format!(" xmlns:n{i}='urn:{i}'"));
            let open = "<a xmlns:p='urn:p' xmlns:q='urn:p'";

            assert!(Document::from_str(&format!("<a{attributes}{declarations}/>")).is_ok());
            assert!(Document::from_str(&format!("<a{attributes} a0='w'/>")).is_err());
            assert!(Document::from_str(&format!("<a{declarations} xmlns:n0='urn:x'/>")).is_err());
            for repeated in [0, width - 1] {
                let source = format!("{open}{prefixed} q:a{repeated}='w'/>");
                assert!(Document::from_str(&source).is_err(), "{source}");
            }
            assert!(Document::from_str(&format!("{open}{prefixed} q:other='w'/>")).is_ok());
        }
    }

    #[test]
    fn the_nesting_limit_is_exact() {
        let nested = |depth: usize| "<a>".repeat(depth) + &"</a>".repeat(depth);
        assert!(Document::from_str(&nested(MAX_DEPTH)).is_ok());
        assert!(Document::from_str(&nested(MAX_DEPTH + 1)).is_err());
    }

    #[test]
    fn a_namespace_declaration_goes_out_of_scope_at_its_end_tag() {
        assert!(Document::from_str(r#"<r><a xmlns:p="urn:p"><p:b/></a></r>"#).is_ok());
        let error = Document::from_str(r#"<r><a xmlns:p="urn:p"/><p:b/></r>"#).unwrap_err();
        assert!(error.to_string().contains('p'), "{error}");
    }

    #[test]
    fn nesting_limit_empty_text_and_live_positions_are_bounded() {
        let mut source = "<a>".repeat(MAX_DEPTH + 2);
        source.push_str(&"</a>".repeat(MAX_DEPTH + 2));
        assert!(Document::from_str(&source).is_err());

        let mut builder = Builder::new(Input::Streaming);
        assert!(matches!(
            builder.error(Place::at((7, 11)), "x"),
            Error::XmlParse {
                line: 7,
                column: 11,
                ..
            }
        ));
        let root = builder.doc.root;
        builder.push_text(root, "");
        assert!(builder.doc.children(root).is_empty());
        end_element(&mut builder);
    }
}
