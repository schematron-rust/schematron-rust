//! Schematron: rule-based XML validation, in pure Rust.
//!
//! This crate is a thin wrapper. It re-exports
//! [`schematron-core`](https://docs.rs/schematron-core), which holds the
//! implementation, and adds the rest of the project through feature flags.
//!
//! | Feature | Adds |
//! |---|---|
//! | `serde` | Serialization of reports, and JSON output |
//! | `cli` | The command line, as [`cli`](https://docs.rs/schematron-cli) |
//! | `fake` | Fake document generation, as [`fake`](https://docs.rs/schematron-fake) |
//!
//! No feature is on by default, and `full` turns on all three. To install the
//! `schematron` command, install `schematron-cli`.
//!
//! ```
//! use schematron::{Document, Schema};
//!
//! let schema = Schema::from_str(
//!     r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
//!          <pattern><rule context="invoice">
//!            <assert test="total">An invoice must have a total.</assert>
//!          </rule></pattern>
//!        </schema>"#,
//! )?;
//! let report = schema.validate(&Document::from_str("<invoice/>")?)?;
//! assert!(!report.is_valid());
//! # Ok::<(), schematron::Error>(())
//! ```

#![forbid(unsafe_code)]

pub use schematron_core::*;

#[cfg(feature = "cli")]
pub use schematron_cli as cli;
#[cfg(feature = "fake")]
pub use schematron_fake as fake;
