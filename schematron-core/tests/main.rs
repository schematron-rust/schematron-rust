//! Every integration test, built as one binary.
//!
//! One binary links once, where a file per binary links nineteen times. A new
//! test file needs a `mod` line here: `autotests` is off in `Cargo.toml`, so
//! without it the file is silently never run, which
//! `docs::every_integration_test_file_is_a_module` guards against.

mod audit_fixes_2026_11_30;
mod audit_fixes_2026_12_03;
mod audit_fixes_2026_12_07;
mod audit_fixes_2026_12_22;
mod audit_fixes_2026_12_23;
mod audit_fixes_2026_12_31_engine;
mod audit_fixes_2026_12_31_xpath;
mod checked_arithmetic_guards;
mod corpus;
mod differential;
mod documents;
mod keys;
mod parallel;
mod portability;
mod report_size;
mod resource_limits;
mod schema;
mod streaming;
mod validation;
mod xpath2;
mod xpath3;
mod xpath_api_edges;
mod xpath_functions;
mod xpath_generated;
mod xpath_recorded;
mod xpath_reference;
