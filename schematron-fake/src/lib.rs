//! Fake data for Schematron: XML documents that satisfy a schema.
//!
//! Schematron states constraints, not a grammar, so there is no document shape
//! to expand. This crate reads element and attribute names out of the rule
//! contexts and tests, builds a random document from them, and then changes it
//! until the validator reports no failed assertion. A document is returned only
//! if it validates. A schema the search cannot satisfy is an error that lists
//! what still failed, never an invalid document.
//!
//! ```
//! use schematron_core::Schema;
//! use schematron_fake::{generate, Options};
//!
//! let schema = Schema::from_str(
//!     r#"<schema xmlns="http://purl.oclc.org/dsdl/schematron">
//!          <pattern><rule context="order">
//!            <assert test="@id">needs an id</assert>
//!            <assert test="count(line) > 1">needs two lines</assert>
//!          </rule></pattern>
//!        </schema>"#,
//! )?;
//! let fake = generate(&schema, &Options::new().with_seed(7))?;
//! assert!(fake.xml.contains("<order"));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

#![forbid(unsafe_code)]

mod analyze;
mod pattern;
mod rng;
mod search;
mod tree;
mod values;

use schematron_core::{PhaseSelection, Schema};

/// How to generate.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct Options {
    /// The same seed, schema and version give the same document.
    pub seed: u64,
    /// The phase the document must satisfy.
    pub phase: PhaseSelection,
    /// The base URI the generated document will have when read.
    pub base_uri: Option<String>,
    /// How many candidate documents to validate before giving up.
    pub attempts: usize,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            seed: 0,
            phase: PhaseSelection::Default,
            base_uri: None,
            attempts: 4000,
        }
    }
}

impl Options {
    /// Seed 0, the schema's default phase, 4000 attempts.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the seed.
    #[must_use]
    pub fn with_seed(mut self, seed: u64) -> Self {
        self.seed = seed;
        self
    }

    /// Sets the phase.
    #[must_use]
    pub fn with_phase(mut self, phase: PhaseSelection) -> Self {
        self.phase = phase;
        self
    }

    /// Validates candidates with this base URI. For a file, use its path.
    #[must_use]
    pub fn with_base_uri(mut self, uri: impl Into<String>) -> Self {
        self.base_uri = Some(uri.into());
        self
    }

    /// Sets the search budget.
    #[must_use]
    pub fn with_attempts(mut self, attempts: usize) -> Self {
        self.attempts = attempts;
        self
    }
}

/// A generated document.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Fake {
    /// The document, which has no failed assertion under the chosen phase.
    pub xml: String,
    /// Contexts of rules that matched nothing in this document, so that it
    /// says nothing about them. Shared contexts include the pattern name or number.
    pub unfired: Vec<String>,
}

/// Why no document could be produced.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// No rule context names an element to build a document from.
    #[error("no rule context names an element, so there is nothing to build a document from")]
    NoElements,
    /// Every candidate still failed something.
    #[error("no valid document found in {attempts} attempts; still failing:\n{}", failures.join("\n"))]
    Unsatisfied {
        /// How many candidates were tried.
        attempts: usize,
        /// The messages and tests the best candidate still failed.
        failures: Vec<String>,
    },
    /// The validator could not evaluate the schema at all.
    #[error(transparent)]
    Schematron(#[from] schematron_core::Error),
}

/// Generates one document that satisfies `schema`.
///
/// # Errors
///
/// Returns [`Error`] when the schema names no element, cannot be evaluated, or
/// is not satisfied within [`Options::attempts`].
pub fn generate(schema: &Schema, options: &Options) -> Result<Fake, Error> {
    search::search(schema, options)
}
