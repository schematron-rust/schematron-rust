//! Fuzz schema compilation.
//!
//! The property under test: for **any** string, compiling a schema returns
//! `Ok` or `Err`, never a panic. This covers the whole front end at once —
//! XML parsing, the content-model checks, abstract pattern and rule
//! expansion, and expression compilation — including their cycle and depth
//! guards.
//!
//! A schema is often supplied by a user, or assembled from includes, so the
//! same "malformed is an error, not a crash" rule applies as for documents.

#![no_main]

use std::sync::Arc;

use libfuzzer_sys::fuzz_target;
use schematron_core::schema::MemoryResolver;
use schematron_core::{Schema, SchemaOptions};

fuzz_target!(|data: &str| {
    // Exercise include resolution against a bounded in-memory fragment too.
    let resolver = Arc::new(
        MemoryResolver::new().with(
            "part.sch",
            r#"<pattern xmlns="http://purl.oclc.org/dsdl/schematron"><rule context="*"><assert test="true()">ok</assert></rule></pattern>"#,
        ),
    );
    let options = SchemaOptions::new().with_resolver(resolver);
    let Ok(schema) = Schema::from_str_with(data, &options) else {
        return;
    };

    // A schema that compiled must be inspectable, lintable, and checkable without panicking.
    let _ = schema.id();
    let _ = schema.title();
    let _ = schema.default_phase();
    let _ = schema.phases().count();
    let _ = schema.lint();
    let _ = schema.portability();
    let _ = schema.streaming_eligible();
    for pattern in schema.patterns() {
        for rule in &pattern.rules {
            let _ = rule.assertions().count();
        }
    }
});
