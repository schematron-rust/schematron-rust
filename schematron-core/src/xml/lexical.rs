//! The lexical rules of XML 1.0 that the tokenizer does not check: names,
//! literal characters and the XML declaration.

/// XML 1.0 `[2] Char`. Surrogates are already excluded by `char`.
pub(crate) const fn is_xml_char(ch: char) -> bool {
    matches!(
        ch,
        '\t' | '\n' | '\r' | '\u{20}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}'
    )
}

/// XML 1.0 fifth edition `[4] NameStartChar`, less the colon.
pub(crate) const fn is_name_start(ch: char) -> bool {
    matches!(
        ch,
        'A'..='Z' | '_' | 'a'..='z' | '\u{C0}'..='\u{D6}' | '\u{D8}'..='\u{F6}'
            | '\u{F8}'..='\u{2FF}' | '\u{370}'..='\u{37D}' | '\u{37F}'..='\u{1FFF}'
            | '\u{200C}'..='\u{200D}' | '\u{2070}'..='\u{218F}' | '\u{2C00}'..='\u{2FEF}'
            | '\u{3001}'..='\u{D7FF}' | '\u{F900}'..='\u{FDCF}' | '\u{FDF0}'..='\u{FFFD}'
            | '\u{10000}'..='\u{EFFFF}'
    )
}

/// XML 1.0 `[4a] NameChar`, less the colon.
pub(crate) const fn is_name_char(ch: char) -> bool {
    is_name_start(ch)
        || matches!(
            ch,
            '-' | '.' | '0'..='9' | '\u{B7}' | '\u{300}'..='\u{36F}' | '\u{203F}'..='\u{2040}'
        )
}

/// Namespaces in XML `NCName`: a name with no colon.
pub(super) fn is_ncname(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(is_name_start) && chars.all(is_name_char)
}

/// XML 1.0 `[5] Name`, which may hold colons anywhere.
pub(super) fn is_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c == ':' || is_name_start(c))
        && chars.all(|c| c == ':' || is_name_char(c))
}

/// The keyword of a document type declaration, given the markup from its `<`.
///
/// The tokenizer also takes `<!doctype`, and drops the keyword and the white
/// space after it from what it reports, so both are checked on the source.
pub(super) fn check_doctype_keyword(markup: &[u8]) -> Result<(), String> {
    match markup.strip_prefix(b"<!DOCTYPE") {
        Some(rest)
            if rest
                .first()
                .is_some_and(|&b| super::is_xml_space(char::from(b))) =>
        {
            Ok(())
        }
        Some(_) => Err("white space is required after <!DOCTYPE".to_string()),
        None => Err("a document type declaration begins <!DOCTYPE, in capitals".to_string()),
    }
}

/// XML 1.0 `[28] doctypedecl`, given the text after `<!DOCTYPE` and its white
/// space, up to the closing `>`: a name, then optionally an external
/// identifier and an internal subset.
///
/// Only the form is checked. Nothing in the declaration is read, and no
/// external identifier is ever followed.
pub(super) fn check_doctype(raw: &str) -> Result<(), String> {
    let end = raw
        .find(|c| super::is_xml_space(c) || c == '[')
        .unwrap_or(raw.len());
    let (name, mut rest) = raw.split_at(end);
    if !is_name(name) {
        return Err(format!(
            "malformed DOCTYPE declaration: {name:?} is not an XML name"
        ));
    }
    let after_space = rest.trim_start_matches(super::is_xml_space);
    // An external identifier needs white space before it.
    if after_space.len() < rest.len() {
        if let Some(keyword) = after_space.strip_prefix("SYSTEM") {
            rest = quoted_literal(keyword)?.1;
        } else if let Some(keyword) = after_space.strip_prefix("PUBLIC") {
            let (public, after) = quoted_literal(keyword)?;
            if !public.chars().all(is_pubid_char) {
                return Err(format!(
                    "malformed DOCTYPE declaration: {public:?} is not a public identifier"
                ));
            }
            rest = quoted_literal(after)?.1;
        }
    }
    rest = rest.trim_start_matches(super::is_xml_space);
    if let Some(subset) = rest.strip_prefix('[') {
        rest = after_internal_subset(subset)?.trim_start_matches(super::is_xml_space);
    }
    if rest.is_empty() {
        Ok(())
    } else {
        Err(
            "malformed DOCTYPE declaration: after the name come only SYSTEM or PUBLIC \
             and their quoted identifiers, then an internal subset in [ ]"
                .to_string(),
        )
    }
}

/// XML 1.0 `[13] PubidChar`.
const fn is_pubid_char(c: char) -> bool {
    matches!(
        c,
        ' ' | '\r' | '\n' | 'a'..='z' | 'A'..='Z' | '0'..='9' | '-' | '\'' | '(' | ')' | '+' | ','
            | '.' | '/' | ':' | '=' | '?' | ';' | '!' | '*' | '#' | '@' | '$' | '_' | '%'
    )
}

/// White space and a quoted literal: the literal, and what follows it.
fn quoted_literal(raw: &str) -> Result<(&str, &str), String> {
    let malformed = || {
        "malformed DOCTYPE declaration: SYSTEM and PUBLIC take white space and \
         then a quoted identifier"
            .to_string()
    };
    let after_space = raw.trim_start_matches(super::is_xml_space);
    if after_space.len() == raw.len() {
        return Err(malformed());
    }
    let mut chars = after_space.chars();
    let quote = chars
        .next()
        .filter(|&c| c == '"' || c == '\'')
        .ok_or_else(malformed)?;
    chars.as_str().split_once(quote).ok_or_else(malformed)
}

/// What follows the `]` that ends an internal subset, `[28b] intSubset`, given
/// the text after its `[`. Each thing in the subset must be a markup
/// declaration, comment, processing instruction or parameter entity reference;
/// what a declaration says is not examined.
fn after_internal_subset(mut rest: &str) -> Result<&str, String> {
    const DECLARATIONS: [&str; 4] = ["<!ELEMENT", "<!ATTLIST", "<!ENTITY", "<!NOTATION"];
    let malformed = || "malformed DOCTYPE declaration: the internal subset is not well-formed";
    loop {
        rest = rest.trim_start_matches(super::is_xml_space);
        if let Some(after) = rest.strip_prefix(']') {
            return Ok(after);
        }
        rest = if let Some(comment) = rest.strip_prefix("<!--") {
            comment.split_once("-->").ok_or_else(malformed)?.1
        } else if let Some(instruction) = rest.strip_prefix("<?") {
            instruction.split_once("?>").ok_or_else(malformed)?.1
        } else if let Some(reference) = rest.strip_prefix('%') {
            let (name, after) = reference.split_once(';').ok_or_else(malformed)?;
            if !is_name(name) {
                return Err(malformed().to_string());
            }
            after
        } else {
            let body = DECLARATIONS
                .iter()
                .find_map(|keyword| rest.strip_prefix(keyword))
                .filter(|body| body.starts_with(super::is_xml_space))
                .ok_or_else(malformed)?;
            after_declaration(body).ok_or_else(malformed)?
        };
    }
}

/// What follows the `>` that ends a markup declaration. A `>` in a quoted
/// literal does not end it.
fn after_declaration(mut rest: &str) -> Option<&str> {
    loop {
        let found = rest.trim_start_matches(|c| !matches!(c, '>' | '"' | '\''));
        if let Some(after) = found.strip_prefix('>') {
            return Some(after);
        }
        let (quote, literal) = ['"', '\'']
            .into_iter()
            .find_map(|quote| Some((quote, found.strip_prefix(quote)?)))?;
        rest = literal.split_once(quote)?.1;
    }
}

/// The byte transport the parser is reading, used to validate any `encoding`
/// attribute in the XML declaration.
#[derive(Clone, Copy)]
pub(crate) enum ExpectedEncoding {
    /// Already-decoded `&str` (from `from_str`, `MemoryResolver`, or a
    /// BOM-decoded file resolved through `Resolver`). UTF-8 and UTF-16 labels
    /// are accepted; other encodings are refused because the crate only
    /// decodes UTF-8 and UTF-16.
    DecodedStr,
    /// Raw UTF-8 bytes or a UTF-8 stream.
    Utf8,
    /// UTF-16 little-endian bytes (BOM-marked).
    Utf16Le,
    /// UTF-16 big-endian bytes (BOM-marked).
    Utf16Be,
}

/// XML 1.0 `[23] XMLDecl`, given the text between `<?` and `?>`: a version,
/// then optionally an encoding and a standalone flag, in that order.
///
/// Returns the declared `encoding` value, if present.
pub(super) fn check_declaration(raw: &str) -> Result<Option<&str>, String> {
    let malformed = || format!("malformed XML declaration <?{raw}?>");
    // The tokenizer reports a declaration only for text starting `xml`.
    let mut rest = raw.strip_prefix("xml").unwrap_or(raw);
    // The names still allowed, in the order the grammar gives them.
    let mut expected: &[&str] = &["version", "encoding", "standalone"];
    let mut declared_encoding = None;
    loop {
        let after_space = rest.trim_start_matches(super::is_xml_space);
        if after_space.is_empty() {
            break;
        }
        if after_space.len() == rest.len() {
            return Err(malformed());
        }
        let (name, after_name) = after_space.split_once('=').ok_or_else(malformed)?;
        let name = name.trim_end_matches(super::is_xml_space);
        let after_equals = after_name.trim_start_matches(super::is_xml_space);
        let mut chars = after_equals.chars();
        let quote = chars
            .next()
            .filter(|&c| c == '"' || c == '\'')
            .ok_or_else(malformed)?;
        let (value, remainder) = chars.as_str().split_once(quote).ok_or_else(malformed)?;

        let position = expected
            .iter()
            .position(|&allowed| allowed == name)
            .ok_or_else(malformed)?;
        // The version is not optional, so nothing may come before it.
        if expected.len() == 3 && position != 0 {
            return Err(malformed());
        }
        let valid = match name {
            "version" => value.strip_prefix("1.").is_some_and(|minor| {
                !minor.is_empty() && minor.bytes().all(|b| b.is_ascii_digit())
            }),
            "encoding" => {
                let ok = value.starts_with(|c: char| c.is_ascii_alphabetic())
                    && value
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
                if ok {
                    declared_encoding = Some(value);
                }
                ok
            }
            _ => value == "yes" || value == "no",
        };
        if !valid {
            return Err(malformed());
        }
        expected = expected
            .get(position.saturating_add(1)..)
            .unwrap_or_default();
        rest = remainder;
    }
    if expected.len() == 3 {
        return Err(malformed());
    }
    Ok(declared_encoding)
}

/// Checks that an XML declaration's `encoding` agrees with the decoded byte
/// transport and stays within the supported UTF-8 / UTF-16 family.
pub(super) fn check_declared_encoding(
    declared: Option<&str>,
    expected: ExpectedEncoding,
) -> Result<(), String> {
    let Some(encoding) = declared else {
        return Ok(());
    };
    let matches = if encoding.eq_ignore_ascii_case("UTF-8") {
        matches!(
            expected,
            ExpectedEncoding::Utf8 | ExpectedEncoding::DecodedStr
        )
    } else if encoding.eq_ignore_ascii_case("UTF-16") {
        matches!(
            expected,
            ExpectedEncoding::Utf16Le | ExpectedEncoding::Utf16Be | ExpectedEncoding::DecodedStr
        )
    } else if encoding.eq_ignore_ascii_case("UTF-16LE") {
        matches!(
            expected,
            ExpectedEncoding::Utf16Le | ExpectedEncoding::DecodedStr
        )
    } else if encoding.eq_ignore_ascii_case("UTF-16BE") {
        matches!(
            expected,
            ExpectedEncoding::Utf16Be | ExpectedEncoding::DecodedStr
        )
    } else {
        return Err(format!(
            "unsupported XML encoding {encoding:?}; only UTF-8 and UTF-16 are supported"
        ));
    };
    if matches {
        Ok(())
    } else {
        Err(format!(
            "XML encoding declaration {encoding:?} does not match the input encoding"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Most of these cannot be reached through a document: the reader finds no
    // end to the declaration and refuses it first. The check must not rely on
    // that.
    #[test]
    fn an_unfinished_doctype_is_refused() {
        for raw in [
            "a PUBLIC junk",
            "a [ <!-- ",
            "a [ <? ",
            "a [ %name ",
            "a [ <!ELEMENT a EMPTY ",
            "a [ <!ENTITY e 'open> ]",
        ] {
            assert!(check_doctype(raw).is_err(), "{raw}");
        }
    }
}
