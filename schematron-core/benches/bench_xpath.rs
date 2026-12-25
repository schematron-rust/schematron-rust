//! Benchmarks for the `XPath` engine, split into compiling and evaluating.
//!
//! The split matters because the crate's central performance claim is that
//! compiling happens once per schema while evaluating happens once per node.
//! If the two ever drift together, these numbers say so.

// `criterion_group!` generates undocumented functions.
#![allow(missing_docs)]

use criterion::{criterion_group, criterion_main, BenchmarkId, Criterion};
use schematron_core::xml::Document;
use schematron_core::xpath::{evaluate, parse, EvalContext, Namespaces, Variables, XPathVersion};
use std::hint::black_box;

/// Expressions from trivial to the kind of thing real schemas contain.
const EXPRESSIONS: &[(&str, &str)] = &[
    ("simple_name", "line"),
    ("attribute", "@qty"),
    ("descendant", ".//sku"),
    ("predicate", "line[@qty > 0]"),
    ("function", "count(line[number(@amount) > 10])"),
    (
        "compound",
        "count(line[@qty > 0 and starts-with(sku, 'SKU-')]) > 0 and sum(line/@amount) < 10000",
    ),
];

fn sample_document(count: usize) -> Document {
    let mut source = String::from("<order>");
    for i in 0..count {
        source.push_str(&format!(
            "<line qty=\"{}\" amount=\"{}\"><sku>SKU-{i}</sku></line>",
            i % 7 + 1,
            i % 100
        ));
    }
    source.push_str("</order>");
    Document::from_str(&source).unwrap()
}

fn bench_compile(c: &mut Criterion) {
    let mut group = c.benchmark_group("xpath_compile");
    for (name, expression) in EXPRESSIONS {
        group.bench_function(*name, |b| {
            b.iter(|| parse(black_box(expression)).unwrap());
        });
    }
    group.finish();
}

fn bench_evaluate(c: &mut Criterion) {
    let document = sample_document(1_000);
    let node = document.document_element().unwrap();
    let variables = Variables::new();
    let namespaces = Namespaces::new();

    let mut group = c.benchmark_group("xpath_evaluate_1k");
    for (name, expression) in EXPRESSIONS {
        let expr = parse(expression).unwrap();
        group.bench_function(*name, |b| {
            b.iter(|| {
                let context = EvalContext::new(&document, node, &variables, &namespaces);
                evaluate(black_box(&expr), &context).unwrap()
            });
        });
    }
    group.finish();
}

fn bench_axes(c: &mut Criterion) {
    let document = sample_document(500);
    let node = document.document_element().unwrap();
    let variables = Variables::new();
    let namespaces = Namespaces::new();

    // The axes differ enormously in cost: `child` is a slice, while
    // `following` and `preceding` scan the document.
    let mut group = c.benchmark_group("xpath_axes_500");
    for axis in [
        "child::*",
        "descendant::*",
        "descendant-or-self::node()",
        "line[1]/following-sibling::*",
        "line[250]/following::*",
        "line[250]/preceding::*",
        "line[250]/sku/ancestor::*",
    ] {
        let expr = parse(axis).unwrap();
        group.bench_function(axis, |b| {
            b.iter(|| {
                let context = EvalContext::new(&document, node, &variables, &namespaces);
                evaluate(black_box(&expr), &context).unwrap()
            });
        });
    }
    group.finish();
}

/// Each expression runs on every one of N siblings, as a rule's test does, or
/// compares N nodes with N others. Four times the nodes must take about four
/// times as long; when each evaluation scanned the document, or the comparison
/// tried every pair, it took sixteen times.
fn bench_scaling(c: &mut Criterion) {
    let variables = Variables::new();
    let namespaces = Namespaces::new();
    let mut group = c.benchmark_group("xpath_scaling");
    for count in [1_000_usize, 4_000] {
        let mut source = String::from("<list>");
        for i in 0..count {
            source.push_str(&format!("<i id=\"n{i}\" ref=\"n{}\">{i}</i>", count - i));
        }
        source.push_str("</list>");
        let document = Document::from_str(&source).unwrap();
        let list = document.document_element().unwrap();
        for (expression, nodes) in [
            ("id(@ref)", document.children(list)),
            ("following::*[1]", document.children(list)),
            ("preceding::*[1]", document.children(list)),
            ("following-sibling::*[1]", document.children(list)),
            ("preceding-sibling::*[1]", document.children(list)),
            ("i/@id = i", std::slice::from_ref(&list)),
            ("i/@id < i/@ref", std::slice::from_ref(&list)),
            ("i/@id < i", std::slice::from_ref(&list)),
            ("data(i/@id) < data(i)", std::slice::from_ref(&list)),
        ] {
            let expr = parse(expression).unwrap();
            group.bench_function(BenchmarkId::new(expression, count), |b| {
                b.iter(|| {
                    for &node in nodes {
                        let context = EvalContext::new(&document, node, &variables, &namespaces)
                            .with_version(XPathVersion::V2);
                        black_box(evaluate(&expr, &context).unwrap());
                    }
                });
            });
        }
    }
    group.finish();
}

criterion_group!(
    benches,
    bench_compile,
    bench_evaluate,
    bench_axes,
    bench_scaling
);
criterion_main!(benches);
