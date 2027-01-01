/*
 * reptirs.h — the stable C ABI of reptirs (libreptirs), the Rust-native RDF
 * 1.2 engine of the leptris family.
 *
 * RDF 1.2 datasets (terms incl. triple terms and directional language tags,
 * quads, named graphs, prefixes), parsers and serializers for N-Quads,
 * N-Triples, Turtle, TriG, RDF/XML and JSON-LD 1.1 (expansion + toRdf), and
 * SHACL/ShEx validation and introspection, backed by the one Rust
 * implementation (the reptirs crate).
 *
 * ABI version
 * -----------
 * REPTIRS_ABI_VERSION is the ABI version this header describes. A consumer
 * checks reptirs_abi_version() == REPTIRS_ABI_VERSION at load time. The ABI
 * version is bumped on any incompatible change to the symbols, types or
 * documented semantics below; reptirs_version() reports the crate version
 * separately.
 *
 * Symbol naming
 * -------------
 * Every exported symbol is prefixed `reptirs_`. Data-producing functions
 * return an allocated reptirs_result* handle (status + payload bytes); the
 * parse entry point returns a status code and an out-parameter dataset
 * handle. Opaque handles are `reptirs_dataset` and `reptirs_result`.
 *
 * Memory ownership
 * ----------------
 * - reptirs_dataset* handles are created by reptirs_dataset_new or
 *   reptirs_parse and released with reptirs_dataset_free.
 * - reptirs_result* handles are released with reptirs_result_free.
 * - reptirs_result_data returns a borrowed pointer valid only until the
 *   result is freed. The payload is UTF-8 bytes of length *out_len, always
 *   followed by a NUL byte at index *out_len (not counted in *out_len).
 *   On a failed result the payload is the structured error JSON (see
 *   "Error handling").
 * - reptirs_last_error and reptirs_last_error_json return newly allocated
 *   strings (or NULL when no error is set); release them with
 *   reptirs_string_free. reptirs_string_free(NULL) is a no-op.
 * - reptirs_version, reptirs_engine_name, reptirs_manifest_json,
 *   reptirs_default_limits_json and reptirs_error_code_name return static
 *   strings valid for the process lifetime; do NOT free them.
 * - reptirs_dataset_free(NULL) and reptirs_result_free(NULL) are no-ops.
 *
 * Strings and input validation
 * ----------------------------
 * - `format` is a NUL-terminated ASCII format name: "n-quads", "n-triples",
 *   "turtle", "trig", "rdf-xml" or "json-ld" (aliases such as "nq", "nt",
 *   "ttl", "rdf", "jsonld" and the media types are accepted). An unknown
 *   format is REPTIRS_ERROR_UNSUPPORTED.
 * - Every document input is an explicit (pointer, length) pair of bytes;
 *   it need not be NUL-terminated. A NULL pointer with length 0 is the
 *   empty document; a NULL pointer with a non-zero length is
 *   REPTIRS_ERROR_INVALID_ARGUMENT. Malformed UTF-8 in options/format
 *   strings is REPTIRS_ERROR_INVALID_ARGUMENT.
 * - `options_json` is an optional NUL-terminated UTF-8 JSON object; NULL
 *   or "" selects the defaults. Unknown option keys are refused. Parse
 *   options: {"base_iri": "...", "prefixes": {"ex": "..."},
 *   "allow_dtd": false, "limits": {<limit>: <number>},
 *   "jsonld": {"processing_mode": "1.1", "contexts": {"url": "..."},
 *   "expand_context": "..."}}. Serialize options: {"base_iri": "...",
 *   "prefixes": {"ex": "..."}}. Partial objects are valid: omitted fields
 *   take the defaults.
 *
 * Formats
 * -------
 * - RDF/XML refuses any DOCTYPE by default (parse option allow_dtd true
 *   accepts an internal DTD subset); external entity declarations
 *   (SYSTEM/PUBLIC) are always refused. Both are REPTIRS_ERROR_PARSE with
 *   error kinds "dtd_not_allowed" and "external_entity".
 * - JSON-LD never performs network access: remote contexts are resolved
 *   only through the static "contexts" map and otherwise refused with
 *   error code "jsonld_remote_context".
 *
 * Error handling
 * --------------
 * - Parsing returns a reptirs_status directly; result-producing functions
 *   return a reptirs_result* whose reptirs_result_status is REPTIRS_OK or
 *   an error code.
 * - On every failure the calling thread's last-error slot is set to the
 *   structured error JSON:
 *     { "code": "parse", "kind": "syntax", "message": "...",
 *       "format": "n-quads", "span": { "start": {"line":1,"column":1,
 *       "offset":0}, "end": {...} }, "limit": "max_quads",
 *       "limit_value": 5000000 }
 *   (`format`, `span`, `limit`, `limit_value` are omitted when absent).
 *   `code` is one of "invalid_argument", "unsupported_format", "parse",
 *   "io", "limit_exceeded", "unsupported", "jsonld_remote_context",
 *   "jsonld", "validation", "panic", "internal"; `kind` is a stable
 *   machine-readable sub-code. `limit`/`limit_value` are set for hazard
 *   limit refusals (`max_input_bytes`, `max_depth`, `max_quads`,
 *   `max_nodes`, `max_time_ms`, `max_context_depth`, `max_recursion`,
 *   `max_validation_results`).
 * - Every fallible call clears the slot before it runs; accessors and free
 *   functions do not touch it. The slot is thread-local.
 * - No panic crosses the ABI: an internal panic is caught and reported as
 *   REPTIRS_ERROR_PANIC with a message in the last-error slot.
 *
 * Status codes
 * ------------
 * REPTIRS_OK                    success
 * REPTIRS_ERROR_INVALID_ARGUMENT NULL pointer, bad length, malformed
 *                               options JSON, non-UTF-8 string
 * REPTIRS_ERROR_UNSUPPORTED     unknown format or unsupported construct
 *                               (e.g. named graphs to N-Triples)
 * REPTIRS_ERROR_PARSE           malformed input, refused DTD, external
 *                               entity
 * REPTIRS_ERROR_LIMIT           hazard limit exceeded
 * REPTIRS_ERROR_IO              I/O error
 * REPTIRS_ERROR_JSONLD          JSON-LD processing or remote-context error
 * REPTIRS_ERROR_VALIDATION      SHACL/ShEx validation error
 * REPTIRS_ERROR_PANIC           internal panic caught at the ABI boundary
 * REPTIRS_ERROR_INTERNAL        internal error
 */

#ifndef REPTIRS_H
#define REPTIRS_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define REPTIRS_ABI_VERSION 1

typedef enum reptirs_status {
  REPTIRS_OK = 0,
  REPTIRS_ERROR_INVALID_ARGUMENT = 1,
  REPTIRS_ERROR_UNSUPPORTED = 2,
  REPTIRS_ERROR_PARSE = 3,
  REPTIRS_ERROR_LIMIT = 4,
  REPTIRS_ERROR_IO = 5,
  REPTIRS_ERROR_JSONLD = 6,
  REPTIRS_ERROR_VALIDATION = 7,
  REPTIRS_ERROR_PANIC = 8,
  REPTIRS_ERROR_INTERNAL = 9
} reptirs_status;

/* Opaque handles. */
typedef struct reptirs_dataset reptirs_dataset;
typedef struct reptirs_result reptirs_result;

/* --- Version, manifest and limits ------------------------------------- */

/* The ABI version (REPTIRS_ABI_VERSION). */
uint32_t reptirs_abi_version(void);

/* The crate version string (static; do not free). */
const char *reptirs_version(void);

/* The engine name ("reptirs"; static; do not free). */
const char *reptirs_engine_name(void);

/* The capability manifest JSON (schema moxml.engine-manifest/1; static). */
const char *reptirs_manifest_json(void);

/* The default hazard limits JSON (static; do not free). */
const char *reptirs_default_limits_json(void);

/* The lowercase name of a reptirs_status code, or "unknown" (static). */
const char *reptirs_error_code_name(int status);

/* --- Dataset handles --------------------------------------------------- */

/* Creates an empty dataset handle. Free with reptirs_dataset_free. */
reptirs_dataset *reptirs_dataset_new(void);

/* Frees a dataset handle; NULL is a no-op. */
void reptirs_dataset_free(reptirs_dataset *dataset);

/* The number of quads in the dataset (0 for NULL). */
size_t reptirs_dataset_len(const reptirs_dataset *dataset);

/* 1 when the dataset is empty (or NULL), 0 otherwise. */
int reptirs_dataset_is_empty(const reptirs_dataset *dataset);

/*
 * Parses `data` (length `len` bytes) as `format` into a new dataset handle.
 * `options_json` is optional (NULL = defaults). On success returns
 * REPTIRS_OK and stores the handle in *out_dataset. On failure returns a
 * status code, stores NULL in *out_dataset (when out_dataset is not NULL)
 * and sets the thread's last-error slot.
 */
reptirs_status reptirs_parse(const char *format, const uint8_t *data,
                             size_t len, const char *options_json,
                             reptirs_dataset **out_dataset);

/*
 * Serializes `dataset` as `format`. The result payload is the serialized
 * UTF-8 text. `options_json` is optional (NULL = defaults).
 */
reptirs_result *reptirs_dataset_serialize(const reptirs_dataset *dataset,
                                          const char *format,
                                          const char *options_json);

/*
 * Returns the deterministic dataset JSON: { "prefixes": {...}, "len": N,
 * "quads": [ { "subject": <term>, "predicate": "iri", "object": <term>,
 * "graph_name": <term> } ] } sorted by N-Quads lexical form. Term shapes:
 * {"term_type":"named_node","value":"iri"},
 * {"term_type":"blank_node","value":"id"},
 * {"term_type":"literal","value":"...","datatype":"iri",
 *  "language":"en","direction":"ltr"}, (language/direction optional)
 * {"term_type":"triple","subject":<term>,"predicate":"iri",
 *  "object":<term>}; graph_name is {"term_type":"default_graph"} or a
 *  named_node/blank_node term.
 */
reptirs_result *reptirs_dataset_to_json(const reptirs_dataset *dataset);

/*
 * Expands a JSON-LD document to its expanded JSON-LD form. `options_json`
 * takes the base_iri, limits and jsonld fields of the parse options; no
 * loader hook is available across the C ABI (remote contexts are refused).
 */
reptirs_result *reptirs_jsonld_expand(const uint8_t *data, size_t len,
                                      const char *options_json);

/* --- SHACL and ShEx validation and introspection ----------------------- */

/*
 * Validates a data graph against a SHACL shapes graph. Both graphs are
 * (pointer, length, format name) byte pairs. `options_json` (nullable) is a
 * JSON object with the ShaclOptions fields: base_iri, data_base_iri,
 * limits, allow_sparql (default true), include_details (default true) and
 * recursion ("none" | "lfp" | "gfp", default "none"). The payload is the
 * structured report JSON:
 * {"format":"shacl","version":"1.2","conforms":bool,
 *  "counts":{"violations":N,"warnings":N,"infos":N,"total":N},
 *  "results":[{"focus_node":...,"path":...,"value":...,"severity":...,
 *  "source_shape":...,"source_constraint_component":...,
 *  "source_constraint":...,"message":...,"source_span":...,
 *  "details":...}]}
 * Failures (invalid shapes, unsupported constructs such as sh:import or
 * SERVICE, limits exceeded) return a non-OK status with reptirs_last_error.
 */
reptirs_result *reptirs_shacl_validate(const char *shapes_format,
                                       const uint8_t *shapes, size_t shapes_len,
                                       const char *data_format,
                                       const uint8_t *data, size_t data_len,
                                       const char *options_json);

/*
 * Introspects a SHACL shapes graph and returns the structured shape JSON:
 * {"format":"shacl","version":"1.2","shape_count":N,"shapes":[{"id":...,
 *  "node_kind":"node"|"property","targets":{...},"severity":"...",
 *  "messages":[...],"path":...,"min_count":...,"max_count":...,
 *  "datatype":...,"class":[...],"node_kind_constraint":...,"in":[...],
 *  "pattern":...,"flags":...,"closed":...,"ignored_properties":[...],
 *  "node_shape":...,"property_shapes":[...],"not_shape":...,"and":[...],
 *  "or":[...],"xone":[...], ...}]}.
 */
reptirs_result *reptirs_shacl_introspect(const char *shapes_format,
                                         const uint8_t *shapes, size_t shapes_len,
                                         const char *options_json);

/*
 * Validates an RDF data graph against a ShEx schema and shape map. The
 * schema is ShExC (default) or ShExJ (options.syntax = "shexj"); the
 * shapemap is a ShEx shape map expression. `options_json` (nullable) takes
 * the ShexOptions fields: base_iri, data_base_iri, syntax ("shexc" |
 * "shexj"), limits, max_steps (null = engine default), include_conformant
 * (default true). The payload is the structured report JSON:
 * {"format":"shex","version":"2.1","conforms":bool,
 *  "counts":{"conformant":N,"nonconformant":N,"total":N},
 *  "results":[{"focus_node":...,"shape":...,"status":"conformant"|...,
 *  "severity":...,"message":...,"source_shape":...,"value":null,
 *  "path":null,"source_constraint_component":null,"app_info":...,
 *  "source_span":null}]}.
 * IMPORT/EXTERNAL shapes are refused loudly.
 */
reptirs_result *reptirs_shex_validate(const uint8_t *schema, size_t schema_len,
                                      const char *data_format,
                                      const uint8_t *data, size_t data_len,
                                      const uint8_t *shapemap,
                                      size_t shapemap_len,
                                      const char *options_json);

/*
 * Introspects a ShEx schema and returns the structured shape JSON:
 * {"format":"shex","version":"2.1","shape_count":N,"start":...,
 *  "prefixes":{...},"shapes":[{"id":...,"type":"shape"|"node"|...,
 *  "closed":bool,"extra":[...],"extends":[...],"constraints":[{"predicate":
 *  ...,"inverse":bool,"min":...,"max":...,"value_expr":...}]}]}.
 */
reptirs_result *reptirs_shex_introspect(const uint8_t *schema, size_t schema_len,
                                        const char *options_json);

/* --- Result handles ---------------------------------------------------- */

/* The status code of a result (REPTIRS_OK on success). */
int reptirs_result_status(const reptirs_result *result);

/*
 * Borrowed payload pointer (valid until reptirs_result_free). *out_len (when
 * out_len is not NULL) receives the payload length in bytes; the buffer is
 * always NUL-terminated at that index. Returns NULL for a NULL result.
 */
const char *reptirs_result_data(const reptirs_result *result, size_t *out_len);

/* The payload length in bytes. */
size_t reptirs_result_len(const reptirs_result *result);

/* Frees a result handle; NULL is a no-op. */
void reptirs_result_free(reptirs_result *result);

/* --- Last error and string ownership ----------------------------------- */

/*
 * Returns a newly allocated copy of the thread's last error as
 * human-readable text, or NULL when no error is set. Free with
 * reptirs_string_free.
 */
char *reptirs_last_error(void);

/*
 * Returns a newly allocated copy of the thread's last error as structured
 * JSON, or NULL when no error is set. Free with reptirs_string_free.
 */
char *reptirs_last_error_json(void);

/* Frees a string returned by reptirs_last_error*; NULL is a no-op. */
void reptirs_string_free(char *text);

#ifdef __cplusplus
}
#endif

#endif /* REPTIRS_H */
