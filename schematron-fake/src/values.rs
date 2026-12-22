//! Plausible values, chosen by what an element or attribute is called.

use crate::rng::Rng;

const PEOPLE: &[&str] = &[
    "Ada Lovelace",
    "Alan Turing",
    "Grace Hopper",
    "Katherine Johnson",
];
const CITIES: &[&str] = &["Lima", "Nairobi", "Oslo", "Kyoto", "Cardiff"];
const WORDS: &[&str] = &["alpha", "bravo", "cedar", "delta", "ember", "fjord"];

/// A value suggested by `name`.
pub(crate) fn by_name(name: &str, rng: &mut Rng) -> String {
    let name = name.to_ascii_lowercase();
    let has = |part: &str| name.contains(part);
    let word = |rng: &mut Rng, from: &[&str]| rng.pick(from).copied().unwrap_or("x").to_string();
    if has("email") {
        format!("{}@example.com", word(rng, WORDS))
    } else if has("date") || has("due") || has("issued") {
        format!(
            "20{:02}-{:02}-{:02}",
            20 + rng.below(10),
            1 + rng.below(12),
            1 + rng.below(28)
        )
    } else if has("city") {
        word(rng, CITIES)
    } else if has("name") || has("author") || has("customer") {
        word(rng, PEOPLE)
    } else if name == "id" || name.ends_with("id") || has("code") || has("sku") || has("ref") {
        format!(
            "{}-{}",
            word(rng, WORDS).to_uppercase(),
            1000 + rng.below(9000)
        )
    } else if has("qty") || has("quantity") || has("count") {
        (1 + rng.below(9)).to_string()
    } else if has("amount") || has("price") || has("total") || has("cost") || has("tax") {
        format!("{}.{:02}", 1 + rng.below(500), rng.below(100))
    } else {
        word(rng, WORDS)
    }
}

/// Values worth trying when the name's suggestion keeps failing.
pub(crate) fn generic(rng: &mut Rng) -> String {
    const COMMON: &[&str] = &[
        "0",
        "1",
        "2",
        "3",
        "10",
        "100",
        "-1",
        "0.5",
        "-5.00",
        "true",
        "false",
        "",
        "2024-01-31",
        "2024-01-31T12:00:00Z",
        "12:00:00",
        "P1D",
        "a",
        "A1",
    ];
    rng.pick(COMMON).copied().unwrap_or("1").to_string()
}
