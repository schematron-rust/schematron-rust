//! The lexical rules of XML 1.0 that the tokenizer does not check: names,
//! literal characters and the XML declaration.

/// XML 1.0 `[2] Char`. Surrogates are already excluded by `char`.
pub(super) const fn is_xml_char(ch: char) -> bool {
    matches!(
        ch,
        '\t' | '\n' | '\r' | '\u{20}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}'
    )
}

/// XML 1.0 fifth edition `[4] NameStartChar`, less the colon.
const fn is_name_start(ch: char) -> bool {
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
const fn is_name_char(ch: char) -> bool {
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

/// XML 1.0 `[23] XMLDecl`, given the text between `<?` and `?>`: a version,
/// then optionally an encoding and a standalone flag, in that order.
pub(super) fn check_declaration(raw: &str) -> Result<(), String> {
    let malformed = || format!("malformed XML declaration <?{raw}?>");
    // The tokenizer reports a declaration only for text starting `xml`.
    let mut rest = raw.strip_prefix("xml").unwrap_or(raw);
    // The names still allowed, in the order the grammar gives them.
    let mut expected: &[&str] = &["version", "encoding", "standalone"];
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
                value.starts_with(|c: char| c.is_ascii_alphabetic())
                    && value
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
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
    Ok(())
}
