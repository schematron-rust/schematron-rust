//! End-to-end parsing and validation of the same UTF-8 bytes. Both arms
//! retain findings only. Criterion measures elapsed time. Peak memory also
//! depends on the largest direct child and the report retained by the caller.

// `criterion_group!` generates undocumented functions.
#![allow(missing_docs)]

use criterion::{criterion_group, criterion_main, BenchmarkId, Criterion, Throughput};
use schematron_core::validate::ValidateOptions;
use schematron_core::{Document, Schema};
use std::hint::black_box;

const SCHEMA: &str = r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
  <pattern>
    <rule context="order">
      <assert test="@id">An order must have an id.</assert>
      <assert test="sum(line/@amount) = @total">The lines must sum to @total.</assert>
    </rule>
  </pattern>
</schema>"#;

/// An `<orders>` document of `count` `<order>` records, each with a few
/// `<line>` children — a plausible batch-file shape, and streaming's own
/// record boundary (`spec/streaming/`): direct children of the document
/// element.
fn orders_of(count: usize) -> String {
    let mut out = String::with_capacity(count * 96);
    out.push_str("<orders>");
    for i in 0..count {
        out.push_str(&format!(
            "<order id=\"{i}\" total=\"{}.00\"><line amount=\"{}.00\"/><line amount=\"{}.00\"/></order>",
            (i % 50) * 2,
            i % 50,
            i % 50,
        ));
    }
    out.push_str("</orders>");
    out
}

fn bench_full_validate_orders(c: &mut Criterion) {
    let schema = Schema::from_str(SCHEMA).unwrap();
    let options = ValidateOptions::new().with_record_fired_rules(false);
    let mut group = c.benchmark_group("orders_full_parse_validate");
    for count in [10_usize, 1_000, 100_000] {
        let source = orders_of(count);
        group.throughput(Throughput::Elements(count as u64));
        group.bench_with_input(BenchmarkId::from_parameter(count), &source, |b, source| {
            b.iter(|| {
                let document = Document::from_bytes(black_box(source.as_bytes())).unwrap();
                schema.validate_with(&document, &options).unwrap()
            });
        });
    }
    group.finish();
}

/// Isolate validation for callers that already hold a parsed document.
fn bench_validate_parsed_orders(c: &mut Criterion) {
    let schema = Schema::from_str(SCHEMA).unwrap();
    let options = ValidateOptions::new().with_record_fired_rules(false);
    let mut group = c.benchmark_group("orders_full_validate_only");
    for count in [10_usize, 1_000, 100_000] {
        let document = Document::from_bytes(orders_of(count).as_bytes()).unwrap();
        group.throughput(Throughput::Elements(count as u64));
        group.bench_with_input(BenchmarkId::from_parameter(count), &document, |b, doc| {
            b.iter(|| schema.validate_with(black_box(doc), &options).unwrap());
        });
    }
    group.finish();
}

fn bench_streaming_validate_orders(c: &mut Criterion) {
    let schema = Schema::from_str(SCHEMA).unwrap();
    let options = ValidateOptions::new().with_record_fired_rules(false);
    let mut group = c.benchmark_group("orders_streaming_parse_validate");
    for count in [10_usize, 1_000, 100_000] {
        let source = orders_of(count);
        group.throughput(Throughput::Elements(count as u64));
        group.bench_with_input(BenchmarkId::from_parameter(count), &source, |b, source| {
            b.iter(|| {
                schema
                    .validate_streaming(black_box(source.as_bytes()), &options)
                    .unwrap()
            });
        });
    }
    group.finish();
}

criterion_group!(
    benches,
    bench_full_validate_orders,
    bench_streaming_validate_orders,
    bench_validate_parsed_orders
);
criterion_main!(benches);
