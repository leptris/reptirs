#![no_main]

use libfuzzer_sys::fuzz_target;
use reptirs::{parse_with, serialize_str, Format, Limits, ParseOptions, SerializeOptions};

const FORMATS: [Format; 6] = [
    Format::NTriples,
    Format::NQuads,
    Format::Turtle,
    Format::TriG,
    Format::RdfXml,
    Format::JsonLd,
];

fuzz_target!(|data: &[u8]| {
    if data.is_empty() {
        return;
    }
    let format = FORMATS[(data[0] as usize) % FORMATS.len()];
    let input = &data[1..];
    let options = ParseOptions {
        limits: Limits {
            max_input_bytes: 1 << 20,
            max_depth: 64,
            max_quads: 100_000,
            max_nodes: 100_000,
            max_time_ms: 2_000,
            max_recursion: 64,
            max_context_depth: 8,
            max_validation_results: 1_000,
        },
        ..ParseOptions::default()
    };
    if let Ok(dataset) = parse_with(input, format, &options) {
        for target in FORMATS {
            let _ = serialize_str(&dataset, target, &SerializeOptions::default());
        }
    }
});
