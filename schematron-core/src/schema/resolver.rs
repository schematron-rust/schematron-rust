//! Fetching the documents that `include` and `extends href` point at.
//!
//! Resolution is behind a trait so that a caller can supply schemas from a
//! bundle, a database, or a test fixture rather than the filesystem. The
//! default reads local files and refuses network URIs: fetching over the
//! network is a decision an application makes, not something a validation
//! library should do behind the caller's back.

use std::borrow::Cow;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::error::{Error, Result};

/// Turns an `href` into document source text.
pub trait Resolver: fmt::Debug + Send + Sync {
    /// Fetches the document at `href`, resolved relative to `base`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Resolve`] when the target cannot be fetched, or when
    /// the resolver declines to fetch it.
    fn resolve(&self, href: &str, base: Option<&str>) -> Result<String>;

    /// The base URI to use for references *inside* the fetched document.
    ///
    /// The default joins `href` onto `base` the way a relative path joins a
    /// directory, so that nested includes resolve relative to the file that
    /// contains them rather than to the top-level schema.
    fn rebase(&self, href: &str, base: Option<&str>) -> Option<String> {
        Some(base_uri_of(&join(href, base)))
    }
}

/// Collapses `.` and redundant `..` segments lexically without touching the filesystem.
fn normalize_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                if matches!(
                    out.components().next_back(),
                    Some(std::path::Component::Normal(_))
                ) {
                    out.pop();
                } else {
                    out.push(component);
                }
            }
            other => out.push(other),
        }
    }
    out
}

/// A joined path as a base URI.
///
/// Rebuilding a path from its components writes the platform separator, so on
/// Windows a base would come back with `\` and no longer match an href or a
/// resolver key written with `/`. Windows file APIs accept `/`, except after a
/// `\\` prefix (UNC and verbatim paths), which is left alone.
fn base_uri_of(path: &Path) -> String {
    let text = path.to_string_lossy();
    #[cfg(windows)]
    if !text.starts_with(r"\\") {
        return text.replace('\\', "/");
    }
    text.into_owned()
}

/// File paths may contain `file://` schemes, redundant separators, `.` or `..`
/// segments, relative paths confined to a [`DirectoryResolver`] root, or
/// Windows backslashes. Ask the resolver before treating those spellings as
/// aliases, since a memory resolver can use the same strings as distinct
/// opaque keys and a custom resolver may map unrelated names to one token.
pub(crate) fn same_location(resolver: &dyn Resolver, primary: &str, origin: &str) -> bool {
    if primary == origin {
        return true;
    }
    let (primary_file, origin_file) = (base_path(primary), base_path(origin));
    let primary_path = normalize_path(Path::new(&*primary_file));
    let origin_path = normalize_path(Path::new(&*origin_file));
    let lexical_alias = primary_path == origin_path
        || (primary_path.is_relative()
            && primary_path.file_name().is_some()
            && origin_path.ends_with(&primary_path));
    lexical_alias
        && resolver.rebase(primary, None).as_deref() == Some(origin)
        && same_file_if_present(&primary_file, &origin_file)
}

/// Lets the filesystem overrule a lexical alias. `..` after a symlink, or a
/// relative name that a [`DirectoryResolver`] places under its root, can
/// spell two different files alike, and calling them one would validate the
/// instance in place of the referenced document. A primary name that is not a
/// file (a synthetic base URI) is left to the lexical rule.
fn same_file_if_present(primary: &str, origin: &str) -> bool {
    std::fs::canonicalize(primary).map_or(true, |primary| {
        std::fs::canonicalize(origin).is_ok_and(|origin| origin == primary)
    })
}

/// Joins a relative `href` onto the directory containing `base`.
fn join(href: &str, base: Option<&str>) -> PathBuf {
    let path = Path::new(href);
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        match base.map(Path::new).and_then(Path::parent) {
            Some(directory) => directory.join(path),
            None => path.to_path_buf(),
        }
    };
    normalize_path(&joined)
}

/// The local file that `href` names, relative to the file at `base`.
fn local_path(href: &str, base: Option<&str>) -> PathBuf {
    join(&href_path(href), base.map(base_path).as_deref())
}

fn refuse_network_uri(href: &str) -> Result<()> {
    let lower = href.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Err(Error::Resolve {
            href: href.to_string(),
            message: "this resolver does not perform network access; \
                      fetch the document yourself and supply it through a \
                      custom Resolver, or vendor it next to the schema"
                .to_string(),
        });
    }
    Ok(())
}

/// The path that an `href` names. It is a URI reference, so a space is written
/// `%20`, and a percent sign `%25`.
fn href_path(href: &str) -> Cow<'_, str> {
    percent_decode(href.strip_prefix(FILE_SCHEME).unwrap_or(href))
}

/// The path of a base, which is a plain path unless written as a `file:` URI.
fn base_path(base: &str) -> Cow<'_, str> {
    base.strip_prefix(FILE_SCHEME)
        .map_or(Cow::Borrowed(base), percent_decode)
}

/// Decodes `%XX` escapes. Anything that is not one stays as written, and so
/// does the whole text if the result is not UTF-8.
fn percent_decode(text: &str) -> Cow<'_, str> {
    if !text.contains('%') {
        return Cow::Borrowed(text);
    }
    let digit = |byte: Option<&u8>| char::from(*byte?).to_digit(16);
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut rest = bytes;
    while let Some((&byte, after)) = rest.split_first() {
        let escape = digit(after.first())
            .zip(digit(after.get(1)))
            .filter(|_| byte == b'%')
            .and_then(|(high, low)| u8::try_from(high << 4 | low).ok());
        out.push(escape.unwrap_or(byte));
        rest = if escape.is_some() { &after[2..] } else { after };
    }
    String::from_utf8(out).map_or(Cow::Borrowed(text), Cow::Owned)
}

fn read_local_file(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path).map_err(|source| Error::Resolve {
        href: path.display().to_string(),
        message: source.to_string(),
    })?;
    crate::xml::decode_bytes(&bytes).map_err(|source| Error::Resolve {
        href: path.display().to_string(),
        message: source.to_string(),
    })
}

/// Reads included documents from the local filesystem.
///
/// Relative hrefs resolve against the directory of the including document.
/// `%XX` escapes in an href are decoded, so `my%20rules.sch` is the file
/// `my rules.sch`.
/// `http:` and `https:` URIs are refused with a message that says why, rather
/// than being silently skipped or silently fetched.
///
/// For untrusted schemas or documents, prefer [`DirectoryResolver`] (confined
/// to one root directory) or [`MemoryResolver`].
///
/// # Examples
///
/// ```
/// use schematron_core::schema::{FileResolver, Resolver};
///
/// let resolver = FileResolver::new();
/// let error = resolver.resolve("https://example.com/x.sch", None).unwrap_err();
/// assert!(error.to_string().contains("network"));
/// ```
#[derive(Debug, Clone, Default)]
pub struct FileResolver;

impl FileResolver {
    /// A resolver that reads the local filesystem.
    #[must_use]
    pub fn new() -> Self {
        Self
    }
}

impl Resolver for FileResolver {
    fn resolve(&self, href: &str, base: Option<&str>) -> Result<String> {
        refuse_network_uri(href)?;
        read_local_file(&local_path(href, base))
    }

    fn rebase(&self, href: &str, base: Option<&str>) -> Option<String> {
        Some(base_uri_of(&local_path(href, base)))
    }
}

/// Reads included documents from a single root directory on the local
/// filesystem, refusing any path that escapes that root.
///
/// Unlike [`FileResolver`], `DirectoryResolver` canonicalizes both its root
/// directory and every resolved target, refusing `../` traversals, absolute
/// paths outside the root, symbolic links pointing outside the root, and
/// `http:`/`https:` URIs.
///
/// # Examples
///
/// ```
/// use schematron_core::schema::{DirectoryResolver, Resolver};
///
/// let resolver = DirectoryResolver::new(std::env::temp_dir())?;
/// assert!(resolver.resolve("https://example.com/x.sch", None).is_err());
/// # Ok::<(), schematron_core::Error>(())
/// ```
#[derive(Debug, Clone)]
pub struct DirectoryResolver {
    root: PathBuf,
}

impl DirectoryResolver {
    /// Creates a resolver confined to `root`, canonicalizing `root` up front.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] if `root` does not exist or cannot be
    /// canonicalized.
    pub fn new<P: AsRef<Path>>(root: P) -> Result<Self> {
        let path = root.as_ref();
        let canonical = std::fs::canonicalize(path).map_err(|source| Error::Io {
            path: path.display().to_string(),
            source,
        })?;
        Ok(Self { root: canonical })
    }

    /// The canonicalized root directory this resolver is confined to.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    fn resolve_path(&self, href: &str, base: Option<&str>) -> PathBuf {
        let joined = local_path(href, base);
        if joined.is_absolute() {
            joined
        } else {
            normalize_path(&self.root.join(joined))
        }
    }
}

impl Resolver for DirectoryResolver {
    fn resolve(&self, href: &str, base: Option<&str>) -> Result<String> {
        refuse_network_uri(href)?;
        let candidate = self.resolve_path(href, base);
        // One message for a missing file and a refused one. Two would tell
        // the author of an untrusted schema which files exist outside.
        let canonical = std::fs::canonicalize(&candidate)
            .ok()
            .filter(|path| path.starts_with(&self.root))
            .ok_or_else(|| Error::Resolve {
                href: href.to_string(),
                message: format!(
                    "there is no such file inside the resolver root {}, and a path \
                     outside it is refused",
                    self.root.display()
                ),
            })?;
        read_local_file(&canonical)
    }

    fn rebase(&self, href: &str, base: Option<&str>) -> Option<String> {
        Some(base_uri_of(&self.resolve_path(href, base)))
    }
}

const FILE_SCHEME: &str = "file://";

/// Serves documents from an in-memory map, keyed by href.
///
/// Intended for tests and for embedding a schema and its includes in a
/// binary, where reaching the filesystem is neither possible nor wanted.
///
/// # Examples
///
/// ```
/// use schematron_core::schema::{MemoryResolver, Resolver};
///
/// let resolver = MemoryResolver::new().with("common.sch", "<p/>");
/// assert_eq!(resolver.resolve("common.sch", None).unwrap(), "<p/>");
/// assert!(resolver.resolve("missing.sch", None).is_err());
/// ```
#[derive(Debug, Clone, Default)]
pub struct MemoryResolver {
    documents: std::collections::HashMap<String, String>,
}

impl MemoryResolver {
    /// An empty resolver.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a document, returning the resolver so calls can be chained.
    #[must_use]
    pub fn with(mut self, href: impl Into<String>, source: impl Into<String>) -> Self {
        self.documents.insert(href.into(), source.into());
        self
    }
}

impl Resolver for MemoryResolver {
    fn resolve(&self, href: &str, _base: Option<&str>) -> Result<String> {
        self.documents
            .get(href)
            .cloned()
            .ok_or_else(|| Error::Resolve {
                href: href.to_string(),
                message: "not present in this MemoryResolver".to_string(),
            })
    }

    fn rebase(&self, href: &str, _base: Option<&str>) -> Option<String> {
        // Keys are opaque, so an included document's own hrefs are looked up
        // by their literal keys too.
        Some(href.to_string())
    }
}

/// A shared resolver handle.
pub type SharedResolver = Arc<dyn Resolver>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_resolver_rebases_to_the_literal_key() {
        let resolver = MemoryResolver::new();
        assert_eq!(
            resolver.rebase("lib.sch", Some("main.sch")),
            Some("lib.sch".to_string())
        );
    }

    #[test]
    fn file_resolver_refuses_network_uris() {
        let error = FileResolver::new()
            .resolve("https://example.com/a.sch", None)
            .unwrap_err();
        assert!(error.to_string().contains("network"), "{error}");
    }

    #[test]
    fn file_resolver_reports_a_missing_local_file() {
        let error = FileResolver::new()
            .resolve("this-path-must-not-exist/schematron.sch", None)
            .unwrap_err();
        assert!(error.to_string().contains("this-path-must-not-exist"));
    }

    #[test]
    fn file_resolver_reports_invalid_document_encoding() {
        let path = std::env::temp_dir().join(format!(
            "schematron-invalid-encoding-{}.sch",
            std::process::id()
        ));
        std::fs::write(&path, [0xFF]).unwrap();
        let error = FileResolver::new()
            .resolve(path.to_str().unwrap(), None)
            .unwrap_err();
        std::fs::remove_file(&path).unwrap();
        assert!(error.to_string().contains("UTF-8"), "{error}");
    }

    #[test]
    fn relative_hrefs_join_the_base_directory() {
        assert_eq!(
            join("b.sch", Some("/schemas/a.sch")),
            PathBuf::from("/schemas/b.sch")
        );
        assert_eq!(
            join("sub/b.sch", Some("/schemas/a.sch")),
            PathBuf::from("/schemas/sub/b.sch")
        );
    }

    #[test]
    fn absolute_hrefs_ignore_the_base() {
        assert_eq!(
            join("/other/b.sch", Some("/schemas/a.sch")),
            PathBuf::from("/other/b.sch")
        );
    }

    #[test]
    fn memory_resolver_serves_and_reports_misses() {
        let resolver = MemoryResolver::new().with("a", "<x/>");
        assert_eq!(resolver.resolve("a", None).unwrap(), "<x/>");
        assert!(resolver.resolve("b", None).is_err());
    }

    #[test]
    fn same_location_resolves_file_aliases_without_collapsing_opaque_keys() {
        let file = FileResolver::new();
        assert!(same_location(&file, "/a/b.xml", "/a/b.xml"));
        assert!(same_location(&file, "/a/sub/../b.xml", "/a/b.xml"));
        assert!(same_location(&file, "file:///a/b.xml", "/a/b.xml"));
        assert!(!same_location(&file, "/a/primary.xml", "/a/other.xml"));
        assert!(!same_location(&file, ".", "/a/other.xml"));
        assert!(!same_location(&file, "..", "/a/other.xml"));
        assert!(!same_location(&file, "primary.xml", "/a/other.xml"));

        let memory = MemoryResolver::new();
        assert!(!same_location(&memory, "./in.xml", "in.xml"));
        assert!(!same_location(&memory, "file:///in.xml", "/in.xml"));
        assert!(!same_location(&memory, "in.xml", "/dir/in.xml"));

        let directory = DirectoryResolver::new(std::env::temp_dir()).unwrap();
        let expected = directory.rebase("input.xml", None).unwrap();
        assert!(same_location(&directory, "./sub/../input.xml", &expected));
    }
}
