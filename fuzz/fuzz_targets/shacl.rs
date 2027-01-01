#![no_main]

use libfuzzer_sys::fuzz_target;
use reptirs::limits::Limits;
use reptirs::shacl::{shacl_introspect, shacl_validate, ShaclOptions};
use reptirs::Format;

fuzz_target!(|data: &[u8]| {
    // Split the input into a shapes graph and a data graph.
    let split = if data.is_empty() {
        0
    } else {
        (data[0] as usize) % data.len()
    };
    let shapes = &data[1..split.max(1).min(data.len())];
    let graph = data.get(shapes.len() + 1..).unwrap_or(&[]);
    let options = ShaclOptions {
        limits: Limits {
            max_input_bytes: 1 << 20,
            max_depth: 32,
            max_quads: 10_000,
            max_nodes: 10_000,
            max_time_ms: 2_000,
            max_recursion: 16,
            max_context_depth: 8,
            max_validation_results: 100,
        },
        ..ShaclOptions::default()
    };
    let _ = shacl_introspect(shapes, Format::Turtle, &options);
    let _ = shacl_validate(shapes, Format::Turtle, graph, Format::Turtle, &options);
});
