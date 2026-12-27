//! Fuzz streaming validation against ordinary validation.
//!
//! Three properties under test, for **any** pair of inputs:
//!
//! 1. `Schema::validate_streaming` terminates and returns `Ok` or `Err`,
//!    never a panic and never a hang — the same bar `fuzz_validate` holds
//!    ordinary validation to.
//! 2. When the schema is streaming-eligible, streaming and ordinary
//!    validation must agree on the report **exactly** — this is the
//!    stronger, more specific property this target exists for, and the one
//!    `tests/streaming.rs`'s hand-written cases cannot cover exhaustively.
//!    A schema `fuzz_schema` already shows compiles, run against a document
//!    `fuzz_xml` already shows parses, is exactly the input space a
//!    disagreement between the two `run_pattern` variants
//!    (`src/validate/engine.rs`) would show up in.
//! 3. Streaming never accepts a document that whole-document parsing
//!    rejects as malformed. The one deliberate exception is the namespace
//!    node cap, which streaming applies only to the nodes it holds at once
//!    (`spec/streaming/`, `tests/resource_limits.rs`). The converse is
//!    allowed: streaming refuses UTF-16 and non-UTF-8 encoding declarations
//!    that `Document::from_bytes` transcodes.

#![no_main]

use arbitrary::Arbitrary;
use libfuzzer_sys::fuzz_target;
use schematron_core::validate::ValidateOptions;
use schematron_core::{Document, Schema};

/// A schema and a document to run it against — structured, like
/// `fuzz_validate`'s `Input`, so the fuzzer mutates the two halves
/// independently.
#[derive(Debug, Arbitrary)]
struct Input<'a> {
    schema: &'a str,
    document: &'a str,
}

fuzz_target!(|input: Input<'_>| {
    let Ok(schema) = Schema::from_str(input.schema) else {
        return;
    };

    // Both evaluations must see the same clock. A failure cap would rule
    // out every schema with more than one active pattern.
    let options = ValidateOptions::new().with_current_time(0.0);
    let options = if schema.patterns().len() == 1 {
        options.with_max_failures(1_000)
    } else {
        options
    };

    let Ok(streamed) = schema.validate_streaming(input.document.as_bytes(), &options) else {
        return;
    };

    // Streaming accepted the document, so whole-document parsing must too:
    // both check the same well-formedness rules, and both accept an optional
    // UTF-8 byte-order mark (`spec/streaming/`). Only the namespace node
    // cap may part them, by design.
    let document = match Document::from_bytes(input.document.as_bytes()) {
        Ok(document) => document,
        Err(error) if error.to_string().contains("namespace nodes") => return,
        Err(error) => panic!(
            "streaming accepted a document whole-document parsing rejects: {error}\n\
             schema: {:?}\ndocument: {:?}",
            input.schema, input.document,
        ),
    };

    // A whole-document evaluation error with no streaming counterpart (a
    // work allowance counted differently, say) is not this target's property.
    let Ok(full) = schema.validate_with(&document, &options) else {
        return;
    };

    assert_eq!(
        streamed, full,
        "schema: {:?}, document: {:?}",
        input.schema, input.document
    );
});
