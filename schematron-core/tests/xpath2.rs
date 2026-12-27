//! Integration tests for the XPath 2.0 phase-1 subset.
//!
//! Two properties matter here, and they pull in opposite directions.
//!
//! The additions must **work** under an XPath 2.0 query binding: regular
//! expressions, conditionals, and the string and numeric functions that
//! schemas declaring `xslt2` actually reach for.
//!
//! And everything outside the subset must be a **hard error naming the
//! construct** — never a wrong answer. That is what makes a partial
//! implementation of a different language honest rather than dangerous. See
//! `spec/xpath2/`.

use assertables::*;
use schematron_core::{Document, Schema};

/// Wraps a body in a schema with the given query binding.
fn schema_with(binding: &str, body: &str) -> String {
    format!(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron" queryBinding="{binding}">{body}</schema>"#
    )
}

/// Compiles an `xslt2` schema with one assertion, and validates `document`.
fn check(test: &str, document: &str) -> bool {
    let source = schema_with(
        "xslt2",
        &format!(
            r#"<pattern><rule context="a"><assert test="{test}">failed</assert></rule></pattern>"#
        ),
    );
    let schema = Schema::from_str(&source)
        .unwrap_or_else(|e| panic!("schema with test {test:?} should compile: {e}"));
    let document = Document::from_str(document).expect("document should parse");
    schema
        .validate(&document)
        .expect("validation should run")
        .is_valid()
}

/// Like [`check`], but with `document`'s base URI set first — for the
/// functions (`resolve-uri()`'s one-argument form) that fall back to it.
fn check_with_base(test: &str, document: &str, base: &str) -> bool {
    let source = schema_with(
        "xslt2",
        &format!(
            r#"<pattern><rule context="a"><assert test="{test}">failed</assert></rule></pattern>"#
        ),
    );
    let schema = Schema::from_str(&source)
        .unwrap_or_else(|e| panic!("schema with test {test:?} should compile: {e}"));
    let mut document = Document::from_str(document).expect("document should parse");
    document.set_base_uri(base);
    schema
        .validate(&document)
        .expect("validation should run")
        .is_valid()
}

/// The compile error for a test under a binding, if it does not compile.
fn compile_error(binding: &str, test: &str) -> String {
    let source = schema_with(
        binding,
        &format!(r#"<pattern><rule context="a"><assert test="{test}">m</assert></rule></pattern>"#),
    );
    Schema::from_str(&source).map_or_else(
        |error| error.to_string(),
        |_| panic!("test {test:?} unexpectedly compiled under {binding}"),
    )
}

#[test]
fn matches_tests_a_regular_expression() {
    assert!(check("matches(@x, '^[0-9]+$')", r#"<a x="123"/>"#));
    assert!(!check("matches(@x, '^[0-9]+$')", r#"<a x="12a"/>"#));
    // Unanchored by default, as XPath 2.0 specifies.
    assert!(check("matches(@x, '[0-9]')", r#"<a x="ab1cd"/>"#));
}

#[test]
fn matches_honours_the_flags_argument() {
    assert!(!check("matches(@x, '^abc$')", r#"<a x="ABC"/>"#));
    assert!(check("matches(@x, '^abc$', 'i')", r#"<a x="ABC"/>"#));
}

#[test]
fn replace_rewrites_with_group_references() {
    assert!(check(
        "replace(@x, '([0-9]+)-([0-9]+)', '$2-$1') = '34-12'",
        r#"<a x="12-34"/>"#
    ));
}

#[test]
fn replace_expands_numbered_groups_and_preserves_adjacent_text() {
    for expression in [
        "replace('ab ab', '(a)(b)', '$1tail_$2') = 'atail_b atail_b'",
        "replace('ab', '(a)(b)', '$23-$9-$0') = 'b3--ab'",
        "replace('abcdefghij', '(a)(b)(c)(d)(e)(f)(g)(h)(i)(j)', '$10x') = 'jx'",
        "replace('ab', '(a)(b)(c)?', '$000-$01-$09-$3') = 'ab-a--'",
        "replace('a', '(a)', '$199999999999999999999') = 'a99999999999999999999'",
    ] {
        assert!(check(expression, "<a/>"), "{expression}");
    }
}

#[test]
fn replace_accepts_escaped_dollars_and_backslashes() {
    for expression in [
        r"replace('x', '(x)', '\$$1') = '$x'",
        r"replace('x', '(x)', '\\$1') = '\x'",
        r"replace('x', '(x)', '\\\$é') = '\$é'",
    ] {
        assert!(check(expression, "<a/>"), "{expression}");
    }
}

#[test]
fn replace_reports_invalid_replacements_even_without_a_match() {
    for replacement in ["$", "$name", "$９", r"\q", "\\"] {
        let document = format!("<a replacement='{replacement}'/>");
        let error = eval_error("replace('a', 'z', @replacement)", &document);
        assert!(error.contains("FORX0004"), "{replacement:?}: {error}");
    }
}

#[test]
fn a_conditional_chooses_a_branch() {
    let test = "if (@type = 'credit') then number(@total) &lt; 0 else number(@total) &gt;= 0";
    assert!(check(test, r#"<a type="credit" total="-5"/>"#));
    assert!(!check(test, r#"<a type="credit" total="5"/>"#));
    assert!(check(test, r#"<a type="debit" total="5"/>"#));
    assert!(!check(test, r#"<a type="debit" total="-5"/>"#));
}

#[test]
fn a_conditional_evaluates_only_the_taken_branch() {
    // The untaken branch is a union of two numbers, which is a type error if
    // it is evaluated — and is not caught at compile time, because operand
    // types are not known until there is a document.
    assert!(check("if (true()) then true() else boolean(1 | 2)", "<a/>"));
    assert!(check(
        "if (false()) then boolean(1 | 2) else true()",
        "<a/>"
    ));
}

#[test]
fn string_functions() {
    assert!(check("upper-case(@x) = 'ABC'", r#"<a x="abc"/>"#));
    assert!(check("lower-case(@x) = 'abc'", r#"<a x="ABC"/>"#));
    assert!(check("ends-with(@x, '.pdf')", r#"<a x="doc.pdf"/>"#));
    assert!(!check("ends-with(@x, '.pdf')", r#"<a x="doc.txt"/>"#));
}

#[test]
fn string_join_concatenates_a_node_set_in_document_order() {
    assert!(check(
        "string-join(b, ',') = 'x,y,z'",
        "<a><b>x</b><b>y</b><b>z</b></a>"
    ));
}

#[test]
fn numeric_functions() {
    assert!(check("abs(number(@x)) = 5", r#"<a x="-5"/>"#));
    assert!(check("min(b) = 1", "<a><b>3</b><b>1</b><b>2</b></a>"));
    assert!(check("max(b) = 3", "<a><b>3</b><b>1</b><b>2</b></a>"));
    assert!(check("avg(b) = 2", "<a><b>3</b><b>1</b><b>2</b></a>"));
}

#[test]
fn exists_and_empty_are_opposites() {
    assert!(check("exists(b)", "<a><b/></a>"));
    assert!(!check("exists(b)", "<a/>"));
    assert!(check("empty(b)", "<a/>"));
    assert!(!check("empty(b)", "<a><b/></a>"));
}

#[test]
fn two_point_zero_functions_are_refused_under_a_one_point_zero_binding() {
    for binding in ["xslt", "xpath"] {
        let message = compile_error(binding, "matches(@x, 'y')");
        assert_contains!(message, "matches()");
        assert_contains!(message, "XPath 2.0");
        // The message must say what to do about it.
        assert_contains!(message, "xslt2");
    }
}

#[test]
fn a_conditional_is_refused_under_a_one_point_zero_binding() {
    let message = compile_error("xslt", "if (b) then 1 else 2");
    assert_contains!(message, "XPath 2.0 syntax");
    assert_contains!(message, "xslt2");
}

#[test]
fn a_conditional_requires_both_branches() {
    let message = compile_error("xslt2", "if (b) then 1");
    assert_contains!(message, "else");
}

#[test]
fn constructs_still_needing_phase_two_b_say_so() {
    // What no phase has added yet still names itself rather than
    // misbehaving.
    let message = compile_error("xslt2", "trace(b, 'x')");
    assert_contains!(message, "does not implement");
    assert_contains!(message, "spec/xpath2/");
}

#[test]
fn for_each_is_implemented_but_needs_the_xpath_three_binding() {
    // `for-each` looks like its XPath 2.0 neighbour `subsequence` (phase 5)
    // but needs a function item, which only a 3.0 binding admits.
    let message = compile_error("xslt2", "count(for-each(b, string-length#1))");
    assert_contains!(message, "XPath 3.0");
    assert_contains!(message, "xslt3");
}

#[test]
fn constructs_still_needing_the_type_system_say_so() {
    // What the subset does not reach still names itself rather than
    // misbehaving. `adjust-date-to-timezone()` moved out of this list in
    // phase 9; `duration()` — the general xs:duration type, a deliberate
    // omission — has not.
    let message = compile_error("xslt2", "duration(@d)");
    assert_contains!(message, "date and time");
    assert_contains!(message, "spec/xpath2/");
}

#[test]
fn a_malformed_regular_expression_fails_when_the_schema_loads() {
    // Not part-way through validating somebody's document.
    let message = compile_error("xslt2", "matches(@x, '[unclosed')");
    assert_contains!(message, "did not compile");
    assert_contains!(message, "[unclosed");
}

#[test]
fn an_unknown_regular_expression_flag_fails_when_the_schema_loads() {
    let message = compile_error("xslt2", "matches(@x, 'y', 'q')");
    assert_contains!(message, "flag");
}

#[test]
fn a_computed_regular_expression_is_checked_at_evaluation_time() {
    // It cannot be checked earlier, so it must still be an error rather than
    // a silently false test.
    let source = schema_with(
        "xslt2",
        r#"<pattern><rule context="a"><assert test="matches('x', @pattern)">m</assert></rule></pattern>"#,
    );
    let schema = Schema::from_str(&source).expect("schema should compile");
    let document = Document::from_str(r#"<a pattern="[unclosed"/>"#).unwrap();

    let error = schema.validate(&document).unwrap_err();
    assert_contains!(error.to_string(), "did not compile");
}

#[test]
fn xpath_one_point_zero_still_works_under_a_two_point_zero_binding() {
    // The 2.0 binding adds to the language; it does not remove anything.
    assert!(check("count(b) = 2", "<a><b/><b/></a>"));
    assert!(check("b/@x = '1'", r#"<a><b x="1"/></a>"#));
    assert!(check("normalize-space(@x) = 'a b'", r#"<a x="  a   b "/>"#));
    assert!(check("substring(@x, 2, 3) = 'bcd'", r#"<a x="abcde"/>"#));
}

#[test]
fn bindings_above_three_point_zero_are_still_refused() {
    // xslt3/xpath3 are supported as of phase 1 (see spec/xpath3/); only
    // 3.1 and later remain refused.
    for binding in ["xpath31", "xslt31"] {
        let message = compile_error(binding, "true()");
        assert_contains!(message, "unsupported query binding");
    }
}

#[test]
fn the_documented_divergence_from_real_xpath_two_holds() {
    // spec/xpath2/ states that where XPath 2.0 raises a type error, this
    // crate produces NaN and the test is simply false. Asserting it here
    // means the documentation cannot drift away from the behaviour.
    assert!(!check("number(@x) + 1 &gt; 0", r#"<a x="not-a-number"/>"#));
    assert!(!check("'x' &gt; 0", "<a/>"));
}

// ---------------------------------------------------------------------------
// Phase 2a: the sequence type.
// ---------------------------------------------------------------------------

#[test]
fn a_sequence_can_be_constructed_and_counted() {
    assert!(check("count((1, 2, 3)) = 3", "<a/>"));
    assert!(check("count(()) = 0", "<a/>"));
    // Sequences do not nest: building one from others flattens them.
    assert!(check("count((1, (2, 3), 4)) = 4", "<a/>"));
}

#[test]
fn a_sequence_can_mix_nodes_and_atomic_values() {
    assert!(check("count((b, 'x', 1)) = 4", "<a><b/><b/></a>"));
}

#[test]
fn a_range_counts_up_and_is_empty_when_descending() {
    assert!(check("count(1 to 5) = 5", "<a/>"));
    assert!(check("count(5 to 1) = 0", "<a/>"));
    assert!(check("count(3 to 3) = 1", "<a/>"));
}

#[test]
fn an_absurd_range_is_an_error_rather_than_an_allocation() {
    let source = schema_with(
        "xslt2",
        r#"<pattern><rule context="a"><assert test="count(1 to 100000000) > 0">m</assert></rule></pattern>"#,
    );
    let schema = Schema::from_str(&source).expect("schema should compile");
    let document = Document::from_str("<a/>").unwrap();
    let error = schema.validate(&document).unwrap_err();
    assert_contains!(error.to_string(), "exceeds the limit");
}

#[test]
fn for_iterates_and_concatenates() {
    assert!(check(
        "count(for $b in b return $b) = 3",
        "<a><b/><b/><b/></a>"
    ));
    // The bound variable is a node, so a path can continue from it.
    assert!(check(
        "count(for $b in b return $b/c) = 2",
        "<a><b><c/></b><b><c/></b><b/></a>"
    ));
    // Each iteration may yield several items; the results concatenate.
    assert!(check("count(for $n in (1, 2) return (1 to 3)) = 6", "<a/>"));
}

#[test]
fn some_and_every_quantify_over_a_sequence() {
    let doc = r#"<a><b n="1"/><b n="2"/><b n="3"/></a>"#;
    assert!(check("some $b in b satisfies number($b/@n) = 2", doc));
    assert!(!check("some $b in b satisfies number($b/@n) = 9", doc));
    assert!(check("every $b in b satisfies number($b/@n) > 0", doc));
    assert!(!check("every $b in b satisfies number($b/@n) > 1", doc));
}

#[test]
fn every_is_true_for_an_empty_input_and_some_is_false() {
    // Vacuous truth, as XPath 2.0 specifies.
    assert!(check("every $b in nothing satisfies false()", "<a/>"));
    assert!(!check("some $b in nothing satisfies true()", "<a/>"));
}

#[test]
fn quantifiers_work_over_a_constructed_sequence() {
    assert!(check("some $n in (1 to 10) satisfies $n = 7", "<a/>"));
    assert!(check(
        "every $n in (2, 4, 6) satisfies $n mod 2 = 0",
        "<a/>"
    ));
}

#[test]
fn a_bound_variable_does_not_escape_its_expression() {
    // `$b` is bound only inside the quantified expression. Referencing it
    // outside is an unbound variable, and since no `let` binds that name the
    // schema does not even compile.
    let message = compile_error("xslt2", "(every $b in b satisfies true()) and $b");
    assert_contains!(message, "$b");
}

#[test]
fn a_variable_bound_by_a_quantifier_is_in_scope_inside_it() {
    // The other half: the binding must be visible where it should be, or the
    // compile-time check would reject every quantified expression.
    assert!(check("every $n in (1, 2) satisfies $n > 0", "<a/>"));
    assert!(check("count(for $n in (1, 2) return $n) = 2", "<a/>"));
    assert!(check("some $n in (1 to 3) satisfies $n = 2", "<a/>"));
}

#[test]
fn tokenize_splits_into_a_sequence() {
    assert!(check("count(tokenize(@x, ',')) = 3", r#"<a x="p,q,r"/>"#));
    assert!(check(
        "string-join(tokenize(@x, ',\\s*'), '-') = 'p-q-r'",
        r#"<a x="p, q,  r"/>"#
    ));
}

#[test]
fn tokenize_empty_input_has_no_tokens_but_adjacent_separators_leave_empty_tokens() {
    for expression in [
        "empty(tokenize('', ','))",
        "empty(tokenize((), ','))",
        "deep-equal(tokenize(',a,,', ','), ('', 'a', '', ''))",
    ] {
        assert!(check(expression, "<a/>"), "{expression}");
    }
}

#[test]
fn tokenize_and_replace_reject_patterns_that_match_the_empty_string() {
    for expression in [
        "count(tokenize('abc', @pattern))",
        "replace('', @pattern, '-')",
        "count(tokenize('', ' ', 'x'))",
        "replace('abc', ' ', '-', 'x')",
    ] {
        let error = eval_error(expression, "<a pattern='a*'/>");
        assert!(error.contains("FORX0003"), "{expression}: {error}");
    }
    assert!(check("matches('', 'a*')", "<a/>"));
    assert!(check("replace('b', '(a*)b', 'x$1') = 'x'", "<a/>"));
}

#[test]
fn tokenize_reports_invalid_patterns_and_flags_when_they_are_known() {
    for (expression, code) in [
        ("count(tokenize('', '['))", "FORX0002"),
        ("count(tokenize('', ',', 'z'))", "FORX0001"),
    ] {
        let error = compile_error("xslt2", expression);
        assert!(error.contains(code), "{expression}: {error}");
    }
    for (expression, code) in [
        ("count(tokenize('', @pattern))", "FORX0002"),
        ("count(tokenize('', ',', @flags))", "FORX0001"),
    ] {
        let error = eval_error(expression, "<a pattern='[' flags='z'/>");
        assert!(error.contains(code), "{expression}: {error}");
    }
}

#[test]
fn distinct_values_removes_duplicates_keeping_order() {
    assert!(check(
        "string-join(distinct-values((1, 2, 1, 3, 2)), ',') = '1,2,3'",
        "<a/>"
    ));
    assert!(check(
        "count(distinct-values(b)) = 2",
        "<a><b>x</b><b>y</b><b>x</b></a>"
    ));
}

#[test]
fn distinct_values_preserves_the_first_equal_atomic_value() {
    for test in [
        "deep-equal(distinct-values((@n, 1, '1', 1.0, true(), 'true')), ('1', 1, true(), 'true'))",
        "distinct-values((1.0, 1)) instance of xs:decimal",
        "not(distinct-values((1.0, 1)) instance of xs:integer)",
        "distinct-values((1, 1.0)) instance of xs:integer",
        "deep-equal(distinct-values((number('x'), number('y'), 'NaN')), (number('x'), 'NaN'))",
        "count(distinct-values((xs:double('-0'), xs:double('0')))) = 1",
        "deep-equal(distinct-values((9007199254740992, xs:double(9007199254740992), 9007199254740993)), (9007199254740992, 9007199254740993))",
        "count(distinct-values((xs:double(9007199254740992), 9007199254740992, 9007199254740993))) = 1",
        "count(distinct-values((xs:date('2020-01-01Z'), xs:dateTime('2020-01-01T00:00:00Z')))) = 2",
        "count(distinct-values((xs:yearMonthDuration('P0M'), xs:dayTimeDuration('PT0S')))) = 1",
        "count(distinct-values((xs:dayTimeDuration('PT1M'), xs:dayTimeDuration('PT60S'), xs:yearMonthDuration('P1M')))) = 2",
        "empty(distinct-values(()))",
    ] {
        assert!(check(test, "<a n='1'/>"), "{test}");
    }
}

#[test]
fn index_of_reports_one_based_positions() {
    assert!(check("index-of(('a', 'b', 'c'), 'b') = 2", "<a/>"));
    assert!(check("count(index-of(('a', 'b', 'a'), 'a')) = 2", "<a/>"));
    assert!(check("count(index-of(('a', 'b'), 'z')) = 0", "<a/>"));
}

#[test]
fn index_of_compares_atomic_values_and_returns_integer_positions() {
    for test in [
        "deep-equal(index-of(('1', 1, false(), 1.0, @n), 1), (2, 4))",
        "deep-equal(index-of(('1', 1, false(), 1.0, @n), @n), (1, 5))",
        "index-of((true(), 'true'), true()) instance of xs:integer",
        "empty(index-of(number('NaN'), number('NaN')))",
        "deep-equal(index-of((9007199254740992, 9007199254740993), 9007199254740993), 2)",
        "deep-equal(index-of((xs:double(9007199254740992), 1), 9007199254740993), 1)",
        "deep-equal(index-of(xs:dateTime('2020-01-01T01:00:00+01:00'), xs:dateTime('2020-01-01T00:00:00Z')), 1)",
    ] {
        assert!(check(test, "<a n='1'/>"), "{test}");
    }
}

#[test]
fn index_of_requires_one_search_item_even_when_the_input_is_empty() {
    for test in ["index-of((), ())", "index-of((), (1, 2))"] {
        let error = eval_error(test, "<a/>");
        assert_contains!(error, "exactly one");
        assert_contains!(error, "index-of()");
    }
}

#[test]
fn reverse_reverses_a_sequence() {
    assert!(check(
        "string-join(reverse((1, 2, 3)), ',') = '3,2,1'",
        "<a/>"
    ));
    assert!(check("count(reverse(())) = 0", "<a/>"));
}

#[test]
fn unordered_returns_every_item_unchanged() {
    // The result order is implementation-defined; this crate's choice is to
    // leave it as-is, so the count and membership are what's guaranteed.
    assert!(check("count(unordered((3, 1, 2))) = 3", "<a/>"));
    assert!(check(
        "string-join(unordered((3, 1, 2)), ',') = '3,1,2'",
        "<a/>"
    ));
}

#[test]
fn subsequence_selects_by_one_based_position() {
    assert!(check(
        "string-join(subsequence(('a', 'b', 'c', 'd', 'e'), 3), ',') = 'c,d,e'",
        "<a/>"
    ));
    assert!(check(
        "string-join(subsequence(('a', 'b', 'c', 'd', 'e'), 2, 3), ',') = 'b,c,d'",
        "<a/>"
    ));
    // A fractional start rounds like `round()` does: halves go up.
    assert!(check(
        "string-join(subsequence(('a', 'b', 'c', 'd', 'e'), 1.5), ',') = 'b,c,d,e'",
        "<a/>"
    ));
    assert!(check("count(subsequence(('a', 'b'), 5)) = 0", "<a/>"));
}

#[test]
fn insert_before_splices_in_a_sequence() {
    assert!(check(
        "string-join(insert-before(('a', 'b', 'c'), 2, ('x', 'y')), ',') = 'a,x,y,b,c'",
        "<a/>"
    ));
    // A position before the start clamps to the front.
    assert!(check(
        "string-join(insert-before(('a', 'b'), -3, 'x'), ',') = 'x,a,b'",
        "<a/>"
    ));
    // A position past the end appends.
    assert!(check(
        "string-join(insert-before(('a', 'b'), 99, 'x'), ',') = 'a,b,x'",
        "<a/>"
    ));
}

#[test]
fn remove_drops_one_item_by_position() {
    assert!(check(
        "string-join(remove(('a', 'b', 'c'), 2), ',') = 'a,c'",
        "<a/>"
    ));
    // Out of range leaves the sequence unchanged.
    assert!(check(
        "string-join(remove(('a', 'b', 'c'), 99), ',') = 'a,b,c'",
        "<a/>"
    ));
    assert!(check("count(remove((), 1)) = 0", "<a/>"));
}

#[test]
fn cardinality_checks_pass_through_a_matching_sequence() {
    assert!(check("count(zero-or-one(())) = 0", "<a/>"));
    assert!(check("zero-or-one((1)) = 1", "<a/>"));
    assert!(check(
        "string-join(one-or-more((1, 2)), ',') = '1,2'",
        "<a/>"
    ));
    assert!(check("exactly-one((1)) = 1", "<a/>"));
}

#[test]
fn cardinality_checks_raise_on_a_mismatch() {
    let too_many = eval_error("zero-or-one((1, 2))", "<a/>");
    assert_contains!(too_many, "zero-or-one()");
    assert_contains!(too_many, "2 items");

    let empty = eval_error("one-or-more(())", "<a/>");
    assert_contains!(empty, "one-or-more()");

    let two = eval_error("exactly-one((1, 2))", "<a/>");
    assert_contains!(two, "exactly-one()");
    assert_contains!(two, "2 items");

    let zero = eval_error("exactly-one(())", "<a/>");
    assert_contains!(zero, "exactly-one()");
}

#[test]
fn data_atomizes_nodes_and_passes_atomic_values_through() {
    assert!(check("data(@x) eq 'open'", r#"<a x="open"/>"#));
    assert!(check("data(1) = 1", "<a/>"));
    assert!(check(
        "string-join(data((@x, 'y')), ',') = 'open,y'",
        r#"<a x="open"/>"#
    ));
}

#[test]
fn deep_equal_compares_atomic_sequences_by_value_and_length() {
    assert!(check("deep-equal((1, 2, 'x'), (1, 2, 'x'))", "<a/>"));
    assert!(!check("deep-equal((1, 2), (1, 2, 3))", "<a/>"));
    assert!(!check("deep-equal((1, 2), (1, 9))", "<a/>"));
    // Unlike `eq`, mismatched types are simply unequal, not an error.
    assert!(!check("deep-equal(1, 'a')", "<a/>"));
    // Unlike `eq`, NaN deep-equals NaN.
    assert!(check("deep-equal(avg(()), avg(()))", "<a/>"));
}

#[test]
fn deep_equal_compares_elements_structurally() {
    // Each comparison is between two `<b>` elements — deep-equal requires
    // the same expanded *name* too, so the two sides of a comparison must
    // share a tag; wrapper elements (`p`, `q`, ...) distinguish the pairs.
    let doc = r#"<a>
        <p><b x="1"><i>t</i></b></p>
        <q><b x="1"><i>t</i></b></q>
        <r><b x="2"><i>t</i></b></r>
        <s><b x="1" y="2"><i>t</i></b></s>
        <t><b y="2" x="1"><i>t</i></b></t>
        <u><b><i>t</i><j>u</j></b></u>
        <v><b><j>u</j><i>t</i></b></v>
    </a>"#;
    // Same name, same attribute, same single child: equal.
    assert!(check("deep-equal(p/b, q/b)", doc));
    // Different attribute value: not equal.
    assert!(!check("deep-equal(p/b, r/b)", doc));
    // Attribute order is not significant.
    assert!(check("deep-equal(s/b, t/b)", doc));
    // Child order is significant.
    assert!(!check("deep-equal(u/b, v/b)", doc));
    // A node never deep-equals an atomic value, even with the same string
    // value — this crate does not atomize for `deep-equal`.
    assert!(!check("deep-equal(p/b/i, 't')", doc));
}

#[test]
fn resolve_uri_resolves_against_an_explicit_base() {
    assert!(check(
        "resolve-uri('g', 'http://a/b/c/d;p?q') eq 'http://a/b/c/g'",
        "<a/>"
    ));
    // A reference with its own scheme ignores the base entirely.
    assert!(check(
        "resolve-uri('mailto:x@example.com', 'http://a/') eq 'mailto:x@example.com'",
        "<a/>"
    ));
    // The empty sequence in, the empty sequence out.
    assert!(check("empty(resolve-uri((), 'http://a/'))", "<a/>"));
}

#[test]
fn resolve_uri_falls_back_to_the_documents_base_uri() {
    assert!(check_with_base(
        "resolve-uri('g') eq 'http://a/b/c/g'",
        "<a/>",
        "http://a/b/c/d"
    ));
}

#[test]
fn resolve_uri_without_a_base_needs_one() {
    // No base argument, and the test document has no base URI either —
    // the resolver has nothing to resolve against, and says so.
    let message = eval_error("resolve-uri('g')", "<a/>");
    assert_contains!(message, "resolve-uri()");
    assert_contains!(message, "base URI");
}

#[test]
fn aggregates_accept_sequences_as_well_as_node_sets() {
    assert!(check("sum((1, 2, 3)) = 6", "<a/>"));
    assert!(check("min((3, 1, 2)) = 1", "<a/>"));
    assert!(check("max((3, 1, 2)) = 3", "<a/>"));
    assert!(check("avg((2, 4)) = 3", "<a/>"));
    assert!(check("exists((1))", "<a/>"));
    assert!(check("empty(())", "<a/>"));
}

#[test]
fn a_sequence_compares_existentially_like_a_node_set() {
    assert!(check("(1, 2, 3) = 2", "<a/>"));
    assert!(!check("(1, 2, 3) = 9", "<a/>"));
    assert!(check("(1, 2, 3) > 2", "<a/>"));
    // Both can be true at once, as for node-sets.
    assert!(check("((1, 2) = 1) and ((1, 2) != 1)", "<a/>"));
}

#[test]
fn a_multi_item_sequence_has_no_effective_boolean_value() {
    // XPath 2.0 makes this a type error; guessing a branch would be worse.
    let source = schema_with(
        "xslt2",
        r#"<pattern><rule context="a"><assert test="if ((1, 2)) then true() else false()">m</assert></rule></pattern>"#,
    );
    let schema = Schema::from_str(&source).expect("schema should compile");
    let document = Document::from_str("<a/>").unwrap();
    let error = schema.validate(&document).unwrap_err();
    assert_contains!(error.to_string(), "effective boolean value");
}

#[test]
fn assertion_and_report_tests_require_an_effective_boolean_value() {
    let document = Document::from_str("<a/>").unwrap();
    for kind in ["assert", "report"] {
        let body = format!(
            r#"<pattern><rule context="a"><{kind} test="(1, 2)">m</{kind}></rule></pattern>"#
        );
        let schema = Schema::from_str(&schema_with("xslt2", &body)).unwrap();
        let error = schema.validate(&document).unwrap_err().to_string();
        assert_contains!(error, &format!("{kind}/@test: (1, 2)"));
        assert_contains!(error, "FORG0006");
    }
}

#[test]
fn boolean_contexts_reject_undefined_values_and_preserve_short_circuiting() {
    for expression in [
        "boolean((1, 2))",
        "not((1, .))",
        "(1, 2) and false()",
        "true() and (1, 2)",
        "(1, 2) or true()",
        "false() or (1, 2)",
        "if (xs:date('2020-01-01')) then true() else false()",
        "xs:dayTimeDuration('P1D')",
    ] {
        assert_contains!(eval_error(expression, "<a/>"), "FORG0006");
    }
    for expression in [
        "not(false() and (1, 2))",
        "true() or (1, 2)",
        "boolean((., 2))",
    ] {
        assert!(check(expression, "<a/>"), "{expression}");
    }
}

#[test]
fn sequence_syntax_is_refused_under_a_one_point_zero_binding() {
    for (test, fragment) in [
        ("count((1, 2))", "sequence"),
        ("count(1 to 3)", "`to` range"),
        ("count(for $b in b return $b)", "for"),
        ("some $b in b satisfies true()", "some"),
        ("every $b in b satisfies true()", "every"),
    ] {
        let message = compile_error("xslt", test);
        assert_contains!(message, fragment);
        assert_contains!(message, "xslt2");
    }
}

#[test]
fn keywords_are_not_reserved_words() {
    // `in`, `to`, `return` and the rest are ordinary names in XPath, so a
    // document may legitimately use them as element names.
    assert!(check("count(to) = 1", "<a><to/></a>"));
    assert!(check("count(for) = 1", "<a><for/></a>"));
    assert!(check("count(some) = 1", "<a><some/></a>"));
    // And a keyword directly followed by `(` is still the keyword.
    assert!(check("some $n in (1 to 3) satisfies $n = 2", "<a/>"));
    assert!(check("count(for $n in (1, 2) return ($n)) = 2", "<a/>"));
}

// ---------------------------------------------------------------------------
// Phase 2b: dates and times.
// ---------------------------------------------------------------------------

/// A fixed instant, so every date test below is reproducible: the seconds
/// from the Unix epoch to 2026-08-21T12:00:00Z.
const FIXED_NOW: f64 = 1_787_313_600.0;

/// As `check`, but with the clock pinned to [`FIXED_NOW`].
fn check_at_fixed_time(test: &str, document: &str) -> bool {
    use schematron_core::validate::ValidateOptions;

    let source = schema_with(
        "xslt2",
        &format!(
            r#"<ns prefix="xs" uri="http://www.w3.org/2001/XMLSchema"/>
               <pattern><rule context="a"><assert test="{test}">failed</assert></rule></pattern>"#
        ),
    );
    let schema = Schema::from_str(&source)
        .unwrap_or_else(|e| panic!("schema with test {test:?} should compile: {e}"));
    let document = Document::from_str(document).expect("document should parse");
    let options = ValidateOptions::new().with_current_time(FIXED_NOW);
    schema
        .validate_with(&document, &options)
        .expect("validation should run")
        .is_valid()
}

#[test]
fn the_clock_reports_the_supplied_instant() {
    assert!(check_at_fixed_time(
        "current-date() = xs:date('2026-08-21Z')",
        "<a/>"
    ));
    assert!(check_at_fixed_time(
        "current-dateTime() = xs:dateTime('2026-08-21T12:00:00Z')",
        "<a/>"
    ));
    assert!(check_at_fixed_time(
        "year-from-date(current-date()) = 2026",
        "<a/>"
    ));
}

#[test]
fn the_canonical_schematron_example_now_runs() {
    // "ContractDate should be in the past, because future contracts are not
    // allowed" — the example Schematron is most often quoted with, and which
    // this crate could not run until dates existed.
    let test = "@ContractDate &lt; current-date()";
    assert!(check_at_fixed_time(
        test,
        r#"<a ContractDate="2020-01-01"/>"#
    ));
    assert!(!check_at_fixed_time(
        test,
        r#"<a ContractDate="2099-12-31"/>"#
    ));
}

#[test]
fn an_untyped_value_is_cast_to_the_other_operands_type() {
    // The attribute is untyped, so the comparison casts it to a date rather
    // than comparing strings.
    assert!(check_at_fixed_time(
        "@d = xs:date('2026-08-21')",
        r#"<a d="2026-08-21"/>"#
    ));
    assert!(check_at_fixed_time(
        "@d &gt; xs:date('2020-01-01')",
        r#"<a d="2026-08-21"/>"#
    ));
}

#[test]
fn a_timezone_offset_is_honoured_rather_than_compared_as_text() {
    // Lexically `00:00:00+01:00` sorts after `00:00:00Z`, but as an instant
    // it is an hour earlier. Comparing as text would get this backwards.
    assert!(check_at_fixed_time(
        "xs:dateTime('2026-08-21T00:00:00+01:00') &lt; xs:dateTime('2026-08-21T00:00:00Z')",
        "<a/>"
    ));
}

#[test]
fn date_components_can_be_read() {
    let doc = r#"<a d="2026-08-21" t="10:30:05" dt="2026-08-21T10:30:05"/>"#;
    assert!(check_at_fixed_time("year-from-date(@d) = 2026", doc));
    assert!(check_at_fixed_time("month-from-date(@d) = 8", doc));
    assert!(check_at_fixed_time("day-from-date(@d) = 21", doc));
    assert!(check_at_fixed_time("hours-from-time(@t) = 10", doc));
    assert!(check_at_fixed_time("minutes-from-time(@t) = 30", doc));
    assert!(check_at_fixed_time("seconds-from-time(@t) = 5", doc));
    assert!(check_at_fixed_time("hours-from-dateTime(@dt) = 10", doc));
}

#[test]
fn a_malformed_date_is_an_error_not_a_false_test() {
    // A date typo must fail loudly. A quietly false assertion would report
    // the document as broken for the wrong reason, or pass it for one.
    use schematron_core::validate::ValidateOptions;

    let source = schema_with(
        "xslt2",
        r#"<pattern><rule context="a">
             <assert test="@d &lt; current-date()">m</assert>
           </rule></pattern>"#,
    );
    let schema = Schema::from_str(&source).expect("schema should compile");
    let document = Document::from_str(r#"<a d="2026-02-30"/>"#).unwrap();
    let options = ValidateOptions::new().with_current_time(FIXED_NOW);

    let error = schema.validate_with(&document, &options).unwrap_err();
    assert_contains!(error.to_string(), "2026-02-30");
    assert_contains!(error.to_string(), "xs:date");
}

#[test]
fn the_constructors_reject_impossible_values_when_the_schema_loads() {
    // A literal argument is checked at evaluation, not compile, time — but it
    // must still be an error.
    use schematron_core::validate::ValidateOptions;

    let source = schema_with(
        "xslt2",
        r#"<ns prefix="xs" uri="http://www.w3.org/2001/XMLSchema"/>
           <pattern><rule context="a">
             <assert test="xs:date('2026-13-01') &lt; current-date()">m</assert>
           </rule></pattern>"#,
    );
    let schema = Schema::from_str(&source).expect("schema should compile");
    let document = Document::from_str("<a/>").unwrap();
    let options = ValidateOptions::new().with_current_time(FIXED_NOW);
    let error = schema.validate_with(&document, &options).unwrap_err();
    assert_contains!(error.to_string(), "2026-13-01");
}

#[test]
fn atomic_constructor_functions_convert_and_retain_the_named_type() {
    for expression in [
        "xs:string(12) eq '12'",
        "xs:boolean('1')",
        "not(xs:boolean('false'))",
        "xs:integer('12') instance of xs:integer",
        "xs:decimal('10.5') instance of xs:decimal",
        "xs:float('1.5') instance of xs:float",
        "xs:double('1.5') instance of xs:double",
        "sum((xs:decimal('10'), xs:decimal('20'))) = 30",
        "empty(xs:decimal(()))",
    ] {
        assert!(check(expression, "<a/>"), "{expression}");
    }
}

#[test]
fn atomic_constructor_functions_reject_bad_lexical_forms_and_cardinality() {
    for expression in [
        "xs:integer('10.5')",
        "xs:decimal('NaN')",
        "xs:boolean('yes')",
        "xs:decimal((1, 2))",
    ] {
        let message = eval_error(expression, "<a/>");
        assert!(
            message.contains("cannot be cast") || message.contains("zero or one item"),
            "{expression}: {message}"
        );
    }

    let message = compile_error("xslt", "xs:decimal('1') = 1");
    assert_contains!(message, "XPath 2.0 function");
}

#[test]
fn the_clock_is_stable_across_a_whole_run() {
    // Every call must agree, or one rule could contradict another halfway
    // down a document.
    assert!(check_at_fixed_time(
        "current-date() = current-date() and current-dateTime() = current-dateTime()",
        "<a/>"
    ));
}

#[test]
fn a_run_without_a_supplied_instant_still_works() {
    // The system clock is read once, so this must not error — only be
    // non-reproducible, which is why the tests above pin it.
    assert!(check("year-from-date(current-date()) > 2000", "<a/>"));
}

#[test]
fn date_functions_are_refused_under_a_one_point_zero_binding() {
    let message = compile_error("xslt", "current-date()");
    assert_contains!(message, "XPath 2.0");
    assert_contains!(message, "xslt2");
}

#[test]
fn calling_the_clock_without_a_run_instant_is_an_error() {
    // Evaluating XPath directly has no run, so an arbitrary instant would be
    // silently non-reproducible.
    use schematron_core::xpath::{
        evaluate, parse, EvalContext, Namespaces, Variables, XPathVersion,
    };

    let document = Document::from_str("<a/>").unwrap();
    let expr = parse("current-date()").unwrap();
    let variables = Variables::new();
    let namespaces = Namespaces::new();
    let context = EvalContext::new(&document, document.root(), &variables, &namespaces)
        .with_version(XPathVersion::V2);

    let error = evaluate(&expr, &context).unwrap_err();
    assert_contains!(error.message, "instant");
}

// ---------------------------------------------------------------------------
// Phase 2c: value comparisons.
// ---------------------------------------------------------------------------

/// The evaluation error for a test under `xslt2`, if it produces one.
fn eval_error(test: &str, document: &str) -> String {
    let source = schema_with(
        "xslt2",
        &format!(
            r#"<ns prefix="xs" uri="http://www.w3.org/2001/XMLSchema"/>
               <pattern><rule context="a"><assert test="{test}">m</assert></rule></pattern>"#
        ),
    );
    let schema = Schema::from_str(&source)
        .unwrap_or_else(|e| panic!("schema with test {test:?} should compile: {e}"));
    let document = Document::from_str(document).expect("document should parse");
    schema.validate(&document).map_or_else(
        |error| error.to_string(),
        |_| panic!("test {test:?} unexpectedly evaluated without error"),
    )
}

#[test]
fn value_comparisons_compare_two_values() {
    assert!(check("'a' eq 'a'", "<a/>"));
    assert!(!check("'a' eq 'b'", "<a/>"));
    assert!(check("'a' ne 'b'", "<a/>"));
    assert!(check("1 lt 2", "<a/>"));
    assert!(check("2 le 2", "<a/>"));
    assert!(check("3 gt 2", "<a/>"));
    assert!(check("2 ge 2", "<a/>"));
}

#[test]
fn a_node_atomizes_to_its_string_value() {
    assert!(check("@x eq 'open'", r#"<a x="open"/>"#));
    assert!(check("b eq 'text'", "<a><b>text</b></a>"));
    // Strings order lexically.
    assert!(check("@x lt 'M'", r#"<a x="ABC"/>"#));
}

#[test]
fn more_than_one_item_is_an_error_where_a_general_comparison_is_not() {
    // The whole reason to reach for `eq`: `=` would quietly pick whichever
    // pair happened to match.
    let doc = r#"<a><b q="1"/><b q="2"/></a>"#;
    assert!(check("b/@q = 1", doc));

    let message = eval_error("b/@q eq '1'", doc);
    assert_contains!(message, "2 items");
    assert_contains!(message, "exactly one");
    // And it points at the operator that would have worked.
    assert_contains!(message, "=");
}

#[test]
fn mismatched_types_are_an_error() {
    // Everything in an XML document is untyped, so it counts as a string.
    let message = eval_error("@n eq 1", r#"<a n="1"/>"#);
    assert_contains!(message, "string");
    assert_contains!(message, "number");

    // Which the schema author fixes by saying what they meant.
    assert!(check("number(@n) eq 1", r#"<a n="1"/>"#));
    assert!(check("@n eq '1'", r#"<a n="1"/>"#));
}

#[test]
fn an_untyped_value_is_not_coerced_to_a_date() {
    // A general comparison would cast it; a value comparison will not.
    let message = eval_error("@d eq xs:date('2020-01-01')", r#"<a d="2020-01-01"/>"#);
    assert_contains!(message, "xs:date");

    // Cast it explicitly and the comparison is fine.
    assert!(check(
        "xs:date(@d) eq xs:date('2020-01-01')",
        r#"<a d="2020-01-01"/>"#
    ));
}

#[test]
fn dates_compare_by_instant() {
    assert!(check(
        "xs:date('2020-01-01') lt xs:date('2026-08-21')",
        "<a/>"
    ));
    assert!(check(
        "xs:dateTime('2026-08-21T00:00:00+01:00') lt xs:dateTime('2026-08-21T00:00:00Z')",
        "<a/>"
    ));
}

#[test]
fn an_empty_operand_yields_the_empty_sequence() {
    // Nothing to compare, so nothing is claimed — false in a boolean
    // position, and not an error.
    assert!(!check("missing eq 'x'", "<a/>"));
    assert!(!check("missing ne 'x'", "<a/>"));
    assert!(!check("'x' eq missing", "<a/>"));
    assert!(!check("missing lt 1", "<a/>"));
}

#[test]
fn value_comparisons_are_refused_under_a_one_point_zero_binding() {
    for op in ["eq", "ne", "lt", "le", "gt", "ge"] {
        let message = compile_error("xslt", &format!("'a' {op} 'b'"));
        assert_contains!(message, "value comparison");
        assert_contains!(message, "xslt2");
    }
}

#[test]
fn the_operator_names_are_still_element_names_in_name_position() {
    // `eq`, `lt` and the rest are not reserved words, so a document may use
    // them as element names.
    assert!(check("count(eq) = 1", "<a><eq/></a>"));
    assert!(check("count(lt) = 1", "<a><lt/></a>"));
    assert!(check("count(a/ge) = 0", "<a/>"));
}

#[test]
fn booleans_compare_with_false_below_true() {
    assert!(check("false() lt true()", "<a/>"));
    assert!(check("true() eq true()", "<a/>"));
    assert!(check("false() ne true()", "<a/>"));
}

#[test]
fn nan_is_never_equal_and_never_ordered() {
    // Consistent with IEEE 754, and with the rest of the engine.
    assert!(!check("number('x') eq number('x')", "<a/>"));
    assert!(!check("number('x') lt 1", "<a/>"));
    assert!(!check("number('x') ge 1", "<a/>"));
    assert!(check("number('x') ne number('x')", "<a/>"));
}

// ---------------------------------------------------------------------------
// Phase 2d: durations and date arithmetic.
// ---------------------------------------------------------------------------

#[test]
fn subtracting_two_dates_measures_the_distance() {
    assert!(check(
        "xs:date('2026-08-21') - xs:date('2026-01-01') eq xs:dayTimeDuration('P232D')",
        "<a/>"
    ));
    assert!(check(
        "days-from-duration(xs:date('2026-08-21') - xs:date('2026-01-01')) = 232",
        "<a/>"
    ));
}

#[test]
fn the_constraint_a_schema_actually_wants_to_write() {
    let test = "xs:date(@end) - xs:date(@start) le xs:dayTimeDuration('P90D')";
    assert!(check(test, r#"<a start="2026-01-01" end="2026-03-01"/>"#));
    assert!(!check(test, r#"<a start="2026-01-01" end="2026-08-21"/>"#));
}

#[test]
fn a_duration_moves_a_date() {
    assert!(check(
        "xs:date('2026-01-01') + xs:dayTimeDuration('P90D') eq xs:date('2026-04-01')",
        "<a/>"
    ));
    assert!(check(
        "xs:date('2026-04-01') - xs:dayTimeDuration('P90D') eq xs:date('2026-01-01')",
        "<a/>"
    ));
    assert!(check(
        "xs:date('2026-01-01') + xs:yearMonthDuration('P1Y6M') eq xs:date('2027-07-01')",
        "<a/>"
    ));
}

#[test]
fn adding_months_clamps_the_day_rather_than_overflowing() {
    // XML Schema requires 31 January plus one month to be 28 February.
    assert!(check(
        "xs:date('2026-01-31') + xs:yearMonthDuration('P1M') eq xs:date('2026-02-28')",
        "<a/>"
    ));
    // And 29 February in a leap year.
    assert!(check(
        "xs:date('2024-01-31') + xs:yearMonthDuration('P1M') eq xs:date('2024-02-29')",
        "<a/>"
    ));
}

#[test]
fn durations_add_and_subtract_within_a_subtype() {
    assert!(check(
        "xs:dayTimeDuration('P1D') + xs:dayTimeDuration('P2D') eq xs:dayTimeDuration('P3D')",
        "<a/>"
    ));
    assert!(check(
        "xs:yearMonthDuration('P1Y') - xs:yearMonthDuration('P6M') eq xs:yearMonthDuration('P6M')",
        "<a/>"
    ));
}

#[test]
fn mixing_the_two_duration_subtypes_is_an_error() {
    // Whether a month exceeds thirty days has no answer, which is why the
    // subtypes are separate in the first place.
    let message = eval_error(
        "xs:yearMonthDuration('P1M') + xs:dayTimeDuration('P30D') eq xs:dayTimeDuration('P30D')",
        "<a/>",
    );
    assert_contains!(message, "xs:yearMonthDuration");
    assert_contains!(message, "xs:dayTimeDuration");
}

#[test]
fn durations_of_different_subtypes_do_not_compare() {
    let message = eval_error(
        "xs:yearMonthDuration('P1M') lt xs:dayTimeDuration('P30D')",
        "<a/>",
    );
    assert_contains!(message, "same type");
}

#[test]
fn duration_components_can_be_read() {
    assert!(check(
        "days-from-duration(xs:dayTimeDuration('P1DT2H30M15S')) = 1",
        "<a/>"
    ));
    assert!(check(
        "hours-from-duration(xs:dayTimeDuration('P1DT2H30M15S')) = 2",
        "<a/>"
    ));
    assert!(check(
        "minutes-from-duration(xs:dayTimeDuration('P1DT2H30M15S')) = 30",
        "<a/>"
    ));
    assert!(check(
        "seconds-from-duration(xs:dayTimeDuration('P1DT2H30M15S')) = 15",
        "<a/>"
    ));
    assert!(check(
        "years-from-duration(xs:yearMonthDuration('P1Y6M')) = 1",
        "<a/>"
    ));
    assert!(check(
        "months-from-duration(xs:yearMonthDuration('P1Y6M')) = 6",
        "<a/>"
    ));
}

#[test]
fn a_negative_duration_signs_every_component() {
    assert!(check(
        "days-from-duration(xs:dayTimeDuration('-P3D')) = -3",
        "<a/>"
    ));
    assert!(check(
        "xs:date('2026-01-01') - xs:date('2026-01-04') eq xs:dayTimeDuration('-P3D')",
        "<a/>"
    ));
}

#[test]
fn a_component_accessor_refuses_the_wrong_subtype() {
    let message = eval_error(
        "days-from-duration(xs:yearMonthDuration('P1M')) = 0",
        "<a/>",
    );
    assert_contains!(message, "xs:dayTimeDuration");
}

#[test]
fn adding_two_dates_is_an_error() {
    // XPath 2.0 gives it no meaning, and inventing one would hide a mistake.
    let message = eval_error(
        "xs:date('2026-01-01') + xs:date('2026-01-02') eq xs:date('2026-01-01')",
        "<a/>",
    );
    assert_contains!(message, "cannot be added");
}

#[test]
fn a_malformed_duration_is_an_error() {
    let message = eval_error(
        "xs:dayTimeDuration('P1X') eq xs:dayTimeDuration('P1D')",
        "<a/>",
    );
    assert_contains!(message, "P1X");

    // A month field in a dayTimeDuration is not a dayTimeDuration.
    let message = eval_error(
        "xs:dayTimeDuration('P1M') eq xs:dayTimeDuration('P1D')",
        "<a/>",
    );
    assert_contains!(message, "P1M");
}

#[test]
fn duration_constructors_are_refused_under_a_one_point_zero_binding() {
    let message = compile_error("xslt", "xs:dayTimeDuration('P1D')");
    assert_contains!(message, "XPath 2.0");
}

// ---------------------------------------------------------------------------
// Phase 2e: node comparisons, duration scaling, implicit timezone.
// ---------------------------------------------------------------------------

#[test]
fn is_asks_about_identity_not_content() {
    // Two elements with the same content are equal, and are not the same node.
    let doc = "<a><b>x</b><c>x</c></a>";
    assert!(check("b = c", doc));
    assert!(!check("b is c", doc));
    assert!(check("b is b", doc));
    assert!(check("b[1] is b[1]", doc));
}

#[test]
fn document_order_operators() {
    let doc = "<a><b/><c/></a>";
    assert!(check("b &lt;&lt; c", doc));
    assert!(!check("c &lt;&lt; b", doc));
    assert!(check("c >> b", doc));
    assert!(!check("b >> c", doc));
    // A node neither precedes nor follows itself.
    assert!(!check("b &lt;&lt; b", doc));
    assert!(!check("b >> b", doc));
}

#[test]
fn a_node_comparison_takes_exactly_one_node() {
    let doc = "<a><b/><b/></a>";
    let message = eval_error("b is b", doc);
    assert_contains!(message, "2 nodes");
    assert_contains!(message, "exactly one");

    // An atomic operand is a type error, not a coercion.
    let message = eval_error("'x' is 'x'", "<a/>");
    assert_contains!(message, "node comparison");
}

#[test]
fn an_empty_node_operand_yields_the_empty_sequence() {
    assert!(!check("missing is missing", "<a/>"));
    assert!(!check("missing &lt;&lt; b", "<a><b/></a>"));
}

#[test]
fn node_comparisons_are_refused_under_a_one_point_zero_binding() {
    for test in ["b is c", "b &lt;&lt; c", "b >> c"] {
        let message = compile_error("xslt", test);
        assert_contains!(message, "node comparison");
        assert_contains!(message, "xslt2");
    }
}

#[test]
fn is_is_still_an_element_name_in_name_position() {
    assert!(check("count(is) = 1", "<a><is/></a>"));
}

#[test]
fn a_duration_scales_by_a_number() {
    assert!(check(
        "xs:dayTimeDuration('P1D') * 3 eq xs:dayTimeDuration('P3D')",
        "<a/>"
    ));
    assert!(check(
        "3 * xs:dayTimeDuration('P1D') eq xs:dayTimeDuration('P3D')",
        "<a/>"
    ));
    assert!(check(
        "xs:dayTimeDuration('P6D') div 2 eq xs:dayTimeDuration('P3D')",
        "<a/>"
    ));
    assert!(check(
        "xs:yearMonthDuration('P1Y') * 2 eq xs:yearMonthDuration('P2Y')",
        "<a/>"
    ));
}

#[test]
fn dividing_two_durations_gives_a_number() {
    assert!(check(
        "xs:dayTimeDuration('P90D') div xs:dayTimeDuration('P30D') = 3",
        "<a/>"
    ));
    assert!(check(
        "xs:yearMonthDuration('P1Y') div xs:yearMonthDuration('P3M') = 4",
        "<a/>"
    ));
}

#[test]
fn multiplying_two_durations_is_an_error() {
    let message = eval_error(
        "xs:dayTimeDuration('P1D') * xs:dayTimeDuration('P1D') eq xs:dayTimeDuration('P1D')",
        "<a/>",
    );
    assert_contains!(message, "cannot be multiplied");
}

#[test]
fn months_scale_as_whole_months() {
    for test in [
        "xs:yearMonthDuration('P1M') * 1.5 eq xs:yearMonthDuration('P2M')",
        "xs:yearMonthDuration('P1M') * -1.5 eq xs:yearMonthDuration('-P1M')",
        "xs:yearMonthDuration('-P3M') div 2 eq xs:yearMonthDuration('-P1M')",
        "xs:yearMonthDuration('P49M') div 98 eq xs:yearMonthDuration('P1M')",
    ] {
        assert!(check(test, "<a/>"), "{test}");
    }
}

#[test]
fn the_implicit_timezone_defaults_to_utc() {
    // A value with no offset reads as UTC, so it equals the same value
    // written with Z.
    assert!(check(
        "xs:dateTime('2026-08-21T00:00:00') eq xs:dateTime('2026-08-21T00:00:00Z')",
        "<a/>"
    ));
}

#[test]
fn the_implicit_timezone_can_be_set() {
    use schematron_core::validate::ValidateOptions;

    let source = schema_with(
        "xslt2",
        r#"<ns prefix="xs" uri="http://www.w3.org/2001/XMLSchema"/>
           <pattern><rule context="a">
             <assert test="xs:dateTime('2026-08-21T00:00:00') eq xs:dateTime('2026-08-21T05:00:00Z')">m</assert>
             <assert test="index-of(xs:dateTime('2026-08-21T00:00:00'), xs:dateTime('2026-08-21T05:00:00Z')) eq 1">missing instant</assert>
             <assert test="count(distinct-values((xs:dateTime('2026-08-21T00:00:00'), xs:dateTime('2026-08-21T05:00:00Z')))) = 1">duplicate instant</assert>
             <assert test="deep-equal(xs:dateTime('2026-08-21T00:00:00'), xs:dateTime('2026-08-21T05:00:00Z'))">same instant</assert>
             <assert test="not(deep-equal(xs:dateTime('2026-08-21T00:00:00'), xs:dateTime('2026-08-21T00:00:00Z')))">different instants</assert>
           </rule></pattern>"#,
    );
    let schema = Schema::from_str(&source).expect("schema should compile");
    let document = Document::from_str("<a/>").unwrap();

    // Under UTC the two are five hours apart.
    assert!(!schema.validate(&document).unwrap().is_valid());

    // Read as UTC-5, the offsetless value is the same instant.
    let options = ValidateOptions::new().with_implicit_timezone(-5 * 60);
    assert!(schema
        .validate_with(&document, &options)
        .unwrap()
        .is_valid());
}

#[test]
fn timezone_from_a_value_reports_its_own_offset() {
    assert!(check(
        "timezone-from-dateTime(xs:dateTime('2026-08-21T00:00:00+01:00')) eq xs:dayTimeDuration('PT1H')",
        "<a/>"
    ));
    assert!(check(
        "timezone-from-date(xs:date('2026-08-21Z')) eq xs:dayTimeDuration('PT0S')",
        "<a/>"
    ));
    // A value with no offset has no timezone, which is the empty sequence.
    assert!(check(
        "empty(timezone-from-date(xs:date('2026-08-21')))",
        "<a/>"
    ));
}

#[test]
fn adjust_to_timezone_converts_when_a_timezone_is_already_present() {
    // The instant is preserved; only its offset — and so its local fields —
    // changes. A date can roll to an adjacent day this way.
    assert!(check(
        "adjust-dateTime-to-timezone(xs:dateTime('2026-08-21T09:00:00+02:00'), xs:dayTimeDuration('-PT5H')) \
         eq xs:dateTime('2026-08-21T02:00:00-05:00')",
        "<a/>"
    ));
    assert!(check(
        "adjust-date-to-timezone(xs:date('2002-03-07-07:00'), xs:dayTimeDuration('-PT10H')) \
         eq xs:date('2002-03-06-10:00')",
        "<a/>"
    ));
    assert!(check(
        "adjust-time-to-timezone(xs:time('10:00:00-07:00'), xs:dayTimeDuration('-PT10H')) \
         eq xs:time('07:00:00-10:00')",
        "<a/>"
    ));
}

#[test]
fn adjust_to_timezone_attaches_without_converting_when_there_was_none() {
    assert!(check(
        "adjust-dateTime-to-timezone(xs:dateTime('2026-08-21T09:00:00'), xs:dayTimeDuration('-PT5H')) \
         eq xs:dateTime('2026-08-21T09:00:00-05:00')",
        "<a/>"
    ));
}

#[test]
fn adjust_to_timezone_with_an_empty_timezone_strips_it() {
    assert!(check(
        "string(adjust-dateTime-to-timezone(xs:dateTime('2026-08-21T09:00:00+02:00'), ())) \
         = '2026-08-21T09:00:00'",
        "<a/>"
    ));
}

#[test]
fn adjust_to_timezone_with_one_argument_uses_the_implicit_timezone() {
    use schematron_core::validate::ValidateOptions;

    let source = schema_with(
        "xslt2",
        r#"<ns prefix="xs" uri="http://www.w3.org/2001/XMLSchema"/>
           <pattern><rule context="a">
             <assert test="adjust-dateTime-to-timezone(xs:dateTime('2026-08-21T09:00:00+02:00'))
                            eq xs:dateTime('2026-08-21T02:00:00-05:00')">m</assert>
           </rule></pattern>"#,
    );
    let schema = Schema::from_str(&source).expect("schema should compile");
    let document = Document::from_str("<a/>").unwrap();
    let options = ValidateOptions::new().with_implicit_timezone(-5 * 60);
    assert!(schema
        .validate_with(&document, &options)
        .unwrap()
        .is_valid());
}

#[test]
fn adjust_to_timezone_propagates_the_empty_sequence() {
    assert!(check("empty(adjust-dateTime-to-timezone(()))", "<a/>"));
}

#[test]
fn timezone_offsets_require_whole_minutes_within_fourteen_hours() {
    for (kind, value) in [
        ("date", "2026-08-21"),
        ("dateTime", "2026-08-21T09:00:00"),
        ("time", "09:00:00"),
    ] {
        let adjust =
            format!("adjust-{kind}-to-timezone(xs:{kind}('{value}'), xs:dayTimeDuration(@offset))");
        for offset in ["PT30S", "-PT0.5S", "PT14H1S", "-PT14H1S"] {
            let error = eval_error(
                &format!("exists({adjust})"),
                &format!("<a offset='{offset}'/>"),
            );
            assert!(
                error.contains("FODT0003"),
                "{adjust} with {offset}: {error}"
            );
        }
        for (duration, offset) in [
            ("PT14H", "+14:00"),
            ("-PT14H", "-14:00"),
            ("PT60S", "+00:01"),
        ] {
            let test = format!("string({adjust}) = '{value}{offset}'");
            assert!(check(&test, &format!("<a offset='{duration}'/>")), "{test}");
        }
    }
}

#[test]
fn timezone_offsets_in_lexical_values_obey_the_same_limits() {
    for (kind, value) in [
        ("date", "2026-08-21"),
        ("dateTime", "2026-08-21T09:00:00"),
        ("time", "09:00:00"),
    ] {
        for offset in ["+14:01", "-14:59", "++1:00", "+01:-2"] {
            let document = format!("<a value='{value}{offset}'/>");
            assert!(
                check(&format!("not(@value castable as xs:{kind})"), &document),
                "{value}{offset}"
            );
        }
        for offset in ["+14:00", "-14:00", "+13:59"] {
            let document = format!("<a value='{value}{offset}'/>");
            assert!(
                check(&format!("@value castable as xs:{kind}"), &document),
                "{value}{offset}"
            );
        }
    }
}

#[test]
fn adjust_to_timezone_refuses_an_out_of_range_timezone() {
    let message = eval_error(
        "adjust-dateTime-to-timezone(xs:dateTime('2026-08-21T09:00:00'), xs:dayTimeDuration('PT15H'))",
        "<a/>",
    );
    assert_contains!(message, "adjust-dateTime-to-timezone()");
    assert_contains!(message, "-14:00");
}

#[test]
fn implicit_timezone_reports_the_runs_setting() {
    assert!(check(
        "implicit-timezone() eq xs:dayTimeDuration('PT0S')",
        "<a/>"
    ));
}

// ---------------------------------------------------------------------------
// Phase 3: the type operators.
// ---------------------------------------------------------------------------

#[test]
fn castable_as_reports_instead_of_aborting() {
    // The whole point of the operator. Before it, asking whether an attribute
    // held a date meant calling xs:date(), which raises an error and stops the
    // run — so a schema could not report a bad date as a finding.
    assert!(check("@d castable as xs:date", r#"<a d="2026-08-21"/>"#));
    assert!(!check("@d castable as xs:date", r#"<a d="2026-02-30"/>"#));
    assert!(!check("@d castable as xs:date", r#"<a d="not-a-date"/>"#));

    // And the guarded form a schema actually writes.
    let guarded = "not(@d castable as xs:date) or xs:date(@d) lt xs:date('2030-01-01')";
    assert!(check(guarded, r#"<a d="2026-08-21"/>"#));
    assert!(check(guarded, r#"<a d="rubbish"/>"#));
}

#[test]
fn castable_as_checks_the_lexical_form() {
    assert!(check("'12' castable as xs:integer", "<a/>"));
    assert!(!check("'12.5' castable as xs:integer", "<a/>"));
    assert!(check("'12.5' castable as xs:decimal", "<a/>"));
    assert!(!check("'x' castable as xs:double", "<a/>"));
    assert!(check("'true' castable as xs:boolean", "<a/>"));
    assert!(!check("'yes' castable as xs:boolean", "<a/>"));
    assert!(check("'P90D' castable as xs:dayTimeDuration", "<a/>"));
    assert!(!check("'P90D' castable as xs:yearMonthDuration", "<a/>"));
}

#[test]
fn cast_as_converts_and_the_result_is_usable() {
    assert!(check(
        "'2026-08-21' cast as xs:date eq xs:date('2026-08-21')",
        "<a/>"
    ));
    assert!(check("'12' cast as xs:integer = 12", "<a/>"));
    assert!(check("@n cast as xs:double + 1 = 3", r#"<a n="2"/>"#));
    assert!(check("'true' cast as xs:boolean", "<a/>"));
}

#[test]
fn cast_as_errors_where_castable_as_reports_false() {
    // The two are the same test; only the failure mode differs.
    assert!(!check("'x' castable as xs:date", "<a/>"));
    let message = eval_error("'x' cast as xs:date eq xs:date('2026-08-21')", "<a/>");
    assert_contains!(message, "cannot be cast");
}

#[test]
fn an_empty_operand_needs_the_optional_marker() {
    assert!(!check("missing castable as xs:date", "<a/>"));
    assert!(check("missing castable as xs:date?", "<a/>"));

    let message = eval_error("(missing cast as xs:date) eq xs:date('2026-08-21')", "<a/>");
    assert_contains!(message, "nothing to cast");
}

#[test]
fn instance_of_matches_node_kinds() {
    let doc = "<a><b/>text<!--c--></a>";
    assert!(check(". instance of element()", doc));
    assert!(check(". instance of node()", doc));
    assert!(check(". instance of item()", doc));
    assert!(check("b instance of element()", doc));
    assert!(check("text() instance of text()", doc));
    assert!(check("comment() instance of comment()", doc));
    assert!(!check("b instance of attribute()", doc));
}

#[test]
fn instance_of_matches_a_named_element() {
    let doc = "<a><b/></a>";
    assert!(check("b instance of element(b)", doc));
    assert!(!check("b instance of element(c)", doc));
}

#[test]
fn instance_of_matches_atomic_types() {
    assert!(check("'x' instance of xs:string", "<a/>"));
    assert!(check("true() instance of xs:boolean", "<a/>"));
    assert!(check("xs:date('2026-08-21') instance of xs:date", "<a/>"));
    assert!(check(
        "xs:dayTimeDuration('P1D') instance of xs:dayTimeDuration",
        "<a/>"
    ));
    assert!(check("'x' instance of xs:anyAtomicType", "<a/>"));
    // A node is not an atomic value; `instance of` does not atomize.
    assert!(!check("@n instance of xs:string", r#"<a n="1"/>"#));
}

// ---------------------------------------------------------------------------
// Phase 4: the numeric hierarchy.
// ---------------------------------------------------------------------------

#[test]
fn a_literal_carries_the_type_it_is_written_as() {
    // XPath 2.0 assigns these types lexically, not by value: `1.0` is a
    // decimal even though it equals the integer `1`. Documented in
    // spec/xpath2/.
    assert!(check("1 instance of xs:integer", "<a/>"));
    assert!(!check("1.0 instance of xs:integer", "<a/>"));
    assert!(check("1.0 instance of xs:decimal", "<a/>"));
    assert!(check("1.5 instance of xs:decimal", "<a/>"));
    assert!(!check("1.5 instance of xs:integer", "<a/>"));
}

#[test]
fn an_integer_is_also_a_decimal_but_not_a_double() {
    // `xs:integer` derives from `xs:decimal` by restriction in XML Schema,
    // so an integer matches `instance of xs:decimal` too. `xs:float` and
    // `xs:double` are unrelated primitive types, so an integer matches
    // neither — this corrects a divergence the crate previously had from
    // real XPath 2.0, back when every number reported as `xs:double`.
    assert!(check("1 instance of xs:decimal", "<a/>"));
    assert!(!check("1 instance of xs:double", "<a/>"));
    assert!(!check("1 instance of xs:float", "<a/>"));
    assert!(check("1 instance of xs:anyAtomicType", "<a/>"));
}

#[test]
fn cast_as_tags_the_result_with_the_type_named() {
    assert!(check(
        "'1' cast as xs:integer instance of xs:integer",
        "<a/>"
    ));
    assert!(check(
        "'1.5' cast as xs:decimal instance of xs:decimal",
        "<a/>"
    ));
    assert!(check("'1.5' cast as xs:float instance of xs:float", "<a/>"));
    assert!(check(
        "'1.5' cast as xs:double instance of xs:double",
        "<a/>"
    ));
    // Casting itself is still lexical, unaffected by this: `'1'` is castable
    // as `xs:integer` whether or not the source text looks like one.
    assert!(check("'1' castable as xs:integer", "<a/>"));
}

#[test]
fn a_for_bound_item_keeps_its_tag() {
    // Binding a sequence item to a variable does not launder its type.
    assert!(check(
        "some $x in (1, 2) satisfies $x instance of xs:integer",
        "<a/>"
    ));
    assert!(check(
        "(for $x in (1.5) return $x) instance of xs:decimal",
        "<a/>"
    ));
}

#[test]
fn exact_arithmetic_follows_xpath_two_promotion() {
    // "Exact decimal arithmetic" in spec/xpath2/, row by row.
    for test in [
        "0.1 + 0.2 = 0.3",
        "string(0.1 + 0.2) = '0.3'",
        "(0.1 + 0.2) instance of xs:decimal",
        "(1 + 1) instance of xs:integer",
        "(7 mod 2) instance of xs:integer",
        "(2 * 3) instance of xs:integer",
        "(4 div 2) instance of xs:decimal",
        "not((4 div 2) instance of xs:integer)",
        "string(1 div 3) = '0.3333333333333333333333333333'",
        "string(123456789012345678 + 1) = '123456789012345679'",
        "123456789012345678 != 123456789012345679",
        "123456789012345678 lt 123456789012345679",
        "(1 + xs:double(1)) instance of xs:double",
        "(@n + 1) instance of xs:double",
        "(xs:decimal(@n) + 1) instance of xs:decimal",
        "string(-(0.5)) = '-0.5'",
        "(-1) instance of xs:integer",
        "string(1.50) = '1.5'",
        "string(2.0) = '2'",
        "string(xs:decimal('0012.3400')) = '12.34'",
        "xs:decimal(xs:double(0.1)) = 0.1",
        "string(xs:integer(10.0)) = '10'",
        "deep-equal(0.1 + 0.2, 0.3)",
        "0.3 = (for $x in (0.1, 0.2) return $x + 0.1)",
        "every $x in (1 to 3) satisfies $x instance of xs:integer",
        "count((1, 2)) instance of xs:integer",
        // General comparisons, each operator, exactly.
        "0.1 + 0.2 &lt;= 0.3",
        "0.3 >= 0.1 + 0.2",
        "not(0.1 + 0.2 &lt; 0.3)",
        "not(0.1 + 0.2 > 0.3)",
        "123456789012345678 &lt; 123456789012345679",
        "123456789012345679 > 123456789012345678",
    ] {
        assert!(check(test, "<a n='2'/>"), "{test}");
    }
}

#[test]
fn deep_equal_compares_each_numeric_pair_at_its_promoted_precision() {
    for test in [
        "not(deep-equal((1, 9007199254740992), (1, 9007199254740993)))",
        "not(deep-equal(1.00000000000000000001, 1.00000000000000000002))",
        "deep-equal(9007199254740993, 9007199254740993.0)",
        "deep-equal(9007199254740993, xs:double(9007199254740992))",
    ] {
        assert!(check(test, "<a/>"), "{test}");
    }
}

#[test]
fn exact_aggregates_and_rounding_keep_their_type() {
    for test in [
        "sum((0.1, 0.2)) = 0.3",
        "sum((1, 2)) instance of xs:integer",
        "sum((1, 2.5)) instance of xs:decimal",
        "sum(()) = 0",
        "avg((1, 2)) instance of xs:decimal",
        "string(avg((1, 2))) = '1.5'",
        "min((3, 1.5, 2)) = 1.5",
        "min((3, 1.5)) instance of xs:decimal",
        "max((3, 1, 2)) instance of xs:integer",
        "max((3, 1, 2)) = 3",
        "string(abs(-0.25)) = '0.25'",
        "abs(-2) instance of xs:integer",
        "string(floor(-1.5)) = '-2'",
        "string(ceiling(1.25)) = '2'",
        "string(round(2.5)) = '3'",
        "string(round(-2.5)) = '-2'",
        "round(-2.51) = -3",
        "round(79228162514264337593543950335) = 79228162514264337593543950335",
        "round(-79228162514264337593543950335) = -79228162514264337593543950335",
        "round(7922816251426433759354395033.5) = 7922816251426433759354395034",
        "floor(1.5) instance of xs:decimal",
        "round(1) instance of xs:integer",
        // Not all exact: the double path, as before.
        "sum((1, xs:double(2))) instance of xs:double",
        "max((1, xs:double(2))) instance of xs:double",
        "avg((1, xs:double(2))) = 1.5",
        "floor(xs:double(1.5)) = 1",
    ] {
        assert!(check(test, "<a/>"), "{test}");
    }
}

#[test]
fn node_predicates_use_single_numbers_as_positions() {
    let document = "<a><item>first</item><item>second</item></a>";
    for test in [
        "string-join(item[2 to 2], ',') = 'second'",
        "string-join((item)[reverse(xs:double(2))], ',') = 'second'",
        "empty(item[1.00000000000000000001])",
        "empty(item[reverse(1.00000000000000000001)])",
        "count(item[reverse('yes')]) = 2",
        "empty(item[()])",
    ] {
        assert!(check(test, document), "{test}");
    }
}

#[test]
fn a_multi_number_predicate_is_an_evaluation_error() {
    let message = eval_error("exists(item[(1, 2)])", "<a><item/></a>");
    assert_contains!(message, "no effective boolean value");
}

#[test]
fn exact_division_by_zero_and_overflow_are_errors() {
    for (test, code) in [
        ("1 div 0 = 0", "FOAR0001"),
        ("1.5 mod 0 = 0", "FOAR0001"),
        ("79228162514264337593543950335 + 1 = 0", "FOAR0002"),
        ("79228162514264337593543950335 * 2 = 0", "FOAR0002"),
        ("sum((79228162514264337593543950335, 1)) = 0", "FOAR0002"),
        ("avg((79228162514264337593543950335, 1)) = 0", "FOAR0002"),
    ] {
        assert_contains!(evaluation_fails(test, "<a/>").unwrap(), code);
    }
    // With a double operand, IEEE 754 as before.
    assert!(check("string(1 div xs:double(0)) = 'INF'", "<a/>"));
    // Too large to be exact: a literal is a double, a cast is refused.
    assert!(check(
        "100000000000000000000000000000 instance of xs:double",
        "<a/>"
    ));
    assert!(evaluation_fails("xs:decimal('100000000000000000000000000000') = 0", "<a/>").is_some());
    assert!(evaluation_fails("xs:decimal('1e3') = 0", "<a/>").is_some());
    assert!(evaluation_fails("xs:integer('100000000000000000000000000000') = 0", "<a/>").is_some());
}

#[test]
fn xpath_one_numbers_are_still_doubles() {
    let schema = Schema::from_str(
        r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
             <pattern><rule context="a">
               <report test="true()">[<value-of select="123456789012345678"/>|<value-of select="0.1 + 0.2"/>|<value-of select="1 div 0"/>]</report>
             </rule></pattern>
           </schema>"#,
    )
    .unwrap();
    let report = schema
        .validate(&Document::from_str("<a/>").unwrap())
        .unwrap();
    assert_eq!(
        report.reports().next().unwrap().text,
        "[123456789012345680|0.30000000000000004|Infinity]"
    );
}

#[test]
fn occurrence_indicators_bound_the_length() {
    let doc = "<a><b/><b/></a>";
    assert!(check("b instance of element()*", doc));
    assert!(check("b instance of element()+", doc));
    assert!(!check("b instance of element()", doc));
    assert!(!check("b instance of element()?", doc));

    assert!(check("missing instance of element()*", doc));
    assert!(check("missing instance of element()?", doc));
    assert!(!check("missing instance of element()+", doc));
}

#[test]
fn empty_sequence_matches_only_nothing() {
    assert!(check("missing instance of empty-sequence()", "<a/>"));
    assert!(!check("b instance of empty-sequence()", "<a><b/></a>"));
}

#[test]
fn treat_as_passes_through_or_errors() {
    assert!(check(
        "(b treat as element()) instance of element()",
        "<a><b/></a>"
    ));

    let message = eval_error("(b treat as attribute()) instance of node()", "<a><b/></a>");
    assert_contains!(message, "treat as");
}

#[test]
fn cast_as_refuses_a_node_or_sequence_type() {
    // Casting a node has no meaning, so it is a syntax error rather than a
    // silently odd result.
    let message = compile_error("xslt2", "@d cast as element()");
    assert_contains!(message, "atomic type");
}

#[test]
fn type_operators_bind_tighter_than_comparison() {
    // `x cast as xs:integer = 12` must group as `(x cast as xs:integer) = 12`.
    assert!(check("'12' cast as xs:integer = 12", "<a/>"));
    assert!(check("'12' castable as xs:integer = true()", "<a/>"));
}

#[test]
fn type_operators_are_refused_under_a_one_point_zero_binding() {
    for (test, fragment) in [
        ("@d castable as xs:date", "castable as"),
        ("@d cast as xs:date", "cast as"),
        (". instance of element()", "instance of"),
        (". treat as element()", "treat as"),
    ] {
        let message = compile_error("xslt", test);
        assert_contains!(message, fragment);
        assert_contains!(message, "xslt2");
    }
}

#[test]
fn the_keywords_are_still_element_names_in_name_position() {
    // `cast`, `instance` and the rest are not reserved words. They are only
    // operators when their partner word follows.
    assert!(check("count(cast) = 1", "<a><cast/></a>"));
    assert!(check("count(instance) = 1", "<a><instance/></a>"));
    assert!(check("count(treat) = 1", "<a><treat/></a>"));
}

#[test]
fn kind_tests_work_as_path_node_tests() {
    const DOC: &str = r#"<a>text<b id="1"/><c/><b id="2"/><!--note--><?pi data?></a>"#;

    // `element()` names the kind outright, so it selects elements whatever
    // the axis — unlike `*`, which selects the axis's principal node type.
    assert!(check("count(element()) = 3", DOC));
    assert!(check("count(element(b)) = 2", DOC));
    assert!(check("count(element(*)) = 3", DOC));
    assert!(check("count(self::element(a)) = 1", DOC));

    // A step whose test is an attribute kind test defaults to the attribute
    // axis, per XPath 2.0 section 3.2.1.1. Without that rule it could never
    // match: the child axis yields no attributes.
    assert!(check("count(b/attribute()) = 2", DOC));
    assert!(check("count(b/attribute(id)) = 2", DOC));
    assert!(check("count(b/attribute(absent)) = 0", DOC));

    // An axis written out is respected, and the child axis has no attributes.
    assert!(check("count(b/child::attribute()) = 0", DOC));

    // `document-node()` matches the root, which is the parent of the
    // document element rather than one of its children.
    assert!(check("count(/self::document-node()) = 1", DOC));
    assert!(check("count(ancestor-or-self::document-node()) = 1", DOC));
    assert!(check("count(/document-node()) = 0", DOC));

    // The XPath 1.0 node tests keep working and keep their meaning.
    assert!(check("count(node()) = 6", DOC));
    assert!(check("count(text()) = 1", DOC));
    assert!(check("count(comment()) = 1", DOC));
    assert!(check("count(processing-instruction()) = 1", DOC));
}

#[test]
fn kind_tests_as_node_tests_are_refused_under_a_one_point_zero_binding() {
    // Being told `element` is an unknown function would send the reader
    // hunting for a typo. The message names the construct and the binding
    // that enables it.
    for (test, written) in [
        ("count(element())", "element()"),
        ("count(element(b))", "element()"),
        ("count(b/attribute())", "attribute()"),
        ("count(self::document-node())", "document-node()"),
    ] {
        let message = compile_error("xslt", test);
        assert_contains!(message, written);
        assert_contains!(message, "kind test");
        assert_contains!(message, "xslt2");
    }
}

#[test]
fn an_element_named_like_a_kind_test_is_still_a_name_test() {
    // `element` is only a kind test when followed by `(`. As a bare name it
    // is an ordinary element name, under either binding.
    const DOC: &str = "<a><element/><attribute/></a>";
    assert!(check("count(element) = 1", DOC));
    assert!(check("count(attribute) = 1", DOC));
    assert!(check("name(element) = 'element'", DOC));
}

#[test]
fn nested_ranges_and_loops_are_bounded_together() {
    // A limit on one range cannot see this: each of the three below is well
    // under it, and the product is close to a billion items. libFuzzer found
    // the shape as a slow unit; the budget is shared across nested
    // constructs so that the product is what is bounded.
    const DOC: &str = "<a/>";

    // Each of these is legitimate and must keep working.
    assert!(check("count(1 to 999999) = 999999", DOC));
    assert!(check(
        "count(for $i in 1 to 999 return for $j in 1 to 999 return $j) = 998001",
        DOC
    ));
    assert!(check("count(for $i in 1 to 10 return $i * 2) = 10", DOC));
    assert!(check("some $i in 1 to 10 satisfies $i = 5", DOC));

    // And each of these asks for more than the budget allows.
    for test in [
        "count(for $i in 1 to 999 return for $j in 1 to 999 return for $k in 1 to 999 return $k)",
        // Both ranges are under the single-range limit; their product is not.
        "count(for $i in 1 to 4000 return for $j in 1 to 4000 return $j)",
    ] {
        let source = schema_with(
            "xslt2",
            &format!(
                r#"<pattern><rule context="a"><assert test="{test}">m</assert></rule></pattern>"#
            ),
        );
        let schema = Schema::from_str(&source).expect("it compiles; the cost is at evaluation");
        let document = Document::from_str(DOC).unwrap();
        let error = schema
            .validate(&document)
            .expect_err("an expression this large must be refused, not run");
        assert_contains!(error.to_string(), "items");
    }
}

#[test]
fn the_budget_does_not_leak_between_expressions() {
    // The budget is thread-local, so a large-but-legal expression must not
    // leave a later one short. Two rules, each asking for most of it.
    let source = schema_with(
        "xslt2",
        r#"<pattern>
             <rule context="a">
               <assert test="count(1 to 900000) = 900000">first</assert>
               <assert test="count(1 to 900000) = 900000">second</assert>
             </rule>
           </pattern>"#,
    );
    let schema = Schema::from_str(&source).unwrap();
    let document = Document::from_str("<a/>").unwrap();
    let report = schema.validate(&document).expect("both must run");
    assert!(report.is_valid(), "{}", report.to_text());
}

#[test]
fn insert_before_refuses_a_nan_position() {
    let error = eval_error(
        "count(insert-before(('a'), xs:double('NaN'), 'x')) = 2",
        "<a/>",
    );
    assert!(error.contains("must be a number, not NaN"), "{error}");
}

#[test]
fn a_timezone_that_overflows_minutes_is_refused() {
    let error = eval_error(
        "exists(adjust-dateTime-to-timezone(xs:dateTime('2026-08-21T09:00:00+02:00'), \
         xs:dayTimeDuration('P100000000000000000000D')))",
        "<a/>",
    );
    assert!(error.contains("outside the valid range"), "{error}");
}

#[test]
fn ranges_from_zero_and_duration_types_are_exact() {
    assert!(check("count(0 to 5) = 6", "<a/>"));
    assert!(check(
        "xs:dayTimeDuration('PT1H') instance of xs:duration",
        "<a/>"
    ));
    assert!(check(
        "not(xs:dayTimeDuration('PT1H') instance of xs:date)",
        "<a/>"
    ));
}

/// Whether validating `<a .../>` with `test` under `xslt2` is an evaluation error.
fn evaluation_fails(test: &str, document: &str) -> Option<String> {
    let source = schema_with(
        "xslt2",
        &format!(
            r#"<pattern><rule context="a"><assert test="{test}">failed</assert></rule></pattern>"#
        ),
    );
    let schema = Schema::from_str(&source).unwrap();
    schema
        .validate(&Document::from_str(document).unwrap())
        .err()
        .map(|e| e.to_string())
}

#[test]
fn temporal_and_duration_operations_keep_their_types_and_signs() {
    assert!(check(
        "xs:date('2020-01-01') != xs:date('2020-01-02')",
        "<a/>"
    ));
    assert!(check(
        "not(xs:date('2020-01-01') != xs:date('2020-01-01'))",
        "<a/>"
    ));
    assert!(check(
        "xs:date('2020-01-01') instance of xs:anyAtomicType",
        "<a/>"
    ));
    assert!(check(
        "not(xs:date('2020-01-01') instance of xs:string)",
        "<a/>"
    ));
    assert!(check(
        "xs:dayTimeDuration('PT2H') - xs:dayTimeDuration('PT30M') = xs:dayTimeDuration('PT1H30M')",
        "<a/>"
    ));
    assert!(check(
        "xs:yearMonthDuration('P2Y') - xs:yearMonthDuration('P3M') = xs:yearMonthDuration('P1Y9M')",
        "<a/>"
    ));
    assert_contains!(
        evaluation_fails(
            "xs:date('2020-01-01') lt xs:dateTime('2020-01-01T00:00:00')",
            "<a/>"
        )
        .unwrap(),
        "lt"
    );
}

#[test]
fn value_comparison_errors_name_the_general_comparison() {
    for (op, general) in [
        ("eq", "="),
        ("ne", "!="),
        ("lt", "<"),
        ("le", "<="),
        ("gt", ">"),
        ("ge", ">="),
    ] {
        let message = evaluation_fails(&format!("(1, 2) {op} 1"), "<a/>").unwrap();
        assert_contains!(message, &format!("use `{general}`"));
    }
}

#[test]
fn ranges_check_their_bounds_and_budget() {
    assert_contains!(
        evaluation_fails("count(1 to number('x')) = 0", "<a/>").unwrap(),
        "must be numbers"
    );
    assert_contains!(
        evaluation_fails("count(number('x') to 1) = 0", "<a/>").unwrap(),
        "must be numbers"
    );
    // Ten items, far from either limit, however large the bounds are.
    assert!(check("count(9000000 to 9000009) = 10", "<a/>"));
    // Scopes close: a hundred sequential inner `for`s never nest.
    assert!(check(
        "sum(for $i in 1 to 100 return (for $j in 1 return $j)) = 100",
        "<a/>"
    ));
}

#[test]
fn sequence_functions_compare_and_atomize_exactly() {
    assert!(check("deep-equal(number('x'), number('x'))", "<a/>"));
    assert!(check("not(deep-equal(number('x'), 1))", "<a/>"));
    assert!(check(
        "not(deep-equal(xs:date('2020-01-02'), xs:date('2020-01-01')))",
        "<a/>"
    ));
    assert!(check("not(deep-equal(@x, @y))", "<a x='1' y='1'/>"));
    assert!(check("deep-equal(@x, @x)", "<a x='1' y='1'/>"));
    assert!(check("not(data(.) instance of node())", "<a>v</a>"));
    assert!(check("string(max((1, number('x')))) = 'NaN'", "<a/>"));
    assert!(check("string(min((number('x'), 1))) = 'NaN'", "<a/>"));
}

#[test]
fn end_of_day_times_denote_midnight() {
    for test in [
        "xs:time('24:00:00') eq xs:time('00:00:00')",
        "hours-from-time(xs:time('24:00:00.000Z')) = 0",
        "string(xs:time('24:00:00+05:30')) = '00:00:00+05:30'",
        "not('24:00:00.' castable as xs:time)",
        "not('24:+0:00' castable as xs:time)",
        "not('24:00:00.0001' castable as xs:time)",
    ] {
        assert!(check(test, "<a/>"), "{test}");
    }
}

#[test]
fn end_of_day_date_times_advance_the_local_calendar_date() {
    for (input, expected) in [
        ("2024-02-28T24:00:00.0+05:30", "2024-02-29T00:00:00+05:30"),
        ("2024-02-29T24:00:00", "2024-03-01T00:00:00"),
        ("2100-02-28T24:00:00", "2100-03-01T00:00:00"),
        ("2026-12-31T24:00:00Z", "2027-01-01T00:00:00Z"),
        (
            "9223372036854775807-12-30T24:00:00",
            "9223372036854775807-12-31T00:00:00",
        ),
    ] {
        let test = format!("string(xs:dateTime(@value)) = '{expected}'");
        assert!(check(&test, &format!("<a value='{input}'/>")), "{input}");
    }
    for input in ["2023-02-29T24:00:00", "9223372036854775807-12-31T24:00:00"] {
        assert!(
            check(
                "not(@value castable as xs:dateTime)",
                &format!("<a value='{input}'/>")
            ),
            "{input}"
        );
    }
}

#[test]
fn date_and_time_arithmetic_is_exact_across_offsets_and_centuries() {
    for test in [
        // A timezone offset is kept, not applied twice or in reverse.
        "string(xs:dateTime('2020-01-01T10:00:00+01:00') + xs:dayTimeDuration('PT1H')) = '2020-01-01T11:00:00+01:00'",
        "string(xs:dateTime('2020-01-01T10:00:00-05:30') + xs:dayTimeDuration('PT30M')) = '2020-01-01T10:30:00-05:30'",
        // Minutes and seconds both count toward an instant, and back out of one.
        "xs:dateTime('2020-01-01T10:01:00Z') - xs:dateTime('2020-01-01T10:00:00Z') = xs:dayTimeDuration('PT1M')",
        "xs:dateTime('2020-01-01T10:00:30Z') - xs:dateTime('2020-01-01T10:00:00Z') = xs:dayTimeDuration('PT30S')",
        "string(xs:dateTime('2020-01-01T10:00:00Z') + xs:dayTimeDuration('PT1H23M45S')) = '2020-01-01T11:23:45Z'",
        // Century and 400-year boundaries of the civil calendar.
        "string(xs:date('2100-02-28') + xs:dayTimeDuration('P1D')) = '2100-03-01'",
        "string(xs:date('2400-02-28') + xs:dayTimeDuration('P1D')) = '2400-02-29'",
        "string(xs:date('2400-02-28') + xs:dayTimeDuration('P2D')) = '2400-03-01'",
        "string(xs:date('2399-12-31') + xs:dayTimeDuration('P1D')) = '2400-01-01'",
        // Durations compare by kind and by every component.
        "not(deep-equal(xs:dayTimeDuration('PT1H'), xs:dayTimeDuration('PT2H')))",
        "string(xs:yearMonthDuration('P0M')) = 'P0M'",
        // Time lexical forms.
        "'24:00:00' castable as xs:time",
        "not('24:30:00' castable as xs:time)",
        "not('24:00:01' castable as xs:time)",
        "not('10:00:5' castable as xs:time)",
        "not('10:00:0x' castable as xs:time)",
        // A one-number sequence is true exactly when the number is non-zero.
        "boolean(for $x in 1 return $x)",
        "not(boolean(for $x in 0 return $x))",
    ] {
        assert!(check(test, "<a/>"), "{test}");
    }
}

#[test]
fn node_order_operators_lex_at_any_offset() {
    // `>>` and `<<` are two characters wherever they appear.
    assert!(check("b[2] >> b[1]", "<a><b/><b/></a>"));
    assert!(check("not(b[1] >> b[2])", "<a><b/><b/></a>"));
    assert!(check("b[1] &lt;&lt; b[2]", "<a><b/><b/></a>"));
}

#[test]
fn decimal_seconds_survive_calendar_operations() {
    let xml = "<doc><a/></doc>";
    let document = Document::from_str(xml).unwrap();
    for binding in ["xslt2", "xslt3"] {
        for test in [
            "xs:date('2024-01-01') + xs:dayTimeDuration('PT86399.9999999999999999S') = xs:date('2024-01-01')",
            "xs:date('2024-01-01') - xs:dayTimeDuration('PT0.0000000000000001S') = xs:date('2023-12-31')",
            "xs:time('12:00:01.0000000000000001') ne xs:time('12:00:01')",
            "xs:time('12:00:59.9999999999999999') + xs:dayTimeDuration('PT0.0000000000000001S') eq xs:time('12:01:00')",
            "seconds-from-time(xs:time('12:00:59.9999999999999999')) eq 59.9999999999999999",
            "xs:time('12:00:01.0000000000000001') - xs:time('12:00:01') eq xs:dayTimeDuration('PT0.0000000000000001S')",
            "string(adjust-dateTime-to-timezone(xs:dateTime('2024-01-01T23:00:01.0000000000000001Z') + xs:yearMonthDuration('P1M'), xs:dayTimeDuration('PT1H'))) eq '2024-02-02T00:00:01.0000000000000001+01:00'",
            "count(distinct-values((xs:time('12:00:01.0000000000000001'), xs:time('12:00:01')))) eq 2",
        ] {
            let body = format!(r#"<pattern><rule context="a"><assert test="{test}">failed</assert></rule></pattern>"#);
            let schema = Schema::from_str(&schema_with(binding, &body)).unwrap();
            assert!(schema.validate(&document).unwrap().is_valid(), "{binding} {test}");
            let report = schema.validate_streaming(xml.as_bytes(), &schematron_core::ValidateOptions::new()).unwrap();
            assert!(report.is_valid(), "streaming {binding} {test}");
        }
    }
}
