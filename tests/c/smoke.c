/*
 * C smoke test for the reptirs C ABI (include/reptirs.h + libreptirs).
 *
 * Exercises the bootstrap acceptance path: ABI/manifest queries, the
 * N-Quads parse -> dataset -> serialize round trip, the deterministic
 * dataset JSON, structured parse errors with spans, hazard-limit refusals,
 * the RDF/XML DTD policy and JSON-LD expansion with the no-network default.
 */

#include "reptirs.h"

#include <stdio.h>
#include <string.h>

static int failures = 0;

#define CHECK(condition)                                                   \
  do {                                                                     \
    if (!(condition)) {                                                    \
      fprintf(stderr, "FAIL %s:%d: %s\n", __FILE__, __LINE__, #condition); \
      failures++;                                                          \
    }                                                                      \
  } while (0)

static int contains(const char *text, size_t text_len, const char *needle) {
  size_t needle_len = strlen(needle);
  size_t i;
  if (needle_len == 0) {
    return 1;
  }
  if (needle_len > text_len) {
    return 0;
  }
  for (i = 0; i + needle_len <= text_len; i++) {
    if (memcmp(text + i, needle, needle_len) == 0) {
      return 1;
    }
  }
  return 0;
}

static void expect_ok_text(reptirs_result *result, const char *label,
                           const char **out_data, size_t *out_len) {
  size_t len = 0;
  const char *data;
  int status;
  CHECK(result != NULL);
  if (result == NULL) {
    return;
  }
  status = reptirs_result_status(result);
  data = reptirs_result_data(result, &len);
  if (status != REPTIRS_OK) {
    fprintf(stderr, "FAIL %s: expected OK, got %d (%s): %.*s\n", label, status,
            reptirs_error_code_name(status), (int)len,
            data != NULL ? data : "(null)");
    failures++;
    reptirs_result_free(result);
    return;
  }
  CHECK(data != NULL);
  CHECK(reptirs_result_len(result) == len);
  CHECK(data != NULL && data[len] == '\0');
  if (out_data != NULL) {
    *out_data = data;
  }
  if (out_len != NULL) {
    *out_len = len;
  }
}

static void take_last_error_json(char **out_json) {
  *out_json = reptirs_last_error_json();
}

int main(void) {
  char *error_json = NULL;
  size_t len = 0;
  const char *data = NULL;

  /* Version, ABI, manifest and limits. */
  CHECK(reptirs_abi_version() == REPTIRS_ABI_VERSION);
  CHECK(strlen(reptirs_version()) > 0);
  CHECK(strcmp(reptirs_engine_name(), "reptirs") == 0);
  CHECK(strstr(reptirs_manifest_json(), "\"schema\": \"moxml.engine-manifest/1\"") != NULL);
  CHECK(strstr(reptirs_manifest_json(), "\"name\": \"reptirs\"") != NULL);
  CHECK(strstr(reptirs_default_limits_json(), "\"max_input_bytes\"") != NULL);
  CHECK(strcmp(reptirs_error_code_name(REPTIRS_OK), "ok") == 0);
  CHECK(strcmp(reptirs_error_code_name(REPTIRS_ERROR_PARSE), "parse") == 0);
  CHECK(strcmp(reptirs_error_code_name(REPTIRS_ERROR_LIMIT), "limit_exceeded") == 0);
  CHECK(strcmp(reptirs_error_code_name(REPTIRS_ERROR_JSONLD), "jsonld") == 0);

  /* N-Quads parse -> dataset -> serialize round trip. */
  {
    const char *nquads =
        "<http://example.org/s> <http://example.org/p> \"hello\"@en .\n"
        "<http://example.org/s> <http://example.org/p> \"42\"^^<http://www.w3.org/2001/XMLSchema#integer> <http://example.org/g> .\n";
    reptirs_dataset *dataset = NULL;
    reptirs_status status = reptirs_parse("n-quads", (const uint8_t *)nquads,
                                          strlen(nquads), NULL, &dataset);
    CHECK(status == REPTIRS_OK);
    CHECK(dataset != NULL);
    CHECK(reptirs_dataset_len(dataset) == 2);
    CHECK(reptirs_dataset_is_empty(dataset) == 0);

    reptirs_result *serialized =
        reptirs_dataset_serialize(dataset, "n-quads", NULL);
    expect_ok_text(serialized, "n-quads round trip", &data, &len);
    if (data != NULL) {
      CHECK(len == strlen(nquads));
      CHECK(memcmp(data, nquads, len) == 0);
    }
    reptirs_result_free(serialized);

    reptirs_result *json = reptirs_dataset_to_json(dataset);
    expect_ok_text(json, "dataset json", &data, &len);
    if (data != NULL) {
      CHECK(contains(data, len, "\"len\":2"));
      CHECK(contains(data, len, "\"term_type\":\"literal\""));
      CHECK(contains(data, len, "\"graph_name\":{\"term_type\":\"named_node\",\"value\":\"http://example.org/g\"}"));
    }
    reptirs_result_free(json);

    /* Serialize with a prefix map option as Turtle. */
    {
      const char *options = "{\"prefixes\":{\"ex\":\"http://example.org/\"}}";
      reptirs_result *turtle =
          reptirs_dataset_serialize(dataset, "turtle", options);
      /* The dataset has a named graph, so Turtle is refused. */
      CHECK(turtle != NULL);
      CHECK(reptirs_result_status(turtle) == REPTIRS_ERROR_UNSUPPORTED);
      reptirs_result_free(turtle);
    }

    reptirs_dataset_free(dataset);
  }

  /* Malformed input: structured error with code, kind and span. */
  {
    const char *bad = "<http://example.org/s> <http://example.org/p> .\n";
    reptirs_dataset *dataset = NULL;
    reptirs_status status =
        reptirs_parse("n-triples", (const uint8_t *)bad, strlen(bad), NULL, &dataset);
    CHECK(status == REPTIRS_ERROR_PARSE);
    CHECK(dataset == NULL);
    take_last_error_json(&error_json);
    CHECK(error_json != NULL);
    if (error_json != NULL) {
      CHECK(strstr(error_json, "\"code\":\"parse\"") != NULL);
      CHECK(strstr(error_json, "\"format\":\"n-triples\"") != NULL);
      CHECK(strstr(error_json, "\"span\"") != NULL);
      reptirs_string_free(error_json);
    }
    {
      char *message = reptirs_last_error();
      CHECK(message != NULL);
      reptirs_string_free(message);
    }
  }

  /* Hazard limit: max_quads. */
  {
    const char *two_quads =
        "<http://example.org/s> <http://example.org/p> \"a\" .\n"
        "<http://example.org/s> <http://example.org/p> \"b\" .\n";
    const char *options = "{\"limits\":{\"max_quads\":1}}";
    reptirs_dataset *dataset = NULL;
    reptirs_status status = reptirs_parse("n-quads", (const uint8_t *)two_quads,
                                          strlen(two_quads), options, &dataset);
    CHECK(status == REPTIRS_ERROR_LIMIT);
    CHECK(dataset == NULL);
    take_last_error_json(&error_json);
    CHECK(error_json != NULL);
    if (error_json != NULL) {
      CHECK(strstr(error_json, "\"limit\":\"max_quads\"") != NULL);
      CHECK(strstr(error_json, "\"limit_value\":1") != NULL);
      reptirs_string_free(error_json);
    }
  }

  /* RDF/XML: DOCTYPE refused by default; internal DTD accepted when
   * explicitly allowed; external entities always refused. */
  {
    const char *xml =
        "<?xml version=\"1.0\"?>"
        "<!DOCTYPE rdf:RDF [ <!ENTITY ex \"http://example.org/\"> ]>"
        "<rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\" "
        "xmlns:ex=\"http://example.org/\">"
        "<rdf:Description rdf:about=\"http://example.org/s\"><ex:p>v</ex:p>"
        "</rdf:Description></rdf:RDF>";
    reptirs_dataset *dataset = NULL;
    reptirs_status status =
        reptirs_parse("rdf-xml", (const uint8_t *)xml, strlen(xml), NULL, &dataset);
    CHECK(status == REPTIRS_ERROR_PARSE);
    take_last_error_json(&error_json);
    CHECK(error_json != NULL && strstr(error_json, "\"dtd_not_allowed\"") != NULL);
    reptirs_string_free(error_json);

    status = reptirs_parse("rdf-xml", (const uint8_t *)xml, strlen(xml),
                           "{\"allow_dtd\":true}", &dataset);
    CHECK(status == REPTIRS_OK);
    CHECK(dataset != NULL && reptirs_dataset_len(dataset) == 1);
    reptirs_dataset_free(dataset);

    {
      const char *external =
          "<?xml version=\"1.0\"?>"
          "<!DOCTYPE rdf:RDF [ <!ENTITY xxe SYSTEM \"file:///etc/passwd\"> ]>"
          "<rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"/>";
      dataset = NULL;
      status = reptirs_parse("rdf-xml", (const uint8_t *)external,
                             strlen(external), "{\"allow_dtd\":true}", &dataset);
      CHECK(status == REPTIRS_ERROR_PARSE);
      take_last_error_json(&error_json);
      CHECK(error_json != NULL && strstr(error_json, "\"external_entity\"") != NULL);
      reptirs_string_free(error_json);
    }
  }

  /* JSON-LD expansion and toRdf with the no-network default. */
  {
    const char *jsonld =
        "{\"@context\":{\"@vocab\":\"http://example.org/\"},"
        "\"@id\":\"http://example.org/s\",\"name\":\"Alice\"}";
    reptirs_result *expanded =
        reptirs_jsonld_expand((const uint8_t *)jsonld, strlen(jsonld), NULL);
    expect_ok_text(expanded, "jsonld expand", &data, &len);
    if (data != NULL) {
      CHECK(contains(data, len, "\"@id\":\"http://example.org/s\""));
      CHECK(contains(data, len, "\"@value\":\"Alice\""));
    }
    reptirs_result_free(expanded);

    {
      const char *remote =
          "{\"@context\":\"http://example.org/ctx.jsonld\",\"name\":\"x\"}";
      reptirs_result *refused =
          reptirs_jsonld_expand((const uint8_t *)remote, strlen(remote), NULL);
      CHECK(reptirs_result_status(refused) == REPTIRS_ERROR_JSONLD);
      {
        size_t error_len = 0;
        const char *error_data = reptirs_result_data(refused, &error_len);
        CHECK(error_data != NULL &&
              contains(error_data, error_len, "jsonld_remote_context"));
      }
      reptirs_result_free(refused);
    }
  }

  /* Invalid arguments and NULL tolerance. */
  {
    reptirs_dataset *dataset = NULL;
    CHECK(reptirs_parse(NULL, (const uint8_t *)"x", 1, NULL, &dataset) ==
          REPTIRS_ERROR_INVALID_ARGUMENT);
    CHECK(reptirs_parse("n-triples", NULL, 3, NULL, &dataset) ==
          REPTIRS_ERROR_INVALID_ARGUMENT);
    CHECK(reptirs_parse("n3", (const uint8_t *)"x", 1, NULL, &dataset) ==
          REPTIRS_ERROR_UNSUPPORTED);
    reptirs_dataset_free(NULL);
    reptirs_result_free(NULL);
    reptirs_string_free(NULL);
    CHECK(reptirs_result_status(NULL) == REPTIRS_ERROR_INVALID_ARGUMENT);
    CHECK(reptirs_result_len(NULL) == 0);
    CHECK(reptirs_result_data(NULL, NULL) == NULL);
  }

  if (failures > 0) {
    fprintf(stderr, "%d C smoke check(s) failed\n", failures);
    return 1;
  }
  printf("reptirs C smoke: all checks passed\n");
  return 0;
}
