//! Recursive-descent parser for XPath 1.0.
//!
//! The grammar is transcribed straight from the specification, one function
//! per production, so it can be checked against the standard by reading. The
//! only cleverness is in the [`lexer`](super::lexer), which has already
//! resolved XPath's context-sensitive token classes.

use super::ast::{
    Axis, BinaryOp, Expr, ItemType, NameTest, NodeTest, Occurrence, PathExpr, PathStart,
    Quantifier, SequenceType, Step, TypeOp,
};
use super::lexer::{tokenize_with_flags, Token, TokenKind};
use super::numeric;

/// The maximum nesting depth accepted while parsing.
///
/// Recursive descent on hostile input — a thousand nested parentheses — would
/// otherwise exhaust the stack. Exceeding this is an error, never a crash;
/// the `fuzz_xpath` target exists to keep that true.
///
/// The limit counts nested sub-expressions: parentheses, predicates,
/// function arguments, and unary minus. It does not count the length of a
/// location path, which is parsed iteratively, so `a/b/c/…` of any length is
/// fine. Nor does the length of a chain of one precedence level
/// (`a + b + c + …`, `a or b or …`): it costs one level for the chain, plus the
/// deepest nesting inside any operand, however many operands there are. See
/// `Parser::parse_chain`. Thirty-two is far beyond any expression a person writes; the
/// ceiling is set by how much stack one nesting level costs in an
/// unoptimised build, where each level descends the whole precedence chain
/// — and needs deliberate headroom, not just whatever survives today's
/// types, because this crate's own regression test for it
/// (`refuses_absurd_nesting_instead_of_overflowing`) found real recursion
/// starting to overflow the stack at a depth in the *low seventies* on this
/// toolchain, once. That number moved on its own the very next time
/// `Expr`/`NameTest`/`Step` grew by even one field elsewhere in this file's
/// own history, from a margin of roughly ten levels above the then-64
/// ceiling to *below* it — an EQName's `Q{uri}local` needing one more field
/// on `NameTest`. This crate does not re-measure the real threshold on
/// every future change to confirm the margin still holds; thirty-two keeps
/// roughly half of the last-measured danger zone as headroom instead, so a
/// modest future size increase to a type these functions hold does not
/// silently reopen this. Measure again with a bare `Expr::Path` node
/// (`a`) wrapped in an increasing number of parentheses and a temporarily
/// inflated `MAX_RECURSION_DEPTH`, watching for where it starts to abort
/// rather than return cleanly, if this ever needs revisiting.
pub const MAX_RECURSION_DEPTH: usize = 32;

/// The depth of no open construct: where `leave` stays when there is nothing to leave.
const OUTERMOST_DEPTH: usize = 0;

/// The token index before anything is consumed: where `rewind` stays at the start.
const START_OF_INPUT: usize = 0;

/// A parse failure, with the offset it occurred at.
///
/// The caller turns this into an [`Error::XPathSyntax`](crate::Error) with a
/// caret line pointing at `position`, once it knows which schema construct
/// the expression came from.
#[derive(Debug, Clone)]
pub struct ParseError {
    /// Byte offset into the expression.
    pub position: usize,
    /// What went wrong.
    pub message: String,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} at offset {}", self.message, self.position)
    }
}

impl std::error::Error for ParseError {}

/// Parses an XPath 1.0 expression.
///
/// # Errors
///
/// Returns a [`ParseError`] carrying the byte offset of the problem, which
/// the caller turns into an [`Error::XPathSyntax`](crate::Error::XPathSyntax)
/// with a caret line.
///
/// # Examples
///
/// ```
/// use schematron_core::xpath::parse;
///
/// assert!(parse("count(line[@qty > 0]) > 0").is_ok());
/// assert!(parse("count(line").is_err());
/// ```
pub fn parse(input: &str) -> Result<Expr, ParseError> {
    parse_with_flags(input, &|_| None).map(|(expr, _)| expr)
}

/// The expression, and the name of a spelling only XPath 2.0 has that left no
/// trace in it.
///
/// `canonical` gives the name this crate knows a function by, when the schema
/// spells it with another prefix.
pub(crate) fn parse_with_flags(
    input: &str,
    canonical: &dyn Fn(&str) -> Option<String>,
) -> Result<(Expr, Option<&'static str>), ParseError> {
    let (mut tokens, v2_spelling) = tokenize_with_flags(input).map_err(|e| ParseError {
        position: e.position,
        message: e.message,
    })?;
    for index in 0..tokens.len() {
        // `f(…)`, or `f#1`.
        let is_reference = tokens.get(index + 1).map(|next| &next.kind) == Some(&TokenKind::Hash);
        match &mut tokens[index].kind {
            TokenKind::FunctionName(name) => {
                *name = canonical(name).unwrap_or_else(|| name.clone());
            }
            TokenKind::Name(name) if is_reference => {
                *name = canonical(name).unwrap_or_else(|| name.clone());
            }
            _ => {}
        }
    }
    let mut parser = Parser {
        v2_spelling,
        tokens,
        index: 0,
        depth: 0,
        peak: 0,
        length: input.len(),
    };
    let expr = parser.parse_expr()?;
    if parser.index < parser.tokens.len() {
        let token = parser.tokens[parser.index].clone();
        return Err(ParseError {
            position: token.position,
            message: format!("unexpected {} after a complete expression", token.kind),
        });
    }
    Ok((expr, parser.v2_spelling))
}

struct Parser {
    /// The last construct seen that is XPath 2.0 but leaves no trace in the
    /// tree, for the compiler to refuse under an XPath 1.0 binding.
    v2_spelling: Option<&'static str>,
    tokens: Vec<Token>,
    index: usize,
    depth: usize,
    /// The deepest `depth` reached since it was last reset. An associative
    /// chain reads it to learn how deeply its operands nest, so the balanced
    /// tree built from them can be checked against the limit as a whole.
    peak: usize,
    length: usize,
}

impl Parser {
    fn peek(&self) -> Option<&TokenKind> {
        self.tokens.get(self.index).map(|t| &t.kind)
    }

    fn position(&self) -> usize {
        self.tokens
            .get(self.index)
            .map_or(self.length, |t| t.position)
    }

    fn error<T>(&self, message: impl Into<String>) -> Result<T, ParseError> {
        Err(ParseError {
            position: self.position(),
            message: message.into(),
        })
    }

    /// Steps back one token so an error offset points at the offending one.
    ///
    /// Fallback: `START_OF_INPUT` (0) — with nothing consumed there is no token
    /// to step back over, and the offset points at the first token.
    fn rewind(&mut self) {
        self.index = self.index.checked_sub(1).unwrap_or(START_OF_INPUT);
    }

    fn advance(&mut self) -> Option<TokenKind> {
        let token = self.tokens.get(self.index).map(|t| t.kind.clone());
        if token.is_some() {
            self.index += 1;
        }
        token
    }

    /// Consumes a bare name token with this text, if it is next.
    ///
    /// XPath 2.0's keywords are not reserved words; `then` and `else` are
    /// ordinary names that only mean something in position.
    /// Whether the next token is this keyword.
    ///
    /// XPath 2.0's keywords — `in`, `return`, `satisfies`, `then`, `else`,
    /// `to` — are not reserved words, so the lexer classifies them by
    /// position like any other name. A keyword directly followed by `(`, as
    /// in `in (1 to 10)`, arrives as a function name; both spellings mean the
    /// keyword here.
    fn at_name(&self, text: &str) -> bool {
        matches!(
            self.peek(),
            Some(TokenKind::Name(name) | TokenKind::FunctionName(name)) if name == text
        )
    }

    fn eat_name(&mut self, text: &str) -> bool {
        if self.at_name(text) {
            self.index += 1;
            return true;
        }
        false
    }

    fn eat(&mut self, kind: &TokenKind) -> bool {
        if self.peek() == Some(kind) {
            self.index += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, kind: &TokenKind) -> Result<(), ParseError> {
        if self.eat(kind) {
            Ok(())
        } else {
            let found = self
                .peek()
                .map_or_else(|| "end of expression".to_string(), ToString::to_string);
            self.error(format!("expected {kind} but found {found}"))
        }
    }

    fn enter(&mut self) -> Result<(), ParseError> {
        // The depth is refused at the limit, so it is never counted past it and
        // the increment below cannot overflow (RCA-EXC-2).
        if self.depth >= MAX_RECURSION_DEPTH {
            return self.error(format!(
                "expression nested deeper than the limit of {MAX_RECURSION_DEPTH}"
            ));
        }
        #[expect(
            clippy::arithmetic_side_effects,
            reason = "RCA-EXC-2: depth is below MAX_RECURSION_DEPTH, checked above"
        )]
        let deeper = self.depth + 1;
        self.depth = deeper;
        self.peak = self.peak.max(deeper);
        Ok(())
    }

    fn leave(&mut self) {
        // Fallback: `OUTERMOST_DEPTH` (0) — leaving with nothing entered stays at the top level.
        self.depth = self.depth.checked_sub(1).unwrap_or(OUTERMOST_DEPTH);
    }

    /// `Expr := ExprSingle ("," ExprSingle)*`
    ///
    /// The comma builds an XPath 2.0 sequence. It is admitted only here —
    /// at the top level and inside parentheses — because function arguments
    /// and predicates take an `ExprSingle`, where a comma separates arguments
    /// rather than sequence members.
    fn parse_expr(&mut self) -> Result<Expr, ParseError> {
        let first = self.parse_expr_single()?;
        if self.peek() != Some(&TokenKind::Comma) {
            return Ok(first);
        }
        let mut members = vec![first];
        while self.eat(&TokenKind::Comma) {
            members.push(self.parse_expr_single()?);
        }
        Ok(Expr::Sequence(members))
    }

    /// `ExprSingle := ForExpr | QuantifiedExpr | IfExpr | OrExpr`
    fn parse_expr_single(&mut self) -> Result<Expr, ParseError> {
        self.nested(Self::parse_expr_single_inner)
    }

    /// Runs `parse` one nesting level deeper, refused past the limit.
    fn nested(
        &mut self,
        parse: impl FnOnce(&mut Self) -> Result<Expr, ParseError>,
    ) -> Result<Expr, ParseError> {
        self.enter()?;
        let expr = parse(self);
        self.leave();
        expr
    }

    fn parse_expr_single_inner(&mut self) -> Result<Expr, ParseError> {
        // `for`, `let`, and `some`/`every` are ordinary names until a `$`
        // follows them, which is what tells them apart from an element
        // called `for`.
        if let Some(TokenKind::Name(name) | TokenKind::FunctionName(name)) = self.peek().cloned() {
            let binds_a_variable = matches!(
                self.tokens.get(self.index + 1).map(|t| &t.kind),
                Some(TokenKind::Variable(_))
            );
            if binds_a_variable {
                match name.as_str() {
                    "for" => return self.parse_for(),
                    "let" => return self.parse_let(),
                    "some" => return self.parse_quantified(Quantifier::Some),
                    "every" => return self.parse_quantified(Quantifier::Every),
                    _ => {}
                }
            }
        }
        self.parse_or()
    }

    /// `let $v := ExprSingle ("," $v := ExprSingle)* return ExprSingle`
    ///
    /// XPath 3.0 only; a 1.0/2.0 binding rejects the resulting `Expr::Let`
    /// at compile time. Additional bindings desugar into nested `Expr::Let`
    /// while charging [`Self::enter`] per nesting level.
    fn parse_let(&mut self) -> Result<Expr, ParseError> {
        self.index += 1; // `let`
        self.parse_let_bindings()
    }

    fn parse_let_bindings(&mut self) -> Result<Expr, ParseError> {
        let variable = self.expect_variable()?;
        if !self.eat(&TokenKind::Assign) {
            return self.error("expected `:=` after the variable of a `let` expression");
        }
        let value = self.parse_expr_single()?;
        let body = if self.eat(&TokenKind::Comma) {
            self.nested(Self::parse_let_bindings)?
        } else {
            if !self.eat_name("return") {
                return self.error("expected `return` after the value of a `let` expression");
            }
            self.parse_expr_single()?
        };
        Ok(Expr::Let {
            variable,
            value: Box::new(value),
            body: Box::new(body),
        })
    }

    /// `for $v in ExprSingle ("," $v in ExprSingle)* return ExprSingle`
    fn parse_for(&mut self) -> Result<Expr, ParseError> {
        self.index += 1; // `for`
        self.parse_for_bindings()
    }

    fn parse_for_bindings(&mut self) -> Result<Expr, ParseError> {
        let variable = self.expect_variable()?;
        if !self.eat_name("in") {
            return self.error("expected `in` after the variable of a `for` expression");
        }
        let input = self.parse_expr_single()?;
        let body = if self.eat(&TokenKind::Comma) {
            self.nested(Self::parse_for_bindings)?
        } else {
            if !self.eat_name("return") {
                return self.error("expected `return` after the sequence of a `for` expression");
            }
            self.parse_expr_single()?
        };
        Ok(Expr::For {
            variable,
            input: Box::new(input),
            body: Box::new(body),
        })
    }

    /// `(some | every) $v in ExprSingle ("," $v in ExprSingle)* satisfies ExprSingle`
    fn parse_quantified(&mut self, quantifier: Quantifier) -> Result<Expr, ParseError> {
        self.index += 1; // `some` or `every`
        self.parse_quantified_bindings(quantifier)
    }

    fn parse_quantified_bindings(&mut self, quantifier: Quantifier) -> Result<Expr, ParseError> {
        let variable = self.expect_variable()?;
        if !self.eat_name("in") {
            return self.error(format!(
                "expected `in` after the variable of a `{}` expression",
                quantifier.as_str()
            ));
        }
        let input = self.parse_expr_single()?;
        let test = if self.eat(&TokenKind::Comma) {
            self.nested(|parser| parser.parse_quantified_bindings(quantifier))?
        } else {
            if !self.eat_name("satisfies") {
                return self.error(format!(
                    "expected `satisfies` in a `{}` expression",
                    quantifier.as_str()
                ));
            }
            self.parse_expr_single()?
        };
        Ok(Expr::Quantified {
            quantifier,
            variable,
            input: Box::new(input),
            test: Box::new(test),
        })
    }

    fn expect_variable(&mut self) -> Result<NameTest, ParseError> {
        if let Some(TokenKind::Variable(name)) = self.advance() {
            return Ok(NameTest::parse(&name));
        }
        self.rewind();
        self.error("expected a variable, written `$name`")
    }

    /// A left-associative chain of one precedence level: `Operand (Op
    /// Operand)*`.
    ///
    /// Shared by every repeating binary-operator production in this grammar
    /// (`or`, `and`, the comparisons, `||`, `+`/`-`, `*`/`div`/`mod`, `|`, `!`).
    /// Evaluation, cloning, comparing and dropping a tree recurse once per
    /// level, so a tree as deep as a chain is long would let a long enough
    /// chain overflow the stack — found by fuzzing `fuzz_xpath` on nothing
    /// more exotic than a few hundred `|`s in a row. So no chain is ever
    /// built that deep:
    ///
    /// * `or`, `and`, `|` and `||` are associative, so the operands are grouped
    ///   as a balanced tree of [`Expr::Binary`], in the same order, with the
    ///   same short-circuiting. Its height is about log2 of the operands.
    /// * Every other operator is not (floating-point addition, mixed `+ -`,
    ///   `a = b = c`, `!`), so three or more operands are kept as one flat
    ///   [`Expr::Chain`], which evaluation folds left to right in a loop.
    ///
    /// Either way the tree is a constant number of levels deep for a chain of
    /// any length, so the limit counts one level for the chain plus the
    /// deepest nesting inside any operand, which is what a walk of the finished
    /// tree recurses through.
    fn parse_chain(
        &mut self,
        operand: fn(&mut Self) -> Result<Expr, ParseError>,
        op_of: fn(&TokenKind) -> Option<BinaryOp>,
    ) -> Result<Expr, ParseError> {
        let start = self.depth;
        let outer_peak = std::mem::replace(&mut self.peak, start);
        let collected = self.collect_operands(operand, op_of);
        let inner_peak = std::mem::replace(&mut self.peak, outer_peak);
        let (first, rest) = collected?;

        let (tree, height) = build_chain(first, rest);
        // Fallback: 0 — `peak` starts at `start` and only rises, so this
        // never underflows.
        let nesting = inner_peak.checked_sub(start).unwrap_or(OUTERMOST_DEPTH);
        let deepest = start
            .checked_add(height)
            .and_then(|d| d.checked_add(nesting));
        if deepest.is_none_or(|deepest| deepest > MAX_RECURSION_DEPTH) {
            return self.error(format!(
                "expression nested deeper than the limit of {MAX_RECURSION_DEPTH}"
            ));
        }
        self.peak = self.peak.max(deepest.unwrap_or(MAX_RECURSION_DEPTH));
        Ok(tree)
    }

    /// The first operand of a chain, and each operator with the operand after it.
    fn collect_operands(
        &mut self,
        operand: fn(&mut Self) -> Result<Expr, ParseError>,
        op_of: fn(&TokenKind) -> Option<BinaryOp>,
    ) -> Result<(Expr, Vec<(BinaryOp, Expr)>), ParseError> {
        let first = operand(self)?;
        let mut rest = Vec::new();
        while let Some(op) = self.peek().and_then(op_of) {
            self.index += 1;
            rest.push((op, operand(self)?));
        }
        Ok((first, rest))
    }

    /// `OrExpr := AndExpr ('or' AndExpr)*`
    fn parse_or(&mut self) -> Result<Expr, ParseError> {
        self.parse_chain(Self::parse_and, |kind| {
            matches!(kind, TokenKind::Or).then_some(BinaryOp::Or)
        })
    }

    /// `AndExpr := EqualityExpr ('and' EqualityExpr)*`
    fn parse_and(&mut self) -> Result<Expr, ParseError> {
        self.parse_chain(Self::parse_equality, |kind| {
            matches!(kind, TokenKind::And).then_some(BinaryOp::And)
        })
    }

    /// `EqualityExpr := RelationalExpr (('=' | '!=') RelationalExpr)*`
    fn parse_equality(&mut self) -> Result<Expr, ParseError> {
        self.parse_chain(Self::parse_relational, |kind| match kind {
            TokenKind::Equal => Some(BinaryOp::Equal),
            TokenKind::NotEqual => Some(BinaryOp::NotEqual),
            TokenKind::ValueEqual => Some(BinaryOp::ValueEqual),
            TokenKind::ValueNotEqual => Some(BinaryOp::ValueNotEqual),
            TokenKind::NodeIs => Some(BinaryOp::NodeIs),
            TokenKind::NodeBefore => Some(BinaryOp::NodeBefore),
            TokenKind::NodeAfter => Some(BinaryOp::NodeAfter),
            _ => None,
        })
    }

    /// `RelationalExpr := StringConcatExpr (('<'|'>'|'<='|'>=') StringConcatExpr)*`
    fn parse_relational(&mut self) -> Result<Expr, ParseError> {
        self.parse_chain(Self::parse_concat, |kind| match kind {
            TokenKind::Less => Some(BinaryOp::Less),
            TokenKind::LessEqual => Some(BinaryOp::LessEqual),
            TokenKind::Greater => Some(BinaryOp::Greater),
            TokenKind::GreaterEqual => Some(BinaryOp::GreaterEqual),
            TokenKind::ValueLess => Some(BinaryOp::ValueLess),
            TokenKind::ValueLessEqual => Some(BinaryOp::ValueLessEqual),
            TokenKind::ValueGreater => Some(BinaryOp::ValueGreater),
            TokenKind::ValueGreaterEqual => Some(BinaryOp::ValueGreaterEqual),
            _ => None,
        })
    }

    /// `StringConcatExpr := RangeExpr ("||" RangeExpr)*`
    ///
    /// XPath 3.0 only; a 1.0/2.0 binding rejects the resulting
    /// `BinaryOp::Concat` at compile time, same as every other 3.0-only
    /// construct.
    fn parse_concat(&mut self) -> Result<Expr, ParseError> {
        self.parse_chain(Self::parse_range, |kind| {
            matches!(kind, TokenKind::DoublePipe).then_some(BinaryOp::Concat)
        })
    }

    /// `RangeExpr := AdditiveExpr ("to" AdditiveExpr)?`
    ///
    /// XPath 2.0 only. `to` is an ordinary name in XPath 1.0, and a 1.0
    /// binding rejects the resulting `Expr::Range` at compile time.
    fn parse_range(&mut self) -> Result<Expr, ParseError> {
        let left = self.parse_additive()?;
        if !self.at_name("to") {
            return Ok(left);
        }
        self.index += 1;
        let right = self.parse_additive()?;
        Ok(Expr::Range(Box::new(left), Box::new(right)))
    }

    /// `AdditiveExpr := MultiplicativeExpr (('+'|'-') MultiplicativeExpr)*`
    fn parse_additive(&mut self) -> Result<Expr, ParseError> {
        self.parse_chain(Self::parse_multiplicative, |kind| match kind {
            TokenKind::Plus => Some(BinaryOp::Add),
            TokenKind::Minus => Some(BinaryOp::Subtract),
            _ => None,
        })
    }

    /// `MultiplicativeExpr := TypeExpr (('*'|'div'|'mod'|'idiv') TypeExpr)*`
    fn parse_multiplicative(&mut self) -> Result<Expr, ParseError> {
        self.parse_chain(Self::parse_type_operators, |kind| match kind {
            TokenKind::Multiply => Some(BinaryOp::Multiply),
            TokenKind::Div => Some(BinaryOp::Divide),
            TokenKind::Mod => Some(BinaryOp::Modulo),
            TokenKind::IntegerDivide => Some(BinaryOp::IntegerDivide),
            _ => None,
        })
    }

    /// The XPath 2.0 type operators, innermost binding first.
    ///
    /// `cast as` binds tightest and `instance of` loosest, which is the order
    /// XPath 2.0 gives them, so `$x cast as xs:string instance of xs:string`
    /// means what it reads as.
    fn parse_type_operators(&mut self) -> Result<Expr, ParseError> {
        let mut value = self.parse_arrow()?;

        // `cast as` and `castable as` take a single type; the other two take
        // a sequence type.
        for (first, second, op) in [
            ("cast", "as", TypeOp::CastAs),
            ("castable", "as", TypeOp::CastableAs),
            ("treat", "as", TypeOp::TreatAs),
            ("instance", "of", TypeOp::InstanceOf),
        ] {
            if !self.at_name(first) {
                continue;
            }
            // The keyword is only a keyword when its partner follows; `cast`
            // on its own is an ordinary name.
            let partner = self.tokens.get(self.index + 1).map(|token| &token.kind);
            let follows = matches!(
                partner,
                Some(TokenKind::Name(name) | TokenKind::FunctionName(name)) if name == second
            );
            if !follows {
                continue;
            }
            self.index += 2;
            let sequence_type = self.parse_sequence_type(op)?;
            value = Expr::TypeOp {
                op,
                value: Box::new(value),
                sequence_type,
            };
        }
        Ok(value)
    }

    /// `UnaryExpr := ('-' | '+')* UnionExpr`
    fn parse_unary(&mut self) -> Result<Expr, ParseError> {
        if self.eat(&TokenKind::Plus) {
            self.v2_spelling = Some("a unary `+`");
            // `+x` is `x` as a number: exactly what negating it twice gives.
            self.enter()?;
            self.enter()?;
            let operand = self.parse_unary();
            self.leave();
            self.leave();
            return Ok(Expr::Negate(Box::new(Expr::Negate(Box::new(operand?)))));
        }
        if self.eat(&TokenKind::Minus) {
            self.enter()?;
            let operand = self.parse_unary();
            self.leave();
            return Ok(Expr::Negate(Box::new(operand?)));
        }
        self.parse_union()
    }

    /// `SequenceType := 'empty-sequence()' | ItemType OccurrenceIndicator?`
    fn parse_sequence_type(&mut self, op: TypeOp) -> Result<SequenceType, ParseError> {
        let item_type = self.parse_item_type()?;

        if item_type == ItemType::EmptySequence {
            return Ok(SequenceType {
                item_type,
                occurrence: Occurrence::ZeroOrMore,
            });
        }

        let occurrence = if self.eat(&TokenKind::QuestionMark) {
            Occurrence::ZeroOrOne
        } else if op.takes_single_type() {
            // `cast as` and `castable as` admit only `?`.
            Occurrence::One
        } else if self.eat(&TokenKind::Star) || self.eat(&TokenKind::Multiply) {
            Occurrence::ZeroOrMore
        } else if self.eat(&TokenKind::Plus) {
            Occurrence::OneOrMore
        } else {
            Occurrence::One
        };

        if op.takes_single_type() && !matches!(item_type, ItemType::Atomic(_)) {
            return self.error(format!(
                "`{}` takes an atomic type such as xs:date, because casting a node \
                 or a sequence has no meaning",
                op.as_str()
            ));
        }

        Ok(SequenceType {
            item_type,
            occurrence,
        })
    }

    /// `ItemType := KindTest | 'item()' | AtomicType`
    fn parse_item_type(&mut self) -> Result<ItemType, ParseError> {
        use crate::xml::NodeKind;

        match self.advance() {
            // A kind test: a node type name followed by parentheses.
            Some(TokenKind::NodeType(name) | TokenKind::FunctionName(name)) => {
                self.expect(&TokenKind::LeftParen)?;
                let kind = match name.as_str() {
                    "item" => {
                        self.expect(&TokenKind::RightParen)?;
                        return Ok(ItemType::AnyItem);
                    }
                    "empty-sequence" => {
                        self.expect(&TokenKind::RightParen)?;
                        return Ok(ItemType::EmptySequence);
                    }
                    "node" => None,
                    "element" => Some(NodeKind::Element),
                    "attribute" => Some(NodeKind::Attribute),
                    "text" => Some(NodeKind::Text),
                    "comment" => Some(NodeKind::Comment),
                    "processing-instruction" => Some(NodeKind::ProcessingInstruction),
                    "document-node" => Some(NodeKind::Root),
                    "namespace-node" => Some(NodeKind::Namespace),
                    other => return self.error(format!("{other}() is not a known item type")),
                };
                // `element(name)` and `attribute(name)` narrow by name.
                let named = match kind {
                    Some(NodeKind::Element | NodeKind::Attribute) => self.parse_kind_name()?,
                    _ => None,
                };
                self.expect(&TokenKind::RightParen)?;
                Ok(ItemType::Node { kind, name: named })
            }

            // An atomic type name, such as `xs:date`.
            Some(TokenKind::Name(name)) => Ok(ItemType::Atomic(name)),

            other => {
                self.rewind();
                let found =
                    other.map_or_else(|| "end of expression".to_string(), |kind| kind.to_string());
                self.error(format!("expected a type but found {found}"))
            }
        }
    }

    /// `ArrowExpr := UnionExpr ("=>" ArrowFunctionSpecifier ArgumentList)*`
    ///
    /// XPath 3.0 only; a 1.0/2.0 binding rejects the resulting `Expr::Arrow`
    /// at compile time. Each `=>` pipes the value built so far in as the
    /// call's first argument, ahead of whatever `ArgumentList` supplies —
    /// see `parse_arrow_call`.
    ///
    /// Chained the same way a dynamic call's trailing `(args)(args)…` is
    /// (see `parse_path_expr`): each link is charged against the shared
    /// recursion depth, released only once the whole chain is done, so an
    /// unbounded chain of `=>` is a parse error rather than a risk at
    /// evaluation time.
    fn parse_arrow(&mut self) -> Result<Expr, ParseError> {
        let mut value = self.parse_unary()?;
        let mut chained = 0usize;
        while self.peek() == Some(&TokenKind::Arrow) {
            self.index += 1; // `=>`
            self.enter()?;
            chained += 1;
            match self.parse_arrow_call(value) {
                Ok(called) => value = Expr::Arrow(Box::new(called)),
                Err(error) => {
                    for _ in 0..chained {
                        self.leave();
                    }
                    return Err(error);
                }
            }
        }
        for _ in 0..chained {
            self.leave();
        }
        Ok(value)
    }

    /// `ArrowFunctionSpecifier ArgumentList`, with `input` prepended as the
    /// call's first argument.
    ///
    /// `ArrowFunctionSpecifier := EQName | VarRef | ParenthesizedExpr`. A
    /// bare `EQName` always arrives as a `FunctionName` token here, never a
    /// plain `Name` — the lexer classifies any name immediately followed by
    /// `(` that way, and an `ArrowFunctionSpecifier` is always followed by
    /// one.
    fn parse_arrow_call(&mut self, input: Expr) -> Result<Expr, ParseError> {
        match self.advance() {
            Some(TokenKind::FunctionName(name)) => {
                let mut args = vec![input];
                args.extend(self.parse_arguments()?);
                Ok(Expr::Function { name, args })
            }
            Some(TokenKind::Variable(name)) => {
                let target = Expr::Variable(NameTest::parse(&name));
                let mut args = vec![input];
                args.extend(self.parse_arguments()?);
                Ok(Expr::DynamicCall {
                    function: Box::new(target),
                    args,
                })
            }
            Some(TokenKind::LeftParen) => {
                let target = self.parse_expr()?;
                self.expect(&TokenKind::RightParen)?;
                let mut args = vec![input];
                args.extend(self.parse_arguments()?);
                Ok(Expr::DynamicCall {
                    function: Box::new(target),
                    args,
                })
            }
            other => {
                self.rewind();
                let found =
                    other.map_or_else(|| "end of expression".to_string(), |kind| kind.to_string());
                self.error(format!(
                    "expected a function name, a variable, or a parenthesized \
                     expression after '=>', but found {found}"
                ))
            }
        }
    }

    /// `UnionExpr := IntersectExceptExpr (('|'|'union') IntersectExceptExpr)*`
    fn parse_union(&mut self) -> Result<Expr, ParseError> {
        self.parse_chain(Self::parse_intersect_except, |kind| {
            matches!(kind, TokenKind::Pipe).then_some(BinaryOp::Union)
        })
    }

    /// `IntersectExceptExpr := SimpleMapExpr (('intersect'|'except') SimpleMapExpr)*`
    ///
    /// XPath 2.0 only; a 1.0 binding rejects the operator at compile time.
    fn parse_intersect_except(&mut self) -> Result<Expr, ParseError> {
        self.parse_chain(Self::parse_simple_map, |kind| match kind {
            TokenKind::Intersect => Some(BinaryOp::Intersect),
            TokenKind::Except => Some(BinaryOp::Except),
            _ => None,
        })
    }

    /// `SimpleMapExpr := PathExpr ("!" PathExpr)*`
    ///
    /// XPath 3.0 only; a 1.0/2.0 binding rejects the resulting
    /// `BinaryOp::SimpleMap` at compile time, same as every other 3.0-only
    /// construct. Binds tighter than `|` — real XPath 3.0's grammar nests
    /// `UnionExpr` around `SimpleMapExpr`, not the other way round, so
    /// `a ! b | c` groups as `(a ! b) | c`.
    fn parse_simple_map(&mut self) -> Result<Expr, ParseError> {
        self.parse_chain(Self::parse_path_expr, |kind| {
            matches!(kind, TokenKind::Bang).then_some(BinaryOp::SimpleMap)
        })
    }

    /// Whether the next token can begin a location path step.
    fn at_step_start(&self) -> bool {
        // `name#N` is XPath 3.0's named function reference — a primary
        // expression, not a location step — even though a bare name alone
        // always starts one.
        if matches!(self.peek(), Some(TokenKind::Name(_)))
            && matches!(
                self.tokens.get(self.index + 1).map(|t| &t.kind),
                Some(TokenKind::Hash)
            )
        {
            return false;
        }
        matches!(
            self.peek(),
            Some(
                TokenKind::Name(_)
                    | TokenKind::EQName(_)
                    | TokenKind::Star
                    | TokenKind::NodeType(_)
                    | TokenKind::AxisName(_)
                    | TokenKind::At
                    | TokenKind::Dot
                    | TokenKind::DoubleDot
            )
        )
    }

    /// `PathExpr := LocationPath | FilterExpr (('/'|'//') RelativeLocationPath)?`
    fn parse_path_expr(&mut self) -> Result<Expr, ParseError> {
        // An absolute path, or a relative path starting with a step.
        if matches!(self.peek(), Some(TokenKind::Slash | TokenKind::DoubleSlash)) {
            return self.parse_absolute_path();
        }
        if self.at_step_start() {
            let step = self.parse_step()?;
            return self.parse_path_tail(PathStart::Context, vec![step]);
        }

        // Otherwise it starts with a primary expression: a literal, a number,
        // a variable, a parenthesised expression, or a function call.
        let mut primary = self.parse_primary()?;

        // XPath 3.0's dynamic call: `(args)` directly after a primary,
        // chainable (`$f(1)(2)`). This is new syntax with no prior meaning —
        // a name directly followed by `(` was always a `FunctionName` token,
        // never reaching here — so a 1.0 or 2.0 binding rejects the
        // resulting `Expr::DynamicCall` at compile time rather than the
        // parser needing to know the version.
        //
        // Unlike a location path's steps, which `evaluate_path` walks in a
        // plain loop, each chained call nests one `Expr::DynamicCall` inside
        // the last and `evaluate` unwraps that recursively — so, unlike a
        // path of any length, an unbounded chain here would risk a stack
        // overflow at evaluation time rather than a clean parse error. Each
        // call in the chain is charged against the shared recursion depth,
        // released only once the whole chain is done, so the chain's total
        // length is bounded exactly like any other nesting.
        let mut chained = 0usize;
        while self.peek() == Some(&TokenKind::LeftParen) {
            self.enter()?;
            chained += 1;
            let args = match self.parse_arguments() {
                Ok(args) => args,
                Err(error) => {
                    for _ in 0..chained {
                        self.leave();
                    }
                    return Err(error);
                }
            };
            primary = Expr::DynamicCall {
                function: Box::new(primary),
                args,
            };
        }
        for _ in 0..chained {
            self.leave();
        }

        let predicates = self.parse_predicates()?;
        self.parse_path_tail(PathStart::Expr(Box::new(primary), predicates), Vec::new())
    }

    /// `'/' RelativeLocationPath? | '//' RelativeLocationPath`
    fn parse_absolute_path(&mut self) -> Result<Expr, ParseError> {
        // A lone `/` is the root node itself.
        let lone = self.peek() == Some(&TokenKind::Slash) && {
            self.index += 1;
            let followed = self.at_step_start() || self.at_expression_step();
            self.rewind();
            !followed
        };
        if lone {
            self.index += 1;
            return Ok(Expr::Path(Box::new(PathExpr {
                start: PathStart::Root,
                steps: Vec::new(),
            })));
        }
        self.parse_path_tail(PathStart::Root, Vec::new())
    }

    /// The `(('/' | '//') Step)*` tail of a path that begins with `start` and
    /// `steps`.
    ///
    /// A step that is an expression, as in `a/name()`, ends one [`PathExpr`]: it
    /// becomes the right operand of a [`BinaryOp::PathStep`], and that starts the
    /// next one. Each nests the path before it, so each is charged to the
    /// recursion depth, as a chain of dynamic calls is.
    fn parse_path_tail(
        &mut self,
        mut start: PathStart,
        mut steps: Vec<Step>,
    ) -> Result<Expr, ParseError> {
        let mut nested = 0_usize;
        let outcome = loop {
            if self.eat(&TokenKind::DoubleSlash) {
                steps.push(descendant_or_self_step());
            } else if !self.eat(&TokenKind::Slash) {
                break Ok(());
            }
            if !self.at_expression_step() {
                match self.parse_step() {
                    Ok(step) => steps.push(step),
                    Err(error) => break Err(error),
                }
                continue;
            }
            if let Err(error) = self.enter() {
                break Err(error);
            }
            nested += 1;
            let step = match self.parse_filter_expr() {
                Ok(step) => step,
                Err(error) => break Err(error),
            };
            let before = path_or_primary(start, std::mem::take(&mut steps));
            start = PathStart::Expr(
                Box::new(Expr::Binary(
                    BinaryOp::PathStep,
                    Box::new(before),
                    Box::new(step),
                )),
                Vec::new(),
            );
        };
        for _ in 0..nested {
            self.leave();
        }
        outcome.map(|()| path_or_primary(start, steps))
    }

    /// Whether the next token begins a step that is an expression: XPath 2.0's
    /// `FilterExpr`, such as `name()` or `(b | c)`. An `if` needs parentheses.
    fn at_expression_step(&self) -> bool {
        match self.peek() {
            Some(TokenKind::FunctionName(name)) => name != "if",
            Some(
                TokenKind::LeftParen
                | TokenKind::Variable(_)
                | TokenKind::Literal(_)
                | TokenKind::Number(..),
            ) => true,
            _ => false,
        }
    }

    /// `FilterExpr := PrimaryExpr Predicate*`
    fn parse_filter_expr(&mut self) -> Result<Expr, ParseError> {
        let primary = self.parse_primary()?;
        let predicates = self.parse_predicates()?;
        Ok(path_or_primary(
            PathStart::Expr(Box::new(primary), predicates),
            Vec::new(),
        ))
    }

    /// `Step := AxisSpecifier NodeTest Predicate* | ('.' | '..') Predicate*`
    fn parse_step(&mut self) -> Result<Step, ParseError> {
        if self.eat(&TokenKind::Dot) {
            let predicates = self.parse_predicates()?;
            return Ok(Step {
                axis: Axis::SelfAxis,
                node_test: NodeTest::ContextItem,
                predicates,
            });
        }
        if self.eat(&TokenKind::DoubleDot) {
            let predicates = self.parse_predicates()?;
            if !predicates.is_empty() {
                self.v2_spelling = Some("a predicate after `..`");
            }
            return Ok(Step {
                axis: Axis::Parent,
                node_test: NodeTest::AnyNode,
                predicates,
            });
        }

        let mut written = true;
        let axis = if self.eat(&TokenKind::At) {
            Axis::Attribute
        } else if let Some(TokenKind::AxisName(name)) = self.peek().cloned() {
            self.index += 1;
            self.expect(&TokenKind::ColonColon)?;
            match Axis::from_name(&name) {
                Some(axis) => axis,
                None => return self.error(format!("unknown axis {name:?}")),
            }
        } else {
            written = false;
            Axis::Child
        };

        let node_test = self.parse_node_test(axis)?;

        // XPath 2.0 section 3.2.1.1: a step whose node test is an attribute
        // kind test defaults to the attribute axis, not the child axis. So
        // `b/attribute()` means `b/attribute::attribute()` and selects b's
        // attributes — otherwise the test could never match anything, since
        // the child axis yields no attributes at all.
        let axis = if !written
            && matches!(
                node_test,
                NodeTest::Kind {
                    kind: crate::xml::NodeKind::Attribute,
                    ..
                }
            ) {
            Axis::Attribute
        } else {
            axis
        };

        let predicates = self.parse_predicates()?;
        Ok(Step {
            axis,
            node_test,
            predicates,
        })
    }

    fn parse_node_test(&mut self, axis: Axis) -> Result<NodeTest, ParseError> {
        match self.advance() {
            Some(TokenKind::Star) => Ok(NodeTest::Wildcard),
            Some(TokenKind::Name(name)) => {
                if let Some(prefix) = name.strip_suffix(":*") {
                    Ok(NodeTest::NamespaceWildcard(prefix.to_string()))
                } else if let Some(local) = name.strip_prefix("*:") {
                    Ok(NodeTest::LocalNameWildcard(local.to_string()))
                } else {
                    Ok(NodeTest::Name(NameTest::parse(&name)))
                }
            }
            // XPath 3.0's EQName: `Q{uri}local` names by namespace URI
            // directly. There is no EQName wildcard form — `Q{uri}*` is not
            // part of the grammar — so this always names exactly one node.
            Some(TokenKind::EQName(pair)) => {
                let (uri, local) = *pair;
                Ok(NodeTest::Name(NameTest::eqname(uri, local)))
            }
            Some(TokenKind::NodeType(kind)) => {
                self.expect(&TokenKind::LeftParen)?;
                let test = match kind.as_str() {
                    "node" => NodeTest::AnyNode,
                    "text" => NodeTest::Text,
                    "comment" => NodeTest::Comment,
                    "processing-instruction" => {
                        if let Some(TokenKind::Literal(target)) = self.peek().cloned() {
                            self.index += 1;
                            NodeTest::ProcessingInstruction(Some(target))
                        } else {
                            NodeTest::ProcessingInstruction(None)
                        }
                    }
                    // XPath 2.0 kind tests. A name may be given, and `*`
                    // means the same as no name at all.
                    "element" | "attribute" | "document-node" => {
                        let node_kind = match kind.as_str() {
                            "element" => crate::xml::NodeKind::Element,
                            "attribute" => crate::xml::NodeKind::Attribute,
                            _ => crate::xml::NodeKind::Root,
                        };
                        let name = match node_kind {
                            crate::xml::NodeKind::Root => None,
                            _ => self.parse_kind_name()?,
                        };
                        NodeTest::Kind {
                            kind: node_kind,
                            name,
                        }
                    }
                    other => return self.error(format!("unknown node type {other}()")),
                };
                self.expect(&TokenKind::RightParen)?;
                Ok(test)
            }
            other => {
                // Rewind so the offset points at the offending token.
                self.rewind();
                let found =
                    other.map_or_else(|| "end of expression".to_string(), |kind| kind.to_string());
                self.error(format!(
                    "expected a node test after {}:: but found {found}",
                    axis.as_str()
                ))
            }
        }
    }

    /// The name in `element(name)` or `attribute(name)`. `*` means the same as
    /// no name.
    fn parse_kind_name(&mut self) -> Result<Option<NameTest>, ParseError> {
        match self.peek().cloned() {
            Some(TokenKind::Star) => {
                self.index += 1;
                Ok(None)
            }
            Some(TokenKind::Name(name)) if name.ends_with(":*") => self.error(format!(
                "a kind test takes a whole name or `*`, not {name}; to test the \
                 namespace, write self::{name}"
            )),
            Some(TokenKind::Name(name)) => {
                self.index += 1;
                Ok(Some(NameTest::parse(&name)))
            }
            _ => Ok(None),
        }
    }

    fn parse_predicates(&mut self) -> Result<Vec<Expr>, ParseError> {
        let mut predicates = Vec::new();
        while self.eat(&TokenKind::LeftBracket) {
            predicates.push(self.parse_expr_single()?);
            self.expect(&TokenKind::RightBracket)?;
        }
        Ok(predicates)
    }

    /// `PrimaryExpr := '$' QName | '(' Expr ')' | Literal | Number | FunctionCall`
    fn parse_primary(&mut self) -> Result<Expr, ParseError> {
        match self.advance() {
            Some(TokenKind::Variable(name)) => Ok(Expr::Variable(NameTest::parse(&name))),
            Some(TokenKind::Literal(text)) => Ok(Expr::Literal(text)),
            Some(TokenKind::Number(value, numeric_type)) => Ok(Expr::Number(value, numeric_type)),
            Some(TokenKind::LeftParen) => {
                // `()` is XPath 2.0's empty sequence, not an empty group.
                if self.eat(&TokenKind::RightParen) {
                    return Ok(Expr::Sequence(Vec::new()));
                }
                let inner = self.parse_expr()?;
                self.expect(&TokenKind::RightParen)?;
                Ok(inner)
            }
            Some(TokenKind::FunctionName(name)) if name == "if" => {
                // XPath 2.0's conditional. The lexer classifies `if` followed
                // by `(` as a function name, so the two are told apart by
                // what comes after the closing parenthesis: a `then` keyword
                // means a conditional, anything else means a call to a
                // function named `if` — which does not exist, and is reported
                // as such.
                self.expect(&TokenKind::LeftParen)?;
                let condition = self.parse_expr()?;
                self.expect(&TokenKind::RightParen)?;

                if !self.eat_name("then") {
                    return self.error(
                        "expected `then` after `if (…)`; XPath 2.0 conditionals are \
                         written `if (test) then value else value`",
                    );
                }
                let then_branch = self.parse_expr_single()?;
                if !self.eat_name("else") {
                    return self.error(
                        "expected `else`; an XPath 2.0 conditional must have both \
                         branches",
                    );
                }
                let else_branch = self.parse_expr_single()?;

                Ok(Expr::If {
                    condition: Box::new(condition),
                    then_branch: Box::new(then_branch),
                    else_branch: Box::new(else_branch),
                })
            }
            Some(TokenKind::FunctionName(name)) if name == "function" => {
                self.parse_inline_function()
            }
            Some(TokenKind::FunctionName(name)) => {
                let args = self.parse_arguments()?;
                Ok(Expr::Function { name, args })
            }
            // XPath 3.0's named function reference: `name#arity`. Reached
            // only when `at_step_start` has already ruled out this being a
            // location step — see its doc comment.
            Some(TokenKind::Name(name)) if self.peek() == Some(&TokenKind::Hash) => {
                self.index += 1; // `#`
                match self.advance() {
                    Some(TokenKind::Number(value, super::value::NumericType::Integer(_)))
                        if value >= 0.0 =>
                    {
                        if let Some(arity) = numeric::f64_to_usize(value) {
                            Ok(Expr::NamedFunctionRef { name, arity })
                        } else {
                            self.rewind();
                            self.error(format!(
                                "the arity after `{name}#` is not a whole number that fits"
                            ))
                        }
                    }
                    other => {
                        self.rewind();
                        let found = other.map_or_else(
                            || "end of expression".to_string(),
                            |kind| kind.to_string(),
                        );
                        self.error(format!(
                            "expected a non-negative integer arity after `{name}#`, \
                             but found {found}"
                        ))
                    }
                }
            }
            other => {
                self.rewind();
                let found =
                    other.map_or_else(|| "end of expression".to_string(), |kind| kind.to_string());
                self.error(format!("expected an expression but found {found}"))
            }
        }
    }

    /// `ArgumentList := "(" (ExprSingle ("," ExprSingle)*)? ")"`
    ///
    /// Shared by an ordinary function call, a dynamic call, and — indirectly,
    /// since it takes the same shape — nothing else, but kept as its own
    /// production because two call sites need it identically.
    fn parse_arguments(&mut self) -> Result<Vec<Expr>, ParseError> {
        self.expect(&TokenKind::LeftParen)?;
        let mut args = Vec::new();
        if !self.eat(&TokenKind::RightParen) {
            loop {
                args.push(self.parse_expr_single()?);
                if self.eat(&TokenKind::Comma) {
                    continue;
                }
                self.expect(&TokenKind::RightParen)?;
                break;
            }
        }
        Ok(args)
    }

    /// `InlineFunctionExpr := "function" "(" ParamList? ")" EnclosedExpr`
    ///
    /// `EnclosedExpr := "{" Expr? "}"`. Neither a parameter's nor the
    /// function's own return type may be annotated in this phase — see the
    /// doc comment on `Expr::InlineFunction`.
    fn parse_inline_function(&mut self) -> Result<Expr, ParseError> {
        // The `function` token itself was already consumed by `parse_primary`'s
        // `self.advance()`, which is how it dispatched here.
        self.expect(&TokenKind::LeftParen)?;
        let mut params = Vec::new();
        if !self.eat(&TokenKind::RightParen) {
            loop {
                let name = self.expect_variable()?.to_string();
                if params.contains(&name) {
                    return self.error(format!(
                        "XQST0039: duplicate parameter ${name} in inline function"
                    ));
                }
                params.push(name);
                if self.eat(&TokenKind::Comma) {
                    continue;
                }
                self.expect(&TokenKind::RightParen)?;
                break;
            }
        }
        self.expect(&TokenKind::LeftBrace)?;
        self.enter()?;
        let body = if self.peek() == Some(&TokenKind::RightBrace) {
            Expr::Sequence(Vec::new())
        } else {
            self.parse_expr()?
        };
        self.leave();
        self.expect(&TokenKind::RightBrace)?;
        Ok(Expr::InlineFunction {
            params,
            body: std::sync::Arc::new(body),
        })
    }
}

/// The step that `//` abbreviates: `descendant-or-self::node()`.
/// The path that walks `steps` from `start`, or the expression it starts with
/// when there is nothing to walk or to filter.
fn path_or_primary(start: PathStart, steps: Vec<Step>) -> Expr {
    match start {
        PathStart::Expr(primary, predicates) if predicates.is_empty() && steps.is_empty() => {
            *primary
        }
        start => Expr::Path(Box::new(PathExpr { start, steps })),
    }
}

fn descendant_or_self_step() -> Step {
    Step {
        axis: Axis::DescendantOrSelf,
        node_test: NodeTest::AnyNode,
        predicates: Vec::new(),
    }
}

/// The tree a parsed chain becomes, and its height (0 for a single operand).
///
/// One operator: an [`Expr::Binary`]. An associative operator (`or`, `and`, `|`,
/// `||`): a balanced tree of them, equal to the left-leaning tree because the
/// operator is associative and the operands keep their order. Anything else
/// with three or more operands: a flat [`Expr::Chain`].
fn build_chain(first: Expr, rest: Vec<(BinaryOp, Expr)>) -> (Expr, usize) {
    let Some(&(op, _)) = rest.first() else {
        return (first, OUTERMOST_DEPTH);
    };
    if matches!(
        op,
        BinaryOp::Or | BinaryOp::And | BinaryOp::Union | BinaryOp::Concat
    ) {
        let operands = std::iter::once(first)
            .chain(rest.into_iter().map(|(_, operand)| operand))
            .collect();
        return balanced_tree(op, operands);
    }
    // Exactly one operator is a plain `Binary`; otherwise the whole list stays.
    match <[(BinaryOp, Expr); 1]>::try_from(rest) {
        Ok([(op, operand)]) => (Expr::Binary(op, Box::new(first), Box::new(operand)), 1),
        Err(rest) => (Expr::Chain(Box::new(first), rest), 1),
    }
}

/// The operands of one associative operator as a balanced tree, in order, and
/// the tree's height. Called with at least two operands, then on halves of
/// them, down to one.
fn balanced_tree(op: BinaryOp, mut operands: Vec<Expr>) -> (Expr, usize) {
    let Some(right) = (operands.len() > 1).then(|| operands.split_off(operands.len() / 2)) else {
        // One operand, no operator: the leaf of the recursion.
        //
        // Fallback: the number 0 — a chain always has a first operand, so
        // `operands` is never empty here.
        return (
            operands
                .pop()
                .unwrap_or(Expr::Number(0.0, super::value::NumericType::Double)),
            OUTERMOST_DEPTH,
        );
    };
    let (left, left_height) = balanced_tree(op, operands);
    let (right, right_height) = balanced_tree(op, right);
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "RCA-EXC-2: the height of a tree over at most usize::MAX operands is below 64"
    )]
    let height = left_height.max(right_height) + 1;
    (Expr::Binary(op, Box::new(left), Box::new(right)), height)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(input: &str) -> PathExpr {
        match parse(input).unwrap() {
            Expr::Path(p) => *p,
            other => panic!("expected a path, got {other:?}"),
        }
    }

    #[test]
    fn an_unexpected_token_is_reported_at_its_own_offset() {
        // The parser steps back over the token it could not use, so the
        // offset points at that token rather than at the one after it.
        assert_eq!(parse("for x in (1) return 1").unwrap_err().position, 4);
        assert_eq!(parse("1 instance of 5").unwrap_err().position, 14);
    }

    #[test]
    fn malformed_productions_return_located_errors_instead_of_partial_trees() {
        for source in [
            "",
            "'",
            "1 instance of mystery()",
            "bogus::node()",
            "1 2",
            "a and",
            "(1,)",
            "foo $x",
            "for 1 in a return a",
            "for $x a return a",
            "for $x in a a",
            "for $x in return a",
            "for $x in a return",
            "let 1 := a return a",
            "let $x a return a",
            "let $x := a a",
            "let $x := return a",
            "let $x := a return",
            "some 1 in a satisfies true()",
            "some $x a satisfies true()",
            "some $x in a true()",
            "some $x in satisfies true()",
            "some $x in a satisfies",
            "if (a) b else c",
            "if (a) then b c",
            "1 instance",
            "1 instance of",
            "1 to",
            "1 cast",
            "1 cast as",
            "1 cast as node()",
            "1 castable as node()",
            "1 treat as",
            "a/",
            "//",
            "(a)/",
            "a[]",
            "(1)[",
            "child::",
            "processing-instruction(1)",
            "element(,)",
            "attribute(a b)",
            "f(",
            "f(1,)",
            "f#",
            "f#1.5",
            "function(1) { 1 }",
            "function($x) 1",
            "$x => 1",
            "$x => f",
            "$x =>",
            "$x => f(",
            "$x => $f(",
            "$x => (",
            "$x => (1",
            "$x => (1)(",
            "child::",
            "child::unknown()",
            "(1)(",
            "if () then 1 else 2",
            "if (true() then 1 else 2",
            "if (true()) then else 2",
            "if (true()) then",
            "if (true()) then 1 else",
            "function(",
            "function($x,)",
            "function($x) ",
            "function($x) {",
            "function($x) { 1",
        ] {
            let result = parse(source);
            assert!(result.is_err(), "{source:?} unexpectedly parsed");
            let error = result.unwrap_err();
            assert!(error.position <= source.len(), "{source}: {error:?}");
            assert!(!error.message.is_empty(), "{source}: {error:?}");
            assert!(error.to_string().contains("offset"));
        }
        let mut parser = Parser {
            v2_spelling: None,
            tokens: vec![
                Token {
                    kind: TokenKind::NodeType("unknown".into()),
                    position: 0,
                },
                Token {
                    kind: TokenKind::LeftParen,
                    position: 7,
                },
            ],
            index: 0,
            depth: 0,
            peak: 0,
            length: 8,
        };
        assert!(parser.parse_node_test(Axis::Child).is_err());
        assert!(std::panic::catch_unwind(|| path("1")).is_err());
    }

    fn parser_for(kinds: Vec<TokenKind>) -> Parser {
        Parser {
            v2_spelling: None,
            length: kinds.len(),
            tokens: kinds
                .into_iter()
                .enumerate()
                .map(|(position, kind)| Token { kind, position })
                .collect(),
            index: 0,
            depth: 0,
            peak: 0,
        }
    }

    #[test]
    fn internal_productions_reject_impossible_lexer_and_dispatch_shapes() {
        let name = |text: &str| TokenKind::Name(text.into());
        let variable = || TokenKind::Variable("x".into());

        let mut parser = parser_for(vec![name("let")]);
        assert!(parser.parse_let().is_err());
        let mut parser = parser_for(vec![name("let"), variable(), TokenKind::Assign]);
        assert!(parser.parse_let().is_err());

        let mut parser = parser_for(vec![name("for")]);
        assert!(parser.parse_for().is_err());
        let mut parser = parser_for(vec![name("for"), variable(), name("in")]);
        assert!(parser.parse_for().is_err());

        let mut parser = parser_for(vec![name("some")]);
        assert!(parser.parse_quantified(Quantifier::Some).is_err());
        let mut parser = parser_for(vec![name("some"), variable(), name("in")]);
        assert!(parser.parse_quantified(Quantifier::Some).is_err());

        let mut parser = parser_for(vec![TokenKind::Minus]);
        parser.depth = MAX_RECURSION_DEPTH;
        assert!(parser.parse_unary().is_err());
        let mut parser = parser_for(vec![TokenKind::Minus]);
        assert!(parser.parse_unary().is_err());

        for kinds in [
            vec![TokenKind::FunctionName("item".into())],
            vec![TokenKind::FunctionName("item".into()), TokenKind::LeftParen],
            vec![
                TokenKind::FunctionName("empty-sequence".into()),
                TokenKind::LeftParen,
            ],
            vec![TokenKind::NodeType("element".into()), TokenKind::LeftParen],
            vec![TokenKind::RightParen],
        ] {
            assert!(parser_for(kinds).parse_item_type().is_err());
        }

        // No `/` at all, so no steps.
        assert!(matches!(
            parser_for(Vec::new()).parse_absolute_path(),
            Ok(Expr::Path(path)) if path.steps.is_empty()
        ));
        assert!(parser_for(vec![TokenKind::Slash, TokenKind::At])
            .parse_absolute_path()
            .is_err());
        assert!(parser_for(vec![TokenKind::AxisName("child".into())])
            .parse_step()
            .is_err());
        assert!(parser_for(vec![TokenKind::NodeType("node".into())])
            .parse_node_test(Axis::Child)
            .is_err());
        assert!(parser_for(vec![TokenKind::FunctionName("if".into())])
            .parse_primary()
            .is_err());
        assert!(parser_for(Vec::new()).parse_arguments().is_err());
        assert!(parser_for(vec![TokenKind::FunctionName("function".into())])
            .parse_primary()
            .is_err());
        assert!(parser_for(vec![TokenKind::LeftParen, variable()])
            .parse_inline_function()
            .is_err());
        let mut parser = parser_for(vec![
            TokenKind::LeftParen,
            TokenKind::RightParen,
            TokenKind::LeftBrace,
        ]);
        parser.depth = MAX_RECURSION_DEPTH;
        assert!(parser.parse_inline_function().is_err());
    }

    #[test]
    fn uncommon_item_types_filters_and_empty_functions_parse() {
        for source in [
            "1 instance of processing-instruction()",
            "1 instance of document-node()",
            "1 instance of namespace-node()",
        ] {
            assert!(parse(source).is_ok(), "{source}");
        }
        assert!(matches!(
            parse("('x')[1]").unwrap(),
            Expr::Path(path) if matches!(path.start, PathStart::Expr(_, _)) && path.steps.is_empty()
        ));
        assert!(matches!(
            parse("function() {}").unwrap(),
            Expr::InlineFunction { body, .. } if matches!(*body, Expr::Sequence(ref items) if items.is_empty())
        ));
    }

    #[test]
    fn parses_a_simple_name_step() {
        let p = path("a");
        assert_eq!(p.start, PathStart::Context);
        assert_eq!(p.steps.len(), 1);
        assert_eq!(p.steps[0].axis, Axis::Child);
    }

    #[test]
    fn parses_an_absolute_path() {
        let p = path("/a/b");
        assert_eq!(p.start, PathStart::Root);
        assert_eq!(p.steps.len(), 2);
    }

    #[test]
    fn lone_slash_is_the_root_with_no_steps() {
        let p = path("/");
        assert_eq!(p.start, PathStart::Root);
        assert!(p.steps.is_empty());
    }

    #[test]
    fn double_slash_expands_to_descendant_or_self() {
        let p = path("//a");
        assert_eq!(p.steps[0].axis, Axis::DescendantOrSelf);
        assert_eq!(p.steps[0].node_test, NodeTest::AnyNode);
        assert_eq!(p.steps[1].axis, Axis::Child);
    }

    #[test]
    fn at_abbreviates_the_attribute_axis() {
        assert_eq!(path("@x").steps[0].axis, Axis::Attribute);
    }

    #[test]
    fn dot_and_double_dot_abbreviate_self_and_parent() {
        assert_eq!(path(".").steps[0].axis, Axis::SelfAxis);
        assert_eq!(path("..").steps[0].axis, Axis::Parent);
    }

    #[test]
    fn parses_explicit_axes() {
        assert_eq!(path("ancestor::a").steps[0].axis, Axis::Ancestor);
        assert_eq!(
            path("preceding-sibling::a").steps[0].axis,
            Axis::PrecedingSibling
        );
    }

    #[test]
    fn parses_node_type_tests() {
        assert_eq!(path("text()").steps[0].node_test, NodeTest::Text);
        assert_eq!(path("comment()").steps[0].node_test, NodeTest::Comment);
        assert_eq!(
            path("processing-instruction('t')").steps[0].node_test,
            NodeTest::ProcessingInstruction(Some("t".into()))
        );
    }

    #[test]
    fn parses_predicates_in_order() {
        let p = path("a[1][@x]");
        assert_eq!(p.steps[0].predicates.len(), 2);
    }

    #[test]
    fn respects_operator_precedence() {
        // `1 + 2 * 3` must group as `1 + (2 * 3)`.
        let expr = parse("1 + 2 * 3").unwrap();
        assert!(
            matches!(expr, Expr::Binary(BinaryOp::Add, _, right) if matches!(*right, Expr::Binary(BinaryOp::Multiply, _, _)))
        );
    }

    #[test]
    fn or_binds_looser_than_and() {
        let expr = parse("a or b and c").unwrap();
        assert!(
            matches!(expr, Expr::Binary(BinaryOp::Or, _, right) if matches!(*right, Expr::Binary(BinaryOp::And, _, _)))
        );
    }

    #[test]
    fn parses_function_calls_with_arguments() {
        let expr = parse("concat('a', 'b', 'c')").unwrap();
        assert!(
            matches!(expr, Expr::Function { name, args } if name == "concat" && args.len() == 3)
        );
    }

    #[test]
    fn parses_a_filter_expression_followed_by_a_path() {
        let p = path("id('x')/a");
        assert!(matches!(p.start, PathStart::Expr(_, _)));
        assert_eq!(p.steps.len(), 1);
    }

    #[test]
    fn parses_unions() {
        assert!(matches!(
            parse("a | b").unwrap(),
            Expr::Binary(BinaryOp::Union, _, _)
        ));
    }

    #[test]
    fn rejects_trailing_junk() {
        assert!(parse("a b").is_err());
    }

    #[test]
    fn rejects_unbalanced_parentheses() {
        assert!(parse("count(a").is_err());
        assert!(parse("(a").is_err());
        assert!(parse("a[1").is_err());
    }

    #[test]
    fn reports_the_offset_of_the_problem() {
        let e = parse("count(a").unwrap_err();
        assert_eq!(e.position, 7);
    }

    /// `n` copies of `item` joined by `op`.
    fn chain(item: &str, op: &str, n: usize) -> String {
        vec![item; n].join(&format!(" {op} "))
    }

    /// The most parentheses `wrap` can put around an operand and still parse.
    ///
    /// Also checks that parsing is monotonic: every depth up to the answer
    /// parses and every depth beyond it is refused. Stopping at the first
    /// refusal would let a limit that refuses at the boundary and accepts
    /// beyond it go unnoticed.
    fn most_nesting(wrap: impl Fn(usize) -> String) -> usize {
        let accepted: Vec<bool> = (0..=MAX_RECURSION_DEPTH + 3)
            .map(|depth| parse(&wrap(depth)).is_ok())
            .collect();
        let most = accepted.iter().rposition(|&ok| ok).unwrap_or_default();
        assert!(
            accepted
                .iter()
                .enumerate()
                .all(|(depth, &ok)| ok == (depth <= most)),
            "{accepted:?}"
        );
        most
    }

    /// `inner` inside `depth` pairs of parentheses.
    fn nested(inner: &str, depth: usize) -> String {
        format!("{}{inner}{}", "(".repeat(depth), ")".repeat(depth))
    }

    #[test]
    fn long_associative_chains_parse_as_shallow_balanced_trees() {
        // Each of `or`, `and`, `|` and `||` is associative, so n operands
        // need only about log2(n) levels, not n.
        for (item, op) in [("a", "or"), ("a", "and"), ("a", "|"), ("'x'", "||")] {
            for n in [1, 2, 3, 32, 33, 1000, 20_000] {
                assert!(parse(&chain(item, op, n)).is_ok(), "{n} operands of {op}");
            }
        }
    }

    #[test]
    fn a_balanced_chain_keeps_its_operands_in_order() {
        // Reading the tree's names first to last gives the source order, for
        // every operator that is grouped this way and for several sizes.
        for (op, count) in [("or", 7), ("and", 5), ("|", 9), ("or", 2), ("and", 16)] {
            let names: Vec<String> = (0..count).map(|i| format!("n{i}")).collect();
            let text = format!("{:?}", parse(&names.join(&format!(" {op} "))).unwrap());
            let found: Vec<&str> = text
                .split("local: \"")
                .skip(1)
                .map(|rest| rest.split('"').next().unwrap_or_default())
                .collect();
            assert_eq!(found, names, "{count} operands of {op}");
        }
    }

    #[test]
    fn a_failing_operand_ends_a_chain_cleanly() {
        // An operand that fails to parse fails the whole chain with the
        // error, whatever the operator.
        for source in ["1 + )", "1 + 1 + )", "1 = ", "1 * 2 * +", "a ! "] {
            assert!(parse(source).is_err(), "{source}");
        }
        assert!(parse("(1 + ) or (1 + 1 + 1)").is_err());
        assert!(parse(&chain("1", "+", 32)).is_ok());
    }

    #[test]
    fn the_limit_counts_a_chain_s_height_plus_the_nesting_inside_it() {
        let alone = most_nesting(|depth| nested("a", depth));
        // The innermost expression itself takes one level, so a single
        // operand may sit inside one fewer than MAX_RECURSION_DEPTH pairs.
        assert_eq!(alone, MAX_RECURSION_DEPTH - 1);

        // Two operands make a tree of height 1, and the nesting inside one
        // operand counts on top of it.
        assert_eq!(
            most_nesting(|depth| format!("{} or a", nested("a", depth))),
            alone - 1
        );
        assert_eq!(
            most_nesting(|depth| format!("a or {}", nested("a", depth))),
            alone - 1
        );
        // 3 to 4 operands, height 2; 5 to 8, height 3; 33, height 6.
        assert_eq!(
            most_nesting(|d| format!("{} or a or a", nested("a", d))),
            alone - 2
        );
        assert_eq!(
            most_nesting(|d| format!("{} or {}", nested("a", d), chain("a", "or", 4))),
            alone - 3
        );
        assert_eq!(
            most_nesting(|d| format!("{} or {}", nested("a", d), chain("a", "or", 32))),
            alone - 6
        );
        // The other associative operators count the same way.
        assert_eq!(
            most_nesting(|d| format!("{} | a", nested("a", d))),
            alone - 1
        );
        assert_eq!(
            most_nesting(|d| format!("{} and a", nested("a", d))),
            alone - 1
        );

        // A chain inside an operand adds its own height on top of the outer
        // chain's: one for the `or`, and two for four `and` operands.
        let inside = |d: usize| format!("{} or a", nested(&chain("a", "and", 4), d));
        assert_eq!(most_nesting(inside), alone - 1 - 2);
        // The deepest single path counts, not the sum over operands: the
        // shallow operands beside it cost nothing extra.
        let beside = |d: usize| {
            format!(
                "{} or {} or {}",
                nested("a", d),
                nested("a", 20),
                nested("a", 20)
            )
        };
        assert_eq!(most_nesting(beside), alone - 2);
    }

    #[test]
    fn refuses_absurd_nesting_instead_of_overflowing() {
        let deep = format!("{}a{}", "(".repeat(5000), ")".repeat(5000));
        let error = parse(&deep).unwrap_err();
        assert!(error.message.contains("nested deeper"), "{}", error.message);
    }

    #[test]
    fn accepts_nesting_a_person_might_actually_write() {
        let depth = MAX_RECURSION_DEPTH / 2;
        let nested = format!("{}a{}", "(".repeat(depth), ")".repeat(depth));
        assert!(parse(&nested).is_ok());
    }

    #[test]
    fn long_location_paths_do_not_count_as_nesting() {
        // Paths are parsed iteratively, so length is not depth.
        let long = (0..500).map(|_| "a").collect::<Vec<_>>().join("/");
        assert!(parse(&long).is_ok());
    }

    #[test]
    fn a_long_chain_of_dynamic_calls_is_bounded_unlike_a_path() {
        // Unlike a path's steps, each chained call nests one `DynamicCall`
        // inside the last, and `evaluate` unwraps that recursively — so,
        // unlike `long_location_paths_do_not_count_as_nesting` above, this
        // one genuinely must count, or a long enough chain would risk a
        // stack overflow at evaluation time instead of a clean parse error.
        let chain = format!("a{}", "()".repeat(5000));
        let error = parse(&chain).unwrap_err();
        assert!(error.message.contains("nested deeper"), "{}", error.message);

        let shallow = format!("a{}", "()".repeat(MAX_RECURSION_DEPTH / 2));
        assert!(parse(&shallow).is_ok());
    }

    #[test]
    fn no_chain_of_any_repeating_binary_operator_overflows_the_stack() {
        // Found by fuzzing `fuzz_xpath`: a few hundred `|` in a row parsed
        // fine and then overflowed the stack in `evaluate`, which unwrapped
        // the resulting left-leaning `Expr::Binary` tree recursively — the same
        // risk `a_long_chain_of_dynamic_calls_is_bounded_unlike_a_path` above
        // guards for `(args)(args)…`. No chain is built that deep any more, so
        // none needs a bound: `or`, `and`, `|` and `||` become balanced trees, and
        // every other operator a single flat node. Fifty thousand operands of
        // each parse, and cloning, comparing and dropping the result take a
        // loop or a handful of levels.
        let operators = [
            ("a", "or"),
            ("a", "and"),
            ("a", "|"),
            ("'x'", "||"),
            ("a", "="),
            ("a", "!="),
            ("a", "<"),
            ("a", "<="),
            ("a", ">"),
            ("a", ">="),
            ("a", "+"),
            ("a", "-"),
            ("a", "*"),
            ("a", "div"),
            ("a", "mod"),
            ("a", "!"),
            ("a", "is"),
            ("a", "<<"),
            ("a", ">>"),
            ("a", "eq"),
            ("a", "ne"),
            ("a", "lt"),
            ("a", "le"),
            ("a", "gt"),
            ("a", "ge"),
        ];
        for (item, op) in operators {
            let expr = parse(&chain(item, op, 50_000)).expect(op);
            let copy = expr.clone();
            assert_eq!(expr, copy, "{op}");
            drop(copy);
            drop(expr);
        }
    }

    #[test]
    fn a_chain_is_binary_for_two_operands_and_flat_for_more() {
        assert!(matches!(
            parse("1 + 2").unwrap(),
            Expr::Binary(BinaryOp::Add, _, _)
        ));
        // The operators keep their order, one entry per operator.
        assert!(matches!(
            &parse("1 - 2 + 3 - 4").unwrap(),
            Expr::Chain(_, rest) if rest.iter().map(|(op, _)| *op).eq([
                BinaryOp::Subtract,
                BinaryOp::Add,
                BinaryOp::Subtract
            ])
        ));
        // A different precedence level is its own node inside the chain.
        assert!(matches!(
            &parse("1 + 2 * 3 * 4 + 5").unwrap(),
            Expr::Chain(_, rest) if matches!(&rest[0].1, Expr::Chain(_, inner) if inner.len() == 2)
        ));
    }

    #[test]
    fn a_flat_chain_costs_one_level_whatever_its_length() {
        let alone = most_nesting(|depth| nested("a", depth));
        for n in [2, 3, 33, 5000] {
            assert_eq!(
                most_nesting(|d| format!("{} {}", nested("a", d), " + a".repeat(n - 1))),
                alone - 1,
                "{n} operands"
            );
        }
    }

    #[test]
    fn associative_chains_are_still_balanced_trees_not_flat_chains() {
        assert!(matches!(
            parse("a or b or c").unwrap(),
            Expr::Binary(BinaryOp::Or, _, _)
        ));
    }

    #[test]
    fn parses_string_concatenation() {
        assert!(matches!(
            parse("'a' || 'b'").unwrap(),
            Expr::Binary(BinaryOp::Concat, _, _)
        ));
    }

    #[test]
    fn string_concat_binds_tighter_than_equality_but_looser_than_additive() {
        // `'a' || 'b' = 'ab'` must group as `('a' || 'b') = 'ab'` — `||`
        // binds inside `=`.
        let expr = parse("'a' || 'b' = 'ab'").unwrap();
        assert!(
            matches!(expr, Expr::Binary(BinaryOp::Equal, left, _) if matches!(*left, Expr::Binary(BinaryOp::Concat, _, _)))
        );

        // `1 || 2 + 3` must group as `1 || (2 + 3)` — additive binds inside
        // `||`.
        let expr = parse("1 || 2 + 3").unwrap();
        assert!(
            matches!(expr, Expr::Binary(BinaryOp::Concat, _, right) if matches!(*right, Expr::Binary(BinaryOp::Add, _, _)))
        );
    }

    #[test]
    fn parses_an_arrow_call_to_a_named_function() {
        // `$x => f(1)` is sugar for `f($x, 1)`.
        let expr = parse("$x => f(1)").unwrap();
        assert!(
            matches!(expr, Expr::Arrow(called) if matches!(*called, Expr::Function { ref name, ref args } if name == "f" && args.len() == 2 && matches!(args[0], Expr::Variable(_))))
        );
    }

    #[test]
    fn parses_an_arrow_call_to_a_dynamic_target() {
        for source in ["$x => $f(1)", "$x => (g#1)(1)"] {
            let expr = parse(source).unwrap();
            assert!(
                matches!(expr, Expr::Arrow(called) if matches!(*called, Expr::DynamicCall { .. })),
                "{source}"
            );
        }
    }

    #[test]
    fn arrow_calls_chain() {
        // `$x => f() => g()` is sugar for `g(f($x))`.
        let expr = parse("$x => f() => g()").unwrap();
        assert!(
            matches!(expr, Expr::Arrow(outer) if matches!(*outer, Expr::Function { ref name, ref args } if name == "g" && matches!(args[0], Expr::Arrow(_))))
        );
    }

    #[test]
    fn cast_as_binds_looser_than_arrow() {
        // `$x => f() cast as xs:string` must group as
        // `($x => f()) cast as xs:string`.
        let expr = parse("$x => f() cast as xs:string").unwrap();
        assert!(matches!(expr, Expr::TypeOp { value, .. } if matches!(*value, Expr::Arrow(_))));
    }

    #[test]
    fn a_long_chain_of_arrow_calls_is_bounded() {
        let chain = format!("a{}", " => f()".repeat(5000));
        let error = parse(&chain).unwrap_err();
        assert!(error.message.contains("nested deeper"), "{}", error.message);

        let shallow = format!("a{}", " => f()".repeat(MAX_RECURSION_DEPTH / 2));
        assert!(parse(&shallow).is_ok());
    }

    #[test]
    fn parses_the_simple_map_operator() {
        assert!(matches!(
            parse("a ! b").unwrap(),
            Expr::Binary(BinaryOp::SimpleMap, _, _)
        ));
    }

    #[test]
    fn simple_map_chains_left_associatively() {
        // `a ! b ! c` is `(a ! b) ! c`. Three operands are held as one flat
        // chain that evaluation folds from the left.
        let expr = parse("a ! b ! c").unwrap();
        assert!(matches!(
            &expr,
            Expr::Chain(_, rest) if rest.len() == 2
                && rest.iter().all(|(op, _)| *op == BinaryOp::SimpleMap)
        ));
        // Two operands are an ordinary binary operation.
        assert!(matches!(
            parse("a ! b").unwrap(),
            Expr::Binary(BinaryOp::SimpleMap, _, _)
        ));
    }

    #[test]
    fn simple_map_binds_tighter_than_union() {
        // `a ! b | c` must group as `(a ! b) | c` — real XPath 3.0's grammar
        // nests `UnionExpr` around `SimpleMapExpr`, not the other way round.
        let expr = parse("a ! b | c").unwrap();
        assert!(
            matches!(expr, Expr::Binary(BinaryOp::Union, left, _) if matches!(*left, Expr::Binary(BinaryOp::SimpleMap, _, _)))
        );
    }

    #[test]
    fn range_binds_looser_than_simple_map() {
        // `1 to 2 ! f()` must group as `1 to (2 ! f())` — `to` sits above
        // `!` in this grammar exactly as `RangeExpr` sits above
        // `SimpleMapExpr` in real XPath 3.0's.
        let expr = parse("1 to 2 ! f()").unwrap();
        assert!(
            matches!(expr, Expr::Range(_, right) if matches!(*right, Expr::Binary(BinaryOp::SimpleMap, _, _)))
        );
    }

    #[test]
    fn a_long_chain_of_simple_maps_is_not_bounded() {
        // `!` is the one operator whose right operand is evaluated with a
        // shifted context, but it folds from the left like the rest, so a
        // chain of any length is one flat node.
        let expr = parse(&chain("a", "!", 5000)).unwrap();
        assert!(matches!(&expr, Expr::Chain(_, rest) if rest.len() == 4999));
    }

    #[test]
    fn parses_a_let_expression() {
        let expr = parse("let $x := 1 return $x").unwrap();
        assert!(
            matches!(expr, Expr::Let { variable, value, body } if variable.to_string() == "x" && matches!(*value, Expr::Number(1.0, _)) && matches!(*body, Expr::Variable(_)))
        );
    }

    #[test]
    fn let_is_still_a_name_without_a_following_variable() {
        // Same disambiguation `for`/`some`/`every` already use: `let` is
        // only a keyword directly before `$`, so an element named `let`
        // parses as an ordinary step.
        let p = path("let");
        assert_eq!(p.steps[0].node_test, NodeTest::Name(NameTest::parse("let")));
    }

    #[test]
    fn a_let_expression_needs_colon_equal() {
        let error = parse("let $x 1 return $x").unwrap_err();
        assert!(error.message.contains(":="), "{}", error.message);
    }

    #[test]
    fn parses_an_eqname_step() {
        let p = path("Q{http://example.com/ns}local");
        assert_eq!(
            p.steps[0].node_test,
            NodeTest::Name(NameTest::eqname(
                "http://example.com/ns".to_string(),
                "local".to_string()
            ))
        );
    }

    #[test]
    fn parses_an_eqname_after_an_axis_and_on_an_attribute() {
        assert_eq!(
            path("child::Q{u}local").steps[0].node_test,
            NodeTest::Name(NameTest::eqname("u".to_string(), "local".to_string()))
        );
        let p = path("@Q{u}local");
        assert_eq!(p.steps[0].axis, Axis::Attribute);
        assert_eq!(
            p.steps[0].node_test,
            NodeTest::Name(NameTest::eqname("u".to_string(), "local".to_string()))
        );
    }

    #[test]
    fn parses_wildcard_and_kind_node_tests_and_rejects_unclosed_dot_predicate() {
        assert!(parse(".[1").is_err());
        assert!(parse("p:*").is_ok());
        assert!(parse("element(*)").is_ok());
        assert!(parse("document-node()").is_ok());
        assert!(parse("attribute(x)").is_ok());
        assert!(parse("a instance of attribute()").is_ok());
        assert!(parse("a instance of text()").is_ok());
        assert!(parse("a instance of comment()").is_ok());
        assert!(parse("string#99999999999999999999999").is_err());
    }
}
