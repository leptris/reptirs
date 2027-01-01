#![no_main]

use libfuzzer_sys::fuzz_target;
use reptirs::limits::Limits;
use reptirs::shex::{shex_introspect, shex_validate, ShexOptions};
use reptirs::Format;

fuzz_target!(|data: &[u8]| {
    // Layout: [split_schema][split_data] schema | data | shapemap, with all
    // three parts kept small enough that the step budget bounds validation.
    if data.len() < 2 {
        return;
    }
    let schema_split = (data[0] as usize) % data.len();
    let data_split = schema_split + (data[1] as usize) % (data.len() - schema_split);
    let schema = &data[2..schema_split.max(2).min(data.len())];
    let graph = data
        .get(schema_split.max(2)..data_split.max(schema_split))
        .unwrap_or(&[]);
    let shapemap_bytes = data.get(data_split..).unwrap_or(&[]);
    let shapemap = String::from_utf8_lossy(shapemap_bytes);
    let options = ShexOptions {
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
        max_steps: Some(20_000),
        ..ShexOptions::default()
    };
    let _ = shex_introspect(schema, &options);
    let _ = shex_validate(schema, graph, Format::Turtle, &shapemap, &options);
});
