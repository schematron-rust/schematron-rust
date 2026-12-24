//! The XPath 1.0 tokenizer.
//!
//! XPath's grammar is context-sensitive at the lexical level: whether `*` is
//! a wildcard or a multiply operator, and whether `div` is an element name or
//! an operator, depends on what came before. The three disambiguation rules
//! of XPath 1.0 section 3.7 are implemented here by tracking the previous
//! token, so the parser above can stay a plain recursive descent.

use std::fmt;

use super::value::NumericType;

/// One lexical token, with the byte offset it started at.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Token {
    pub kind: TokenKind,
    pub position: usize,
}

/// The token kinds of XPath 1.0, after disambiguation.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum TokenKind {
    /// A name used as a node test, possibly with a prefix.
    Name(String),
    /// A name followed by `(` that is not a node type: a function call.
    FunctionName(String),
    /// A name followed by `::`.
    AxisName(String),
    /// One of `node`, `text`, `comment`, `processing-instruction`, followed by `(`.
    NodeType(String),
    /// A quoted string.
    Literal(String),
    /// A numeric literal, tagged `Integer` when no `.` was written and
    /// `Decimal` when one was — XPath 2.0 assigns these types lexically.
    Number(f64, NumericType),
    /// `$name`.
    Variable(String),

    Slash,
    DoubleSlash,
    Dot,
    DoubleDot,
    At,
    Comma,
    ColonColon,
    LeftParen,
    RightParen,
    LeftBracket,
    RightBracket,

    /// `*` used as a wildcard node test.
    Star,
    /// `*` used as the multiply operator.
    Multiply,
    Plus,
    Minus,
    Equal,
    NotEqual,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    Pipe,
    And,
    Or,
    Div,
    Mod,
    /// `idiv` — XPath 2.0 integer division.
    IntegerDivide,
    /// `intersect` — XPath 2.0, on node sequences.
    Intersect,
    /// `except`
    Except,
    /// `eq` — XPath 2.0 value comparison.
    ValueEqual,
    /// `ne`
    ValueNotEqual,
    /// `lt`
    ValueLess,
    /// `le`
    ValueLessEqual,
    /// `gt`
    ValueGreater,
    /// `ge`
    ValueGreaterEqual,
    /// `is` — XPath 2.0 node identity.
    NodeIs,
    /// `<<` — precedes in document order.
    NodeBefore,
    /// `>>` — follows in document order.
    NodeAfter,
    /// `?` — the zero-or-one occurrence indicator of a sequence type.
    QuestionMark,
    /// `#` — separates a name from its arity in a named function reference,
    /// XPath 3.0's `string-length#1`.
    Hash,
    /// `{` — opens an inline function expression's body.
    LeftBrace,
    /// `}` — closes it.
    RightBrace,
    /// `||` — XPath 3.0's string concatenation operator.
    DoublePipe,
    /// `=>` — XPath 3.0's arrow operator.
    Arrow,
    /// `!` — XPath 3.0's simple map operator.
    Bang,
    /// `:=` — separates a `let` expression's variable from its value.
    Assign,
    /// `Q{uri}local` — an XPath 3.0 EQName, naming an element or attribute
    /// by namespace URI directly rather than by a prefix to resolve.
    ///
    /// Boxed: `TokenKind` is held in a local on every parser stack frame,
    /// through a precedence chain 64 levels deep at the parser's own limit
    /// (`MAX_RECURSION_DEPTH`), so its size is not free. Every other
    /// variant with data is one `String` (24 bytes); an unboxed `(String,
    /// String)` here would have doubled `TokenKind`'s size to fit the
    /// biggest variant — which is exactly what turned
    /// `refuses_absurd_nesting_instead_of_overflowing` from a clean parse
    /// error into a genuine stack overflow the one time this was tried
    /// unboxed. Boxing keeps this variant pointer-sized, at or under every
    /// other variant, so the deepest legal nesting still fits.
    EQName(Box<(String, String)>),
}

impl fmt::Display for TokenKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TokenKind::Name(n) | TokenKind::AxisName(n) | TokenKind::NodeType(n) => f.write_str(n),
            TokenKind::FunctionName(n) => write!(f, "{n}()"),
            TokenKind::Literal(s) => write!(f, "'{s}'"),
            TokenKind::Number(n, _) => write!(f, "{n}"),
            TokenKind::Variable(v) => write!(f, "${v}"),
            TokenKind::Slash => f.write_str("/"),
            TokenKind::DoubleSlash => f.write_str("//"),
            TokenKind::Dot => f.write_str("."),
            TokenKind::DoubleDot => f.write_str(".."),
            TokenKind::At => f.write_str("@"),
            TokenKind::Comma => f.write_str(","),
            TokenKind::ColonColon => f.write_str("::"),
            TokenKind::LeftParen => f.write_str("("),
            TokenKind::RightParen => f.write_str(")"),
            TokenKind::LeftBracket => f.write_str("["),
            TokenKind::RightBracket => f.write_str("]"),
            TokenKind::Star | TokenKind::Multiply => f.write_str("*"),
            TokenKind::Plus => f.write_str("+"),
            TokenKind::Minus => f.write_str("-"),
            TokenKind::Equal => f.write_str("="),
            TokenKind::NotEqual => f.write_str("!="),
            TokenKind::Less => f.write_str("<"),
            TokenKind::LessEqual => f.write_str("<="),
            TokenKind::Greater => f.write_str(">"),
            TokenKind::GreaterEqual => f.write_str(">="),
            TokenKind::Pipe => f.write_str("|"),
            TokenKind::And => f.write_str("and"),
            TokenKind::Or => f.write_str("or"),
            TokenKind::Div => f.write_str("div"),
            TokenKind::Mod => f.write_str("mod"),
            TokenKind::IntegerDivide => f.write_str("idiv"),
            TokenKind::Intersect => f.write_str("intersect"),
            TokenKind::Except => f.write_str("except"),
            TokenKind::ValueEqual => f.write_str("eq"),
            TokenKind::ValueNotEqual => f.write_str("ne"),
            TokenKind::ValueLess => f.write_str("lt"),
            TokenKind::ValueLessEqual => f.write_str("le"),
            TokenKind::ValueGreater => f.write_str("gt"),
            TokenKind::ValueGreaterEqual => f.write_str("ge"),
            TokenKind::NodeIs => f.write_str("is"),
            TokenKind::NodeBefore => f.write_str("<<"),
            TokenKind::NodeAfter => f.write_str(">>"),
            TokenKind::QuestionMark => f.write_str("?"),
            TokenKind::Hash => f.write_str("#"),
            TokenKind::LeftBrace => f.write_str("{"),
            TokenKind::RightBrace => f.write_str("}"),
            TokenKind::DoublePipe => f.write_str("||"),
            TokenKind::Arrow => f.write_str("=>"),
            TokenKind::Bang => f.write_str("!"),
            TokenKind::Assign => f.write_str(":="),
            TokenKind::EQName(pair) => write!(f, "Q{{{}}}{}", pair.0, pair.1),
        }
    }
}

/// A lexical error, reported with the offset it occurred at.
#[derive(Debug, Clone)]
pub(crate) struct LexError {
    pub position: usize,
    pub message: String,
}

/// The node type names, which take precedence over function names.
/// Names that are node tests rather than function calls when followed by `(`.
///
/// The last three are XPath 2.0 kind tests. They are lexed here whatever the
/// query binding, because the lexer has no version; a 1.0 schema using one
/// gets a compile-time refusal naming the construct, which is a better answer
/// than "unknown function element()".
const NODE_TYPES: [&str; 7] = [
    "node",
    "text",
    "comment",
    "processing-instruction",
    "element",
    "attribute",
    "document-node",
];

/// Tokenizes an XPath expression.
#[cfg(test)]
pub(crate) fn tokenize(input: &str) -> Result<Vec<Token>, LexError> {
    tokenize_with_flags(input).map(|(tokens, _)| tokens)
}

/// Tokenizes an XPath expression, and names an XPath 2.0 spelling in it that the
/// tokens do not show: a doubled quote (`""` or `''`) in a string literal, or
/// `union` for `|`.
pub(crate) fn tokenize_with_flags(
    input: &str,
) -> Result<(Vec<Token>, Option<&'static str>), LexError> {
    let mut lexer = Lexer::new(input);
    lexer.run()?;
    Ok((lexer.tokens, lexer.v2_spelling))
}

struct Lexer<'a> {
    input: &'a str,
    bytes: &'a [u8],
    position: usize,
    tokens: Vec<Token>,
    v2_spelling: Option<&'static str>,
}

impl<'a> Lexer<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            input,
            bytes: input.as_bytes(),
            position: 0,
            tokens: Vec::new(),
            v2_spelling: None,
        }
    }

    fn error(position: usize, message: impl Into<String>) -> LexError {
        LexError {
            position,
            message: message.into(),
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.position).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<u8> {
        self.bytes.get(self.position + offset).copied()
    }

    fn peek_char(&self) -> Option<char> {
        self.input[self.position..].chars().next()
    }

    fn peek_char_at(&self, offset: usize) -> Option<char> {
        self.input
            .get(self.position + offset..)
            .and_then(|rest| rest.chars().next())
    }

    /// Skips white space and comments, which may stand between any two tokens.
    fn skip_ignorable(&mut self) -> Result<(), LexError> {
        let start = self.position;
        let Some(end) = self.after_ignorable(start) else {
            return Err(Lexer::error(start, "unterminated comment, opened by `(:`"));
        };
        if self.input[start..end].contains("(:") {
            self.v2_spelling = Some("a `(: … :)` comment");
        }
        self.position = end;
        Ok(())
    }

    /// Where the white space and comments that start at `from` end, or `None`
    /// when a comment is never closed. Comments nest.
    fn after_ignorable(&self, from: usize) -> Option<usize> {
        let pair = |at: usize| (self.bytes.get(at).copied(), self.bytes.get(at + 1).copied());
        let mut at = from;
        let mut depth = 0_usize;
        loop {
            match pair(at) {
                (Some(b'('), Some(b':')) => {
                    depth += 1;
                    at += 2;
                }
                (Some(b':'), Some(b')')) if depth > 0 => {
                    depth -= 1;
                    at += 2;
                }
                (None, _) => return (depth == 0).then_some(at),
                (Some(b' ' | b'\t' | b'\r' | b'\n'), _) => at += 1,
                _ if depth > 0 => at += 1,
                _ => return Some(at),
            }
        }
    }

    /// Whether the previous token allows an operator here.
    ///
    /// XPath 1.0 section 3.7: if there is a preceding token and it is not one
    /// of `@`, `::`, `(`, `[`, `,` or an operator, then `*` is the multiply
    /// operator and an `NCName` is an operator name. `{`, which opens an
    /// XPath 3.0 inline function body, is added for the same reason: it
    /// starts a fresh expression, so a `*` right after it is a wildcard.
    fn previous_allows_operator(&self) -> bool {
        let Some(last) = self.tokens.last() else {
            return false;
        };
        if matches!(last.kind, TokenKind::Plus | TokenKind::Multiply)
            && ends_with_sequence_type_occurrence(&self.tokens)
        {
            return true;
        }
        if ends_with_clause_keyword(&self.tokens) {
            return false;
        }
        !matches!(
            last.kind,
            TokenKind::At
                | TokenKind::ColonColon
                | TokenKind::LeftParen
                | TokenKind::LeftBracket
                | TokenKind::LeftBrace
                | TokenKind::Comma
                | TokenKind::Slash
                | TokenKind::DoubleSlash
                | TokenKind::Multiply
                | TokenKind::Plus
                | TokenKind::Minus
                | TokenKind::Equal
                | TokenKind::NotEqual
                | TokenKind::Less
                | TokenKind::LessEqual
                | TokenKind::Greater
                | TokenKind::GreaterEqual
                | TokenKind::Pipe
                | TokenKind::And
                | TokenKind::Or
                | TokenKind::Div
                | TokenKind::Mod
                | TokenKind::IntegerDivide
                | TokenKind::Intersect
                | TokenKind::Except
                | TokenKind::ValueEqual
                | TokenKind::ValueNotEqual
                | TokenKind::ValueLess
                | TokenKind::ValueLessEqual
                | TokenKind::ValueGreater
                | TokenKind::ValueGreaterEqual
                | TokenKind::NodeIs
                | TokenKind::NodeBefore
                | TokenKind::NodeAfter
                | TokenKind::DoublePipe
                | TokenKind::Arrow
                | TokenKind::Bang
                | TokenKind::Assign
        )
    }

    /// The byte that starts the next token after `from`, without consuming.
    fn next_significant(&self, from: usize) -> Option<u8> {
        self.bytes.get(self.after_ignorable(from)?).copied()
    }

    /// That byte and the one after it.
    fn next_two_significant(&self, from: usize) -> Option<(u8, u8)> {
        let i = self.after_ignorable(from)?;
        match (self.bytes.get(i), self.bytes.get(i + 1)) {
            (Some(&a), Some(&b)) => Some((a, b)),
            _ => None,
        }
    }

    fn push(&mut self, kind: TokenKind, position: usize) {
        self.tokens.push(Token { kind, position });
    }

    /// The tokenizing loop: one arm per leading character.
    #[allow(clippy::too_many_lines)] // A dispatch table; splitting it hides the flow.
    fn run(&mut self) -> Result<(), LexError> {
        loop {
            self.skip_ignorable()?;
            let start = self.position;
            let Some(c) = self.peek() else { break };

            match c {
                b'(' => {
                    self.position += 1;
                    self.push(TokenKind::LeftParen, start);
                }
                b')' => {
                    self.position += 1;
                    self.push(TokenKind::RightParen, start);
                }
                b'[' => {
                    self.position += 1;
                    self.push(TokenKind::LeftBracket, start);
                }
                b']' => {
                    self.position += 1;
                    self.push(TokenKind::RightBracket, start);
                }
                b',' => {
                    self.position += 1;
                    self.push(TokenKind::Comma, start);
                }
                b'@' => {
                    self.position += 1;
                    self.push(TokenKind::At, start);
                }
                b'|' => {
                    if self.peek_at(1) == Some(b'|') {
                        self.position += 2;
                        self.push(TokenKind::DoublePipe, start);
                    } else {
                        self.position += 1;
                        self.push(TokenKind::Pipe, start);
                    }
                }
                b'?' => {
                    self.position += 1;
                    self.push(TokenKind::QuestionMark, start);
                }
                b'#' => {
                    self.position += 1;
                    self.push(TokenKind::Hash, start);
                }
                b'{' => {
                    self.position += 1;
                    self.push(TokenKind::LeftBrace, start);
                }
                b'}' => {
                    self.position += 1;
                    self.push(TokenKind::RightBrace, start);
                }
                b'+' => {
                    self.position += 1;
                    self.push(TokenKind::Plus, start);
                }
                b'-' => {
                    self.position += 1;
                    self.push(TokenKind::Minus, start);
                }
                b'=' => {
                    if self.peek_at(1) == Some(b'>') {
                        self.position += 2;
                        self.push(TokenKind::Arrow, start);
                    } else {
                        self.position += 1;
                        self.push(TokenKind::Equal, start);
                    }
                }
                b'!' => {
                    if self.peek_at(1) == Some(b'=') {
                        self.position += 2;
                        self.push(TokenKind::NotEqual, start);
                    } else {
                        self.position += 1;
                        self.push(TokenKind::Bang, start);
                    }
                }
                b'<' => {
                    if self.peek_at(1) == Some(b'=') {
                        self.position += 2;
                        self.push(TokenKind::LessEqual, start);
                    } else if self.peek_at(1) == Some(b'<') {
                        // XPath 2.0's document-order operator.
                        self.position += 2;
                        self.push(TokenKind::NodeBefore, start);
                    } else {
                        self.position += 1;
                        self.push(TokenKind::Less, start);
                    }
                }
                b'>' => {
                    if self.peek_at(1) == Some(b'=') {
                        self.position += 2;
                        self.push(TokenKind::GreaterEqual, start);
                    } else if self.peek_at(1) == Some(b'>') {
                        self.position += 2;
                        self.push(TokenKind::NodeAfter, start);
                    } else {
                        self.position += 1;
                        self.push(TokenKind::Greater, start);
                    }
                }
                b'/' => {
                    if self.peek_at(1) == Some(b'/') {
                        self.position += 2;
                        self.push(TokenKind::DoubleSlash, start);
                    } else {
                        self.position += 1;
                        self.push(TokenKind::Slash, start);
                    }
                }
                b':' => {
                    if self.peek_at(1) == Some(b':') {
                        self.position += 2;
                        self.push(TokenKind::ColonColon, start);
                    } else if self.peek_at(1) == Some(b'=') {
                        self.position += 2;
                        self.push(TokenKind::Assign, start);
                    } else {
                        return Err(Lexer::error(
                            start,
                            "':' must be part of '::', ':=', or a prefixed name",
                        ));
                    }
                }
                b'*' => {
                    self.position += 1;
                    if self.previous_allows_operator() {
                        self.push(TokenKind::Multiply, start);
                    } else if self.peek() == Some(b':')
                        && self.peek_char_at(1).is_some_and(crate::xml::is_name_start)
                    {
                        // `*:local`, the mirror image of `prefix:*`.
                        self.position += 1;
                        while let Some(ch) =
                            self.peek_char().filter(|&ch| crate::xml::is_name_char(ch))
                        {
                            self.position += ch.len_utf8();
                        }
                        self.v2_spelling = Some("a `*:name` wildcard");
                        let name = self.input[start..self.position].to_string();
                        self.push(TokenKind::Name(name), start);
                    } else {
                        self.push(TokenKind::Star, start);
                    }
                }
                b'.' => {
                    if self.peek_at(1) == Some(b'.') {
                        self.position += 2;
                        self.push(TokenKind::DoubleDot, start);
                    } else if self.peek_at(1).is_some_and(|b| b.is_ascii_digit()) {
                        self.lex_number(start);
                    } else {
                        self.position += 1;
                        self.push(TokenKind::Dot, start);
                    }
                }
                b'\'' | b'"' => self.lex_literal(start)?,
                b'$' => self.lex_variable(start)?,
                c if c.is_ascii_digit() => self.lex_number(start),
                // `Q{uri}local` — an XPath 3.0 EQName. `Q` directly
                // followed by `{`, no whitespace, is unambiguous: `{`
                // never otherwise follows a name character in this
                // grammar, so an ordinary element or attribute named `Q`
                // is unaffected — only `Q{` itself changes meaning, and
                // that sequence was a syntax error before this existed.
                b'Q' if self.peek_at(1) == Some(b'{') => self.lex_eqname(start)?,
                _ if self.peek_char().is_some_and(crate::xml::is_name_start) => {
                    self.lex_name(start);
                }
                _ => {
                    let ch = self.peek_char().expect("byte was present at start");
                    return Err(Lexer::error(start, format!("unexpected character {ch:?}")));
                }
            }
        }
        Ok(())
    }

    fn lex_literal(&mut self, start: usize) -> Result<(), LexError> {
        let quote = self.bytes[self.position];
        self.position += 1;
        let mut text = String::new();
        let mut chunk_start = self.position;
        while let Some(c) = self.peek() {
            if c == quote {
                text.push_str(&self.input[chunk_start..self.position]);
                self.position += 1;
                if self.peek() == Some(quote) {
                    text.push(char::from(quote));
                    self.position += 1;
                    chunk_start = self.position;
                    self.v2_spelling = Some("a doubled quote in a string literal");
                    continue;
                }
                self.push(TokenKind::Literal(text), start);
                return Ok(());
            }
            self.position += 1;
        }
        Err(Lexer::error(start, "unterminated string literal"))
    }

    fn lex_number(&mut self, start: usize) {
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.position += 1;
        }
        // A `.` makes this XPath 2.0's DecimalLiteral rather than
        // IntegerLiteral — a lexical distinction, not a value one, so `1.0`
        // is a decimal even though it equals the integer `1`.
        let is_decimal = self.peek() == Some(b'.');
        if is_decimal {
            self.position += 1;
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.position += 1;
            }
        }
        // An exponent makes it XPath 2.0's DoubleLiteral. The digits are part of
        // the test, so `1 eq 1` written without its first space still compares.
        let signed = matches!(self.peek_at(1), Some(b'+' | b'-'));
        let is_double = matches!(self.peek(), Some(b'e' | b'E'))
            && self
                .peek_at(if signed { 2 } else { 1 })
                .is_some_and(|c| c.is_ascii_digit());
        if is_double {
            self.position += if signed { 2 } else { 1 };
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.position += 1;
            }
            self.v2_spelling = Some("a number with an exponent");
        }
        let text = &self.input[start..self.position];
        let value = text
            .parse::<f64>()
            .expect("the numeric-token grammar only admits valid f64 syntax");
        // The literal's exact value rides with it; evaluation under XPath 1.0
        // reads it as a double instead. One too large to hold exactly is an
        // `xs:double`. See "Exact decimal arithmetic" in spec/xpath2/.
        let numeric_type = match super::decimal::parse_lexical(text) {
            _ if is_double => NumericType::Double,
            Some(exact) if is_decimal => NumericType::Decimal(exact),
            Some(exact) => NumericType::Integer(exact),
            None => NumericType::Double,
        };
        self.push(TokenKind::Number(value, numeric_type), start);
    }

    fn lex_variable(&mut self, start: usize) -> Result<(), LexError> {
        self.position += 1; // consume '$'
        let name_start = self.position;
        self.consume_qname();
        if self.position == name_start {
            return Err(Lexer::error(
                start,
                "'$' must be followed by a variable name",
            ));
        }
        let name = self.input[name_start..self.position].to_string();
        self.push(TokenKind::Variable(name), start);
        Ok(())
    }

    /// `Q{uri}local`. The `Q{` prefix has already been confirmed by the
    /// caller's lookahead; this consumes from there.
    fn lex_eqname(&mut self, start: usize) -> Result<(), LexError> {
        self.position += 2; // "Q{"
        let uri_start = self.position;
        while self.peek().is_some_and(|c| c != b'{' && c != b'}') {
            self.position += 1;
        }
        if self.peek() != Some(b'}') {
            return Err(Lexer::error(
                start,
                "unterminated 'Q{...}' URI literal in an EQName",
            ));
        }
        let uri = self.input[uri_start..self.position].to_string();
        self.position += 1; // '}'

        let local_start = self.position;
        let Some(first) = self.peek_char().filter(|&ch| crate::xml::is_name_start(ch)) else {
            return Err(Lexer::error(
                start,
                "expected a local name after 'Q{...}' in an EQName",
            ));
        };
        self.position += first.len_utf8();
        while let Some(ch) = self.peek_char().filter(|&ch| crate::xml::is_name_char(ch)) {
            self.position += ch.len_utf8();
        }
        let local = self.input[local_start..self.position].to_string();

        self.push(TokenKind::EQName(Box::new((uri, local))), start);
        Ok(())
    }

    /// Consumes an `NCName`, or a `prefix:local` pair.
    ///
    /// Stops before `::` so that an axis name is not swallowed as a prefix.
    fn consume_qname(&mut self) {
        let Some(first) = self.peek_char().filter(|&ch| crate::xml::is_name_start(ch)) else {
            return;
        };
        self.position += first.len_utf8();
        while let Some(ch) = self.peek_char().filter(|&ch| crate::xml::is_name_char(ch)) {
            self.position += ch.len_utf8();
        }
        if self.peek() == Some(b':')
            && self.peek_at(1) != Some(b':')
            && self.peek_char_at(1).is_some_and(crate::xml::is_name_start)
        {
            self.position += 1;
            while let Some(ch) = self.peek_char().filter(|&ch| crate::xml::is_name_char(ch)) {
                self.position += ch.len_utf8();
            }
        }
    }

    /// Classifies a name token, applying XPath's three disambiguation rules.
    fn lex_name(&mut self, start: usize) {
        self.consume_qname();
        let name = self.input[start..self.position].to_string();

        // `prefix:*` is a node test, not a name followed by a multiply.
        // Only an unprefixed NCName may precede `:*` (rejecting `a:b:*`).
        if !name.contains(':') && self.peek() == Some(b':') && self.peek_at(1) == Some(b'*') {
            self.position += 2;
            self.push(TokenKind::Name(format!("{name}:*")), start);
            return;
        }

        // Rule: two following characters are `::` -> axis name.
        if self.next_two_significant(self.position) == Some((b':', b':')) {
            self.push(TokenKind::AxisName(name), start);
            return;
        }

        // Rule: in operator position, these names are operators.
        //
        // This is checked **before** the followed-by-`(` rule, because XPath
        // 1.0 section 3.7 orders them that way. Getting the order wrong makes
        // `a and (b)` lex as a call to a function named `and`, which is a
        // syntax error — and `and`, `or`, `div` and `mod` followed by an
        // opening parenthesis are all perfectly ordinary things to write.
        if self.previous_allows_operator() {
            let kind = match name.as_str() {
                "and" => Some(TokenKind::And),
                "or" => Some(TokenKind::Or),
                "div" => Some(TokenKind::Div),
                "mod" => Some(TokenKind::Mod),
                // XPath 2.0's value comparisons. Lexed here whatever the
                // query binding, because two juxtaposed names are a syntax
                // error in XPath 1.0 anyway — so recognising them lets the
                // compiler say "that is XPath 2.0" instead of "unexpected
                // name", which is the more useful message.
                "eq" => Some(TokenKind::ValueEqual),
                "ne" => Some(TokenKind::ValueNotEqual),
                "lt" => Some(TokenKind::ValueLess),
                "le" => Some(TokenKind::ValueLessEqual),
                "gt" => Some(TokenKind::ValueGreater),
                "ge" => Some(TokenKind::ValueGreaterEqual),
                "is" => Some(TokenKind::NodeIs),
                "idiv" => Some(TokenKind::IntegerDivide),
                "intersect" => Some(TokenKind::Intersect),
                "except" => Some(TokenKind::Except),
                // Another spelling of `|`, which leaves nothing in the
                // expression for the compiler to notice.
                "union" => {
                    self.v2_spelling = Some("the `union` operator");
                    Some(TokenKind::Pipe)
                }
                _ => None,
            };
            if let Some(kind) = kind {
                self.push(kind, start);
                return;
            }
        }

        // Rule: following character is `(` -> node type or function name.
        if self.next_significant(self.position) == Some(b'(') {
            let kind = if NODE_TYPES.contains(&name.as_str()) {
                TokenKind::NodeType(name)
            } else {
                TokenKind::FunctionName(name)
            };
            self.push(kind, start);
            return;
        }

        self.push(TokenKind::Name(name), start);
    }
}

/// Whether the token stream ends with a sequence-type occurrence indicator
/// (`*` or `+`), as in `xs:integer+` or `element(a)*` after `instance of` /
/// `treat as`.
fn ends_with_sequence_type_occurrence(tokens: &[Token]) -> bool {
    let mut index = tokens.len() - 1;
    match tokens.get(index.wrapping_sub(1)).map(|t| &t.kind) {
        Some(TokenKind::Name(_)) => index -= 1,
        Some(TokenKind::RightParen) => {
            let mut depth = 0_usize;
            while index > 0 {
                index -= 1;
                match tokens[index].kind {
                    TokenKind::RightParen => depth += 1,
                    TokenKind::LeftParen => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
            }
            index = index.saturating_sub(1);
        }
        _ => return false,
    }
    let Some(second) = index.checked_sub(1).and_then(|i| tokens.get(i)) else {
        return false;
    };
    let Some(first) = index.checked_sub(2).and_then(|i| tokens.get(i)) else {
        return false;
    };
    matches!(
        (&first.kind, &second.kind),
        (TokenKind::Name(a), TokenKind::Name(b))
            if (a == "instance" && b == "of") || (a == "treat" && b == "as")
    )
}

/// Whether the token stream ends with an XPath 2.0/3.0 clause keyword that
/// introduces a fresh expression, so a following `*` is a wildcard and a
/// following `div`/`mod`/`and`/`or` is a step name rather than an operator.
fn ends_with_clause_keyword(tokens: &[Token]) -> bool {
    let Some(TokenKind::Name(name)) = tokens.last().map(|t| &t.kind) else {
        return false;
    };
    let Some(previous) = tokens.len().checked_sub(2).and_then(|i| tokens.get(i)) else {
        return false;
    };
    match name.as_str() {
        "then" => previous.kind == TokenKind::RightParen,
        "in" => matches!(previous.kind, TokenKind::Variable(_)),
        "else" | "return" | "satisfies" | "to" => matches!(
            previous.kind,
            TokenKind::RightParen
                | TokenKind::RightBracket
                | TokenKind::RightBrace
                | TokenKind::Literal(_)
                | TokenKind::Number(_, _)
                | TokenKind::Variable(_)
                | TokenKind::Name(_)
                | TokenKind::Dot
                | TokenKind::DoubleDot
                | TokenKind::Star
        ),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn integer(value: i64) -> NumericType {
        NumericType::Integer(rust_decimal::Decimal::from(value))
    }

    fn decimal(text: &str) -> NumericType {
        NumericType::Decimal(text.parse().unwrap())
    }

    fn kinds(input: &str) -> Vec<TokenKind> {
        tokenize(input)
            .unwrap()
            .into_iter()
            .map(|t| t.kind)
            .collect()
    }

    #[test]
    fn every_token_has_a_readable_diagnostic_spelling() {
        let cases = vec![
            (TokenKind::Name("a".into()), "a"),
            (TokenKind::AxisName("child".into()), "child"),
            (TokenKind::NodeType("text".into()), "text"),
            (TokenKind::FunctionName("count".into()), "count()"),
            (TokenKind::Literal("x".into()), "'x'"),
            (TokenKind::Number(2.0, integer(2)), "2"),
            (TokenKind::Variable("v".into()), "$v"),
            (TokenKind::Slash, "/"),
            (TokenKind::DoubleSlash, "//"),
            (TokenKind::Dot, "."),
            (TokenKind::DoubleDot, ".."),
            (TokenKind::At, "@"),
            (TokenKind::Comma, ","),
            (TokenKind::ColonColon, "::"),
            (TokenKind::LeftParen, "("),
            (TokenKind::RightParen, ")"),
            (TokenKind::LeftBracket, "["),
            (TokenKind::RightBracket, "]"),
            (TokenKind::Star, "*"),
            (TokenKind::Multiply, "*"),
            (TokenKind::Plus, "+"),
            (TokenKind::Minus, "-"),
            (TokenKind::Equal, "="),
            (TokenKind::NotEqual, "!="),
            (TokenKind::Less, "<"),
            (TokenKind::LessEqual, "<="),
            (TokenKind::Greater, ">"),
            (TokenKind::GreaterEqual, ">="),
            (TokenKind::Pipe, "|"),
            (TokenKind::And, "and"),
            (TokenKind::Or, "or"),
            (TokenKind::Div, "div"),
            (TokenKind::Mod, "mod"),
            (TokenKind::IntegerDivide, "idiv"),
            (TokenKind::Intersect, "intersect"),
            (TokenKind::Except, "except"),
            (TokenKind::ValueEqual, "eq"),
            (TokenKind::ValueNotEqual, "ne"),
            (TokenKind::ValueLess, "lt"),
            (TokenKind::ValueLessEqual, "le"),
            (TokenKind::ValueGreater, "gt"),
            (TokenKind::ValueGreaterEqual, "ge"),
            (TokenKind::NodeIs, "is"),
            (TokenKind::NodeBefore, "<<"),
            (TokenKind::NodeAfter, ">>"),
            (TokenKind::QuestionMark, "?"),
            (TokenKind::Hash, "#"),
            (TokenKind::LeftBrace, "{"),
            (TokenKind::RightBrace, "}"),
            (TokenKind::DoublePipe, "||"),
            (TokenKind::Arrow, "=>"),
            (TokenKind::Bang, "!"),
            (TokenKind::Assign, ":="),
            (
                TokenKind::EQName(Box::new(("urn:x".into(), "a".into()))),
                "Q{urn:x}a",
            ),
        ];
        for (token, expected) in cases {
            assert_eq!(token.to_string(), expected);
        }
    }

    #[test]
    fn malformed_colons_variables_and_eqnames_are_located() {
        for (source, expected) in [
            (":", "must be part"),
            ("$", "variable name"),
            ("Q{urn:x}", "local name"),
            ("Q{urn:x", "unterminated"),
        ] {
            let error = tokenize(source).unwrap_err();
            assert_eq!(error.position, 0);
            assert!(error.message.contains(expected), "{source}: {error:?}");
        }
    }

    #[test]
    fn star_is_a_wildcard_at_the_start() {
        assert_eq!(kinds("*"), vec![TokenKind::Star]);
    }

    #[test]
    fn star_is_multiply_after_a_name() {
        assert_eq!(
            kinds("a * b"),
            vec![
                TokenKind::Name("a".into()),
                TokenKind::Multiply,
                TokenKind::Name("b".into())
            ]
        );
    }

    #[test]
    fn star_is_a_wildcard_after_a_slash() {
        assert_eq!(
            kinds("a/*"),
            vec![
                TokenKind::Name("a".into()),
                TokenKind::Slash,
                TokenKind::Star
            ]
        );
    }

    #[test]
    fn lexes_the_xpath_three_tokens() {
        assert_eq!(
            kinds("string-length#1"),
            vec![
                TokenKind::Name("string-length".into()),
                TokenKind::Hash,
                TokenKind::Number(1.0, integer(1)),
            ]
        );
        assert_eq!(
            kinds("{}"),
            vec![TokenKind::LeftBrace, TokenKind::RightBrace]
        );
    }

    #[test]
    fn star_is_a_wildcard_after_a_left_brace() {
        assert_eq!(
            kinds("function() { * }"),
            vec![
                TokenKind::FunctionName("function".into()),
                TokenKind::LeftParen,
                TokenKind::RightParen,
                TokenKind::LeftBrace,
                TokenKind::Star,
                TokenKind::RightBrace,
            ]
        );
    }

    #[test]
    fn div_is_a_name_in_name_position() {
        assert_eq!(kinds("div"), vec![TokenKind::Name("div".into())]);
    }

    #[test]
    fn div_is_an_operator_after_a_name() {
        assert_eq!(
            kinds("a div b"),
            vec![
                TokenKind::Name("a".into()),
                TokenKind::Div,
                TokenKind::Name("b".into())
            ]
        );
    }

    #[test]
    fn operator_names_beat_function_names() {
        // XPath 1.0 section 3.7 orders the operator-position rule before the
        // followed-by-`(` rule. With the two the other way round, `a and (b)`
        // lexed as a call to a function named `and` and failed to parse — a
        // real bug, found while adding XPath 2.0 sequences.
        for (input, expected) in [
            ("a and (b)", TokenKind::And),
            ("a or (b)", TokenKind::Or),
            ("1 div (2)", TokenKind::Div),
            ("1 mod (2)", TokenKind::Mod),
        ] {
            assert_eq!(kinds(input)[1], expected, "{input}");
        }
    }

    #[test]
    fn operator_names_are_still_function_names_in_name_position() {
        // At the start of an expression there is no preceding token, so the
        // operator rule does not apply and `and(...)` is a function call.
        assert_eq!(kinds("and(1)")[0], TokenKind::FunctionName("and".into()));
    }

    #[test]
    fn node_types_beat_function_names() {
        assert_eq!(
            kinds("text()"),
            vec![
                TokenKind::NodeType("text".into()),
                TokenKind::LeftParen,
                TokenKind::RightParen
            ]
        );
        assert_eq!(
            kinds("count(a)")[0],
            TokenKind::FunctionName("count".into())
        );
    }

    #[test]
    fn axis_names_are_recognised_before_the_double_colon() {
        assert_eq!(kinds("child::a")[0], TokenKind::AxisName("child".into()));
    }

    #[test]
    fn prefixed_names_stay_together() {
        assert_eq!(kinds("p:a"), vec![TokenKind::Name("p:a".into())]);
        assert_eq!(kinds("p:*"), vec![TokenKind::Name("p:*".into())]);
    }

    #[test]
    fn numbers_with_and_without_a_leading_digit() {
        assert_eq!(kinds("1"), vec![TokenKind::Number(1.0, integer(1))]);
        assert_eq!(kinds(".5"), vec![TokenKind::Number(0.5, decimal("0.5"))]);
        assert_eq!(kinds("1.5"), vec![TokenKind::Number(1.5, decimal("1.5"))]);
    }

    #[test]
    fn dot_and_double_dot() {
        assert_eq!(kinds("."), vec![TokenKind::Dot]);
        assert_eq!(kinds(".."), vec![TokenKind::DoubleDot]);
    }

    #[test]
    fn literals_in_either_quote_style() {
        assert_eq!(kinds("'a'"), vec![TokenKind::Literal("a".into())]);
        assert_eq!(kinds("\"a'b\""), vec![TokenKind::Literal("a'b".into())]);
    }

    #[test]
    fn variables() {
        assert_eq!(kinds("$x"), vec![TokenKind::Variable("x".into())]);
        assert_eq!(kinds("$p:x"), vec![TokenKind::Variable("p:x".into())]);
    }

    #[test]
    fn comparison_operators() {
        assert_eq!(kinds("a<=b")[1], TokenKind::LessEqual);
        assert_eq!(kinds("a!=b")[1], TokenKind::NotEqual);
        assert_eq!(kinds("a>=b")[1], TokenKind::GreaterEqual);
    }

    #[test]
    fn unterminated_literal_is_an_error() {
        assert!(tokenize("'abc").is_err());
    }

    #[test]
    fn lexes_the_xpath_three_phase_two_tokens() {
        assert_eq!(
            kinds("a || b"),
            vec![
                TokenKind::Name("a".into()),
                TokenKind::DoublePipe,
                TokenKind::Name("b".into()),
            ]
        );
        assert_eq!(
            kinds("$x => f()"),
            vec![
                TokenKind::Variable("x".into()),
                TokenKind::Arrow,
                TokenKind::FunctionName("f".into()),
                TokenKind::LeftParen,
                TokenKind::RightParen,
            ]
        );
        // A lone `|` is still the union operator, not a truncated `||`.
        assert_eq!(kinds("a | b")[1], TokenKind::Pipe);
        // A lone `=` is still equality, not a truncated `=>`.
        assert_eq!(kinds("a = b")[1], TokenKind::Equal);
    }

    #[test]
    fn stray_characters_are_errors() {
        assert!(tokenize("a ; b").is_err());
    }

    #[test]
    fn bang_is_the_simple_map_operator_and_bang_equal_is_still_not_equal() {
        assert_eq!(
            kinds("a ! b"),
            vec![
                TokenKind::Name("a".into()),
                TokenKind::Bang,
                TokenKind::Name("b".into()),
            ]
        );
        assert_eq!(kinds("a!=b")[1], TokenKind::NotEqual);
    }

    #[test]
    fn colon_equal_is_assign_and_colon_colon_still_works() {
        assert_eq!(
            kinds("$x := 1"),
            vec![
                TokenKind::Variable("x".into()),
                TokenKind::Assign,
                TokenKind::Number(1.0, integer(1)),
            ]
        );
        assert_eq!(kinds("child::a")[1], TokenKind::ColonColon);
    }

    #[test]
    fn lexes_an_eqname() {
        assert_eq!(
            kinds("Q{http://example.com/ns}local"),
            vec![TokenKind::EQName(Box::new((
                "http://example.com/ns".into(),
                "local".into()
            )))]
        );
        // The empty braced URI literal means no namespace; still an EQName
        // token, not two.
        assert_eq!(
            kinds("Q{}local"),
            vec![TokenKind::EQName(Box::new((String::new(), "local".into())))]
        );
    }

    #[test]
    fn an_element_named_q_is_unaffected() {
        // Only `Q` directly followed by `{` changes meaning.
        assert_eq!(kinds("Q"), vec![TokenKind::Name("Q".into())]);
        assert_eq!(
            kinds("Q/a"),
            vec![
                TokenKind::Name("Q".into()),
                TokenKind::Slash,
                TokenKind::Name("a".into()),
            ]
        );
    }

    #[test]
    fn an_unterminated_eqname_uri_is_an_error() {
        assert!(tokenize("Q{unterminated").is_err());
        assert!(kinds("1 cast as xs:integer?").contains(&TokenKind::QuestionMark));
    }
}
