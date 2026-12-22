//! Write fake documents that satisfy a schema.
//!
//! `cargo run --example fake_data --features fake`

use schematron::fake::{generate, Options};
use schematron::Schema;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/invoice.sch");
    let schema = Schema::from_path(path)?;

    // The same seed gives the same document; change it for another.
    for seed in 0..3 {
        let fake = generate(&schema, &Options::new().with_seed(seed))?;
        println!("{}", fake.xml);
    }
    Ok(())
}
