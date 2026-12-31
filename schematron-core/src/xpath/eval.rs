//! The XPath 1.0 evaluator.
//!
//! Takes a parsed [`Expr`] and an [`EvalContext`] and produces a [`Value`].
//! The interesting parts are the axes, and the comparison rules, where XPath
//! 1.0's existential node-set semantics differ from what most readers expect
//! and are implemented literally rather than "fixed".

use super::ast::{
    Axis, BinaryOp, Expr, ItemType, NodeTest, Occurrence, PathExpr, PathStart, Quantifier,
    SequenceType, Step, TypeOp,
};
use super::context::EvalContext;
use std::cmp::Ordering;
use std::collections::HashSet;

use super::decimal::{self, Exact};
use super::functions;
use super::numeric;
use super::temporal::{
    add_decimal_seconds, add_months, Duration, DurationKind, Temporal, TemporalKind,
};
use super::types::integer_type_range;
use super::value::{flatten_into_sequence, format_number, FunctionItem, Item, NumericType, Value};
use super::version::XPathVersion;
use crate::xml::{Document, NodeId, NodeKind};

/// A failure during evaluation.
///
/// Evaluation errors are genuine faults — an unbound variable, a type error,
/// an unknown function — not "the test was false". Schematron treats them as
/// errors so that a broken schema cannot report a clean bill of health.
#[derive(Debug, Clone)]
pub struct EvalError {
    /// What went wrong.
    pub message: String,
}

impl EvalError {
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl std::fmt::Display for EvalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for EvalError {}

/// Evaluates an expression in a boolean context, including Schematron tests.
pub(crate) fn evaluate_boolean(expr: &Expr, context: &EvalContext<'_>) -> Result<bool, EvalError> {
    evaluate(expr, context)?
        .effective_boolean_value()
        .map_err(EvalError::new)
}

/// Evaluates an expression.
///
/// # Errors
///
/// Returns an [`EvalError`] for an unbound variable, a type error such as a
/// union of non-node-sets, or an unknown function.
///
/// # Examples
///
/// ```
/// use schematron_core::xml::Document;
/// use schematron_core::xpath::{evaluate, parse, EvalContext, Namespaces, Value, Variables};
///
/// let doc = Document::from_str("<a><b>1</b><b>2</b></a>").unwrap();
/// let expr = parse("count(b)").unwrap();
/// let vars = Variables::new();
/// let ns = Namespaces::new();
/// let context = EvalContext::new(&doc, doc.document_element().unwrap(), &vars, &ns);
/// assert_eq!(evaluate(&expr, &context).unwrap(), Value::Number(2.0, Default::default()));
/// ```
pub fn evaluate(expr: &Expr, context: &EvalContext<'_>) -> Result<Value, EvalError> {
    match expr {
        Expr::Literal(text) => Ok(Value::String(text.clone())),
        Expr::Number(value, numeric_type) => Ok(literal_number(*value, *numeric_type, context)),

        Expr::Variable(name) => {
            let key = name.to_string();
            context.variables.lookup(&key).cloned().ok_or_else(|| {
                let known: Vec<&str> = context.variables.names().collect();
                EvalError::new(format!(
                    "variable ${key} is not bound{}",
                    if known.is_empty() {
                        String::new()
                    } else {
                        format!("; bound here: {}", known.join(", "))
                    }
                ))
            })
        }

        Expr::Negate(inner) => negate(&evaluate(inner, context)?, context),

        Expr::Binary(op, left, right) => {
            let left = evaluate(left, context)?;
            apply_binary(*op, left, right, context)
        }

        Expr::Chain(first, rest) => evaluate_chain(first, rest, context),

        Expr::Function { name, args } => {
            let mut values = Vec::with_capacity(args.len());
            for arg in args {
                values.push(evaluate(arg, context)?);
            }
            functions::call(name, &values, context)
        }

        Expr::Path(path) => evaluate_path_or_context_item(path, context),

        Expr::TypeOp {
            op,
            value,
            sequence_type,
        } => {
            let value = evaluate(value, context)?;
            evaluate_type_op(*op, &value, sequence_type, context)
        }

        Expr::Sequence(members) => {
            let _bytes = ByteScope::enter();
            let mut values = Vec::with_capacity(members.len());
            for member in members {
                values.push(keep(evaluate(member, context)?)?);
            }
            bounded_sequence(values)
        }

        Expr::Range(from, to) => evaluate_range(from, to, context),

        Expr::For {
            variable,
            input,
            body,
        } => evaluate_for(variable, input, body, context),

        // No iteration, no budget: `value` is bound to `variable` once, as
        // a whole `Value`, not per-item the way `for`'s binding is — see
        // `Expr::Let`'s doc comment.
        Expr::Let {
            variable,
            value,
            body,
        } => {
            let _bytes = ByteScope::enter();
            let bound = evaluate(value, context)?;
            let mut scope = context.variables.clone();
            scope.bind(variable.to_string(), bound);
            let inner = EvalContext {
                variables: &scope,
                ..context.clone()
            };
            evaluate(body, &inner)
        }

        Expr::Quantified {
            quantifier,
            variable,
            input,
            test,
        } => evaluate_quantified(*quantifier, variable, input, test, context),

        Expr::If {
            condition,
            then_branch,
            else_branch,
        } => {
            // Only the taken branch is evaluated, so a conditional can guard
            // an expression that would fail on the other side.
            if evaluate_boolean(condition, context)? {
                evaluate(then_branch, context)
            } else {
                evaluate(else_branch, context)
            }
        }

        Expr::InlineFunction { params, body } => inline_function_value(params, body, context),
        Expr::NamedFunctionRef { name, arity } => Ok(named_function_value(name, *arity)),
        Expr::DynamicCall { function, args } => evaluate_dynamic_call(function, args, context),
        // Pure sugar — see the doc comment on `Expr::Arrow`. Whatever call
        // the parser built (`Expr::Function` or `Expr::DynamicCall`)
        // evaluates exactly as it would if written directly.
        Expr::Arrow(called) => evaluate(called, context),
    }
}

/// Builds the closure an [`Expr::InlineFunction`] evaluates to.
///
/// `body`'s `Arc` is cloned, not the tree it points to — see the field's
/// doc comment in `ast.rs`. `captured` is the lexical environment now, by
/// value, so the closure is good for as long as it is held, independent of
/// how long this evaluation lasts.
///
/// A closure that captures a closure is one level deeper, and dropping it
/// recurses once per level. This is the only place one is built, so the check
/// here bounds every later walk, including the drop. The call depth limit
/// cannot: a fold builds such a chain without calling any of it.
fn inline_function_value(
    params: &[String],
    body: &std::sync::Arc<Expr>,
    context: &EvalContext<'_>,
) -> Result<Value, EvalError> {
    if context.variables.closure_depth() >= MAX_CLOSURE_DEPTH {
        return Err(EvalError::new(format!(
            "inline functions capture one another more than {MAX_CLOSURE_DEPTH} levels deep"
        )));
    }
    Ok(Value::Sequence(vec![Item::Function(
        FunctionItem::Inline {
            params: params.to_vec(),
            body: body.clone(),
            captured: context.variables.clone(),
        },
    )]))
}

/// Builds the reference an [`Expr::NamedFunctionRef`] evaluates to.
fn named_function_value(name: &str, arity: usize) -> Value {
    Value::Sequence(vec![Item::Function(FunctionItem::Named {
        name: name.to_string(),
        arity,
    })])
}

/// Evaluates an [`Expr::DynamicCall`]: the target to a function item, each
/// argument, and then the call itself.
fn evaluate_dynamic_call(
    function: &Expr,
    args: &[Expr],
    context: &EvalContext<'_>,
) -> Result<Value, EvalError> {
    let function_value = evaluate(function, context)?;
    let item = single_function_item(&function_value)?;
    let mut values = Vec::with_capacity(args.len());
    for arg in args {
        values.push(evaluate(arg, context)?);
    }
    call_function_item(item, values, context)
}

/// Extracts the one function item a dynamic call's target must evaluate to.
///
/// Anything else — zero items, more than one, or an item that is not a
/// function — is an error naming what was found instead, the same
/// discipline [`compare_items`] applies to a mismatched comparison operand.
fn single_function_item(value: &Value) -> Result<&FunctionItem, EvalError> {
    match value.as_sequence() {
        Some([Item::Function(function)]) => Ok(function),
        Some([other]) => Err(EvalError::new(format!(
            "a dynamic call's target must be a function item, not a {}",
            other.type_name()
        ))),
        Some(items) => Err(EvalError::new(format!(
            "a dynamic call's target must be exactly one function item, but there \
             are {}",
            items.len()
        ))),
        None => Err(EvalError::new(format!(
            "a dynamic call's target must be a function item, not a {}",
            value.type_name()
        ))),
    }
}

/// Invokes a function item with already-evaluated arguments.
///
/// A [`FunctionItem::Named`] dispatches through the ordinary built-in
/// function table — the reference does not close over anything, so there is
/// nothing to restore afterward. A [`FunctionItem::Inline`] evaluates its
/// body against the environment it captured when written, extended with the
/// arguments bound to its parameters — lexical scoping, not the dynamic
/// scoping every other construct in this engine uses, because a closure
/// that saw its *caller's* variables would not be a closure.
///
/// Every field of `context` other than `variables` — the document, the
/// current node, the clock, the version — comes from the *caller's*
/// context, not from wherever the function item was written. XPath has no
/// notion of a function item outliving the run that created it, so this is
/// never observable: only `variables` is genuinely lexical here.
pub(crate) fn call_function_item(
    function: &FunctionItem,
    args: Vec<Value>,
    context: &EvalContext<'_>,
) -> Result<Value, EvalError> {
    if args.len() != function.arity() {
        return Err(EvalError::new(format!(
            "a function item declared with {} parameter(s) was called with {}",
            function.arity(),
            args.len()
        )));
    }
    match function {
        FunctionItem::Named { name, .. } => functions::call(name, &args, context),
        FunctionItem::Inline {
            params,
            body,
            captured,
        } => {
            let _call_depth = CallDepthGuard::enter()?;
            let _scope = SequenceScope::enter()?;
            spend(1)?;
            let mut scope = captured.clone();
            for (param, value) in params.iter().zip(args) {
                scope.bind(param.clone(), value);
            }
            let inner = EvalContext {
                variables: &scope,
                ..context.clone()
            };
            evaluate(body, &inner)
        }
    }
}

/// `for-each($sequence, $action)`: applies `action` to each item and
/// concatenates the results.
///
/// A multiplying construct exactly like `for`, so it shares the same
/// budget: `action` runs once per item, and if `action` itself contains a
/// nested `for-each`, a range, or a `for`, the product is what the shared
/// budget bounds — see [`SequenceScope`]. Kept in `eval.rs` rather than
/// `functions.rs`, where the rest of the XPath 2.0/3.0 function library
/// lives, because it needs that machinery directly.
pub(crate) fn for_each(
    items: Vec<Item>,
    action: &FunctionItem,
    context: &EvalContext<'_>,
) -> Result<Value, EvalError> {
    let _scope = SequenceScope::enter()?;
    spend_len(items.len())?;
    let _bytes = ByteScope::enter();
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let result = call_function_item(action, vec![item_to_value(item)], context)?;
        out.push(keep(result)?);
    }
    bounded_sequence(out)
}

/// `filter($sequence, $predicate)`: keeps the items for which `predicate`'s
/// effective boolean value holds, in order.
///
/// A multiplying construct exactly like `for-each`, so it shares the same
/// budget — see [`SequenceScope`] and `for_each`'s doc comment, which this
/// mirrors.
pub(crate) fn filter(
    items: Vec<Item>,
    predicate: &FunctionItem,
    context: &EvalContext<'_>,
) -> Result<Value, EvalError> {
    let _scope = SequenceScope::enter()?;
    spend_len(items.len())?;
    let mut kept = Vec::new();
    for item in items {
        let holds = call_function_item(predicate, vec![item_to_value(item.clone())], context)?
            .effective_boolean_value()
            .map_err(EvalError::new)?;
        if holds {
            kept.push(item);
        }
    }
    bounded_items(kept)
}

/// One step of a fold. Only the accumulator outlives it, so temporary
/// strings built inside `f` do not accumulate across iterations, while the
/// returned accumulator itself still counts against the fold's entry byte count.
fn fold_step(
    f: &FunctionItem,
    args: Vec<Value>,
    context: &EvalContext<'_>,
    entry_bytes: usize,
) -> Result<Value, EvalError> {
    SEQUENCE_BYTES.with(|bytes| bytes.set(entry_bytes));
    let result = call_function_item(f, args, context)?;
    SEQUENCE_BYTES.with(|bytes| bytes.set(entry_bytes));
    keep(result)
}

/// `fold-left($sequence, $zero, $f)`: combines the sequence from the left,
/// `f(f(f(zero, i1), i2), i3)…` — `$zero` need not be a single item, so it
/// is threaded through as a whole [`Value`] rather than an [`Item`].
///
/// Shares [`SequenceScope`]'s budget the same way `for_each` does.
pub(crate) fn fold_left(
    items: Vec<Item>,
    zero: Value,
    f: &FunctionItem,
    context: &EvalContext<'_>,
) -> Result<Value, EvalError> {
    let _scope = SequenceScope::enter()?;
    spend_len(items.len())?;
    let _bytes = ByteScope::enter();
    let entry_bytes = SEQUENCE_BYTES.with(std::cell::Cell::get);
    // The zero value was counted when its argument was evaluated.
    let mut accumulator = zero;
    for item in items {
        accumulator = fold_step(
            f,
            vec![accumulator, item_to_value(item)],
            context,
            entry_bytes,
        )?;
    }
    Ok(accumulator)
}

/// `fold-right($sequence, $zero, $f)`: combines the sequence from the
/// right, `f(i1, f(i2, f(i3, zero)))` — the mirror image of `fold_left`,
/// including which argument is the running accumulator.
///
/// Shares [`SequenceScope`]'s budget the same way `for_each` does.
pub(crate) fn fold_right(
    items: Vec<Item>,
    zero: Value,
    f: &FunctionItem,
    context: &EvalContext<'_>,
) -> Result<Value, EvalError> {
    let _scope = SequenceScope::enter()?;
    spend_len(items.len())?;
    let _bytes = ByteScope::enter();
    let entry_bytes = SEQUENCE_BYTES.with(std::cell::Cell::get);
    let mut accumulator = zero;
    for item in items.into_iter().rev() {
        accumulator = fold_step(
            f,
            vec![item_to_value(item), accumulator],
            context,
            entry_bytes,
        )?;
    }
    Ok(accumulator)
}

/// `for-each-pair($sequence1, $sequence2, $f)`: applies `f` to
/// corresponding items of both sequences and concatenates the results,
/// stopping at the shorter sequence — F&O does not treat the length
/// mismatch as an error.
///
/// Shares [`SequenceScope`]'s budget the same way `for_each` does, charged
/// by the number of pairs actually formed, not by either input's own
/// length.
pub(crate) fn for_each_pair(
    a: Vec<Item>,
    b: Vec<Item>,
    f: &FunctionItem,
    context: &EvalContext<'_>,
) -> Result<Value, EvalError> {
    let _scope = SequenceScope::enter()?;
    let pairs = a.len().min(b.len());
    spend_len(pairs)?;
    let _bytes = ByteScope::enter();
    let mut out = Vec::with_capacity(pairs);
    for (x, y) in a.into_iter().zip(b) {
        let result = call_function_item(f, vec![item_to_value(x), item_to_value(y)], context)?;
        out.push(keep(result)?);
    }
    bounded_sequence(out)
}

/// `E1 ! E2` — XPath 3.0's simple map operator: evaluates `E2` once for
/// each item of `E1`, with that item as the context item, and concatenates
/// the results.
///
/// A multiplying construct exactly like `for-each`, so it shares the same
/// budget — see [`SequenceScope`]. Per XPath 3.0 section 3.14, each item's
/// position in `E1`'s result is the context *position* and that result's
/// length is the context *size*, so `(10, 20, 30) ! position()` is
/// `(1, 2, 3)`.
///
/// The interesting part is what "the context item" means for `.` when the
/// item isn't a node. A node moves `context.node` exactly the way `for`'s
/// per-iteration binding would if `for` rebound the context item instead
/// of a variable — ordinary, and every axis and predicate already knows
/// how to read it. An atomic value or a function item has no node to
/// become, so it goes into [`EvalContext::context_item`] instead, which
/// only the `Expr::Path` arm of `evaluate` reads, and only to resolve a
/// bare `.` — a step needing a real axis (`child::x`, `@a`, even `..`) is
/// a dynamic error there, precisely because there is no node to walk from,
/// the same way it would be in real XPath 3.0.
fn evaluate_simple_map(
    left: Value,
    right: &Expr,
    context: &EvalContext<'_>,
) -> Result<Value, EvalError> {
    let _scope = SequenceScope::enter()?;
    let items = left.into_items();
    spend_len(items.len())?;
    let size = items.len();
    let _bytes = ByteScope::enter();
    let mut out = Vec::with_capacity(size);
    // XPath 3.0 section 3.14: each item provides an inner focus, with its
    // position in the sequence as the context position and the sequence's
    // length as the context size.
    for (position, item) in (1..).zip(items) {
        let inner = match item {
            Item::Node(node) => context.focus(node, position, size),
            other => EvalContext {
                context_item: Some(other),
                position,
                size,
                ..context.clone()
            },
        };
        out.push(keep(evaluate(right, &inner)?)?);
    }
    bounded_sequence(out)
}

/// `E1/E2` where `E2` is not an axis step: evaluates `E2` once for each node of
/// `E1`, in sequence order, with that node as the context item.
///
/// XPath 2.0 section 3.2: the results are all nodes, and then come in document
/// order without duplicates, or all atomic values, and then stay in the order
/// they were made.
fn evaluate_path_step(
    left: Value,
    right: &Expr,
    context: &EvalContext<'_>,
) -> Result<Value, EvalError> {
    let nodes = into_node_set(left).map_err(|type_name| {
        EvalError::new(format!(
            "XPTY0019: a path can only continue from nodes, but the left side of `/` has a \
             {type_name}"
        ))
    })?;
    let nodes = nodes.into_iter().map(Item::Node).collect();
    let results = evaluate_simple_map(Value::Sequence(nodes), right, context)?.into_items();
    let is_node = |item: &Item| matches!(item, Item::Node(_));
    if results.iter().all(is_node) {
        return into_node_set(Value::Sequence(results))
            .map(|nodes| Value::NodeSet(sort_and_deduplicate(nodes, context.document)))
            .map_err(EvalError::new);
    }
    if results.iter().any(is_node) {
        return Err(EvalError::new(
            "XPTY0018: the last step of a path gave both nodes and other values",
        ));
    }
    Ok(Value::Sequence(results))
}

/// A chain is a left fold: `a + b - c` is `(a + b) - c`, evaluated in a loop
/// rather than by recursing through a tree as deep as it is long.
fn evaluate_chain(
    first: &Expr,
    rest: &[(BinaryOp, Expr)],
    context: &EvalContext<'_>,
) -> Result<Value, EvalError> {
    let mut value = evaluate(first, context)?;
    for (op, operand) in rest {
        value = apply_binary(*op, value, operand, context)?;
    }
    Ok(value)
}

// Keeping the exhaustive operator classification and evaluation together
// makes a newly added `BinaryOp` fail compilation instead of silently taking
// the wrong eager or short-circuit path.
#[allow(clippy::too_many_lines)]
fn apply_binary(
    op: BinaryOp,
    left: Value,
    right: &Expr,
    context: &EvalContext<'_>,
) -> Result<Value, EvalError> {
    enum Eager {
        Nodes(BinaryOp),
        NodeComparison(BinaryOp),
        Concat,
        ValueComparison(BinaryOp),
        Equality(BinaryOp),
        Relational(BinaryOp),
        Arithmetic(BinaryOp),
    }

    // `and` and `or` short-circuit, which matters when the right operand
    // would raise an error on nodes the left operand has already ruled out.
    let eager = match op {
        BinaryOp::And => {
            return Ok(Value::Boolean(
                left.effective_boolean_value().map_err(EvalError::new)?
                    && evaluate_boolean(right, context)?,
            ));
        }
        BinaryOp::Or => {
            return Ok(Value::Boolean(
                left.effective_boolean_value().map_err(EvalError::new)?
                    || evaluate_boolean(right, context)?,
            ));
        }
        // `!` evaluates `right` once per item of `left`, each with its own
        // shifted context, rather than evaluating both sides once against
        // the shared one — genuinely different from every operator below,
        // not just short-circuited the way `and`/`or` are.
        BinaryOp::SimpleMap => return evaluate_simple_map(left, right, context),
        BinaryOp::PathStep => return evaluate_path_step(left, right, context),
        BinaryOp::Union | BinaryOp::Intersect | BinaryOp::Except => Eager::Nodes(op),
        BinaryOp::NodeIs | BinaryOp::NodeBefore | BinaryOp::NodeAfter => Eager::NodeComparison(op),
        BinaryOp::Concat => Eager::Concat,
        BinaryOp::ValueEqual
        | BinaryOp::ValueNotEqual
        | BinaryOp::ValueLess
        | BinaryOp::ValueLessEqual
        | BinaryOp::ValueGreater
        | BinaryOp::ValueGreaterEqual => Eager::ValueComparison(op),
        BinaryOp::Equal | BinaryOp::NotEqual => Eager::Equality(op),
        BinaryOp::Less | BinaryOp::LessEqual | BinaryOp::Greater | BinaryOp::GreaterEqual => {
            Eager::Relational(op)
        }
        BinaryOp::Add
        | BinaryOp::Subtract
        | BinaryOp::Multiply
        | BinaryOp::Divide
        | BinaryOp::Modulo
        | BinaryOp::IntegerDivide => Eager::Arithmetic(op),
    };

    let right = evaluate(right, context)?;
    let document = context.document;

    match eager {
        Eager::Nodes(op) => combine_nodes(op, left, right, document),

        Eager::NodeComparison(op) => compare_by_node(op, &left, &right, document),

        Eager::Concat => evaluate_concat(BinaryOp::Concat, &left, &right, document),

        Eager::ValueComparison(op) => {
            compare_by_value(op, &left, &right, document, context.implicit_timezone)
        }

        Eager::Equality(op) => {
            reject_function_item(op.as_str(), &left, &right)?;
            let want_equal = op == BinaryOp::Equal;
            // XPath 2.0: a comparison involving a date compares instants, not
            // strings, so an offset is honoured and an untyped operand is
            // cast. Unreachable under XPath 1.0, which has no temporal type.
            if has_temporal(&left) || has_temporal(&right) {
                return compare_temporals(op, &left, &right, context);
            }
            if has_duration(&left) || has_duration(&right) {
                return compare_durations(op, &left, &right, document);
            }
            if context.version.is_v2() && needs_boolean_cast(&left, &right) {
                return compare_with_boolean(op, &left, &right, document);
            }
            if let Some(ordering) = decimal::compare(&left, &right) {
                return Ok(Value::Boolean((ordering == Ordering::Equal) == want_equal));
            }
            Ok(Value::Boolean(compare_equality(
                &left,
                &right,
                document,
                context.version,
                want_equal,
            )))
        }

        Eager::Relational(op) => {
            reject_function_item(op.as_str(), &left, &right)?;
            if has_temporal(&left) || has_temporal(&right) {
                return compare_temporals(op, &left, &right, context);
            }
            if has_duration(&left) || has_duration(&right) {
                return compare_durations(op, &left, &right, document);
            }
            if context.version.is_v2() && needs_boolean_cast(&left, &right) {
                return compare_with_boolean(op, &left, &right, document);
            }
            if let Some(ordering) = decimal::compare(&left, &right) {
                return Ok(Value::Boolean(ordering_satisfies(op, ordering)));
            }
            Ok(Value::Boolean(compare_relational(
                op,
                &left,
                &right,
                document,
                context.version,
            )))
        }

        // XPath 2.0 section 3.4: an empty operand makes the result empty. In
        // XPath 1.0 an empty node-set is `NaN`, below.
        Eager::Arithmetic(op)
            if context.version.is_v2() && (value_is_empty(&left) || value_is_empty(&right)) =>
        {
            reject_function_item(op.as_str(), &left, &right)?;
            Ok(Value::Sequence(Vec::new()))
        }

        Eager::Arithmetic(op)
            if matches!(op, BinaryOp::Add | BinaryOp::Subtract)
                && (lone_temporal(&left).is_some()
                    || lone_temporal(&right).is_some()
                    || lone_duration(&left).is_some()
                    || lone_duration(&right).is_some()) =>
        {
            temporal_arithmetic(op, &left, &right, context.implicit_timezone)
        }

        Eager::Arithmetic(op)
            if matches!(op, BinaryOp::Multiply | BinaryOp::Divide)
                && (lone_duration(&left).is_some() || lone_duration(&right).is_some()) =>
        {
            scale_duration(op, &left, &right, document, context.version)
        }

        Eager::Arithmetic(op) => {
            reject_function_item(op.as_str(), &left, &right)?;
            require_numeric(op.as_str(), &left)?;
            require_numeric(op.as_str(), &right)?;
            // Two exact operands stay exact, with XPath 2.0's promotion.
            if let (Some(a), Some(b)) = (Exact::of_value(&left), Exact::of_value(&right)) {
                return decimal::arithmetic(op, a, b).map(Exact::into_value);
            }
            let a = left.to_number_in(document, context.version);
            let b = right.to_number_in(document, context.version);
            if op == BinaryOp::IntegerDivide {
                return integer_quotient(a, b);
            }
            Ok(Value::Number(
                numeric::arithmetic(op, a, b),
                // Any non-exact operand promotes the result to `xs:double`.
                // See "Exact decimal arithmetic" in `spec/xpath2/`.
                NumericType::Double,
            ))
        }
    }
}

/// `|`, `intersect` and `except`: the nodes in either operand, in both, or only
/// in the left one, in document order.
fn combine_nodes(
    op: BinaryOp,
    left: Value,
    right: Value,
    document: &Document,
) -> Result<Value, EvalError> {
    let (mut nodes, others) = match (into_node_set(left), into_node_set(right)) {
        (Ok(nodes), Ok(others)) => (nodes, others),
        (left_result, right_result) => {
            let left_type = left_result.err().unwrap_or("node-set");
            let right_type = right_result.err().unwrap_or("node-set");
            return Err(EvalError::new(format!(
                "the operator {} requires two node-sets, but was given a \
                 {left_type} and a {right_type}",
                op.as_str()
            )));
        }
    };
    if op == BinaryOp::Union {
        nodes.extend(others);
    } else {
        let others: std::collections::HashSet<NodeId> = others.into_iter().collect();
        nodes.retain(|node| others.contains(node) == (op == BinaryOp::Intersect));
    }
    Ok(Value::NodeSet(sort_and_deduplicate(nodes, document)))
}

/// `idiv` when an operand is not exact: the quotient without its fraction, as
/// an `xs:integer`.
fn integer_quotient(a: f64, b: f64) -> Result<Value, EvalError> {
    if b == 0.0 {
        return Err(EvalError::new(format!(
            "FOAR0001: {} idiv 0 divides by zero",
            format_number(a)
        )));
    }
    rust_decimal::Decimal::try_from((a / b).trunc())
        .map(|value| {
            Exact {
                value: value.normalize(),
                integer: true,
            }
            .into_value()
        })
        .map_err(|_| {
            EvalError::new(format!(
                "FOAR0002: {} idiv {} has no xs:integer result",
                format_number(a),
                format_number(b)
            ))
        })
}

/// `||`, split out to keep `apply_binary` under the line-count lint.
///
/// Atomizes both operands to their string value — the same conversion
/// `concat()` applies to each of its arguments — and rejects a function
/// item explicitly rather than silently stringifying it to nothing, same
/// as every other operator that atomizes.
fn evaluate_concat(
    op: BinaryOp,
    left: &Value,
    right: &Value,
    document: &Document,
) -> Result<Value, EvalError> {
    reject_function_item(op.as_str(), left, right)?;
    let a = left.to_xpath_string_in(document, XPathVersion::V3);
    let b = right.to_xpath_string_in(document, XPathVersion::V3);
    check_string_len(a.len().saturating_add(b.len()))?;
    Ok(Value::String(a + &b))
}

/// Rejects a date, a time or a duration where only a number has a meaning.
///
/// Each converts to `NaN`, which would make a test quietly false.
pub(super) fn require_numeric(operation: &str, value: &Value) -> Result<(), EvalError> {
    match value.as_sequence() {
        Some([item @ (Item::Temporal(_) | Item::Duration(_))]) => Err(EvalError::new(format!(
            "XPTY0004: `{operation}` takes a number, but was given an {}",
            item.type_name()
        ))),
        _ => Ok(()),
    }
}

/// Rejects a function item as either operand of a general comparison.
///
/// `=`, `!=`, `<`, `<=`, `>`, `>=` all atomize their operands, and `eq` and
/// its family already get this for free from [`compare_items`]'s exhaustive
/// match — a function item simply matches no arm, and the catch-all names
/// both types. General comparison's own path (`compare_equality`,
/// `compare_relational`) returns a plain `bool` with no error path of its
/// own, so it needs the check made explicit here instead.
fn reject_function_item(op: &str, left: &Value, right: &Value) -> Result<(), EvalError> {
    if left.contains_function_item() || right.contains_function_item() {
        return Err(EvalError::new(format!(
            "`{op}` cannot compare a function item; it has no value to compare"
        )));
    }
    Ok(())
}

/// A general comparison under XPath 2.0 or later where a side holds a boolean.
///
/// XPath 2.0 section 3.5.2 casts an untyped operand to `xs:boolean`, so
/// `@approved = true()` reads the attribute. XPath 1.0 asks only whether the
/// node exists, which [`compare_equality`] and [`compare_relational`] keep.
///
/// A string is cast too, although 2.0 calls that a type error: this crate does
/// not tell an atomized node from a string, and both must give the node's
/// answer. A value that is not a boolean is an error, never a quiet false.
fn compare_with_boolean(
    op: BinaryOp,
    left: &Value,
    right: &Value,
    document: &Document,
) -> Result<Value, EvalError> {
    let cast = |item: &Item| match cast_item(item, "xs:boolean", document) {
        Ok(cast) => Ok(cast == Item::Boolean(true)),
        Err(why) => Err(EvalError::new(format!("`{}`: {why}", op.as_str()))),
    };
    // Only XPath 2.0 and later cast here, and they read numbers alike.
    let version = XPathVersion::V2;
    let right = right.clone().into_items();
    for a in left.clone().into_items() {
        for b in &right {
            let holds = if matches!(a, Item::Boolean(_)) || matches!(b, Item::Boolean(_)) {
                let ordering = cast(&a)?.cmp(&cast(b)?);
                match op {
                    BinaryOp::Equal => ordering == Ordering::Equal,
                    BinaryOp::NotEqual => ordering != Ordering::Equal,
                    _ => ordering_satisfies(op, ordering),
                }
            } else {
                match op {
                    BinaryOp::Equal => general_items_equal(&a, b, document, version),
                    BinaryOp::NotEqual => !general_items_equal(&a, b, document, version),
                    _ => general_items_relational(op, &a, b, document, version),
                }
            };
            if holds {
                return Ok(Value::Boolean(true));
            }
        }
    }
    Ok(Value::Boolean(false))
}

/// Whether [`compare_with_boolean`] applies. Two lone booleans need no cast, and
/// compare the same way in every version, so they keep the shorter path.
fn needs_boolean_cast(left: &Value, right: &Value) -> bool {
    let has_boolean = |value: &Value| match value {
        Value::Boolean(_) => true,
        Value::Sequence(items) => items.iter().any(|item| matches!(item, Item::Boolean(_))),
        _ => false,
    };
    !matches!((left, right), (Value::Boolean(_), Value::Boolean(_)))
        && (has_boolean(left) || has_boolean(right))
}

/// `=` and `!=`, with XPath 1.0's existential node-set semantics.
///
/// When either side is a node-set, the comparison is true if *any* node
/// satisfies it. That is why `a != b` is not `not(a = b)` for node-sets: both
/// can be true at once when `a` has two different values.
fn compare_equality(
    left: &Value,
    right: &Value,
    document: &Document,
    version: XPathVersion,
    want_equal: bool,
) -> bool {
    let test = |a: &str, b: &str| (a == b) == want_equal;

    match (left, right) {
        // XPath 2.0: a general comparison involving a sequence is
        // existential over its atomized items, comparing numeric pairs
        // numerically (preserving NaN != NaN and exact decimals) instead of
        // collapsing everything to strings.
        (Value::Sequence(_), _) | (_, Value::Sequence(_)) => {
            let a = left.clone().into_items();
            let b = right.clone().into_items();
            // Without a number, two items compare as strings.
            if !a
                .iter()
                .chain(&b)
                .any(|item| matches!(item, Item::Number(..)))
            {
                return any_strings_compare(
                    a.iter().map(|item| item.to_xpath_string(document)),
                    b.iter().map(|item| item.to_xpath_string(document)),
                    want_equal,
                );
            }
            a.iter().any(|x| {
                b.iter()
                    .any(|y| general_items_equal(x, y, document, version) == want_equal)
            })
        }

        (Value::NodeSet(a), Value::NodeSet(b)) => any_strings_compare(
            a.iter().map(|&node| document.string_value(node)),
            b.iter().map(|&node| document.string_value(node)),
            want_equal,
        ),

        (Value::NodeSet(nodes), Value::Boolean(b)) | (Value::Boolean(b), Value::NodeSet(nodes)) => {
            // Comparing a node-set to a boolean converts the node-set to a
            // boolean first — that is, to whether it is non-empty — and does
            // not look at the nodes' values at all.
            (nodes.is_empty() != *b) == want_equal
        }
        (Value::NodeSet(nodes), Value::Number(n, _))
        | (Value::Number(n, _), Value::NodeSet(nodes)) => nodes.iter().any(|&node| {
            let value = version.number(&document.string_value(node));
            // NaN is never equal to anything, so `!=` against a
            // non-numeric string is true, and `=` is false.
            (value == *n) == want_equal
        }),
        (Value::NodeSet(nodes), Value::String(s)) | (Value::String(s), Value::NodeSet(nodes)) => {
            nodes
                .iter()
                .any(|&node| test(&document.string_value(node), s))
        }

        // Neither side is a node-set: boolean wins, then number, then string.
        (a, b) => {
            if matches!(a, Value::Boolean(_)) || matches!(b, Value::Boolean(_)) {
                (a.to_boolean() == b.to_boolean()) == want_equal
            } else if matches!(a, Value::Number(_, _)) || matches!(b, Value::Number(_, _)) {
                (a.to_number_in(document, version) == b.to_number_in(document, version))
                    == want_equal
            } else {
                test(&a.to_xpath_string(document), &b.to_xpath_string(document))
            }
        }
    }
}

/// Whether some string of `left` and some string of `right` are equal, or with
/// `want_equal` false, differ. Linear: trying every pair is not.
fn any_strings_compare(
    left: impl Iterator<Item = String>,
    right: impl Iterator<Item = String>,
    want_equal: bool,
) -> bool {
    let (mut left, mut right) = (left, right);
    let Some(first) = right.next() else {
        return false;
    };
    let mut others: HashSet<String> = right.collect();
    if others.is_empty() {
        return left.any(|text| (text == first) == want_equal);
    }
    if want_equal {
        others.insert(first);
        return left.any(|text| others.contains(&text));
    }
    // Two different strings on the right cannot both equal one on the left.
    others.remove(&first);
    left.any(|text| !others.is_empty() || text != first)
}

/// `<`, `<=`, `>`, `>=`.
///
/// XPath 1.0 always compares as numbers. XPath 2.0 compares two texts as text, by
/// code point, so `@start <= @end` puts ISO dates in order.
fn compare_relational(
    op: BinaryOp,
    left: &Value,
    right: &Value,
    document: &Document,
    version: XPathVersion,
) -> bool {
    let compare = |a: f64, b: f64| match op {
        BinaryOp::Less => a < b,
        BinaryOp::LessEqual => a <= b,
        BinaryOp::Greater => a > b,
        BinaryOp::GreaterEqual => a >= b,
        _ => unreachable!("caller limits the operators"),
    };

    // XPath 1.0 section 3.4: when one side is a node-set and the other a
    // boolean, the node-set is converted with `boolean()` — that is, to
    // whether it is non-empty — and the two booleans are then compared as
    // numbers. It is *not* existential over the nodes, and the difference
    // shows when the node-set is empty: `z >= false()` is `0 >= 0`, true,
    // whereas an existential walk over no nodes yields false.
    let as_boolean = |value: &Value, other: &Value| -> Option<Value> {
        match (value, other) {
            (Value::NodeSet(nodes), Value::Boolean(_)) => Some(Value::Boolean(!nodes.is_empty())),
            _ => None,
        }
    };
    let converted_left = as_boolean(left, right);
    let converted_right = as_boolean(right, left);
    let left = converted_left.as_ref().unwrap_or(left);
    let right = converted_right.as_ref().unwrap_or(right);

    if version.is_v2() && is_text(left) && is_text(right) {
        // Only the most favourable pair can improve the result. Keep a single
        // endpoint per side, including for atomized sequences from data().
        let less = matches!(op, BinaryOp::Less | BinaryOp::LessEqual);
        let endpoint = |value: &Value, least: bool| {
            let choose = |a: String, b: String| if least { a.min(b) } else { a.max(b) };
            match value {
                Value::NodeSet(nodes) => nodes
                    .iter()
                    .map(|&n| document.string_value(n))
                    .reduce(choose),
                Value::Sequence(items) => items
                    .iter()
                    .map(|item| item.to_xpath_string(document))
                    .reduce(choose),
                other => Some(other.to_xpath_string(document)),
            }
        };
        return match (endpoint(left, less), endpoint(right, !less)) {
            (Some(a), Some(b)) => ordering_satisfies(op, a.cmp(&b)),
            _ => false,
        };
    }

    if matches!(left, Value::Sequence(_)) || matches!(right, Value::Sequence(_)) {
        let left_items = left.clone().into_items();
        let right_items = right.clone().into_items();
        return left_items.iter().any(|a| {
            right_items
                .iter()
                .any(|b| general_items_relational(op, a, b, document, version))
        });
    }

    // The least and the greatest number of a side, or NaN if it has none:
    // `min` and `max` pass over a NaN, which satisfies no comparison.
    let range = |value: &Value| -> (f64, f64) {
        let widen = |(least, greatest): (f64, f64), n: f64| (least.min(n), greatest.max(n));
        match value {
            Value::NodeSet(nodes) => nodes
                .iter()
                .map(|&n| version.number(&document.string_value(n)))
                .fold((f64::NAN, f64::NAN), widen),
            other => {
                let number = other.to_number_in(document, version);
                (number, number)
            }
        }
    };

    let (left_least, left_greatest) = range(left);
    let (right_least, right_greatest) = range(right);
    // Existential again: some pair satisfies the comparison exactly when the
    // most favourable pair does, so there is no need to try the others.
    match op {
        BinaryOp::Less | BinaryOp::LessEqual => compare(left_least, right_greatest),
        _ => compare(left_greatest, right_least),
    }
}

/// Whether a value is text: a string, or nodes, whose values are untyped.
fn is_text(value: &Value) -> bool {
    match value {
        Value::Sequence(items) => items
            .iter()
            .all(|item| matches!(item, Item::String(_) | Item::Node(_))),
        _ => matches!(value, Value::NodeSet(_) | Value::String(_)),
    }
}

/// `for $v in E return E`: evaluates the body once per item and concatenates.
fn evaluate_for(
    variable: &super::ast::NameTest,
    input: &Expr,
    body: &Expr,
    context: &EvalContext<'_>,
) -> Result<Value, EvalError> {
    let _scope = SequenceScope::enter()?;
    let items = evaluate(input, context)?.into_items();
    spend_len(items.len())?;
    let _bytes = ByteScope::enter();
    let mut out = Vec::with_capacity(items.len());

    // One clone of the enclosing scope for the whole loop; the binding is
    // replaced per iteration rather than the scope being rebuilt each time.
    let mut scope = context.variables.clone();
    let mark = scope.mark();
    let name = variable.to_string();

    for item in items {
        scope.truncate(mark);
        scope.bind(name.clone(), item_to_value(item));
        let inner = EvalContext {
            variables: &scope,
            ..context.clone()
        };
        out.push(keep(evaluate(body, &inner)?)?);
    }
    bounded_sequence(out)
}

/// `some`/`every $v in E satisfies E`.
fn evaluate_quantified(
    quantifier: Quantifier,
    variable: &super::ast::NameTest,
    input: &Expr,
    test: &Expr,
    context: &EvalContext<'_>,
) -> Result<Value, EvalError> {
    // `some`/`every` do not accumulate a sequence, but they iterate one, and
    // nesting them multiplies the iterations exactly as `for` does.
    let _scope = SequenceScope::enter()?;
    let items = evaluate(input, context)?.into_items();
    spend_len(items.len())?;
    let mut scope = context.variables.clone();
    let mark = scope.mark();
    let name = variable.to_string();

    for item in items {
        scope.truncate(mark);
        scope.bind(name.clone(), item_to_value(item));
        let inner = EvalContext {
            variables: &scope,
            ..context.clone()
        };
        let holds = evaluate_boolean(test, &inner)?;
        // Both quantifiers short-circuit on the first decisive item.
        match quantifier {
            Quantifier::Some if holds => return Ok(Value::Boolean(true)),
            Quantifier::Every if !holds => return Ok(Value::Boolean(false)),
            _ => {}
        }
    }
    // `every` over an empty sequence is true, `some` is false.
    Ok(Value::Boolean(matches!(quantifier, Quantifier::Every)))
}

/// Wraps a sequence item back into a value, for binding to a variable.
fn item_to_value(item: Item) -> Value {
    match item {
        // A single node binds as a one-node node-set, so paths can continue
        // from it: `for $x in a return $x/b`.
        Item::Node(node) => Value::NodeSet(vec![node]),
        Item::String(text) => Value::String(text),
        // Preserves the tag: a `for`-bound integer literal is still one.
        Item::Number(number, ty) => Value::Number(number, ty),
        Item::Boolean(boolean) => Value::Boolean(boolean),
        // Neither a temporal, a duration, nor a function item has a scalar
        // `Value` of its own; XPath 2.0 treats every value as a sequence,
        // and these are one-item ones.
        Item::Temporal(_) | Item::Duration(_) | Item::Function(_) => Value::Sequence(vec![item]),
    }
}

/// A general comparison where either side holds a date, dateTime, or time.
///
/// Compares instants rather than strings, so a timezone offset is honoured,
/// and casts an untyped operand to the other side's type — which is what lets
/// `@ContractDate < current-date()` be written without a constructor.
fn compare_temporals(
    op: BinaryOp,
    left: &Value,
    right: &Value,
    context: &EvalContext<'_>,
) -> Result<Value, EvalError> {
    let kind = temporal_kind_of(left, right);
    let a = temporal_operands(left, kind, context.document)?;
    let b = temporal_operands(right, kind, context.document)?;
    for x in &a {
        for y in &b {
            let order = x
                .compare_in(y, context.implicit_timezone)
                .ok_or_else(temporal_range)?;
            let holds = match op {
                BinaryOp::Equal => order.is_eq(),
                BinaryOp::NotEqual => !order.is_eq(),
                BinaryOp::Less
                | BinaryOp::LessEqual
                | BinaryOp::Greater
                | BinaryOp::GreaterEqual => ordering_satisfies(op, order),
                _ => unreachable!("caller limits the operators"),
            };
            if holds {
                return Ok(Value::Boolean(true));
            }
        }
    }
    Ok(Value::Boolean(false))
}

/// Multiplying or dividing a duration.
///
/// A duration scaled by a number stays a duration; a duration divided by
/// another of the same subtype is a number — how many of the second fit in
/// the first. Anything else is a type error.
///
/// XPath scales a year-month duration to whole months using its `round()` rule.
pub(super) fn scale_duration(
    op: BinaryOp,
    left: &Value,
    right: &Value,
    document: &Document,
    version: XPathVersion,
) -> Result<Value, EvalError> {
    let item = |item: Item| Ok(Value::Sequence(vec![item]));
    let divide = op == BinaryOp::Divide;

    // duration div duration, of the same subtype, gives a plain number.
    if let (Some(a), Some(b)) = (lone_duration(left), lone_duration(right)) {
        if !divide {
            return Err(EvalError::new(
                "two durations cannot be multiplied; divide them to ask how many \
                 of one fit in the other",
            ));
        }
        if a.kind() != b.kind() {
            return Err(EvalError::new(format!(
                "cannot divide a {} by a {}",
                a.kind().as_str(),
                b.kind().as_str()
            )));
        }
        let (a, b) = match a.kind() {
            DurationKind::YearMonth => {
                if b.to_months() == 0 {
                    return Err(EvalError::new("FOAR0001: division by a zero duration"));
                }
                (as_f64_i64(a.to_months())?, as_f64_i64(b.to_months())?)
            }
            DurationKind::DayTime => {
                if b.to_seconds() == 0.0 {
                    return Err(EvalError::new("FOAR0001: division by a zero duration"));
                }
                return decimal::arithmetic(op, duration_seconds(a)?, duration_seconds(b)?)
                    .map(Exact::into_value);
            }
        };
        return Ok(numeric::exact_digits(op, a, b)
            .map_or(Value::Number(a / b, NumericType::Double), Exact::into_value));
    }

    // Otherwise one side is a duration and the other must be a number.
    let (duration, operand) = match (lone_duration(left), lone_duration(right)) {
        (Some(duration), None) => (duration, right),
        // `2 * P1D` is legal; `2 div P1D` is not.
        (None, Some(duration)) if !divide => (duration, left),
        _ => {
            return Err(EvalError::new(format!(
                "`{}` has no meaning for these operands; a duration may be \
                 multiplied or divided by a number",
                op.as_str()
            )))
        }
    };

    let factor = operand.to_number_in(document, version);
    if !factor.is_finite() {
        return Err(EvalError::new(
            "FODT0002: a duration can only be scaled by a finite number",
        ));
    }
    if divide && factor == 0.0 {
        return Err(EvalError::new("FOAR0001: division of a duration by zero"));
    }

    item(Item::Duration(match duration.kind() {
        DurationKind::YearMonth => {
            let months = numeric::arithmetic(op, as_f64_i64(duration.to_months())?, factor);
            // An infinite or out of range result has no month count, and no
            // fallback is declared for it (RCA-DECL-5).
            let rounded =
                numeric::f64_to_i64(numeric::round_half_up(months)).ok_or_else(month_overflow)?;
            Duration::from_months(rounded)
        }
        DurationKind::DayTime => {
            let scale = Exact::of_value(operand)
                .or_else(|| {
                    decimal::parse_lexical(&factor.to_string()).map(|value| Exact {
                        value,
                        integer: false,
                    })
                })
                .ok_or_else(duration_range)?;
            let scaled = decimal::arithmetic(op, duration_seconds(duration)?, scale)?;
            Duration::from_decimal(scaled.value)
        }
    }))
}

/// Converts a month count to `f64`, refusing one above 2^53 where it would round.
fn as_f64_i64(value: i64) -> Result<f64, EvalError> {
    numeric::i64_to_f64(value).ok_or_else(month_overflow)
}

fn duration_range() -> EvalError {
    EvalError::new("FODT0002: day-time duration is outside the decimal range")
}

fn duration_seconds(duration: Duration) -> Result<Exact, EvalError> {
    Ok(Exact {
        value: duration.decimal_seconds().ok_or_else(duration_range)?,
        integer: false,
    })
}

/// The refusal for date or time arithmetic whose result cannot be represented.
pub(super) fn temporal_range() -> EvalError {
    EvalError::new("the result is outside the range of dates and times this engine represents")
}

/// The refusal for a month count that does not fit the arithmetic done on it.
fn month_overflow() -> EvalError {
    EvalError::new("a year-month duration is too large for this arithmetic")
}

/// `instance of`, `castable as`, `cast as`, `treat as`.
fn evaluate_type_op(
    op: TypeOp,
    value: &Value,
    sequence_type: &SequenceType,
    context: &EvalContext<'_>,
) -> Result<Value, EvalError> {
    let items = value.clone().into_items();

    match op {
        TypeOp::InstanceOf => Ok(Value::Boolean(matches_sequence_type(
            &items,
            sequence_type,
            context,
        ))),

        TypeOp::TreatAs => {
            if matches_sequence_type(&items, sequence_type, context) {
                return Ok(value.clone());
            }
            Err(EvalError::new(format!(
                "`treat as {}` was given a value that is not one",
                sequence_type.as_written()
            )))
        }

        TypeOp::CastableAs | TypeOp::CastAs => {
            let casting = op == TypeOp::CastAs;
            // An empty operand is false for `castable as`, and the empty
            // sequence for `cast as` — but only when the type admits it.
            if items.is_empty() {
                if sequence_type.occurrence == Occurrence::ZeroOrOne {
                    return Ok(if casting {
                        Value::Sequence(Vec::new())
                    } else {
                        Value::Boolean(true)
                    });
                }
                return if casting {
                    Err(EvalError::new(format!(
                        "`cast as {}` was given nothing to cast; write `{}?` to \
                         allow that",
                        sequence_type.as_written(),
                        sequence_type.as_written()
                    )))
                } else {
                    Ok(Value::Boolean(false))
                };
            }
            let [item] = items.as_slice() else {
                return if casting {
                    Err(EvalError::new(format!(
                        "`cast as {}` takes one value, and was given {}",
                        sequence_type.as_written(),
                        items.len()
                    )))
                } else {
                    Ok(Value::Boolean(false))
                };
            };

            let ItemType::Atomic(name) = &sequence_type.item_type else {
                return Err(EvalError::new(format!(
                    "`{}` takes an atomic type",
                    op.as_str()
                )));
            };

            match cast_item(item, name, context.document) {
                Ok(cast) => Ok(if casting {
                    Value::Sequence(vec![cast])
                } else {
                    Value::Boolean(true)
                }),
                Err(message) => {
                    if casting {
                        Err(EvalError::new(message))
                    } else {
                        Ok(Value::Boolean(false))
                    }
                }
            }
        }
    }
}

/// Whether a sequence matches a sequence type.
fn matches_sequence_type(
    items: &[Item],
    sequence_type: &SequenceType,
    context: &EvalContext<'_>,
) -> bool {
    if sequence_type.item_type == ItemType::EmptySequence {
        return items.is_empty();
    }
    if !sequence_type.occurrence.admits(items.len()) {
        return false;
    }
    items
        .iter()
        .all(|item| matches_item_type(item, &sequence_type.item_type, context))
}

/// Whether one item matches an item type.
fn matches_item_type(item: &Item, item_type: &ItemType, context: &EvalContext<'_>) -> bool {
    match item_type {
        ItemType::AnyItem => true,
        ItemType::EmptySequence => false,

        ItemType::Node { kind, name } => {
            let Item::Node(node) = item else {
                return false;
            };
            let document = context.document;
            if let Some(wanted) = kind {
                if document.kind(*node) != *wanted {
                    return false;
                }
            }
            match name {
                None => true,
                Some(wanted) => {
                    let uri = match &wanted.prefix {
                        Some(prefix) => match context.namespaces.resolve(prefix) {
                            Some(uri) => Some(uri),
                            None => return false,
                        },
                        None => None,
                    };
                    document
                        .name(*node)
                        .is_some_and(|actual| actual.matches_parts(uri, &wanted.local))
                }
            }
        }

        ItemType::Atomic(name) => {
            let local = name.rsplit(':').next().unwrap_or(name);
            match item {
                // A node is not an atomic value; it would have to be
                // atomized first, which `instance of` does not do. A
                // function item is not atomic either, for the same reason a
                // node isn't: it has no typed value. Real XPath 3.0 tests
                // one with its own item type, `function(*)`, which this
                // phase does not implement, so no `instance of` target
                // matches a function item at all.
                Item::Node(_) | Item::Function(_) => false,
                Item::String(_) => matches!(local, "string" | "anyAtomicType" | "untypedAtomic"),
                Item::Boolean(_) => matches!(local, "boolean" | "anyAtomicType"),
                Item::Number(_, ty) => numeric_type_matches(*ty, local),
                Item::Temporal(temporal) => {
                    local == "anyAtomicType"
                        || local
                            == temporal
                                .kind()
                                .as_str()
                                .rsplit(':')
                                .next()
                                .unwrap_or_default()
                }
                Item::Duration(duration) => {
                    local == "anyAtomicType"
                        || local == "duration"
                        || local
                            == duration
                                .kind()
                                .as_str()
                                .rsplit(':')
                                .next()
                                .unwrap_or_default()
                }
            }
        }
    }
}

/// Whether a numeric item's tracked type matches an atomic type name.
///
/// `xs:integer` derives from `xs:decimal` by restriction in XML Schema, so
/// an `Integer`-tagged value also matches `xs:decimal`; the reverse is not
/// true. `xs:float` and `xs:double` are separate primitive types, related to
/// neither `xs:decimal` nor each other, so each matches only itself. See
/// [`NumericType`] and `spec/xpath2/`.
fn numeric_type_matches(ty: NumericType, local: &str) -> bool {
    matches!(
        (ty, local),
        (_, "anyAtomicType")
            | (NumericType::Double, "double")
            | (NumericType::Float, "float")
            | (NumericType::Decimal(_) | NumericType::Integer(_), "decimal")
            | (NumericType::Integer(_), "integer")
    )
}

/// Casts one item to an atomic type, by its lexical form.
///
/// Reading the lexical form is what XML Schema specifies for untyped input,
/// and untyped is what a Schematron schema nearly always has in front of it.
pub(super) fn cast_item(item: &Item, type_name: &str, document: &Document) -> Result<Item, String> {
    if matches!(item, Item::Function(_)) {
        return Err("FOTY0013: a function item cannot be cast".to_string());
    }
    let local = type_name.rsplit(':').next().unwrap_or(type_name);
    let text = item.to_xpath_string(document);
    let reject = || format!("{text:?} cannot be cast to {type_name}");

    Ok(match local {
        "string" | "untypedAtomic" | "anyAtomicType" => {
            Item::String(item.to_xpath_string_in(document, XPathVersion::V2))
        }
        "boolean" => match item {
            Item::Number(n, _) => Item::Boolean(!n.is_nan() && *n != 0.0),
            _ => match text.trim_matches(crate::xml::is_xml_space) {
                "true" | "1" => Item::Boolean(true),
                "false" | "0" => Item::Boolean(false),
                _ => return Err(reject()),
            },
        },
        "double" | "float" => {
            let number = match item {
                Item::Boolean(b) => {
                    if *b {
                        1.0
                    } else {
                        0.0
                    }
                }
                Item::Number(n, _) => *n,
                _ => parse_xsd_double(&text).ok_or_else(reject)?,
            };
            let numeric_type = if local == "float" {
                NumericType::Float
            } else {
                NumericType::Double
            };
            Item::Number(number, numeric_type)
        }
        // Exact: the lexical form is read as a decimal, never through a
        // double, so `xs:decimal('0.1')` is exactly 0.1. A value too large
        // for the representation is refused, as XPath 2.0's FOCA0001 does.
        "decimal" => {
            let exact = match item {
                Item::Boolean(b) => {
                    if *b {
                        rust_decimal::Decimal::ONE
                    } else {
                        rust_decimal::Decimal::ZERO
                    }
                }
                _ => super::decimal::parse_lexical(&text).ok_or_else(reject)?,
            };
            super::decimal::Exact {
                value: exact,
                integer: false,
            }
            .into_item()
        }
        _ if local == "integer" || integer_type_range(local).is_some() => {
            cast_integer(item, local, &text)
                .map_err(|why| why.map_or_else(reject, |why| detailed(&reject(), why)))?
        }
        // The parse errors carry the specific reason; the framing is added
        // here so that every failed cast reads the same way whatever the
        // target type.
        "date" => cast_temporal(item, TemporalKind::Date, &text, reject)?,
        "dateTime" => cast_temporal(item, TemporalKind::DateTime, &text, reject)?,
        "time" => cast_temporal(item, TemporalKind::Time, &text, reject)?,
        "dayTimeDuration" => cast_duration(item, DurationKind::DayTime, &text, reject)?,
        "yearMonthDuration" => cast_duration(item, DurationKind::YearMonth, &text, reject)?,
        other => return Err(format!("{other} is not a type this crate can cast to")),
    })
}

/// Casts to a date, dateTime or time: from another of them, or from text.
fn cast_temporal(
    item: &Item,
    kind: TemporalKind,
    text: &str,
    reject: impl Fn() -> String,
) -> Result<Item, String> {
    match item {
        Item::Temporal(temporal) => temporal
            .cast(kind)
            .ok_or_else(|| detailed(&reject(), &format!("it is an {}", temporal.kind().as_str()))),
        _ => Temporal::parse(text, kind).map_err(|why| detailed(&reject(), &why)),
    }
    .map(Item::Temporal)
}

/// Casts to a duration: from the other subtype, or from text.
fn cast_duration(
    item: &Item,
    kind: DurationKind,
    text: &str,
    reject: impl Fn() -> String,
) -> Result<Item, String> {
    match item {
        Item::Duration(duration) => Ok(duration.cast(kind)),
        _ => Duration::parse(text, kind).map_err(|why| detailed(&reject(), &why)),
    }
    .map(Item::Duration)
}

/// Casts to `xs:integer` or a type derived from it by restriction, whose range
/// is checked. The error is the specific reason, when there is one to give.
fn cast_integer(item: &Item, local: &str, text: &str) -> Result<Item, Option<&'static str>> {
    use rust_decimal::Decimal;

    let value = match item {
        Item::Boolean(true) => Decimal::ONE,
        Item::Boolean(false) => Decimal::ZERO,
        Item::Number(n, ty) => match Exact::of(*ty) {
            Some(exact) => exact.value.trunc().normalize(),
            None => Decimal::try_from(n.trunc()).map_err(|_| None)?.normalize(),
        },
        _ => parse_xsd_integer(text).ok_or(None)?,
    };
    let (least, greatest) = integer_type_range(local).unwrap_or_default();
    let bound = |value: i128| Decimal::from_i128_with_scale(value, 0);
    if least.is_some_and(|least| value < bound(least))
        || greatest.is_some_and(|greatest| value > bound(greatest))
    {
        return Err(Some("it is outside the range of that type"));
    }
    Ok(Exact {
        value,
        integer: true,
    }
    .into_item())
}

/// Parses an XML Schema `xs:double` / `xs:float` lexical value: optional sign,
/// decimal digits with optional exponent, or `INF`, `+INF`, `-INF`, `NaN`.
pub(super) fn parse_xsd_double(text: &str) -> Option<f64> {
    let trimmed = text.trim_matches(crate::xml::is_xml_space);
    match trimmed {
        "INF" | "+INF" => Some(f64::INFINITY),
        "-INF" => Some(f64::NEG_INFINITY),
        "NaN" => Some(f64::NAN),
        _ => {
            if trimmed.is_empty()
                || !trimmed
                    .bytes()
                    .all(|b| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.' | b'e' | b'E'))
            {
                return None;
            }
            trimmed.parse::<f64>().ok()
        }
    }
}

/// Parses a strict XML Schema `xs:integer` lexical value: optional sign and
/// one or more ASCII digits, with no decimal point or exponent.
fn parse_xsd_integer(text: &str) -> Option<rust_decimal::Decimal> {
    let trimmed = text.trim_matches(crate::xml::is_xml_space);
    let unsigned = trimmed.strip_prefix(['+', '-']).unwrap_or(trimmed);
    if unsigned.is_empty() || !unsigned.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    super::decimal::parse_lexical(trimmed)
}

/// Joins a cast's framing to the specific reason it failed.
fn detailed(framing: &str, why: &str) -> String {
    format!("{framing}: {why}")
}

/// XPath 2.0's node comparisons: `is`, `<<`, `>>`.
///
/// `is` asks about identity, not content: two elements with the same string
/// value are equal by `=` and are not the same node. `<<` and `>>` ask about
/// document order.
///
/// Each takes exactly one node on either side. An empty operand yields the
/// empty sequence, so the comparison is false; anything else is a type error,
/// the same strictness as the value comparisons and for the same reason.
fn compare_by_node(
    op: BinaryOp,
    left: &Value,
    right: &Value,
    document: &Document,
) -> Result<Value, EvalError> {
    let node_of = |value: &Value, side: &str| -> Result<Option<NodeId>, EvalError> {
        let items = value.clone().into_items();
        match items.as_slice() {
            [] => Ok(None),
            [Item::Node(node)] => Ok(Some(*node)),
            [other] => Err(EvalError::new(format!(
                "the {side} operand of `{}` is a {}, and a node comparison takes a \
                 node",
                op.as_str(),
                other.type_name()
            ))),
            many => Err(EvalError::new(format!(
                "the {side} operand of `{}` has {} nodes, and a node comparison \
                 takes exactly one",
                op.as_str(),
                many.len()
            ))),
        }
    };

    let Some(a) = node_of(left, "left")? else {
        // Nothing to compare, so nothing is claimed.
        return Ok(Value::Sequence(Vec::new()));
    };
    let Some(b) = node_of(right, "right")? else {
        // Nothing to compare, so nothing is claimed.
        return Ok(Value::Sequence(Vec::new()));
    };

    Ok(Value::Boolean(match op {
        BinaryOp::NodeIs => a == b,
        BinaryOp::NodeBefore => document.order(a) < document.order(b),
        BinaryOp::NodeAfter => document.order(a) > document.order(b),
        _ => unreachable!("caller limits the operators"),
    }))
}

/// The single temporal a value holds, if that is all it holds.
fn lone_temporal(value: &Value) -> Option<Temporal> {
    match value.as_sequence()? {
        [Item::Temporal(temporal)] => Some(*temporal),
        _ => None,
    }
}

/// The single duration a value holds, if that is all it holds.
fn lone_duration(value: &Value) -> Option<Duration> {
    match value.as_sequence()? {
        [Item::Duration(duration)] => Some(*duration),
        _ => None,
    }
}

/// Arithmetic involving a date or a duration.
///
/// Subtracting two dates measures the distance between them; adding a
/// duration to a date moves it. Anything else — a date plus a date, or two
/// durations of different subtypes — is a type error rather than a number,
/// because XPath 2.0 gives it no meaning and inventing one would hide a
/// mistake. See `spec/xpath2/`.
pub(super) fn temporal_arithmetic(
    op: BinaryOp,
    left: &Value,
    right: &Value,
    implicit_timezone: i32,
) -> Result<Value, EvalError> {
    let subtract = op == BinaryOp::Subtract;
    let item = |item: Item| Ok(Value::Sequence(vec![item]));

    match (
        lone_temporal(left),
        lone_temporal(right),
        lone_duration(left),
        lone_duration(right),
    ) {
        // date - date, yielding the distance between them.
        (Some(a), Some(b), _, _) => {
            if !subtract {
                return Err(EvalError::new(format!(
                    "two {} values cannot be added; subtract them to measure the \
                     distance between them",
                    a.kind().as_str()
                )));
            }
            if a.kind() != b.kind() {
                return Err(EvalError::new(format!(
                    "cannot subtract a {} from a {}",
                    b.kind().as_str(),
                    a.kind().as_str()
                )));
            }
            // An instant too far from the epoch to be an exact `f64` has no
            // difference to report, and no fallback is declared for it.
            let (Some((left_minutes, left_second)), Some((right_minutes, right_second))) = (
                a.normalized_instant_in(implicit_timezone),
                b.normalized_instant_in(implicit_timezone),
            ) else {
                return Err(temporal_range());
            };
            let delta_minutes = i64::try_from(left_minutes - right_minutes)
                .ok()
                .filter(|&minutes| numeric::i64_to_f64(minutes).is_some())
                .ok_or_else(temporal_range)?;
            let seconds = left_second
                .checked_sub(right_second)
                .ok_or_else(temporal_range)?;
            let whole =
                rust_decimal::Decimal::from(delta_minutes) * rust_decimal::Decimal::from(60);
            item(Item::Duration(Duration::from_decimal(
                whole.checked_add(seconds).ok_or_else(temporal_range)?,
            )))
        }

        // date +/- duration, moving the date.
        (Some(temporal), None, _, Some(duration)) => item(Item::Temporal(
            add_duration_to_temporal(&temporal, &duration, subtract)?,
        )),

        // duration +/- duration, of the same subtype.
        (None, None, Some(a), Some(b)) => {
            if a.kind() != b.kind() {
                return Err(EvalError::new(format!(
                    "cannot combine a {} with a {}: the two are separate types \
                     because whether a month exceeds thirty days has no answer",
                    a.kind().as_str(),
                    b.kind().as_str()
                )));
            }
            item(Item::Duration(match a.kind() {
                DurationKind::YearMonth => {
                    let signed = b
                        .to_months()
                        .checked_mul(if subtract { -1 } else { 1 })
                        .ok_or_else(month_overflow)?;
                    Duration::from_months(
                        a.to_months()
                            .checked_add(signed)
                            .ok_or_else(month_overflow)?,
                    )
                }
                DurationKind::DayTime => Duration::from_decimal(
                    decimal::arithmetic(op, duration_seconds(a)?, duration_seconds(b)?)?.value,
                ),
            }))
        }

        // duration + date is legal in XPath 2.0; the operands commute.
        (None, Some(temporal), Some(duration), None) if !subtract => item(Item::Temporal(
            add_duration_to_temporal(&temporal, &duration, false)?,
        )),

        _ => Err(EvalError::new(format!(
            "`{}` has no meaning for these operands; see spec/xpath2/ for the \
             date and duration arithmetic that is defined",
            op.as_str()
        ))),
    }
}

/// Moves `temporal` by `duration` (subtracting when `subtract` is true).
fn add_duration_to_temporal(
    temporal: &Temporal,
    duration: &Duration,
    subtract: bool,
) -> Result<Temporal, EvalError> {
    let signed = if subtract { -1 } else { 1 };
    match duration.kind() {
        DurationKind::YearMonth => {
            if temporal.kind() == TemporalKind::Time {
                return Err(EvalError::new(
                    "cannot add or subtract an xs:yearMonthDuration and an xs:time",
                ));
            }
            let months = duration
                .to_months()
                .checked_mul(i64::from(signed))
                .ok_or_else(month_overflow)?;
            add_months(temporal, months).ok_or_else(temporal_range)
        }
        DurationKind::DayTime => {
            let total = duration_seconds(*duration)?.value * rust_decimal::Decimal::from(signed);
            add_decimal_seconds(temporal, total).ok_or_else(temporal_range)
        }
    }
}

/// XPath 2.0's value comparisons: `eq`, `ne`, `lt`, `le`, `gt`, `ge`.
///
/// Where a general comparison asks whether *some* pair of items matches, a
/// value comparison compares exactly two values — and says so when it cannot.
/// Three rules follow, and each is a deliberate strictness rather than a
/// limitation:
///
/// - An empty operand yields the empty sequence, which is false in a boolean
///   position. Nothing to compare, so nothing is claimed.
/// - An operand of two or more items is a **type error**. `=` would quietly
///   pick whichever pair happened to match.
/// - Operands of different types are a **type error**. An untyped value — and
///   everything in an XML document is untyped — counts as a string, so
///   `@n eq 1` is an error even when `@n` is `"1"`. That is `eq` reporting
///   that the comparison written is not the one meant.
///
/// See `spec/xpath2/`.
fn compare_by_value(
    op: BinaryOp,
    left: &Value,
    right: &Value,
    document: &Document,
    implicit_timezone: i32,
) -> Result<Value, EvalError> {
    let left_items = left.clone().into_items();
    let right_items = right.clone().into_items();

    // An empty operand makes the whole comparison the empty sequence.
    if left_items.is_empty() || right_items.is_empty() {
        return Ok(Value::Sequence(Vec::new()));
    }

    let single = |items: &[Item], side: &str| -> Result<Item, EvalError> {
        match items {
            [only] => Ok(only.clone()),
            _ => Err(EvalError::new(format!(
                "the {side} operand of `{}` has {} items, and a value comparison \
                 takes exactly one; use `{}` for an existential comparison",
                op.as_str(),
                items.len(),
                general_counterpart(op)
            ))),
        }
    };

    let a = single(&left_items, "left")?;
    let b = single(&right_items, "right")?;
    if matches!(op, BinaryOp::ValueEqual | BinaryOp::ValueNotEqual) {
        if let (Item::Duration(x), Item::Duration(y)) = (&a, &b) {
            let equal = x == y;
            return Ok(Value::Boolean(if op == BinaryOp::ValueEqual {
                equal
            } else {
                !equal
            }));
        }
    }
    let ordering = compare_items(a, b, op, document, implicit_timezone)?;

    Ok(Value::Boolean(match op {
        BinaryOp::ValueEqual => ordering == Some(std::cmp::Ordering::Equal),
        BinaryOp::ValueNotEqual => ordering != Some(std::cmp::Ordering::Equal),
        BinaryOp::ValueLess => ordering == Some(std::cmp::Ordering::Less),
        BinaryOp::ValueLessEqual => {
            matches!(
                ordering,
                Some(std::cmp::Ordering::Less | std::cmp::Ordering::Equal)
            )
        }
        BinaryOp::ValueGreater => ordering == Some(std::cmp::Ordering::Greater),
        BinaryOp::ValueGreaterEqual => {
            matches!(
                ordering,
                Some(std::cmp::Ordering::Greater | std::cmp::Ordering::Equal)
            )
        }
        _ => unreachable!("caller limits the operators"),
    }))
}

/// Orders two atomic items of the same type.
///
/// `None` means the two are incomparable but not an error, which happens only
/// for NaN.
fn compare_items(
    a: Item,
    b: Item,
    op: BinaryOp,
    document: &Document,
    implicit_timezone: i32,
) -> Result<Option<std::cmp::Ordering>, EvalError> {
    let (a, b) = (a.atomize_node(document), b.atomize_node(document));

    compare_atomic_items(&a, &b, implicit_timezone, |left, right| {
        Err(EvalError::new(format!(
            "`{}` compares a {left} with a {right}, and a value comparison requires the \
             same type on both sides. Everything in an XML document is untyped \
             and so counts as a string; cast it, or use `{}`, which coerces.",
            op.as_str(),
            general_counterpart(op)
        )))
    })
}

/// Orders atomized operands. Incomparable types are an error for value
/// comparisons and a non-match for `index-of()`. NaN is unordered.
pub(super) fn compare_atomic_items(
    a: &Item,
    b: &Item,
    implicit_timezone: i32,
    incompatible: impl FnOnce(&str, &str) -> Result<Option<Ordering>, EvalError>,
) -> Result<Option<Ordering>, EvalError> {
    match (a, b) {
        (Item::String(x), Item::String(y)) => Ok(Some(x.cmp(y))),
        (Item::Number(x, tx), Item::Number(y, ty)) => Ok(numeric::compare((*x, *tx), (*y, *ty))),
        (Item::Boolean(x), Item::Boolean(y)) => Ok(Some(x.cmp(y))),
        (Item::Temporal(x), Item::Temporal(y)) if x.kind() == y.kind() => x
            .compare_in(y, implicit_timezone)
            .map(Some)
            .ok_or_else(temporal_range),
        (Item::Duration(x), Item::Duration(y)) if x.kind() == y.kind() => Ok(x.partial_cmp(y)),
        _ => incompatible(a.type_name(), b.type_name()),
    }
}

/// A numeric literal's value. XPath 1.0 has one numeric type, so a 1.0
/// literal is a double whatever its lexical form; only 2.0 and later keep it
/// exact. See "Exact decimal arithmetic" in `spec/xpath2/`.
fn literal_number(value: f64, numeric_type: NumericType, context: &EvalContext<'_>) -> Value {
    if context.version.is_v2() {
        Value::Number(value, numeric_type)
    } else {
        Value::Number(value, NumericType::Double)
    }
}

/// Unary minus: an exact number keeps its type, anything else is a double. Of
/// nothing it is nothing under XPath 2.0, and `NaN` under 1.0.
fn negate(value: &Value, context: &EvalContext<'_>) -> Result<Value, EvalError> {
    value.reject_function_item("-")?;
    require_numeric("-", value)?;
    if context.version.is_v2() && value_is_empty(value) {
        return Ok(Value::Sequence(Vec::new()));
    }
    if let Some(exact) = Exact::of_value(value) {
        Ok(decimal::negate(exact).into_value())
    } else {
        Ok(Value::Number(
            -value.to_number_in(context.document, context.version),
            NumericType::Double,
        ))
    }
}

/// Whether `ordering` satisfies a relational operator (`<`, `<=`, `>`, `>=`).
const fn ordering_satisfies(op: BinaryOp, ordering: Ordering) -> bool {
    match op {
        BinaryOp::Less => matches!(ordering, Ordering::Less),
        BinaryOp::LessEqual => !matches!(ordering, Ordering::Greater),
        BinaryOp::Greater => matches!(ordering, Ordering::Greater),
        _ => !matches!(ordering, Ordering::Less),
    }
}

/// The general comparison an error message should point the reader at.
const fn general_counterpart(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::ValueNotEqual => "!=",
        BinaryOp::ValueLess => "<",
        BinaryOp::ValueLessEqual => "<=",
        BinaryOp::ValueGreater => ">",
        BinaryOp::ValueGreaterEqual => ">=",
        // `eq`, and anything else this is ever called with.
        _ => "=",
    }
}

fn has_duration(value: &Value) -> bool {
    value
        .as_sequence()
        .is_some_and(|items| items.iter().any(|item| item.as_duration().is_some()))
}

fn first_duration_kind(value: &Value) -> Option<DurationKind> {
    value.as_sequence().and_then(|items| {
        items
            .iter()
            .find_map(|item| item.as_duration().map(Duration::kind))
    })
}

fn duration_operands(
    value: &Value,
    fallback_kind: DurationKind,
    document: &Document,
) -> Result<Vec<Duration>, EvalError> {
    let mut out = Vec::new();
    for item in value.clone().into_items() {
        match item {
            Item::Duration(duration) => out.push(duration),
            Item::Node(node) => {
                let text = document.string_value(node);
                out.push(Duration::parse(&text, fallback_kind).map_err(EvalError::new)?);
            }
            other => {
                return Err(EvalError::new(format!(
                    "XPTY0004: cannot compare a duration with a {}",
                    other.type_name()
                )))
            }
        }
    }
    Ok(out)
}

fn compare_durations(
    op: BinaryOp,
    left: &Value,
    right: &Value,
    document: &Document,
) -> Result<Value, EvalError> {
    let left_kind = first_duration_kind(left);
    let right_kind = first_duration_kind(right);
    let a = duration_operands(
        left,
        right_kind.or(left_kind).expect("duration present"),
        document,
    )?;
    let b = duration_operands(
        right,
        left_kind.or(right_kind).expect("duration present"),
        document,
    )?;
    let is_equality = matches!(op, BinaryOp::Equal | BinaryOp::NotEqual);
    for x in &a {
        for y in &b {
            if is_equality {
                let holds = if op == BinaryOp::Equal {
                    x == y
                } else {
                    x != y
                };
                if holds {
                    return Ok(Value::Boolean(true));
                }
            } else {
                let Some(ordering) = x.partial_cmp(y) else {
                    return Err(EvalError::new(format!(
                        "XPTY0004: cannot compare a {} with a {}",
                        x.kind().as_str(),
                        y.kind().as_str()
                    )));
                };
                if ordering_satisfies(op, ordering) {
                    return Ok(Value::Boolean(true));
                }
            }
        }
    }
    Ok(Value::Boolean(false))
}

/// Whether a value carries any date, dateTime, or time item.
///
/// Only XPath 2.0 can produce one, so this is always false under XPath 1.0
/// and the temporal comparison path below is unreachable there.
fn has_temporal(value: &Value) -> bool {
    value
        .as_sequence()
        .is_some_and(|items| items.iter().any(|item| item.as_temporal().is_some()))
}

/// The temporal operands a value contributes to a comparison.
///
/// A temporal item is used as it is. Anything else is *untyped* — an
/// attribute or element in an XML document has no type — and is cast to
/// `kind`, which XPath 2.0 requires when an untyped operand meets a typed
/// one. A value that will not cast is an error naming it, because a date
/// typo should fail loudly rather than make a test quietly false.
fn temporal_operands(
    value: &Value,
    kind: TemporalKind,
    document: &Document,
) -> Result<Vec<Temporal>, EvalError> {
    let mut out = Vec::new();
    for item in value.clone().into_items() {
        if let Some(temporal) = item.as_temporal() {
            if temporal.kind() != kind {
                return Err(EvalError::new(format!(
                    "cannot compare a {} with a {}",
                    kind.as_str(),
                    temporal.kind().as_str()
                )));
            }
            out.push(*temporal);
            continue;
        }
        let text = item.to_xpath_string(document);
        let parsed = Temporal::parse(&text, kind).map_err(EvalError::new)?;
        out.push(parsed);
    }
    Ok(out)
}

/// The type a temporal comparison should cast untyped operands to.
fn temporal_kind_of(left: &Value, right: &Value) -> TemporalKind {
    for value in [left, right] {
        if let Some(items) = value.as_sequence() {
            if let Some(temporal) = items.iter().find_map(Item::as_temporal) {
                return temporal.kind();
            }
        }
    }
    TemporalKind::DateTime
}

/// The largest `to` range that will be materialised.
///
/// XPath 2.0 sets no limit, but a range becomes a real `Vec`, so an absurd
/// one would be stopped by the allocator rather than by an error. The fuzz
/// targets exist to keep "hostile input is an error" true, and this is part
/// of it.
/// A shared ceiling on the work a single expression may do in the constructs
/// that **multiply**.
///
/// `MAX_RANGE` bounds one range, and that is not enough: each range in
/// `for $i in 1 to 999 return for $j in 1 to 999 return for $k in 1 to 999
/// return $k` is comfortably under it, and the three together ask for close
/// to a billion items. A limit checked at each level separately can never
/// see that, because no level exceeds it. The budget is shared by every
/// nested construct in one expression, so the product is what is bounded.
///
/// Held in thread-local state rather than in [`EvalContext`], which is `Copy`
/// — a counter stored by value would be duplicated at exactly the nesting
/// points that need to share it. Evaluation is single-threaded within a
/// pattern, so a thread-local is the right scope, and it is touched only by
/// these rare constructs rather than on the hot path.
const MAX_SEQUENCE_WORK: u64 = 10_000_000;
const MAX_CALL_DEPTH: usize = 64;

/// How deeply closures may capture one another.
///
/// Well above [`MAX_CALL_DEPTH`], because capturing is not calling: each
/// function a schema binds with `let` captures all those bound before it, so
/// a library of a hundred functions is a hundred deep and harmless.
const MAX_CLOSURE_DEPTH: usize = 512;
pub(crate) const MAX_SEQUENCE_ITEMS: usize = 1_000_000;

/// Maximum byte length produced by XPath string-building operations (16 MiB).
pub(crate) const MAX_STRING_BYTES: usize = 16 * 1024 * 1024;

/// The string bytes one expression may place into sequences (128 MiB).
///
/// [`MAX_STRING_BYTES`] bounds one string and [`MAX_SEQUENCE_ITEMS`] one
/// sequence, but not their product.
const MAX_SEQUENCE_BYTES: usize = 128 * 1024 * 1024;

/// A pattern's work allowance, before its document's size is added.
const PATTERN_WORK: u64 = 100_000_000;

/// The work each node of the document adds to that allowance. Generous, so
/// that testing every node against a code list of thousands is not refused.
const WORK_PER_NODE: u64 = 10_000;

/// A pattern's work allowance: a fixed part, plus a part for each node.
///
/// Always [`SHIPPED_WORK`] outside tests. Scaling both parts down lets a test
/// reach the same boundaries with a fixture a thousandth the size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WorkPolicy {
    pub(crate) fixed: u64,
    pub(crate) per_node: u64,
}

/// The allowance every validation uses unless a test scales it.
pub(crate) const SHIPPED_WORK: WorkPolicy = WorkPolicy {
    fixed: PATTERN_WORK,
    per_node: WORK_PER_NODE,
};

/// The policy in force on this thread.
pub(crate) fn work_policy() -> WorkPolicy {
    WORK_POLICY.with(std::cell::Cell::get)
}

/// Runs `body` with `policy` in force on this thread, restoring the
/// enclosing one however `body` exits.
pub(crate) fn with_work_policy<T>(policy: WorkPolicy, body: impl FnOnce() -> T) -> T {
    struct Restore(WorkPolicy);
    impl Drop for Restore {
        fn drop(&mut self) {
            WORK_POLICY.with(|cell| cell.set(self.0));
        }
    }
    let _restore = Restore(WORK_POLICY.with(|cell| cell.replace(policy)));
    body()
}

/// The allowance for `nodes` more nodes of input.
pub(crate) fn work_for_nodes(nodes: usize) -> u64 {
    u64::try_from(nodes)
        .unwrap_or(u64::MAX)
        .saturating_mul(work_policy().per_node)
}

/// The allowance a pattern starts with over a document of `nodes` nodes.
pub(crate) fn pattern_work(nodes: usize) -> u64 {
    work_policy().fixed.saturating_add(work_for_nodes(nodes))
}

/// Runs `body` with every [`spend`] on this thread also drawn from `left`.
///
/// The per-expression budget restarts for each context node; this one does
/// not.
pub(crate) fn with_work_budget<T>(left: &mut u64, body: impl FnOnce() -> T) -> T {
    /// Restores the enclosing budget however `body` exits.
    struct Restore(Option<u64>);
    impl Drop for Restore {
        fn drop(&mut self) {
            PATTERN_LEFT.with(|cell| cell.set(self.0));
        }
    }
    let _restore = Restore(PATTERN_LEFT.with(|cell| cell.replace(Some(*left))));
    let result = body();
    // Set just above, and every nested budget restores it.
    *left = PATTERN_LEFT.with(std::cell::Cell::get).unwrap_or_default();
    result
}

thread_local! {
    static WORK_POLICY: std::cell::Cell<WorkPolicy> = const { std::cell::Cell::new(SHIPPED_WORK) };
    static PATTERN_LEFT: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
    static SEQUENCE_BYTES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static BYTE_DEPTH: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static SEQUENCE_WORK: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static SEQUENCE_DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    static CALL_DEPTH: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Guards recursive calls to inline function items against overflowing the stack.
struct CallDepthGuard;

impl CallDepthGuard {
    fn enter() -> Result<Self, EvalError> {
        CALL_DEPTH.with(|depth| {
            let current = depth.get();
            if current >= MAX_CALL_DEPTH {
                return Err(EvalError::new(format!(
                    "inline function calls are nested more than {MAX_CALL_DEPTH} levels deep"
                )));
            }
            depth.set(current + 1);
            Ok(Self)
        })
    }
}

impl Drop for CallDepthGuard {
    fn drop(&mut self) {
        CALL_DEPTH.with(|depth| depth.set(depth.get().saturating_sub(1)));
    }
}

/// Refuses string-building results that would exceed [`MAX_STRING_BYTES`].
pub(crate) fn check_string_len(len: usize) -> Result<(), EvalError> {
    if len > MAX_STRING_BYTES {
        return Err(EvalError::new(format!(
            "string result of {len} bytes exceeds the limit of {MAX_STRING_BYTES} bytes"
        )));
    }
    Ok(())
}

fn value_item_count(value: &Value) -> usize {
    match value {
        Value::Sequence(items) => items.len(),
        Value::NodeSet(nodes) => nodes.len(),
        _ => 1,
    }
}

pub(crate) fn check_sequence_len(total: usize) -> Result<(), EvalError> {
    if total > MAX_SEQUENCE_ITEMS {
        return Err(EvalError::new(format!(
            "a sequence of {total} items exceeds the limit of {MAX_SEQUENCE_ITEMS}"
        )));
    }
    Ok(())
}

pub(crate) fn bounded_items(items: Vec<Item>) -> Result<Value, EvalError> {
    check_sequence_len(items.len())?;
    Ok(Value::Sequence(items))
}

fn bounded_sequence(values: Vec<Value>) -> Result<Value, EvalError> {
    let total = values
        .iter()
        .map(value_item_count)
        .fold(0_usize, usize::saturating_add);
    check_sequence_len(total)?;
    Ok(Value::Sequence(flatten_into_sequence(values)))
}

/// Accounts for string bytes when an operation materializes strings in a
/// sequence, enforcing [`MAX_SEQUENCE_BYTES`].
pub(crate) fn keep_sequence_bytes(items: Vec<Item>) -> Result<Value, EvalError> {
    let _bytes = ByteScope::enter();
    keep(Value::Sequence(items))
}

/// Enters a construct that holds sequences, starting a fresh byte count at the
/// outermost one.
pub(crate) struct ByteScope;

impl ByteScope {
    pub(crate) fn enter() -> Self {
        BYTE_DEPTH.with(|depth| {
            if depth.get() == 0 {
                SEQUENCE_BYTES.with(|bytes| bytes.set(0));
            }
            // Bounded by the parser's nesting and call depth limits.
            depth.set(depth.get().saturating_add(1));
        });
        Self
    }
}

impl Drop for ByteScope {
    fn drop(&mut self) {
        BYTE_DEPTH.with(|depth| depth.set(depth.get().saturating_sub(1)));
    }
}

/// Charges `added` string bytes against the active sequence byte limit.
pub(crate) fn charge_sequence_bytes(added: usize) -> Result<(), EvalError> {
    SEQUENCE_BYTES.with(|bytes| {
        let total = bytes.get().saturating_add(added);
        if total > MAX_SEQUENCE_BYTES {
            return Err(EvalError::new(format!(
                "this expression collects more than {MAX_SEQUENCE_BYTES} bytes of \
                 strings into sequences"
            )));
        }
        bytes.set(total);
        Ok(())
    })
}

/// Counts the string bytes of `value`, about to be kept in a sequence.
fn keep(value: Value) -> Result<Value, EvalError> {
    let added = match &value {
        Value::String(text) => text.len(),
        Value::Sequence(items) => items
            .iter()
            .map(|item| match item {
                Item::String(text) => text.len(),
                _ => 0,
            })
            .fold(0, usize::saturating_add),
        _ => 0,
    };
    charge_sequence_bytes(added)?;
    Ok(value)
}

/// Enters a multiplying construct, starting a fresh budget at the outermost
/// one and restoring the depth on the way out however the body exits.
struct SequenceScope;

impl SequenceScope {
    fn enter() -> Result<Self, EvalError> {
        SEQUENCE_DEPTH.with(|depth| {
            // No declared fallback (RCA-DECL-5): a depth counter that cannot
            // count further is a refusal, not a depth that stays put.
            let deeper = depth.get().checked_add(1).ok_or_else(|| {
                EvalError::new("multiplying constructs are nested too deeply to be counted")
            })?;
            if depth.get() == 0 {
                SEQUENCE_WORK.with(|work| work.set(MAX_SEQUENCE_WORK));
            }
            depth.set(deeper);
            Ok(Self)
        })
    }
}

impl Drop for SequenceScope {
    fn drop(&mut self) {
        // Fallback: `OUTERMOST_DEPTH` (0) — a scope that closes with no scope
        // open leaves the outermost depth; the depth counter never goes below 0.
        SEQUENCE_DEPTH.with(|depth| {
            depth.set(depth.get().checked_sub(1).unwrap_or(OUTERMOST_DEPTH));
        });
    }
}

/// The depth of no open multiplying construct.
const OUTERMOST_DEPTH: u32 = 0;

/// The refusal for spending more than the shared budget holds.
fn over_budget() -> EvalError {
    EvalError::new(format!(
        "this expression asks for more than {MAX_SEQUENCE_WORK} items across \
         its nested ranges and `for` expressions; each one may be within the \
         limit while the product is not"
    ))
}

/// Charges `items` against the shared budget.
fn spend(items: u64) -> Result<(), EvalError> {
    PATTERN_LEFT.with(|cell| {
        if let Some(left) = cell.get() {
            let left = left.checked_sub(items).ok_or_else(|| {
                let WorkPolicy { fixed, per_node } = work_policy();
                EvalError::new(format!(
                    "this pattern asks for too much work over the whole document: \
                     more than {fixed} items plus {per_node} for each node"
                ))
            })?;
            cell.set(Some(left));
        }
        Ok::<(), EvalError>(())
    })?;
    SEQUENCE_WORK.with(|work| {
        let left = work.get().checked_sub(items).ok_or_else(over_budget)?;
        work.set(left);
        Ok(())
    })
}

/// Charges a collection's length against the shared budget.
fn spend_len(len: usize) -> Result<(), EvalError> {
    // `usize` is never wider than `u64` on a supported target; where it were, the
    // count would be more than the budget holds, so it is refused the same way.
    u64::try_from(len)
        .ok()
        .ok_or_else(over_budget)
        .and_then(spend)
}

const MAX_RANGE: u64 = 1_000_000;

/// A classified `to` endpoint for mixed exact / floating-point comparisons.
#[derive(Clone, Copy)]
enum RangeEndpoint {
    BelowMin,
    InRange(i64),
    AboveMax,
}

/// XPath 2.0 types both bounds `xs:integer?`, so a fraction raises rather than
/// being cut to a range the schema did not ask for.
fn require_whole_bound(value: &Value, document: &Document) -> Result<(), EvalError> {
    if value_is_empty(value) {
        return Ok(());
    }
    let (fraction, shown) = if let Some(exact) = Exact::of_value(value) {
        (!exact.value.fract().is_zero(), exact.value.to_string())
    } else {
        // NaN and infinity are left for `range_endpoint`.
        let number = value.to_number_in(document, XPathVersion::V2);
        (
            number.is_finite() && number.fract() != 0.0,
            number.to_string(),
        )
    };
    if fraction {
        return Err(EvalError::new(format!(
            "XPTY0004: the bounds of a `to` range must be integers, but one is {shown}"
        )));
    }
    Ok(())
}

/// Reached only under XPath 2.0 and later, which have `to`.
fn range_endpoint(value: &Value, document: &Document) -> Result<RangeEndpoint, EvalError> {
    if let Some(exact) = Exact::of_value(value) {
        return Ok(if let Ok(integer) = i64::try_from(exact.value) {
            RangeEndpoint::InRange(integer)
        } else if exact.value.is_sign_negative() {
            RangeEndpoint::BelowMin
        } else {
            RangeEndpoint::AboveMax
        });
    }
    let number = value.to_number_in(document, XPathVersion::V2);
    if number.is_nan() {
        return Err(EvalError::new("the bounds of a `to` range must be numbers"));
    }
    Ok(if let Some(integer) = numeric::f64_to_i64(number) {
        RangeEndpoint::InRange(integer)
    } else if number.is_sign_negative() {
        RangeEndpoint::BelowMin
    } else {
        RangeEndpoint::AboveMax
    })
}

/// `from to to`: the integers between two endpoints.
fn evaluate_range(from: &Expr, to: &Expr, context: &EvalContext<'_>) -> Result<Value, EvalError> {
    let from_value = evaluate(from, context)?;
    let to_value = evaluate(to, context)?;
    from_value.reject_function_item("to")?;
    to_value.reject_function_item("to")?;
    require_whole_bound(&from_value, context.document)?;
    require_whole_bound(&to_value, context.document)?;
    if value_is_empty(&from_value) || value_is_empty(&to_value) {
        return Ok(Value::Sequence(Vec::new()));
    }
    // Exact pairs compare at full decimal precision before narrowing to `i64`,
    // so an out-of-range descending pair still returns `()` rather than
    // rounding through `f64`.
    if let (Some(left), Some(right)) = (Exact::of_value(&from_value), Exact::of_value(&to_value)) {
        let (left, right) = (left.value, right.value);
        if left > right {
            return Ok(Value::Sequence(Vec::new()));
        }
        let (Ok(start), Ok(end)) = (i64::try_from(left), i64::try_from(right)) else {
            return Err(EvalError::new(
                "the bounds of a `to` range are outside the exact integer range",
            ));
        };
        return Ok(Value::Sequence(integer_range(start, end)?));
    }
    let items = match (
        range_endpoint(&from_value, context.document)?,
        range_endpoint(&to_value, context.document)?,
    ) {
        (RangeEndpoint::InRange(start), RangeEndpoint::InRange(end)) => integer_range(start, end)?,
        (RangeEndpoint::AboveMax, RangeEndpoint::InRange(_) | RangeEndpoint::BelowMin)
        | (RangeEndpoint::InRange(_), RangeEndpoint::BelowMin) => Vec::new(),
        _ => {
            return Err(EvalError::new(
                "the bounds of a `to` range are outside the exact integer range",
            ));
        }
    };
    Ok(Value::Sequence(items))
}

/// The items from `start` up to `end`, within the range and budget limits.
fn integer_range(start: i64, end: i64) -> Result<Vec<Item>, EvalError> {
    if start > end {
        return Ok(Vec::new());
    }

    // A range is materialised, so an absurd one would exhaust memory.
    let span = end.abs_diff(start);
    if span >= MAX_RANGE {
        return Err(EvalError::new(format!(
            "a `to` range of {} items exceeds the limit of {MAX_RANGE}",
            span.saturating_add(1)
        )));
    }

    // A range opens a scope of its own, so a bare `1 to 999999` starts a
    // fresh budget rather than drawing on one that was never opened, and a
    // range inside a `for` shares that loop's budget.
    let _scope = SequenceScope::enter()?;
    // `span < MAX_RANGE`, so `span + 1` cannot overflow `u64`.
    spend(span + 1)?;

    let mut items = Vec::new();
    for integer in start..=end {
        items.push(
            Exact {
                value: rust_decimal::Decimal::from(integer),
                integer: true,
            }
            .into_item(),
        );
    }
    Ok(items)
}

/// General equality (`=` / `!=`) between two atomized sequence items.
///
/// Numeric pairs compare numerically, so `NaN = NaN` is false and exact decimals
/// keep full precision. A number compares with a node or a string as doubles:
/// XPath 2.0 casts an untyped operand to `xs:double`, and this crate does not
/// tell an atomized node from a string, so both must give the node's answer.
fn general_items_equal(
    left: &Item,
    right: &Item,
    document: &Document,
    version: XPathVersion,
) -> bool {
    match (left, right) {
        (Item::Number(a, at), Item::Number(b, bt)) => {
            numeric::compare((*a, *at), (*b, *bt)) == Some(Ordering::Equal)
        }
        (Item::Number(n, _), other @ (Item::Node(_) | Item::String(_)))
        | (other @ (Item::Node(_) | Item::String(_)), Item::Number(n, _)) => {
            other.to_number_in(document, version) == *n
        }
        _ => left.to_xpath_string(document) == right.to_xpath_string(document),
    }
}

/// General relational comparison (`<`, `<=`, `>`, `>=`) between two sequence
/// items, keeping exact decimal precision when both items are exact numbers.
fn general_items_relational(
    op: BinaryOp,
    left: &Item,
    right: &Item,
    document: &Document,
    version: XPathVersion,
) -> bool {
    let ordering = match (left, right) {
        (Item::Number(a, at), Item::Number(b, bt)) => numeric::compare((*a, *at), (*b, *bt)),
        // Two texts compare by code point. Sequences exist only from XPath 2.0.
        (Item::Node(_) | Item::String(_), Item::Node(_) | Item::String(_)) => Some(
            left.to_xpath_string(document)
                .cmp(&right.to_xpath_string(document)),
        ),
        _ => left
            .to_number_in(document, version)
            .partial_cmp(&right.to_number_in(document, version)),
    };
    ordering.is_some_and(|ord| ordering_satisfies(op, ord))
}

/// Sorts a node-set into document order and removes duplicates.
fn sort_and_deduplicate(mut nodes: Vec<NodeId>, document: &Document) -> Vec<NodeId> {
    nodes.sort_unstable_by_key(|&n| document.order(n));
    nodes.dedup();
    nodes
}

/// Whether a value holds no items.
pub(super) fn value_is_empty(value: &Value) -> bool {
    match value {
        Value::NodeSet(nodes) => nodes.is_empty(),
        Value::Sequence(items) => items.is_empty(),
        _ => false,
    }
}

/// Extracts all nodes from a `Value::NodeSet` or a node-only `Value::Sequence`.
fn into_node_set(value: Value) -> Result<Vec<NodeId>, &'static str> {
    match value {
        Value::NodeSet(nodes) => Ok(nodes),
        Value::Sequence(items) => items
            .into_iter()
            .map(|item| match item {
                Item::Node(node) => Ok(node),
                other => Err(other.type_name()),
            })
            .collect(),
        other => Err(other.type_name()),
    }
}

/// `Expr::Path`'s evaluation, split from [`evaluate_path`] so that a non-node
/// [`EvalContext::context_item`] (set while `!` maps over an atomic or
/// function item) is checked before walking any context-dependent path.
///
/// Only a bare `.` (`PathStart::Context` with `ContextItem`) or an expression-rooted
/// path (`PathStart::Expr`, e.g. `$doc//a`) succeeds when `context_item` is
/// `Some`; leading `/` / `//` (`PathStart::Root`) and all axis steps (`self::node()`,
/// `child::*`, `@a`, `..`) raise `XPTY0020`.
fn evaluate_path_or_context_item(
    path: &PathExpr,
    context: &EvalContext<'_>,
) -> Result<Value, EvalError> {
    if path.steps.is_empty() {
        if let PathStart::Expr(expr, predicates) = &path.start {
            let value = evaluate(expr, context)?;
            if let Value::NodeSet(nodes) = value {
                let mut nodes = sort_and_deduplicate(nodes, context.document);
                for predicate in predicates {
                    nodes = filter_by_predicate(nodes, predicate, context)?;
                }
                return Ok(Value::NodeSet(nodes));
            }
            if !context.version.is_v2() {
                return Err(EvalError::new(format!(
                    "a path can only continue from a node-set, but the left side is a {}",
                    value.type_name()
                )));
            }
            let mut items = value.into_items();
            for predicate in predicates {
                items = filter_items_by_predicate(items, predicate, context)?;
            }
            return Ok(Value::Sequence(items));
        }
    }
    if let Some(item) = &context.context_item {
        match path.start {
            PathStart::Context => {
                if let [Step {
                    axis: Axis::SelfAxis,
                    node_test: NodeTest::ContextItem,
                    predicates,
                }] = path.steps.as_slice()
                {
                    if predicates.is_empty() {
                        return Ok(item_to_value(item.clone()));
                    }
                    let mut items = vec![item.clone()];
                    for predicate in predicates {
                        items = filter_items_by_predicate(items, predicate, context)?;
                    }
                    return Ok(Value::Sequence(items));
                }
            }
            PathStart::Root => {}
            PathStart::Expr(_, _) => return evaluate_path(path, context).map(Value::NodeSet),
        }
        return Err(EvalError::new(format!(
            "XPTY0020: this step needs the context item to be a node, but it is a {} \
             — the simple map operator `!` is mapping over a sequence that \
             is not all nodes",
            item.type_name()
        )));
    }
    Ok(Value::NodeSet(evaluate_path(path, context)?))
}

/// Applies one predicate to an XPath 2.0+ item sequence, preserving item types
/// and order.
fn filter_items_by_predicate(
    items: Vec<Item>,
    predicate: &Expr,
    context: &EvalContext<'_>,
) -> Result<Vec<Item>, EvalError> {
    let size = items.len();
    let mut kept = Vec::new();
    for (index, item) in items.into_iter().enumerate() {
        let mut inner = EvalContext {
            position: index + 1,
            size,
            ..context.clone()
        };
        match &item {
            Item::Node(node) => {
                inner.node = *node;
                inner.context_item = None;
            }
            _ => {
                inner.context_item = Some(item.clone());
            }
        }
        let value = evaluate(predicate, &inner)?;
        if predicate_matches(&value, index + 1)? {
            kept.push(item);
        }
    }
    Ok(kept)
}

fn evaluate_path(path: &PathExpr, context: &EvalContext<'_>) -> Result<Vec<NodeId>, EvalError> {
    let mut current = match &path.start {
        // The root of the document the context node belongs to, which is the
        // primary one unless `document()` has merged another in. `/invoice`
        // evaluated inside a loaded document must mean *that* document's root.
        PathStart::Root => vec![context.document.root_of(context.node)],
        PathStart::Context => vec![context.node],
        PathStart::Expr(expr, predicates) => {
            let value = evaluate(expr, context)?;
            match value {
                Value::NodeSet(nodes) => {
                    let mut nodes = sort_and_deduplicate(nodes, context.document);
                    for predicate in predicates {
                        nodes = filter_by_predicate(nodes, predicate, context)?;
                    }
                    nodes
                }
                Value::Sequence(mut items) => {
                    for predicate in predicates {
                        items = filter_items_by_predicate(items, predicate, context)?;
                    }
                    let nodes = into_node_set(Value::Sequence(items)).map_err(|type_name| {
                        EvalError::new(format!(
                            "a path can only continue from a node-set, but the left side is a {type_name}"
                        ))
                    })?;
                    sort_and_deduplicate(nodes, context.document)
                }
                other => {
                    return Err(EvalError::new(format!(
                        "a path can only continue from a node-set, but the left side is a {}",
                        other.type_name()
                    )))
                }
            }
        }
    };

    for step in &path.steps {
        current = evaluate_step(step, &current, context)?;
    }
    Ok(current)
}

fn evaluate_step(
    step: &Step,
    input: &[NodeId],
    context: &EvalContext<'_>,
) -> Result<Vec<NodeId>, EvalError> {
    // `following-sibling::*[1]` needs one node, not every sibling.
    let mut predicates = step.predicates.as_slice();
    let mut index = None;
    if let Some((Expr::Number(value, numeric_type), rest)) = predicates.split_first() {
        predicates = rest;
        index = literal_index(*value, *numeric_type, context);
        if index.is_none() {
            return Ok(Vec::new());
        }
    }

    let document = context.document;
    let mut output: Vec<NodeId> = Vec::new();
    for &node in input {
        // Axis order matters: a reverse axis numbers positions outwards from
        // the context node, so predicates must see it in that order.
        let mut candidates: Vec<NodeId> = match index {
            Some(index) => nth_on_axis(step, node, index, context)
                .into_iter()
                .collect(),
            None => collect_axis(document, node, step.axis)
                .into_iter()
                .filter(|&candidate| {
                    matches_node_test(document, candidate, step.axis, &step.node_test, context)
                })
                .collect(),
        };
        for predicate in predicates {
            candidates = filter_by_predicate(candidates, predicate, context)?;
        }
        output.extend(candidates);
    }

    Ok(sort_and_deduplicate(output, document))
}

/// A single numeric item selects by position. All other predicates use their
/// effective boolean value, which can itself be a type error.
fn predicate_matches(value: &Value, position: usize) -> Result<bool, EvalError> {
    let Some((number, ty)) = value.singleton_number() else {
        return value.effective_boolean_value().map_err(EvalError::new);
    };
    if let Some(exact) = Exact::of(ty) {
        return Ok(exact.value == rust_decimal::Decimal::from(position));
    }
    numeric::usize_to_f64(position)
        .map(|position| number == position)
        .ok_or_else(|| EvalError::new("a context position is too large to compare with a number"))
}

/// The zero-based index that a number written as a predicate selects, if it can
/// select anything: `[2]` is index 1, and `[0]` and `[1.5]` select nothing.
fn literal_index(
    value: f64,
    numeric_type: NumericType,
    context: &EvalContext<'_>,
) -> Option<usize> {
    let position = if let Some(exact) = context
        .version
        .is_v2()
        .then_some(numeric_type)
        .and_then(Exact::of)
    {
        exact
            .value
            .fract()
            .is_zero()
            .then(|| usize::try_from(exact.value).ok())
            .flatten()
    } else {
        numeric::f64_to_i64(value).and_then(|position| usize::try_from(position).ok())
    };
    position.and_then(|position| position.checked_sub(1))
}

/// Applies one predicate, giving each node the position it holds in the list.
fn filter_by_predicate(
    nodes: Vec<NodeId>,
    predicate: &Expr,
    context: &EvalContext<'_>,
) -> Result<Vec<NodeId>, EvalError> {
    if nodes.is_empty() {
        return Ok(nodes);
    }
    if let Expr::Number(value, numeric_type) = predicate {
        // Numeric literal predicates (`[1]`, `[250]`) depend only on position,
        // not the candidate node, so select the single matching node in O(1)
        // instead of rebuilding `EvalContext` for every candidate on the axis.
        return Ok(literal_index(*value, *numeric_type, context)
            .and_then(|index| nodes.get(index).copied())
            .into_iter()
            .collect());
    }
    let size = nodes.len();
    let mut kept = Vec::with_capacity(size);
    // Positions count from 1 and never pass `size`, so none can overflow.
    for (position, node) in (1..=size).zip(nodes) {
        let inner = context.focus(node, position, size);
        let value = evaluate(predicate, &inner)?;
        if predicate_matches(&value, position)? {
            kept.push(node);
        }
    }
    Ok(kept)
}

/// The node at `index` among those a step selects before its predicates,
/// looking no further along the axis than that node.
fn nth_on_axis(
    step: &Step,
    node: NodeId,
    index: usize,
    context: &EvalContext<'_>,
) -> Option<NodeId> {
    let document = context.document;
    axis_nodes(document, node, step.axis)
        .filter(|&n| matches_node_test(document, n, step.axis, &step.node_test, context))
        .nth(index)
}

/// The nodes on an axis, in axis order.
///
/// The same as [`axis_nodes`], without its cost for each node on the axes that
/// most steps use.
fn collect_axis(document: &Document, node: NodeId, axis: Axis) -> Vec<NodeId> {
    match axis {
        Axis::Child => document.children(node).to_vec(),
        Axis::Attribute => document.attributes(node).to_vec(),
        Axis::Descendant => document.descendants(node),
        Axis::DescendantOrSelf => document.descendants_or_self(node),
        _ => axis_nodes(document, node, axis).collect(),
    }
}

/// The nodes on an axis, in axis order, found one at a time as they are taken.
///
/// Reverse axes come back nearest-first; forward axes come back in document
/// order.
fn axis_nodes(
    document: &Document,
    node: NodeId,
    axis: Axis,
) -> Box<dyn Iterator<Item = NodeId> + '_> {
    let ancestors = |from| std::iter::successors(from, |&n| document.parent(n));
    match axis {
        Axis::SelfAxis => Box::new(std::iter::once(node)),
        Axis::Child => Box::new(document.children(node).iter().copied()),
        Axis::Attribute => Box::new(document.attributes(node).iter().copied()),
        Axis::Namespace => Box::new(document.namespaces(node).iter().copied()),
        Axis::Parent => Box::new(document.parent(node).into_iter()),
        Axis::Ancestor => Box::new(ancestors(document.parent(node))),
        Axis::AncestorOrSelf => Box::new(ancestors(Some(node))),
        Axis::Descendant => Box::new(document.descendants(node).into_iter()),
        Axis::DescendantOrSelf => Box::new(document.descendants_or_self(node).into_iter()),
        Axis::FollowingSibling | Axis::PrecedingSibling if has_no_siblings(document, node) => {
            Box::new(std::iter::empty())
        }
        Axis::FollowingSibling => Box::new(children_around(document, node).1.iter().copied()),
        // Reverse axis: nearest first.
        Axis::PrecedingSibling => Box::new(children_around(document, node).0.iter().rev().copied()),
        Axis::Following => {
            let mut open: Vec<_> = ancestors(Some(node))
                .map(|n| children_around(document, n).1.iter())
                .collect();
            // The nearest are visited first, so they go on top.
            open.reverse();
            Box::new(Following { document, open })
        }
        Axis::Preceding => {
            let mut open: Vec<_> = ancestors(Some(node))
                .map(|n| (None, children_around(document, n).0.iter()))
                .collect();
            open.reverse();
            Box::new(Preceding { document, open })
        }
    }
}

/// The `following` axis: after a node in document order, and not one of its
/// descendants. Attribute and namespace nodes are on neither this axis nor
/// `preceding`.
struct Following<'a> {
    document: &'a Document,
    /// Lists of nodes still to visit, each with its subtree; the last is next.
    open: Vec<std::slice::Iter<'a, NodeId>>,
}

impl Iterator for Following<'_> {
    type Item = NodeId;

    fn next(&mut self) -> Option<NodeId> {
        loop {
            if let Some(&node) = self.open.last_mut()?.next() {
                self.open.push(self.document.children(node).iter());
                return Some(node);
            }
            self.open.pop();
        }
    }
}

/// The `preceding` axis, nearest first: before a node in document order, and
/// not one of its ancestors.
struct Preceding<'a> {
    document: &'a Document,
    /// Lists of nodes still to visit from the end, each with the parent to give
    /// after them, unless that is an ancestor of the starting node.
    open: Vec<(Option<NodeId>, std::slice::Iter<'a, NodeId>)>,
}

impl Iterator for Preceding<'_> {
    type Item = NodeId;

    fn next(&mut self) -> Option<NodeId> {
        loop {
            let (parent, nodes) = self.open.last_mut()?;
            if let Some(&node) = nodes.next_back() {
                let children = self.document.children(node).iter();
                self.open.push((Some(node), children));
                continue;
            }
            let parent = *parent;
            self.open.pop();
            if parent.is_some() {
                return parent;
            }
        }
    }
}

/// Attribute and namespace nodes have no siblings, by definition of the sibling
/// axes, even though they have a parent.
fn has_no_siblings(document: &Document, node: NodeId) -> bool {
    matches!(
        document.kind(node),
        NodeKind::Attribute | NodeKind::Namespace
    )
}

/// The children of a node's parent that come before the node, and those that
/// come after it, in document order. Every child comes after an attribute.
///
/// Children are in document order, so this searches instead of scanning: a
/// scan would make a rule that looks at its neighbour quadratic.
fn children_around(document: &Document, node: NodeId) -> (&[NodeId], &[NodeId]) {
    let Some(parent) = document.parent(node) else {
        return (&[], &[]);
    };
    let children = document.children(parent);
    let order = document.order(node);
    let before = children.partition_point(|&child| document.order(child) < order);
    let through = children.partition_point(|&child| document.order(child) <= order);
    (&children[..before], &children[through..])
}

/// The node kind an axis principally yields.
///
/// The attribute and namespace axes yield their own kinds; every other axis
/// yields elements. This is what makes `child::foo` mean "element named foo"
/// while `attribute::foo` means "attribute named foo".
const fn principal_kind(axis: Axis) -> NodeKind {
    match axis {
        Axis::Attribute => NodeKind::Attribute,
        Axis::Namespace => NodeKind::Namespace,
        _ => NodeKind::Element,
    }
}

// This runs for every node of every step. As a call it made `child::*` take 1.6
// times as long, and having more than one caller stops the compiler inlining it.
#[allow(clippy::inline_always)]
#[inline(always)]
pub(crate) fn matches_node_test(
    document: &Document,
    node: NodeId,
    axis: Axis,
    test: &NodeTest,
    context: &EvalContext<'_>,
) -> bool {
    let kind = document.kind(node);
    match test {
        NodeTest::AnyNode | NodeTest::ContextItem => true,
        NodeTest::Text => kind == NodeKind::Text,
        NodeTest::Comment => kind == NodeKind::Comment,
        NodeTest::ProcessingInstruction(target) => {
            kind == NodeKind::ProcessingInstruction
                && match target {
                    None => true,
                    Some(wanted) => document.name(node).is_some_and(|n| &n.local == wanted),
                }
        }
        // A kind test names the kind outright, so unlike `*` it does not
        // depend on the axis: `child::attribute()` selects nothing, because
        // the child axis yields no attributes.
        NodeTest::Kind {
            kind: wanted,
            name: None,
        } => kind == *wanted,
        NodeTest::Kind {
            kind: wanted,
            name: Some(name),
        } => {
            if kind != *wanted {
                return false;
            }
            let uri = match &name.prefix {
                Some(prefix) => match context.namespaces.resolve(prefix) {
                    Some(uri) => Some(uri),
                    None => return false,
                },
                // As everywhere else here, an unprefixed name is in no
                // namespace; there is no default namespace to fall back on.
                None => None,
            };
            document
                .name(node)
                .is_some_and(|actual| actual.matches_parts(uri, &name.local))
        }
        NodeTest::Wildcard => kind == principal_kind(axis),
        NodeTest::LocalNameWildcard(local) => {
            kind == principal_kind(axis)
                && document.name(node).is_some_and(|name| name.local == *local)
        }
        NodeTest::NamespaceWildcard(prefix) => {
            kind == principal_kind(axis)
                && match context.namespaces.resolve(prefix) {
                    // An undeclared prefix cannot match anything. The schema
                    // compiler rejects these, so reaching here means the
                    // expression was evaluated outside a compiled schema.
                    None => false,
                    Some(uri) => document
                        .name(node)
                        .is_some_and(|n| n.uri.as_deref() == Some(uri)),
                }
        }
        NodeTest::Name(name) => {
            if kind != principal_kind(axis) {
                return false;
            }
            // On the namespace axis the "name" of a node is its prefix, in no
            // namespace: a prefixed name test (`namespace::p:foo`) or non-empty
            // EQName (`namespace::Q{urn:x}foo`) matches no namespace node.
            if axis == Axis::Namespace {
                return name.prefix.is_none()
                    && name.uri.as_deref().is_none_or(str::is_empty)
                    && document.name(node).is_some_and(|n| n.local == name.local);
            }
            // An EQName (`Q{uri}local`) already carries its namespace URI —
            // nothing to resolve — and treats an empty braced URI literal
            // the same as no namespace, matching `Q{}local`'s own meaning.
            let uri = match &name.uri {
                Some(uri) if uri.is_empty() => None,
                Some(uri) => Some(uri.as_str()),
                None => match &name.prefix {
                    Some(prefix) => match context.namespaces.resolve(prefix) {
                        Some(uri) => Some(uri),
                        None => return false,
                    },
                    // XPath 1.0: an unprefixed name is in no namespace.
                    None => None,
                },
            };
            document
                .name(node)
                .is_some_and(|n| n.matches_parts(uri, &name.local))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xpath::{parse, Namespaces, Variables, XPathVersion};

    fn eval(source: &str, expression: &str) -> Value {
        let document = Document::from_str(source).unwrap();
        let expr = parse(expression).unwrap();
        let variables = Variables::new();
        let namespaces = Namespaces::new();
        let context = EvalContext::new(
            &document,
            document.document_element().unwrap(),
            &variables,
            &namespaces,
        );
        evaluate(&expr, &context).unwrap()
    }

    fn number(source: &str, expression: &str) -> f64 {
        let document = Document::from_str(source).unwrap();
        eval(source, expression).to_number(&document)
    }

    fn boolean(source: &str, expression: &str) -> bool {
        eval(source, expression).to_boolean()
    }

    fn text(source: &str, expression: &str) -> String {
        let document = Document::from_str(source).unwrap();
        eval(source, expression).to_xpath_string(&document)
    }

    const DOC: &str = "<a><b id='1'>one</b><b id='2'>two</b><c><d/></c></a>";

    /// Evaluates under `version`, returning the error message if any.
    fn eval_error(version: XPathVersion, expression: &str) -> Option<String> {
        let document = Document::from_str(DOC).unwrap();
        let expr = parse(expression).unwrap();
        let variables = Variables::new();
        let namespaces = Namespaces::new();
        let context = EvalContext::new(
            &document,
            document.document_element().unwrap(),
            &variables,
            &namespaces,
        )
        .with_version(version);
        evaluate(&expr, &context).err().map(|e| e.message)
    }

    #[test]
    fn functions_from_a_later_version_are_unknown_at_runtime() {
        // The compiler refuses these first; a direct evaluate() call must too.
        let v1 = eval_error(XPathVersion::V1, "upper-case('a')").unwrap();
        assert!(v1.contains("is an XPath 2.0 function"), "{v1}");
        let v2 = eval_error(XPathVersion::V2, "for-each((), ())").unwrap();
        assert!(v2.contains("XPath 3.0"), "{v2}");
        assert_eq!(eval_error(XPathVersion::V2, "upper-case('a')"), None);
    }

    #[test]
    fn following_and_preceding_stop_at_a_subtree_boundary() {
        // `d` is the last node of `c`'s subtree and of `a`'s.
        assert_eq!(number(DOC, "count(c/following::node())"), 0.0);
        assert_eq!(number(DOC, "count(c/d/preceding::*)"), 2.0);
        assert_eq!(number(DOC, "count(b[1]/following::*)"), 3.0);
    }

    #[test]
    fn axes_stop_exactly_at_a_subtree_that_ends_in_text() {
        // Here `c`'s subtree ends with its text node rather than with a
        // namespace node, so an off-by-one at its end would show.
        let source = "<a><c>t</c></a>";
        assert_eq!(number(source, "count(c/following::node())"), 0.0);
        assert_eq!(number(source, "count(c/text()/preceding::node())"), 0.0);
    }

    #[test]
    fn the_sequence_budget_starts_afresh_for_each_evaluation() {
        // Each evaluation spends 900 000 of the 10 000 000-item budget; twelve
        // of them only fit because the budget resets once a scope closes.
        for _ in 0..12 {
            assert_eq!(eval_error(XPathVersion::V2, "count(1 to 900000)"), None);
        }
    }

    #[test]
    fn lang_reads_only_xml_lang() {
        assert!(!boolean("<a lang='en'/>", "lang('en')"));
        assert!(!boolean("<a xml:space='preserve'/>", "lang('preserve')"));
        assert!(boolean("<a xml:lang='en-GB'/>", "lang('en')"));
    }

    #[test]
    fn whitespace_may_surround_an_axis_separator() {
        assert_eq!(number(DOC, "count(child :: b)"), 2.0);
    }

    #[test]
    fn sequential_groups_do_not_accumulate_nesting_depth() {
        // Each group opens and closes one level. If closing did not count,
        // twenty groups plus the chain itself would pass the limit of 32.
        let expression = vec!["(1)"; 20].join(" + ");
        assert_eq!(number(DOC, &expression), 20.0);
    }

    #[test]
    fn numbers_far_from_one_print_without_an_exponent() {
        assert_eq!(text(DOC, "1 div 10000000"), "0.0000001");
        assert_eq!(
            text(DOC, "100000000000 * 100000000000"),
            "10000000000000000000000"
        );
        assert_eq!(text(DOC, "-1 div 10000000"), "-0.0000001");
        assert_eq!(text(DOC, "1 div 4"), "0.25");
    }

    #[test]
    fn a_position_predicate_needs_an_exact_match() {
        // 1 + 2^-52 is a different number from 1, so it selects nothing.
        assert_eq!(number(DOC, "count(b[1.0000000000000002])"), 0.0);
        assert_eq!(number(DOC, "count(b[1.0])"), 1.0);
    }

    #[test]
    fn id_matches_only_id_attributes() {
        let source = "<a><b k='x'/><b id='y'/><b xml:id='z'/></a>";
        assert_eq!(number(source, "count(id('x'))"), 0.0);
        assert_eq!(number(source, "count(id('y z'))"), 2.0);
    }

    #[test]
    fn equality_converts_by_the_xpath_one_precedence() {
        // A node-set against a number compares each node's number.
        assert!(boolean("<a><n>2</n><n>x</n></a>", "n = 2"));
        assert!(!boolean("<a><n>2</n></a>", "n = 3"));
        assert!(boolean("<a><n>2</n><n>3</n></a>", "n != 2"));
        assert!(!boolean("<a><n>2</n></a>", "n != 2"));
        // Neither side a node-set: a boolean on either side wins, then a number.
        assert!(boolean(DOC, "true() = 'x'"));
        assert!(boolean(DOC, "'x' = true()"));
        assert!(boolean(DOC, "1 = '1.0'"));
        assert!(boolean(DOC, "'1.0' = 1"));
    }

    fn with_exhausted_sequence_budget<T>(
        run: impl FnOnce() -> Result<T, EvalError>,
    ) -> Result<T, EvalError> {
        SEQUENCE_DEPTH.with(|depth| depth.set(1));
        SEQUENCE_WORK.with(|work| work.set(0));
        let result = run();
        SEQUENCE_DEPTH.with(|depth| depth.set(0));
        SEQUENCE_WORK.with(|work| work.set(0));
        result
    }

    #[test]
    fn every_multiplying_construct_refuses_an_exhausted_shared_budget() {
        let document = Document::from_str("<a/>").unwrap();
        let variables = Variables::new();
        let namespaces = Namespaces::new();
        let context = EvalContext::new(
            &document,
            document.document_element().unwrap(),
            &variables,
            &namespaces,
        )
        .with_version(XPathVersion::V3);
        let item = Item::Number(1.0, NumericType::Double);
        let unary = FunctionItem::Named {
            name: "string".into(),
            arity: 1,
        };
        let binary = FunctionItem::Named {
            name: "concat".into(),
            arity: 2,
        };

        assert!(with_exhausted_sequence_budget(|| {
            for_each(vec![item.clone()], &unary, &context)
        })
        .is_err());
        assert!(with_exhausted_sequence_budget(|| {
            filter(vec![item.clone()], &unary, &context)
        })
        .is_err());
        assert!(with_exhausted_sequence_budget(|| {
            fold_left(
                vec![item.clone()],
                Value::String(String::new()),
                &binary,
                &context,
            )
        })
        .is_err());
        assert!(with_exhausted_sequence_budget(|| {
            fold_right(
                vec![item.clone()],
                Value::String(String::new()),
                &binary,
                &context,
            )
        })
        .is_err());
        assert!(with_exhausted_sequence_budget(|| {
            for_each_pair(vec![item.clone()], vec![item.clone()], &binary, &context)
        })
        .is_err());

        for expression in [
            "(1) ! .",
            "for $x in 1 return $x",
            "some $x in 1 satisfies true()",
        ] {
            let parsed = parse(expression).unwrap();
            assert!(with_exhausted_sequence_budget(|| evaluate(&parsed, &context)).is_err());
        }
    }

    #[test]
    fn child_axis_selects_named_children() {
        assert_eq!(number(DOC, "count(b)"), 2.0);
        assert_eq!(number(DOC, "count(child::b)"), 2.0);
    }

    #[test]
    fn descendant_axis_reaches_grandchildren() {
        assert_eq!(number(DOC, "count(descendant::*)"), 4.0);
        assert_eq!(number(DOC, "count(.//d)"), 1.0);
    }

    #[test]
    fn attribute_axis_needs_the_attribute_principal_type() {
        assert_eq!(number(DOC, "count(b/@id)"), 2.0);
        // `b/id` is an element test, so it matches nothing.
        assert_eq!(number(DOC, "count(b/id)"), 0.0);
    }

    #[test]
    fn parent_and_ancestor_axes() {
        assert_eq!(number(DOC, "count(c/d/parent::c)"), 1.0);
        assert_eq!(number(DOC, "count(c/d/ancestor::*)"), 2.0);
        assert_eq!(number(DOC, "count(c/d/ancestor-or-self::*)"), 3.0);
    }

    #[test]
    fn sibling_axes_are_side_specific() {
        assert_eq!(number(DOC, "count(c/preceding-sibling::*)"), 2.0);
        assert_eq!(number(DOC, "count(b[1]/following-sibling::*)"), 2.0);
    }

    #[test]
    fn following_and_preceding_exclude_ancestors_and_descendants() {
        assert_eq!(number(DOC, "count(b[1]/following::*)"), 3.0);
        assert_eq!(number(DOC, "count(c/d/preceding::*)"), 2.0);
    }

    /// Every axis from every node, against its definition in terms of document
    /// order and ancestors.
    #[test]
    fn each_axis_agrees_with_its_definition() {
        let source = r#"<a xmlns:p="urn:p" x="1">t<b y="2"><c/>u<c z="3"><d/></c></b><!--n--><b/><e><f/><f/>v</e></a>"#;
        let document = Document::from_str(source).unwrap();
        let all = document.all_nodes_in_document_order();
        let in_tree = |&n: &NodeId| !has_no_siblings(&document, n);
        let (variables, namespaces) = (Variables::new(), Namespaces::new());
        let context = EvalContext::new(&document, document.root(), &variables, &namespaces);
        for &node in &all {
            let above = document.ancestors(node);
            let select = |wanted: &dyn Fn(NodeId) -> bool| -> Vec<NodeId> {
                let tree = all.iter().copied().filter(in_tree);
                tree.filter(|&n| wanted(n)).collect()
            };
            let after = |n| document.order(n) > document.order(node);
            let before = |n| document.order(n) < document.order(node);
            let below = |n| document.is_descendant_of(n, node);
            let beside = |n| in_tree(&node) && document.parent(n) == document.parent(node);
            for (axis, reverse, expected) in [
                (Axis::SelfAxis, false, vec![node]),
                (
                    Axis::Parent,
                    false,
                    document.parent(node).into_iter().collect(),
                ),
                (Axis::Child, false, document.children(node).to_vec()),
                (Axis::Attribute, false, document.attributes(node).to_vec()),
                (Axis::Namespace, false, document.namespaces(node).to_vec()),
                (
                    Axis::DescendantOrSelf,
                    false,
                    [vec![node], select(&below)].concat(),
                ),
                (
                    Axis::AncestorOrSelf,
                    true,
                    [select(&|n| above.contains(&n)), vec![node]].concat(),
                ),
                (Axis::Descendant, false, select(&below)),
                (Axis::Ancestor, true, select(&|n| above.contains(&n))),
                (Axis::Following, false, select(&|n| after(n) && !below(n))),
                (
                    Axis::Preceding,
                    true,
                    select(&|n| before(n) && !above.contains(&n)),
                ),
                (
                    Axis::FollowingSibling,
                    false,
                    select(&|n| after(n) && beside(n)),
                ),
                (
                    Axis::PrecedingSibling,
                    true,
                    select(&|n| before(n) && beside(n)),
                ),
            ] {
                let step = Step {
                    axis,
                    node_test: NodeTest::AnyNode,
                    predicates: Vec::new(),
                };
                let mut found = collect_axis(&document, node, axis);
                for (index, &wanted) in found.iter().enumerate() {
                    let one = nth_on_axis(&step, node, index, &context);
                    assert_eq!(one, Some(wanted), "{axis:?}[{index}] of {node:?}");
                }
                if reverse {
                    found.reverse();
                }
                assert_eq!(found, expected, "{axis:?} of {node:?}");
            }
        }
    }

    /// Comparing two lists gives what trying every pair gives.
    #[test]
    fn comparing_two_lists_agrees_with_trying_every_pair() {
        let lists = [
            "", "1", "2", "x", "1 1", "1 2", "2 1", "x 2", "x x", "-0", "0 3",
        ];
        for left in lists {
            for right in lists {
                let list = |tag: &str, items: &str| -> String {
                    let items = items.split_whitespace();
                    items
                        .map(|i| ["<", tag, ">", i, "</", tag, ">"].concat())
                        .collect()
                };
                let source = format!("<r>{}{}</r>", list("a", left), list("b", right));
                let pairs = |holds: &dyn Fn(&str, &str) -> bool| {
                    left.split_whitespace()
                        .any(|a| right.split_whitespace().any(|b| holds(a, b)))
                };
                let n = |text: &str| text.parse::<f64>().unwrap_or(f64::NAN);
                for (op, expected) in [
                    ("=", pairs(&|a, b| a == b)),
                    ("!=", pairs(&|a, b| a != b)),
                    ("<", pairs(&|a, b| n(a) < n(b))),
                    ("<=", pairs(&|a, b| n(a) <= n(b))),
                    (">", pairs(&|a, b| n(a) > n(b))),
                    (">=", pairs(&|a, b| n(a) >= n(b))),
                ] {
                    let test = format!("a {op} b");
                    assert_eq!(boolean(&source, &test), expected, "{source}: {test}");
                }
            }
        }
    }

    #[test]
    fn predicates_number_positions_from_one() {
        assert_eq!(text(DOC, "b[1]"), "one");
        assert_eq!(text(DOC, "b[2]"), "two");
        assert_eq!(text(DOC, "b[last()]"), "two");
        assert_eq!(number(DOC, "count(b[position() = 1])"), 1.0);
        assert_eq!(number(DOC, "count(b[0.9999999999999999])"), 0.0);
    }

    #[test]
    fn reverse_axis_predicates_count_outwards() {
        // The nearest preceding sibling of `c` is the second `b`, not the first.
        assert_eq!(text(DOC, "c/preceding-sibling::b[1]"), "two");
    }

    #[test]
    fn node_set_equality_is_existential() {
        // One of the two `b` elements has id 1, so this is true, and yet the
        // negation is also true because the other one does not.
        assert!(boolean(DOC, "b/@id = '1'"));
        assert!(boolean(DOC, "b/@id != '1'"));
    }

    #[test]
    fn empty_node_set_compares_false_both_ways() {
        assert!(!boolean(DOC, "nothing = 'x'"));
        assert!(!boolean(DOC, "nothing != 'x'"));
    }

    #[test]
    fn relational_comparison_is_numeric() {
        assert!(boolean(DOC, "b/@id > 1"));
        assert!(!boolean(DOC, "b/@id > 2"));
        // A non-numeric string becomes NaN, and NaN fails every comparison.
        assert!(!boolean(DOC, "'x' > 0"));
    }

    #[test]
    fn a_node_set_against_a_boolean_converts_rather_than_iterating() {
        // XPath 1.0 section 3.4. `boolean()` the node-set, then compare the
        // two booleans as numbers: true is 1, false is 0.
        //
        // The empty node-set is the case that separates this from the
        // existential rule the other operand types use. An existential walk
        // over no nodes is false whatever the comparison; the conversion
        // rule gives `0 >= 0`, which is true.
        assert!(boolean(DOC, "nothing >= false()"));
        assert!(boolean(DOC, "nothing < true()"));
        assert!(!boolean(DOC, "nothing > false()"));
        assert!(!boolean(DOC, "nothing >= true()"));

        // A non-empty node-set is `true`, whatever the nodes contain, so the
        // string values never enter into it.
        assert!(boolean(DOC, "b >= false()"));
        assert!(boolean(DOC, "b > false()"));
        assert!(!boolean(DOC, "b < true()"));
        assert!(boolean(DOC, "b >= true()"));
    }

    #[test]
    fn sum_of_an_empty_node_set_is_positive_zero() {
        assert_eq!(number(DOC, "sum(nothing)"), 0.0);
        assert!(number(DOC, "sum(nothing)").is_sign_positive());

        // `0.0 == -0.0` is true in IEEE 754, so the equality above passes
        // either way and proves nothing on its own. Division is what makes
        // the sign observable, and it is how the bug reached daylight.
        assert_eq!(number(DOC, "1 div sum(nothing)"), f64::INFINITY);
        assert_eq!(number(DOC, "-1 div sum(nothing)"), f64::NEG_INFINITY);
    }

    #[test]
    fn arithmetic_follows_ieee_754() {
        assert_eq!(number(DOC, "1 div 0"), f64::INFINITY);
        assert!(number(DOC, "0 div 0").is_nan());
        assert_eq!(number(DOC, "5 mod 3"), 2.0);
        assert_eq!(number(DOC, "-5 mod 3"), -2.0);
    }

    #[test]
    fn union_merges_into_document_order() {
        assert_eq!(number(DOC, "count(b | c)"), 3.0);
        // A node in both operands appears once.
        assert_eq!(number(DOC, "count(b | b)"), 2.0);
    }

    #[test]
    fn union_of_non_node_sets_is_an_error() {
        let document = Document::from_str(DOC).unwrap();
        let expr = parse("1 | 2").unwrap();
        let variables = Variables::new();
        let namespaces = Namespaces::new();
        let context = EvalContext::new(&document, document.root(), &variables, &namespaces);
        assert!(evaluate(&expr, &context).is_err());
    }

    #[test]
    fn string_functions() {
        assert_eq!(text(DOC, "concat('a', 'b')"), "ab");
        assert_eq!(text(DOC, "substring('12345', 2, 3)"), "234");
        assert_eq!(text(DOC, "substring('12345', 1.5, 2.6)"), "234");
        assert_eq!(text(DOC, "substring-before('a/b', '/')"), "a");
        assert_eq!(text(DOC, "substring-after('a/b', '/')"), "b");
        assert_eq!(text(DOC, "normalize-space('  a  b ')"), "a b");
        assert_eq!(text(DOC, "translate('bar', 'abc', 'ABC')"), "BAr");
        assert_eq!(number(DOC, "string-length('abc')"), 3.0);
        assert!(boolean(DOC, "starts-with('abc', 'a')"));
        assert!(boolean(DOC, "contains('abc', 'b')"));
    }

    #[test]
    fn numeric_functions() {
        assert_eq!(number(DOC, "sum(b/@id)"), 3.0);
        assert_eq!(number(DOC, "floor(1.9)"), 1.0);
        assert_eq!(number(DOC, "ceiling(1.1)"), 2.0);
        assert_eq!(number(DOC, "round(1.5)"), 2.0);
        assert_eq!(number(DOC, "round(-1.5)"), -1.0);
        assert_eq!(number(DOC, "1 div round(-0.5)"), f64::NEG_INFINITY);
        assert_eq!(number(DOC, "1 div round(-0)"), f64::NEG_INFINITY);
        assert_eq!(number(DOC, "round(0.49999999999999994)"), 0.0);
        assert_eq!(
            number(DOC, "round(4503599627370497)"),
            4_503_599_627_370_497.0
        );
    }

    #[test]
    fn name_functions_use_the_context_node() {
        assert_eq!(text(DOC, "name()"), "a");
        assert_eq!(text(DOC, "local-name(b[1])"), "b");
        assert_eq!(text(DOC, "name(b[2]/@id)"), "id");
    }

    #[test]
    fn unbound_variable_is_an_error_not_an_empty_node_set() {
        let document = Document::from_str(DOC).unwrap();
        let expr = parse("$missing").unwrap();
        let variables = Variables::new();
        let namespaces = Namespaces::new();
        let context = EvalContext::new(&document, document.root(), &variables, &namespaces);
        let error = evaluate(&expr, &context).unwrap_err();
        assert!(error.message.contains("$missing"), "{error}");
    }

    #[test]
    fn variables_resolve_when_bound() {
        let document = Document::from_str(DOC).unwrap();
        let expr = parse("$n + 1").unwrap();
        let mut variables = Variables::new();
        variables.bind("n", Value::Number(41.0, NumericType::Double));
        let namespaces = Namespaces::new();
        let context = EvalContext::new(&document, document.root(), &variables, &namespaces);
        assert_eq!(
            evaluate(&expr, &context).unwrap(),
            Value::Number(42.0, NumericType::Double)
        );

        let missing = parse("$missing").unwrap();
        let error = evaluate(&missing, &context).unwrap_err();
        assert!(error.message.contains("bound here: n"));
    }

    #[test]
    fn prefixed_names_resolve_through_the_namespace_bindings() {
        let document = Document::from_str(r#"<a xmlns="urn:n"><b/></a>"#).unwrap();
        let mut namespaces = Namespaces::new();
        namespaces.insert("p", "urn:n");
        let variables = Variables::new();
        let context = EvalContext::new(
            &document,
            document.document_element().unwrap(),
            &variables,
            &namespaces,
        );

        let prefixed = parse("count(p:b)").unwrap();
        assert_eq!(
            evaluate(&prefixed, &context).unwrap(),
            Value::Number(1.0, NumericType::Double)
        );

        // An unprefixed name is in no namespace, so it matches nothing here.
        let bare = parse("count(b)").unwrap();
        assert_eq!(
            evaluate(&bare, &context).unwrap(),
            Value::Number(0.0, NumericType::Double)
        );
    }

    #[test]
    fn text_and_comment_node_tests() {
        let source = "<a>x<!--c--><?pi d?></a>";
        assert_eq!(number(source, "count(text())"), 1.0);
        assert_eq!(number(source, "count(comment())"), 1.0);
        assert_eq!(number(source, "count(processing-instruction())"), 1.0);
        assert_eq!(number(source, "count(processing-instruction('pi'))"), 1.0);
        assert_eq!(
            number(source, "count(processing-instruction('other'))"),
            0.0
        );
        assert_eq!(number(source, "count(node())"), 3.0);
    }

    #[test]
    fn absolute_paths_start_at_the_root() {
        assert_eq!(number(DOC, "count(/a/b)"), 2.0);
        assert_eq!(number(DOC, "count(//b)"), 2.0);
        assert_eq!(number(DOC, "count(/)"), 1.0);
    }

    #[test]
    fn boolean_operators_short_circuit() {
        // The right operand would raise an unbound-variable error if it ran.
        let document = Document::from_str(DOC).unwrap();
        let variables = Variables::new();
        let namespaces = Namespaces::new();
        let context = EvalContext::new(&document, document.root(), &variables, &namespaces);
        let expr = parse("false() and $missing").unwrap();
        assert_eq!(evaluate(&expr, &context).unwrap(), Value::Boolean(false));
        let expr = parse("true() or $missing").unwrap();
        assert_eq!(evaluate(&expr, &context).unwrap(), Value::Boolean(true));
    }

    #[test]
    fn lang_matches_inherited_xml_lang() {
        let source = r#"<a xml:lang="en"><b/></a>"#;
        assert!(boolean(source, "b[lang('en')]"));
        assert!(!boolean(source, "b[lang('fr')]"));
    }

    #[test]
    fn wrong_arity_is_an_error_not_a_panic() {
        // Found by the fuzz_xpath target: `not()` parses fine, and the
        // evaluator used to index args[0] on the strength of the schema
        // compiler having checked arity — which it has not, on this path.
        let document = Document::from_str(DOC).unwrap();
        let variables = Variables::new();
        let namespaces = Namespaces::new();
        let context = EvalContext::new(&document, document.root(), &variables, &namespaces);

        for source in [
            "not()",
            "translate('a')",
            "substring('a')",
            "concat('a')",
            "boolean()",
        ] {
            let expr = parse(source).unwrap();
            let error =
                evaluate(&expr, &context).expect_err(&format!("{source} should be an arity error"));
            assert!(error.message.contains("argument"), "{source}: {error}");
        }
    }

    #[test]
    fn id_function_finds_elements_by_id_attribute() {
        assert_eq!(number(DOC, "count(id('1'))"), 1.0);
        assert_eq!(number(DOC, "count(id('1 2'))"), 2.0);
    }

    #[test]
    fn internal_value_axis_and_temporal_edges_are_total() {
        assert_eq!(item_to_value(Item::Boolean(true)), Value::Boolean(true));
        assert!(evaluate(
            &parse("'a' to 1").unwrap(),
            &EvalContext::new(
                &Document::from_str("<a/>").unwrap(),
                NodeId(0),
                &Variables::new(),
                &Namespaces::new(),
            )
        )
        .is_err());

        let document = Document::from_str(r#"<a xmlns:p="urn:p" id="x"><p:b/><c/></a>"#).unwrap();
        let element = document.document_element().unwrap();
        let p_element = document.children(element)[0];
        let namespace = document.namespaces(element)[0];
        let variables = Variables::new();
        let mut namespaces = Namespaces::new();
        let context = EvalContext::new(&document, element, &variables, &namespaces);

        assert!(!matches_node_test(
            &document,
            p_element,
            Axis::Child,
            &NodeTest::Name(super::super::ast::NameTest::parse("missing:b")),
            &context,
        ));
        assert!(!matches_node_test(
            &document,
            p_element,
            Axis::Child,
            &NodeTest::NamespaceWildcard("missing".into()),
            &context,
        ));
        assert!(matches_node_test(
            &document,
            namespace,
            Axis::Namespace,
            &NodeTest::Name(super::super::ast::NameTest::parse(
                &document.name(namespace).unwrap().local,
            )),
            &context,
        ));

        namespaces.insert("p", "urn:p");
        let context = EvalContext::new(&document, element, &variables, &namespaces);
        assert!(matches_node_test(
            &document,
            p_element,
            Axis::Child,
            &NodeTest::NamespaceWildcard("p".into()),
            &context,
        ));

        let day = Duration::parse("P1D", DurationKind::DayTime).unwrap();
        let month = Duration::parse("P1M", DurationKind::YearMonth).unwrap();
        let day_value = Value::Sequence(vec![Item::Duration(day)]);
        let month_value = Value::Sequence(vec![Item::Duration(month)]);
        let number = Value::Number(2.0, NumericType::Double);
        assert!(scale_duration(
            BinaryOp::Multiply,
            &day_value,
            &month_value,
            &document,
            XPathVersion::V2
        )
        .is_err());
        assert!(scale_duration(
            BinaryOp::Divide,
            &day_value,
            &month_value,
            &document,
            XPathVersion::V2
        )
        .is_err());
        assert!(scale_duration(
            BinaryOp::Divide,
            &number,
            &day_value,
            &document,
            XPathVersion::V2
        )
        .is_err());
        assert!(scale_duration(
            BinaryOp::Multiply,
            &day_value,
            &Value::String("not a number".into()),
            &document,
            XPathVersion::V2,
        )
        .is_err());

        assert_eq!(
            temporal_kind_of(&Value::String("x".into()), &Value::String("y".into())),
            TemporalKind::DateTime
        );
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn internal_type_comparison_and_path_errors_cover_every_result_shape() {
        let document = Document::from_str("<a><b/></a>").unwrap();
        let variables = Variables::new();
        let namespaces = Namespaces::new();
        let context = EvalContext::new(
            &document,
            document.document_element().unwrap(),
            &variables,
            &namespaces,
        );
        let optional_string = SequenceType {
            item_type: ItemType::Atomic("xs:string".into()),
            occurrence: Occurrence::ZeroOrOne,
        };
        let required_string = SequenceType {
            item_type: ItemType::Atomic("xs:string".into()),
            occurrence: Occurrence::One,
        };
        let empty = Value::Sequence(Vec::new());
        assert_eq!(
            evaluate_type_op(TypeOp::CastAs, &empty, &optional_string, &context).unwrap(),
            empty
        );
        assert_eq!(
            evaluate_type_op(TypeOp::CastableAs, &empty, &optional_string, &context).unwrap(),
            Value::Boolean(true)
        );
        assert!(evaluate_type_op(TypeOp::CastAs, &empty, &required_string, &context).is_err());
        assert_eq!(
            evaluate_type_op(TypeOp::CastableAs, &empty, &required_string, &context).unwrap(),
            Value::Boolean(false)
        );

        let many = Value::Sequence(vec![Item::String("a".into()), Item::String("b".into())]);
        assert!(evaluate_type_op(TypeOp::CastAs, &many, &required_string, &context).is_err());
        assert_eq!(
            evaluate_type_op(TypeOp::CastableAs, &many, &required_string, &context).unwrap(),
            Value::Boolean(false)
        );
        let node_type = SequenceType {
            item_type: ItemType::Node {
                kind: Some(NodeKind::Element),
                name: None,
            },
            occurrence: Occurrence::One,
        };
        assert!(evaluate_type_op(
            TypeOp::CastAs,
            &Value::String("a".into()),
            &node_type,
            &context,
        )
        .is_err());

        let named_node = ItemType::Node {
            kind: Some(NodeKind::Element),
            name: Some(super::super::ast::NameTest::parse("missing:b")),
        };
        assert!(!matches_item_type(
            &Item::String("b".into()),
            &named_node,
            &context
        ));
        assert!(!matches_item_type(
            &Item::Node(document.root()),
            &named_node,
            &context
        ));
        assert!(!matches_item_type(
            &Item::Node(document.children(document.document_element().unwrap())[0]),
            &named_node,
            &context
        ));

        for (text, ty) in [
            ("not-a-date", "date"),
            ("not-a-date-time", "dateTime"),
            ("not-a-time", "time"),
            ("not-a-duration", "dayTimeDuration"),
            ("not-a-duration", "yearMonthDuration"),
            ("x", "unknown"),
        ] {
            assert!(cast_item(&Item::String(text.into()), ty, &document).is_err());
        }

        let date = Value::Sequence(vec![Item::Temporal(
            Temporal::parse("2024-01-01", TemporalKind::Date).unwrap(),
        )]);
        let later = Value::Sequence(vec![Item::Temporal(
            Temporal::parse("2024-01-02", TemporalKind::Date).unwrap(),
        )]);
        for op in [
            BinaryOp::Equal,
            BinaryOp::NotEqual,
            BinaryOp::Less,
            BinaryOp::LessEqual,
            BinaryOp::Greater,
            BinaryOp::GreaterEqual,
        ] {
            assert!(compare_temporals(op, &date, &later, &context).is_ok());
        }
        assert!(std::panic::catch_unwind(|| {
            let _ = compare_temporals(BinaryOp::Add, &date, &later, &context);
        })
        .is_err());

        let time = Value::Sequence(vec![Item::Temporal(
            Temporal::parse("12:00:00", TemporalKind::Time).unwrap(),
        )]);
        assert!(temporal_arithmetic(BinaryOp::Add, &date, &later, 0).is_err());
        assert!(temporal_arithmetic(BinaryOp::Subtract, &date, &time, 0).is_err());
        let day = Value::Sequence(vec![Item::Duration(Duration::from_seconds(86_400.0))]);
        let month = Value::Sequence(vec![Item::Duration(Duration::from_months(1))]);
        assert!(temporal_arithmetic(BinaryOp::Add, &day, &month, 0).is_err());
        assert!(temporal_arithmetic(BinaryOp::Subtract, &day, &date, 0).is_err());
        assert!(temporal_arithmetic(BinaryOp::Add, &day, &date, 0).is_ok());

        assert!(std::panic::catch_unwind(|| {
            let _ = compare_by_node(
                BinaryOp::Add,
                &Value::NodeSet(vec![document.root()]),
                &Value::NodeSet(vec![document.root()]),
                &document,
            );
        })
        .is_err());
        assert!(std::panic::catch_unwind(|| {
            let _ = compare_by_value(
                BinaryOp::Add,
                &Value::String("a".into()),
                &Value::String("b".into()),
                &document,
                0,
            );
        })
        .is_err());
        assert!(std::panic::catch_unwind(|| {
            compare_relational(
                BinaryOp::Add,
                &Value::Number(1.0, NumericType::Double),
                &Value::Number(2.0, NumericType::Double),
                &document,
                XPathVersion::V1,
            )
        })
        .is_err());

        let non_node_path = PathExpr {
            start: PathStart::Expr(Box::new(Expr::Literal("x".into())), Vec::new()),
            steps: Vec::new(),
        };
        assert!(evaluate_path(&non_node_path, &context).is_err());
        let mut atomic_context = context;
        atomic_context.context_item = Some(Item::String("x".into()));
        let walking = PathExpr {
            start: PathStart::Context,
            steps: vec![Step {
                axis: Axis::Child,
                node_test: NodeTest::Wildcard,
                predicates: Vec::new(),
            }],
        };
        assert!(evaluate_path_or_context_item(&walking, &atomic_context).is_err());
    }

    #[test]
    fn nested_expression_errors_propagate_from_every_composite_shape() {
        let document = Document::from_str("<root/>").unwrap();
        let variables = Variables::new();
        let namespaces = Namespaces::new();
        let context = EvalContext::new(
            &document,
            document.document_element().unwrap(),
            &variables,
            &namespaces,
        )
        .with_version(XPathVersion::V3);

        for source in [
            "-$missing",
            "($missing, 1)",
            "$missing to 1",
            "1 to $missing",
            "let $x := $missing return $x",
            "if ($missing) then 1 else 2",
            "($missing)(1)",
            "concat#2($missing, 'x')",
            "$missing and true()",
            "$missing or false()",
            "1 ! $missing",
            "for $x in $missing return $x",
            "some $x in $missing satisfies true()",
            "(.)[$missing]/child",
        ] {
            let expression = parse(source).unwrap();
            assert!(evaluate(&expression, &context).is_err(), "{source}");
        }

        for source in [
            "1 instance of empty-sequence()",
            "xs:yearMonthDuration('P1M') + xs:date('2024-01-01')",
            "child::missing:root",
        ] {
            let expression = parse(source).unwrap();
            assert!(evaluate(&expression, &context).is_ok(), "{source}");
        }

        let date = Value::Sequence(vec![Item::Temporal(
            Temporal::parse("2024-01-01", TemporalKind::Date).unwrap(),
        )]);
        assert_eq!(
            temporal_kind_of(&Value::String("2024-01-01".into()), &date),
            TemporalKind::Date
        );
        assert_eq!(
            temporal_kind_of(&Value::String("a".into()), &Value::String("b".into())),
            TemporalKind::DateTime
        );
        assert_eq!(
            temporal_kind_of(
                &Value::Sequence(vec![Item::String("a".into())]),
                &Value::String("b".into()),
            ),
            TemporalKind::DateTime
        );
        assert!(compare_equality(
            &Value::NodeSet(Vec::new()),
            &Value::Boolean(false),
            &document,
            XPathVersion::V1,
            true,
        ));
        assert!(!matches_item_type(
            &Item::String("x".into()),
            &ItemType::EmptySequence,
            &context,
        ));

        let namespaced_document =
            Document::from_str("<p:root xmlns:p='urn:p'><p:a/></p:root>").unwrap();
        let mut bound_namespaces = Namespaces::new();
        bound_namespaces.insert("p", "urn:p");
        let namespaced_context = EvalContext::new(
            &namespaced_document,
            namespaced_document.document_element().unwrap(),
            &variables,
            &bound_namespaces,
        )
        .with_version(XPathVersion::V3);
        for source in [
            ". instance of element(p:root)",
            "child::element(p:a)",
            "child::element(missing:a)",
        ] {
            assert!(evaluate(&parse(source).unwrap(), &namespaced_context).is_ok());
        }

        let mut atomic_context = context.clone();
        atomic_context.context_item = Some(Item::String("x".into()));
        assert!(evaluate(&parse("/root").unwrap(), &atomic_context).is_err());
        assert!(evaluate(&parse("root").unwrap(), &atomic_context).is_err());
        assert!(evaluate(&parse(".").unwrap(), &atomic_context).is_ok());

        // These reach the effective-boolean-value error paths after their
        // condition/predicate has evaluated successfully to a function item.
        for source in [
            "if ((1, 2)) then 1 else 2",
            "some $x in (1) satisfies (1, 2)",
            "filter((1), function($x) { (1, 2) })",
        ] {
            let expression = parse(source).unwrap();
            assert!(evaluate(&expression, &context).is_err(), "{source}");
        }
    }

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn positions_beyond_2_pow_53_can_be_compared_with_exact_numbers() {
        let position = (1_usize << 53) + 1;
        let double = Value::Number(3.0, NumericType::Double);
        assert!(predicate_matches(&double, position).is_err());
        let exact = Exact {
            value: rust_decimal::Decimal::from(position),
            integer: true,
        };
        assert!(predicate_matches(&exact.into_value(), position).unwrap());
    }

    #[test]
    fn a_depth_counter_that_cannot_count_further_is_refused_by_every_multiplying_construct() {
        let document = Document::from_str("<a/>").unwrap();
        let variables = Variables::new();
        let namespaces = Namespaces::new();
        let context = EvalContext::new(
            &document,
            document.document_element().unwrap(),
            &variables,
            &namespaces,
        )
        .with_version(XPathVersion::V3);
        for source in [
            "for-each((1, 2), function($x) { $x })",
            "filter((1, 2), function($x) { true() })",
            "fold-left((1, 2), 0, function($a, $b) { $a + $b })",
            "fold-right((1, 2), 0, function($a, $b) { $a + $b })",
            "for-each-pair((1, 2), (3, 4), function($a, $b) { $a + $b })",
            "(1, 2) ! .",
            "for $i in (1, 2) return $i",
            "some $i in (1, 2) satisfies true()",
            "1 to 2",
            "(function($x) { $x })(1)",
        ] {
            let expression = parse(source).unwrap();
            SEQUENCE_DEPTH.with(|depth| depth.set(u32::MAX));
            let result = evaluate(&expression, &context);
            SEQUENCE_DEPTH.with(|depth| depth.set(0));
            let error = result.expect_err(source);
            assert!(
                error.to_string().contains("nested too deeply"),
                "{source}: {error}"
            );
        }
    }

    #[test]
    fn a_range_with_equal_infinite_bounds_has_no_countable_length() {
        let document = Document::from_str("<a/>").unwrap();
        let variables = Variables::new();
        let namespaces = Namespaces::new();
        let context = EvalContext::new(
            &document,
            document.document_element().unwrap(),
            &variables,
            &namespaces,
        )
        .with_version(XPathVersion::V2);
        assert!(evaluate(&parse("(1 div 0) to (1 div 0)").unwrap(), &context).is_err());
    }

    #[test]
    fn day_time_arithmetic_checks_limits_on_both_operands() {
        let document = Document::from_str("<r/>").unwrap();
        let duration = |d| Value::Sequence(vec![Item::Duration(d)]);
        let huge = duration(Duration::from_seconds(f64::MAX));
        let one = duration(Duration::from_seconds(1.0));
        let max = duration(Duration::from_decimal(rust_decimal::Decimal::MAX));
        let two = Value::Number(2.0, NumericType::Double);
        for (left, right) in [(&huge, &one), (&one, &huge), (&max, &max)] {
            assert!(temporal_arithmetic(BinaryOp::Add, left, right, 0).is_err());
        }
        for (left, right) in [(&huge, &one), (&one, &huge)] {
            assert!(
                scale_duration(BinaryOp::Divide, left, right, &document, XPathVersion::V2).is_err()
            );
        }
        for left in [&huge, &max] {
            assert!(
                scale_duration(BinaryOp::Multiply, left, &two, &document, XPathVersion::V2)
                    .is_err()
            );
        }
        let time = Value::Sequence(vec![Item::Temporal(Temporal::from_utc(
            TemporalKind::Time,
            1972,
            12,
            31,
            0,
            0,
            f64::NAN,
        ))]);
        assert!(temporal_arithmetic(BinaryOp::Subtract, &time, &time, 0).is_err());
        assert!(temporal_arithmetic(BinaryOp::Add, &time, &huge, 0).is_err());
        // Public constructors also admit seconds outside the lexical range.
        let instant = |year, seconds| {
            Value::Sequence(vec![Item::Temporal(Temporal::from_utc(
                TemporalKind::DateTime,
                year,
                1,
                1,
                0,
                0,
                seconds,
            ))])
        };
        let far = instant(1_000_000, 7.922_816_251_426_433e28);
        assert!(temporal_arithmetic(BinaryOp::Subtract, &far, &instant(2000, 0.0), 0).is_err());
        // Each component fits a decimal, but their difference does not.
        let positive = instant(2000, 5e28);
        let negative = instant(2000, -5e28);
        assert!(temporal_arithmetic(BinaryOp::Subtract, &positive, &negative, 0).is_err());
        assert!(numeric::exact_digits(BinaryOp::Add, f64::NAN, 0.0).is_none());
    }

    #[test]
    fn unit_eval_covers_higher_order_comparisons_ranges_and_axes() {
        let document = Document::from_str(r#"<r xmlns:p="urn:p"><a/><b/></r>"#).unwrap();
        let variables = Variables::new();
        let namespaces = Namespaces::new();
        let root = document.document_element().unwrap();
        let ctx = EvalContext::new(&document, root, &variables, &namespaces)
            .with_version(XPathVersion::V3);

        for ok in [
            "for-each((1, 2), function($x) { $x + 1 })",
            "for-each((1, 2), string#1)",
            "filter((1, 2, 3), function($x) { $x > 1 })",
            "fold-left((1, 2), 0, function($a, $b) { $a + $b })",
            "fold-right((1, 2), 0, function($a, $b) { $a + $b })",
            "for-each-pair((1, 2), (3, 4), function($a, $b) { $a + $b })",
            "a ! name(.)",
            "for $i in (1, 2) return $i + 1",
            "some $i in (1, 2) satisfies $i = 2",
            "some $i in (1, 2) satisfies false()",
            "every $i in (1, 2) satisfies $i = 1",
            "every $i in (1, 2) satisfies true()",
            "5 to 1",
            "count(namespace::*)",
            "a <= 2",
            "a is a and a << b and b >> a",
            "empty(() is a) and empty(a is ())",
            "empty(() eq 1) and empty(1 eq ())",
            "xs:dayTimeDuration('PT1S') eq xs:dayTimeDuration('PT1S')",
            "xs:dayTimeDuration('PT1S') ne xs:dayTimeDuration('PT2S')",
            "1 eq 1 and 1 ne 2 and 1 lt 2 and 1 le 2 and 2 gt 1 and 2 ge 1",
        ] {
            assert!(evaluate(&parse(ok).unwrap(), &ctx).is_ok(), "{ok}");
        }

        for err in [
            "1(2)",
            "(function($x) { $x })(1, 2)",
            "let $f := function($g) { $g($g) } return $f($f)",
            "for-each((1), function($x) { 1 div 0 })",
            "filter((1), function($x) { 1 div 0 })",
            "fold-left((1), 0, function($a, $b) { 1 div 0 })",
            "fold-right((1), 0, function($a, $b) { 1 div 0 })",
            "for-each-pair((1), (2), function($a, $b) { 1 div 0 })",
            "1 to 1000001",
            "for $a in 1 to 5000 return (1 to 5000)",
            "1 is a",
            "a is 1",
            "(1, 2) eq 1",
            "'a' eq 1",
        ] {
            assert!(evaluate(&parse(err).unwrap(), &ctx).is_err(), "{err}");
        }
        // Exhaust `spend(1)?` directly inside `call_function_item`.
        let call_expr = parse("(function($x) { $x })(1)").unwrap();
        let outer = SequenceScope::enter().unwrap();
        SEQUENCE_WORK.with(|work| work.set(0));
        assert!(evaluate(&call_expr, &ctx).is_err());
        drop(outer);
    }

    #[test]
    fn unit_eval_covers_type_ops_item_types_and_casts() {
        let document = Document::from_str("<r><a/></r>").unwrap();
        let variables = Variables::new();
        let namespaces = Namespaces::new();
        let root = document.document_element().unwrap();
        let ctx = EvalContext::new(&document, root, &variables, &namespaces)
            .with_version(XPathVersion::V3);

        for ok in [
            "1 treat as xs:integer",
            "'1' cast as xs:integer",
            "'1' castable as xs:integer",
            "not('bad' castable as xs:integer)",
            "1 cast as xs:string",
            "1 cast as xs:boolean",
            "0 cast as xs:boolean",
            "'true' cast as xs:boolean",
            "'false' cast as xs:boolean",
            "true() cast as xs:double",
            "false() cast as xs:double",
            "1 cast as xs:double",
            "'1.5' cast as xs:double",
            "1 cast as xs:float",
            "true() cast as xs:decimal",
            "false() cast as xs:decimal",
            "'1.5' cast as xs:decimal",
            "true() cast as xs:integer",
            "false() cast as xs:integer",
            "1.5 cast as xs:integer",
            "xs:double(1.5) cast as xs:integer",
            "'42' cast as xs:integer",
            "1 instance of item()",
            "a instance of node()",
            "a instance of element()",
            "a instance of element(a)",
            "not(a instance of xs:string)",
            "not(true#0 instance of xs:string)",
            "'s' instance of xs:string",
            "true() instance of xs:boolean",
            "1 instance of xs:integer",
            "xs:date('2020-01-01') instance of xs:date",
            "xs:dayTimeDuration('PT1S') instance of xs:dayTimeDuration",
        ] {
            assert!(evaluate(&parse(ok).unwrap(), &ctx).is_ok(), "{ok}");
        }

        for err in [
            "'x' treat as xs:integer",
            "'bad' cast as xs:integer",
            "true#0 cast as xs:string",
            "'bad' cast as xs:boolean",
            "'bad' cast as xs:double",
            "'bad' cast as xs:decimal",
            "xs:double('INF') cast as xs:integer",
        ] {
            assert!(evaluate(&parse(err).unwrap(), &ctx).is_err(), "{err}");
        }
    }
}
