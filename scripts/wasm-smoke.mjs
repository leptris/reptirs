// Node smoke test for the wasm-bindgen bundle (pkg/reptirs.js).
//
// Build first:
//   wasm-pack build --target web --out-dir pkg -- --features wasm
// Then:
//   node scripts/wasm-smoke.mjs

import assert from "node:assert/strict";
import { readFile, stat } from "node:fs/promises";

import init, * as reptirs from "../pkg/reptirs.js";

const wasmUrl = new URL("../pkg/reptirs_bg.wasm", import.meta.url);
const wasmBytes = await readFile(wasmUrl);
// wasm size sanity: the SHACL/ShEx engine graph is large; the gate pins the
// bundle below 32 MiB (baseline in benchmarks/baseline.json).
const wasmStat = await stat(wasmUrl);
assert.ok(wasmStat.size < 32 * 1024 * 1024, `wasm bundle too large: ${wasmStat.size} bytes`);
console.log(`reptirs wasm size: ${wasmStat.size} bytes`);
const startedAt = Date.now();
await init({ module_or_path: wasmBytes });

// Version, ABI, manifest and limits.
assert.equal(reptirs.abi_version(), 1);
assert.equal(reptirs.engine_name(), "reptirs");
assert.ok(reptirs.version().length > 0);
const manifest = JSON.parse(reptirs.manifest_json());
assert.equal(manifest.schema, "moxml.engine-manifest/1");
assert.equal(manifest.name, "reptirs");
assert.equal(manifest.implementation, "rust");
assert.ok(manifest.formats.some((format) => format.format === "rdf"));
assert.ok(manifest.formats.some((format) => format.format === "jsonld"));
assert.ok(manifest.formats.some((format) => format.format === "shacl"));
assert.ok(manifest.formats.some((format) => format.format === "shex"));
const limits = JSON.parse(reptirs.default_limits_json());
assert.equal(limits.max_input_bytes, 67108864);
assert.equal(limits.max_quads, 5000000);

// N-Quads round trip through a dataset handle.
const nquads =
  '<http://example.org/s> <http://example.org/p> "hello"@en .\n' +
  '<http://example.org/s> <http://example.org/p> "42"^^<http://www.w3.org/2001/XMLSchema#integer> <http://example.org/g> .\n';
const dataset = reptirs.parse("n-quads", nquads);
assert.equal(dataset.len, 2);
assert.equal(dataset.isEmpty(), false);
const roundTrip = dataset.nquads();
assert.deepEqual(
  roundTrip.trim().split("\n").sort(),
  nquads.trim().split("\n").sort()
);
const datasetJson = JSON.parse(dataset.toJson());
assert.equal(datasetJson.len, 2);
assert.equal(datasetJson.quads.length, 2);
assert.ok(datasetJson.quads.some((quad) => quad.object.term_type === "literal"));
assert.ok(
  datasetJson.quads.some(
    (quad) => quad.graph_name.term_type === "named_node" && quad.graph_name.value === "http://example.org/g"
  )
);
dataset.free();

// Syntax variants parse to identical datasets.
const turtle =
  '@prefix ex: <http://example.org/> .\nex:s ex:p "hello"@en ; ex:p "42"^^<http://www.w3.org/2001/XMLSchema#integer> .\n';
const fromTurtle = reptirs.parse("turtle", turtle);
assert.equal(fromTurtle.len, 2);
assert.equal(JSON.parse(fromTurtle.prefixesJson()).ex, "http://example.org/");
fromTurtle.free();

// Options: base IRI and prefix map serialization.
const based = reptirs.parse("turtle", "<item> <p> <o> .", JSON.stringify({ base_iri: "http://example.org/base/" }));
const basedJson = JSON.parse(based.toJson());
assert.ok(JSON.stringify(basedJson.quads[0].subject).includes("http://example.org/base/item"));
const asTurtle = based.serialize("turtle", JSON.stringify({ prefixes: { ex: "http://example.org/" } }));
assert.ok(asTurtle.includes("ex:") && asTurtle.includes("item"));
based.free();

// Structured errors: parse error JSON carries code, kind and span.
assert.throws(
  () => reptirs.parse("n-triples", "<http://example.org/s> <http://example.org/p> ."),
  (error) => {
    const parsed = JSON.parse(error.message);
    return parsed.code === "parse" && parsed.kind === "syntax" && parsed.span?.start?.line === 1;
  }
);

// Hazard limits: max_quads refuses a stream past the limit.
assert.throws(
  () =>
    reptirs.parse("n-quads", nquads, JSON.stringify({ limits: { max_quads: 1 } })),
  (error) => {
    const parsed = JSON.parse(error.message);
    return parsed.code === "limit_exceeded" && parsed.limit === "max_quads" && parsed.limit_value === 1;
  }
);

// Named-graph dataset cannot serialize to Turtle (refused, not lossy).
const named = reptirs.parse(
  "n-quads",
  '<http://example.org/s> <http://example.org/p> "v" <http://example.org/g> .'
);
assert.throws(
  () => named.serialize("turtle"),
  (error) => JSON.parse(error.message).kind === "named_graphs_not_supported"
);
named.free();

// JSON-LD expansion and toRdf with the no-network default.
const jsonld =
  '{"@context":{"@vocab":"http://example.org/"},"@id":"http://example.org/s","name":"Alice"}';
const expanded = JSON.parse(reptirs.jsonldExpand(jsonld));
assert.equal(expanded[0]["@id"], "http://example.org/s");
assert.equal(expanded[0]["http://example.org/name"][0]["@value"], "Alice");
const fromJsonLd = reptirs.jsonldToNquads(jsonld);
assert.ok(fromJsonLd.includes("<http://example.org/s> <http://example.org/name> \"Alice\""));
assert.throws(
  () => reptirs.jsonldExpand('{"@context":"http://example.org/ctx.jsonld","name":"x"}'),
  (error) => JSON.parse(error.message).code === "jsonld_remote_context"
);
// Static offline context map resolves the context without network.
const withContext = {
  jsonld: {
    contexts: {
      "http://example.org/ctx.jsonld": '{"@context":{"@vocab":"http://example.org/"}}',
    },
  },
};
const resolved = JSON.parse(
  reptirs.jsonldExpand('{"@context":"http://example.org/ctx.jsonld","name":"x"}', JSON.stringify(withContext))
);
assert.equal(resolved[0]["http://example.org/name"][0]["@value"], "x");

// RDF/XML DTD policy across wasm.
const dtd = '<!DOCTYPE rdf:RDF [ <!ENTITY ex "http://example.org/"> ]><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:ex="http://example.org/"><rdf:Description rdf:about="http://example.org/s"><ex:p>v</ex:p></rdf:Description></rdf:RDF>';
assert.throws(
  () => reptirs.parse("rdf-xml", dtd),
  (error) => JSON.parse(error.message).kind === "dtd_not_allowed"
);
const allowed = reptirs.parse("rdf-xml", dtd, JSON.stringify({ allow_dtd: true }));
assert.equal(allowed.len, 1);
allowed.free();

// SHACL validation and introspection across wasm.
const shaclShapes =
  "@prefix sh: <http://www.w3.org/ns/shacl#> .\n" +
  "@prefix ex: <http://example.org/> .\n" +
  "ex:PersonShape a sh:NodeShape ; sh:targetClass ex:Person ;\n" +
  "  sh:property [ sh:path ex:name ; sh:minCount 1 ] .\n";
const shaclGood = "@prefix ex: <http://example.org/> .\nex:alice a ex:Person ; ex:name \"Alice\" .\n";
const shaclBad = "@prefix ex: <http://example.org/> .\nex:bob a ex:Person .\n";
const shaclOk = JSON.parse(reptirs.shaclValidate(shaclShapes, "turtle", shaclGood, "turtle"));
assert.equal(shaclOk.format, "shacl");
assert.equal(shaclOk.conforms, true);
const shaclFail = JSON.parse(reptirs.shaclValidate(shaclShapes, "turtle", shaclBad, "turtle"));
assert.equal(shaclFail.conforms, false);
assert.equal(shaclFail.results[0].focus_node.value, "http://example.org/bob");
assert.equal(shaclFail.results[0].source_constraint_component, "http://www.w3.org/ns/shacl#MinCountConstraintComponent");
assert.equal(shaclFail.results[0].source_span, null);
const shaclShapesJson = JSON.parse(reptirs.shaclIntrospect(shaclShapes, "turtle"));
assert.equal(shaclShapesJson.shape_count, 2);
const personShape = shaclShapesJson.shapes.find(
  (shape) => shape.id?.value === "http://example.org/PersonShape"
);
assert.ok(personShape);
assert.equal(personShape.targets[0].type, "target_class");
assert.equal(personShape.property_shapes[0].min_count, 1);
assert.throws(
  () =>
    reptirs.shaclValidate(
      "@prefix sh: <http://www.w3.org/ns/shacl#> .\n<http://example.org/S> a sh:NodeShape ; sh:import <http://example.org/x.ttl> .\n",
      "turtle",
      shaclGood,
      "turtle"
    ),
  (error) => JSON.parse(error.message).kind === "shacl_import_unsupported"
);

// ShEx validation and introspection across wasm.
const shexSchema =
  "prefix : <http://example.org/>\nprefix xsd: <http://www.w3.org/2001/XMLSchema#>\n:Person { :name xsd:string }\n";
const shexOk = JSON.parse(
  reptirs.shexValidate(shexSchema, "@prefix : <http://example.org/> .\n:alice :name \"Alice\" .\n", "turtle", ":alice@:Person")
);
assert.equal(shexOk.format, "shex");
assert.equal(shexOk.conforms, true);
const shexFail = JSON.parse(
  reptirs.shexValidate(shexSchema, "@prefix : <http://example.org/> .\n:bob :name 42 .\n", "turtle", ":bob@:Person")
);
assert.equal(shexFail.conforms, false);
assert.equal(shexFail.results[0].status, "nonconformant");
const shexSchemaJson = JSON.parse(reptirs.shexIntrospect(shexSchema));
assert.equal(shexSchemaJson.shape_count, 1);
assert.equal(shexSchemaJson.shapes[0].id, "http://example.org/Person");
assert.equal(shexSchemaJson.shapes[0].summary.constraints[0].predicate, "http://example.org/name");
assert.throws(
  () => reptirs.shexIntrospect("IMPORT <http://example.org/other>\n:S { :p . }\n"),
  (error) => JSON.parse(error.message).code === "unsupported"
);

// Runtime sanity: the smoke (init + parse/serialize + SHACL/ShEx) must stay
// well under the wasm runtime gate.
const elapsed = Date.now() - startedAt;
assert.ok(elapsed < 30_000, `wasm smoke runtime ${elapsed} ms exceeds gate`);
console.log(`reptirs wasm smoke: all checks passed (${elapsed} ms)`);
