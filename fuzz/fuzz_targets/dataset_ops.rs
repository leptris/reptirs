#![no_main]

use libfuzzer_sys::fuzz_target;
use reptirs::{parse_with, serialize_str, Format, Limits, ParseOptions, SerializeOptions};

fuzz_target!(|data: &[u8]| {
    let options = ParseOptions {
        limits: Limits {
            max_input_bytes: 1 << 20,
            max_depth: 64,
            max_quads: 10_000,
            max_nodes: 10_000,
            max_time_ms: 2_000,
            max_recursion: 64,
            max_context_depth: 8,
            max_validation_results: 1_000,
        },
        ..ParseOptions::default()
    };
    let Ok(dataset) = parse_with(data, Format::NQuads, &options) else {
        return;
    };
    let _ = dataset.to_json();
    let _ = dataset.len();
    let _ = dataset.is_empty();
    let _ = dataset.named_graphs();
    let _ = dataset.has_triple_terms();
    for format in [
        Format::NQuads,
        Format::NTriples,
        Format::Turtle,
        Format::TriG,
        Format::RdfXml,
        Format::JsonLd,
    ] {
        let _ = serialize_str(&dataset, format, &SerializeOptions::default());
    }
});
