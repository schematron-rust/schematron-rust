//! Parsing one repeating record at a time, in bounded memory.
//!
//! [`StreamingReader`] parses the "skeleton" — the document element and
//! nothing else — once, then parses each of its direct children as a
//! complete subtree, one at a time, into the *same* arena: each call to
//! [`StreamingReader::next_record`] first truncates the arena back to the
//! skeleton's own length, so a `NodeId` from the previous record is never
//! observed again once the next one starts. Peak memory is the skeleton
//! plus one record, not the whole document — see `spec/streaming/` for what
//! a schema and document have to look like for this to be sound at all.
//!
//! This does not replace or duplicate [`super::parser`]'s event handling:
//! [`super::parser::handle_event`] is shared verbatim, so entity, CDATA,
//! comment, PI, and depth-limit behavior can never drift between whole-
//! document and streaming parsing.

use std::cell::Cell;
use std::io::{BufRead, BufReader, Cursor, Read};
use std::rc::Rc;

use quick_xml::events::Event;
use quick_xml::Reader;

use super::document::Document;
use super::lexical::check_doctype_keyword;
use super::node::NodeId;
use super::parser::{
    advance, handle_event, Builder, EventOutcome, Input, LineColumn, Place, FIRST,
};
use crate::error::{Error, Result};

const UTF8_BOM: [u8; 3] = [0xEF, 0xBB, 0xBF];

/// Reads up to three leading bytes while they match the UTF-8 byte-order mark.
///
/// Stops immediately on any byte that cannot begin or continue a BOM so an
/// unbuffered pipe carrying `<r/>` never waits for three bytes.
fn read_bom_prefix<R: Read>(source: &mut R) -> Result<Vec<u8>> {
    let mut buf = [0u8; 3];
    let mut len = 0;
    while len < UTF8_BOM.len() {
        match source.read(&mut buf[len..]) {
            Ok(0) => break,
            Ok(n) => {
                let next = len + n;
                if buf[..next] != UTF8_BOM[..next] {
                    len = next;
                    break;
                }
                len = next;
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => {
                return Err(Error::Io {
                    path: "<stream>".to_string(),
                    source: error,
                });
            }
        }
    }
    Ok(buf[..len].to_vec())
}

/// Strips a single leading UTF-8 BOM — even if split across `read()` calls —
/// and rejects a duplicate BOM, matching [`super::parser::decode_bytes`].
fn strip_leading_bom<R: Read>(mut source: R) -> Result<std::io::Chain<Cursor<Vec<u8>>, R>> {
    let first = read_bom_prefix(&mut source)?;
    let prefix = if first == UTF8_BOM {
        let second = read_bom_prefix(&mut source)?;
        if second == UTF8_BOM {
            return Err(Error::XmlParse {
                line: 1,
                column: 1,
                message: "document has a duplicate UTF-8 byte-order mark".to_string(),
            });
        }
        second
    } else {
        first
    };
    Ok(Cursor::new(prefix).chain(source))
}

/// Counts (line, column) as bytes are consumed, so a streaming parse error
/// can still report a real position without ever buffering the whole input.
///
/// Whole-document parsing scans the complete source for this
/// (`super::parser::line_column`); a streaming source is never fully
/// buffered, so this tracks where the next event starts through the
/// standard `Read`/`BufRead` methods quick-xml already calls, rather than
/// re-deriving it from a byte offset after the fact.
struct LineTrackingReader<R> {
    inner: BufReader<R>,
    position: Rc<Cell<LineColumn>>,
}

impl<R: Read> LineTrackingReader<R> {
    fn new(inner: R) -> (Self, Rc<Cell<LineColumn>>) {
        let position = Rc::new(Cell::new(FIRST));
        (
            Self {
                inner: BufReader::new(inner),
                position: Rc::clone(&position),
            },
            position,
        )
    }

    fn advance(position: &Cell<LineColumn>, bytes: &[u8]) {
        position.set(advance(position.get(), bytes));
    }
}

impl<R: Read> Read for LineTrackingReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        Self::advance(&self.position, &buf[..n]);
        Ok(n)
    }
}

impl<R: Read> BufRead for LineTrackingReader<R> {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        self.inner.fill_buf()
    }

    fn consume(&mut self, amt: usize) {
        // `fill_buf` here just returns the buffer already filled above, at
        // no extra read cost, so the bytes being consumed can be scanned
        // for newlines before they are gone.
        if let Ok(buf) = self.inner.fill_buf() {
            let n = amt.min(buf.len());
            Self::advance(&self.position, &buf[..n]);
        }
        self.inner.consume(amt);
    }
}

/// Parses one record's worth of a document at a time. See the module
/// documentation.
///
/// Requires UTF-8 (or ASCII-compatible) input: unlike [`Document::from_bytes`],
/// there is no UTF-16 byte-order-mark transcoding here, because that would
/// mean decoding the whole input up front — exactly the cost streaming
/// exists to avoid. A UTF-16 document needs whole-document validation.
pub(crate) struct StreamingReader<R: Read> {
    reader: Reader<LineTrackingReader<std::io::Chain<Cursor<Vec<u8>>, R>>>,
    /// Reused across every `read_event_into` call: unlike `Reader::from_str`,
    /// a `BufRead`-backed reader hands back events borrowed from a buffer
    /// the caller owns, not from the original source.
    buf: Vec<u8>,
    builder: Builder<'static>,
    /// Where the next event starts.
    position: Rc<Cell<LineColumn>>,
    open: Vec<NodeId>,
    saw_element: bool,
    /// `builder.doc.nodes.len()` once the document element itself is open
    /// and nothing else has been parsed yet — the length every record is
    /// truncated back to before the next one is parsed.
    skeleton_len: usize,
    /// The namespace nodes among those, restored along with the length.
    skeleton_namespace_nodes: usize,
    /// The bytes of namespace names among those, restored likewise.
    skeleton_namespace_bytes: usize,
    /// The document element: every record is one of its direct children.
    record_parent: NodeId,
    /// One running count per (kind, expanded name), matching how
    /// `Document::finalize_subtree` groups siblings — the true cumulative
    /// count `Document::set_sibling_position` needs, since a record's
    /// parent only ever has one child attached at a time.
    sibling_counters: std::collections::HashMap<(super::NodeKind, Option<String>, String), usize>,
}

impl<R: Read> StreamingReader<R> {
    /// Parses down to and including the document element — the skeleton —
    /// leaving the reader positioned to parse its children one at a time.
    ///
    /// # Errors
    ///
    /// As [`Document::from_str`], for anything malformed before or at the
    /// document element itself.
    pub(crate) fn open(source: R) -> Result<Self> {
        let source = strip_leading_bom(source)?;
        let (counting, position) = LineTrackingReader::new(source);
        let mut reader = Reader::from_reader(counting);
        let config = reader.config_mut();
        config.trim_text(false);
        config.expand_empty_elements = false;
        config.check_end_names = true;
        config.check_comments = true;

        let mut builder = Builder::new(Input::Streaming);
        let mut open: Vec<NodeId> = vec![builder.doc.root];
        let mut saw_element = false;
        let mut buf = Vec::new();

        loop {
            buf.clear();
            let start = Place::at(position.get());
            let event = match reader.read_event_into(&mut buf) {
                Ok(event) => event,
                Err(error) => return Err(read_error(&builder, start, &buf, error)),
            };
            // A DOCTYPE after the document element is refused as misplaced,
            // so only here does the keyword need checking. The event does not
            // keep it as written; the buffer does.
            let event = match event {
                Event::DocType(declaration) => {
                    let declaration = declaration.into_owned();
                    check_doctype_keyword(&buf).map_err(|m| builder.error(start, m))?;
                    Event::DocType(declaration)
                }
                other => other,
            };
            match handle_event(&mut builder, &mut open, &mut saw_element, start, event)? {
                EventOutcome::Eof => {
                    return Err(builder.error(Place::offset(0), "document has no element"));
                }
                EventOutcome::Continue => {}
            }
            if saw_element {
                break;
            }
        }

        let record_parent = builder
            .doc
            .document_element()
            .expect("saw the document element");
        // Finalize the skeleton so wrapper nodes have valid `subtree_end` and
        // `sibling_position` before skeleton-level rules run.
        builder.doc.finalize();
        let skeleton_len = builder.doc.nodes.len();
        let skeleton_namespace_nodes = builder.namespace_nodes;
        let skeleton_namespace_bytes = builder.namespace_bytes;

        Ok(Self {
            reader,
            buf,
            builder,
            position,
            open,
            saw_element,
            skeleton_len,
            skeleton_namespace_nodes,
            skeleton_namespace_bytes,
            record_parent,
            sibling_counters: std::collections::HashMap::new(),
        })
    }

    /// The document as it stands right now: the skeleton, plus the current
    /// record if [`StreamingReader::next_record`] has returned one.
    pub(crate) fn document(&self) -> &Document {
        &self.builder.doc
    }

    /// Parses the next direct child of the document element as a complete
    /// subtree, or `None` once the document element itself has closed.
    ///
    /// Resets the arena back to the skeleton first, so a `NodeId` from the
    /// previous record is never valid to use again after this returns.
    pub(crate) fn next_record(&mut self) -> Result<Option<NodeId>> {
        // A self-closing wrapper was already closed by open(). Its epilog
        // belongs to finish(), just as it does for an explicit end tag.
        if self.open.len() == 1 {
            return Ok(None);
        }
        self.builder.namespace_nodes = self.skeleton_namespace_nodes;
        self.builder.namespace_bytes = self.skeleton_namespace_bytes;
        self.builder.doc.nodes.truncate(self.skeleton_len);
        self.builder.doc.nodes[self.record_parent.0]
            .children
            .clear();
        // The skeleton's own nodes never change, but a fresh `Vec` element
        // slot after `truncate` still needs its stale index forgotten from
        // any side table — there is none besides `children`, cleared above.

        let mut record: Option<NodeId> = None;
        loop {
            self.buf.clear();
            let start = Place::at(self.position.get());
            let event = match self.reader.read_event_into(&mut self.buf) {
                Ok(event) => event,
                Err(error) => return Err(read_error(&self.builder, start, &self.buf, error)),
            };

            // The very next `Start`/`Empty` seen while resting at the
            // document element's own depth is the next record — captured
            // before `handle_event` runs, so it is unambiguous even if the
            // event turns out to self-close (`Empty` never changes `open`).
            let opens_next_record = record.is_none()
                && self.open.len() == 2
                && matches!(
                    event,
                    quick_xml::events::Event::Start(_) | quick_xml::events::Event::Empty(_)
                );

            match handle_event(
                &mut self.builder,
                &mut self.open,
                &mut self.saw_element,
                start,
                event,
            )? {
                EventOutcome::Eof => {
                    return Err(self
                        .builder
                        .error(start, "unclosed element at end of input"));
                }
                EventOutcome::Continue => {}
            }

            if opens_next_record {
                record = Some(
                    *self.builder.doc.nodes[self.record_parent.0]
                        .children
                        .last()
                        .expect("handle_event just pushed this record onto its parent"),
                );
            }

            if self.open.len() == 1 {
                // The document element itself just closed: no more records.
                return Ok(None);
            }
            if self.open.len() == 2 {
                if record.is_some() {
                    // Back down to [root, document element]: this record's
                    // whole subtree — `Start`...`End`, or a self-closing
                    // `Empty` that never left this depth to begin with — is
                    // fully parsed.
                    break;
                }
                // Discard inter-record comments, PIs, and text between records
                // immediately so they cannot grow memory without bound.
                self.builder.doc.nodes.truncate(self.skeleton_len);
                self.builder.doc.nodes[self.record_parent.0]
                    .children
                    .clear();
            }
        }

        let record =
            record.expect("open.len() == 2 with a record is only reached after one opened");
        self.builder.doc.finalize_subtree(record);

        let key = self.sibling_key(record);
        let counter = self.sibling_counters.entry(key).or_insert(0);
        *counter += 1;
        self.builder.doc.set_sibling_position(record, *counter);

        Ok(Some(record))
    }

    /// Reads whatever remains after the document element closes — trailing
    /// whitespace, comments, and processing instructions are legal; other
    /// character data is not — mirroring the tail of whole-document
    /// parsing exactly, via the same shared [`handle_event`].
    ///
    /// Call once [`StreamingReader::next_record`] has returned `None`.
    pub(crate) fn finish(&mut self) -> Result<()> {
        if self.open.len() != 1 {
            return Err(self.builder.error(
                Place::offset(0),
                "record input must be consumed before the epilog",
            ));
        }
        let root = self.builder.doc.root;
        let root_children_len = self.builder.doc.nodes[root.0].children.len();
        loop {
            self.buf.clear();
            let start = Place::at(self.position.get());
            let event = match self.reader.read_event_into(&mut self.buf) {
                Ok(event) => event,
                Err(error) => return Err(read_error(&self.builder, start, &self.buf, error)),
            };
            if let EventOutcome::Eof = handle_event(
                &mut self.builder,
                &mut self.open,
                &mut self.saw_element,
                start,
                event,
            )? {
                break;
            }
            // Epilog comments and PIs are validated by `handle_event`, then
            // discarded so trailing content cannot accumulate in the arena.
            self.builder.doc.nodes.truncate(self.skeleton_len);
            self.builder.doc.nodes[root.0]
                .children
                .truncate(root_children_len);
        }
        Ok(())
    }

    fn sibling_key(&self, id: NodeId) -> (super::NodeKind, Option<String>, String) {
        let document = &self.builder.doc;
        let (uri, local) = document
            .name(id)
            .map_or((None, String::new()), |n| (n.uri.clone(), n.local.clone()));
        (document.kind(id), uri, local)
    }
}

/// The error for an event that could not be read. The event starts at `start`,
/// and `buf` holds what was read of it.
fn read_error(
    builder: &Builder<'_>,
    start: Place<'_>,
    buf: &[u8],
    error: quick_xml::Error,
) -> Error {
    match error {
        quick_xml::Error::Io(io) => Error::Io {
            path: "<stream>".to_string(),
            source: std::io::Error::new(io.kind(), io.to_string()),
        },
        other => {
            // Empty unless the event is not UTF-8.
            let valid = buf
                .utf8_chunks()
                .next()
                .filter(|chunk| !chunk.invalid().is_empty());
            let before = valid.map_or("", |chunk| chunk.valid());
            builder.error(start.inside("", before), super::parser::describe(&other))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{LineTrackingReader, StreamingReader};
    use std::io::{BufRead, Read};

    struct FailingRead;

    impl Read for FailingRead {
        fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("expected read failure"))
        }
    }

    struct ToggleRead {
        bytes: Option<&'static [u8]>,
    }

    impl Read for ToggleRead {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            match self.bytes.take() {
                Some(mut slice) => slice.read(buf),
                None => Err(std::io::Error::other("expected read failure")),
            }
        }
    }

    #[test]
    fn line_tracking_covers_read_and_buffered_consumption() {
        let (mut reader, position) = LineTrackingReader::new(ToggleRead {
            bytes: Some(b"a\nbc"),
        });
        let mut first = [0; 2];
        assert_eq!(reader.read(&mut first).unwrap(), 2);
        assert_eq!(position.get(), (2, 1));
        let buffered = reader.fill_buf().unwrap().to_vec();
        reader.consume(buffered.len());
        assert_eq!(position.get(), (2, 3));
        assert!(reader.read(&mut [0]).is_err());
        reader.consume(1);
        assert_eq!(position.get(), (2, 3));
    }

    #[test]
    fn streaming_structure_and_tail_errors_are_contextual() {
        assert!(StreamingReader::open(&b"<"[..]).is_err());
        assert!(StreamingReader::open(&b"bad<a/>"[..]).is_err());
        assert!(StreamingReader::open(&b"<!-- no root -->"[..]).is_err());

        let mut empty = StreamingReader::open(&b"<root/>"[..]).unwrap();
        assert!(empty.next_record().unwrap().is_none());
        empty.finish().unwrap();

        let mut unclosed = StreamingReader::open(&b"<root><record>"[..]).unwrap();
        assert!(unclosed.next_record().is_err());

        let mut mismatched = StreamingReader::open(&b"<root><a></b></root>"[..]).unwrap();
        assert!(mismatched.next_record().is_err());

        let mut malformed_record = StreamingReader::open(&b"<root><record x=></root>"[..]).unwrap();
        assert!(malformed_record.next_record().is_err());

        let mut unread = StreamingReader::open(&b"<root><record/></root>"[..]).unwrap();
        assert!(unread.finish().is_err());

        let mut malformed_tail = StreamingReader::open(&b"<root></root><"[..]).unwrap();
        assert!(malformed_tail.next_record().unwrap().is_none());
        assert!(malformed_tail.finish().is_err());

        let mut second_root = StreamingReader::open(&b"<root/><second/>"[..]).unwrap();
        assert!(second_root.next_record().unwrap().is_none());
        assert!(second_root.finish().is_err());

        // Inter-record and epilog comments are discarded, and I/O read errors
        // propagate as Error::Io.
        let mut with_comments = StreamingReader::open(
            &b"<root><!-- between --><record/><!-- after --></root><!-- epilog -->"[..],
        )
        .unwrap();
        assert!(with_comments.next_record().unwrap().is_some());
        assert!(with_comments.next_record().unwrap().is_none());
        with_comments.finish().unwrap();

        assert!(matches!(
            StreamingReader::open(FailingRead),
            Err(crate::error::Error::Io { .. })
        ));
    }

    #[test]
    fn split_utf8_bom_and_interrupted_reads_match_whole_document() {
        struct ChunkedRead<'a> {
            chunks: &'a [&'a [u8]],
            index: usize,
            offset: usize,
            interrupt_once: bool,
        }

        impl Read for ChunkedRead<'_> {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if self.interrupt_once {
                    self.interrupt_once = false;
                    return Err(std::io::Error::from(std::io::ErrorKind::Interrupted));
                }
                let Some(chunk) = self.chunks.get(self.index) else {
                    return Ok(0);
                };
                let rest = &chunk[self.offset..];
                let count = rest.len().min(buf.len());
                buf[..count].copy_from_slice(&rest[..count]);
                self.offset += count;
                if self.offset == chunk.len() {
                    self.index += 1;
                    self.offset = 0;
                }
                Ok(count)
            }
        }

        let mut split_bom = StreamingReader::open(ChunkedRead {
            chunks: &[&[0xEF], &[0xBB], &[0xBF], b"<root><record/></root>"],
            index: 0,
            offset: 0,
            interrupt_once: true,
        })
        .unwrap();
        assert!(split_bom.next_record().unwrap().is_some());
        assert!(split_bom.next_record().unwrap().is_none());
        split_bom.finish().unwrap();

        let duplicate_bom = StreamingReader::open(ChunkedRead {
            chunks: &[&[0xEF, 0xBB], &[0xBF, 0xEF], &[0xBB, 0xBF], b"<root/>"],
            index: 0,
            offset: 0,
            interrupt_once: false,
        });
        assert!(duplicate_bom.is_err());

        assert!(StreamingReader::open(ChunkedRead {
            chunks: &[&[0xEF, 0xBB]],
            index: 0,
            offset: 0,
            interrupt_once: false,
        })
        .is_err());
        assert!(StreamingReader::open(FailingRead).is_err());
        assert!(
            StreamingReader::open(&b"<?xml version='1.0' encoding='UTF-16'?><root/>"[..]).is_err()
        );
    }

    #[test]
    fn the_live_record_arena_has_the_same_peak_after_an_early_failure() {
        fn peak(records: usize) -> (usize, usize) {
            let xml = format!(
                "<orders><order/>{}</orders>",
                "<order id='ok'/>".repeat(records)
            );
            let mut reader = StreamingReader::open(xml.as_bytes()).unwrap();
            assert!(reader.next_record().unwrap().is_some());
            // The cap is reached on the first record. The validator still
            // consumes this stream to check the well-formedness of its tail.
            let mut peak = (0, 0);
            while reader.next_record().unwrap().is_some() {
                let nodes = &reader.document().nodes;
                peak = (peak.0.max(nodes.len()), peak.1.max(nodes.capacity()));
            }
            reader.finish().unwrap();
            peak
        }
        assert_eq!(peak(10), peak(10_000));
    }
}
