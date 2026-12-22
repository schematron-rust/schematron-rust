//! Fuzz the SVRL parser and round-trip renderers.
//!
//! The property under test: for **any** input string, `Report::from_svrl`
//! returns `Ok` or `Err` without panicking, overflowing the stack, or hanging.
//! Whenever parsing succeeds, rendering back to SVRL, text, and JSON must
//! succeed and the re-rendered SVRL must parse again cleanly.

#![no_main]

use libfuzzer_sys::fuzz_target;
use schematron_core::Report;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let Ok(report) = Report::from_svrl(text) else {
        return;
    };

    let svrl = report.to_svrl();
    let _ = report.to_text();
    let _ = report.to_json();
    let reparsed = Report::from_svrl(&svrl).expect("rendered SVRL must re-parse cleanly");
    assert_eq!(report.count_failures(), reparsed.count_failures());
    assert_eq!(report.reports().count(), reparsed.reports().count());
});
