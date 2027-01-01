//! The wasm-bindgen face (wasm32 + `wasm` feature): the RDF dataset model,
//! parsers, serializers and JSON-LD surfaces of reptirs as a JS module for
//! moxml-ts and browser consumers.
//!
//! Every refusal is a JS `Error` whose `message` is the structured error
//! JSON (`Error::to_json`): `JSON.parse(error.message)` gives the same
//! `{code, kind, message, format?, span?, limit?, limit_value?}` object the
//! C ABI and Rust API produce.

use wasm_bindgen::prelude::*;
use wasm_bindgen::JsError;

use crate::error::Error;
use crate::format::Format;
use crate::jsonld;
use crate::model::RdfDataset;
use crate::parse::{self, ParseOptions};
use crate::serialize::{self, SerializeOptions};

fn js_err(error: Error) -> JsError {
    JsError::new(&error.to_json())
}

fn format_from(name: &str) -> Result<Format, JsError> {
    name.parse::<Format>().map_err(js_err)
}

fn parse_options(options_json: Option<&str>) -> Result<ParseOptions, JsError> {
    match options_json {
        None | Some("") => Ok(ParseOptions::default()),
        Some(text) => serde_json::from_str::<ParseOptions>(text).map_err(|error| {
            js_err(Error::invalid_argument(format!(
                "invalid options JSON: {error}"
            )))
        }),
    }
}

fn serialize_options(options_json: Option<&str>) -> Result<SerializeOptions, JsError> {
    match options_json {
        None | Some("") => Ok(SerializeOptions::default()),
        Some(text) => serde_json::from_str::<SerializeOptions>(text).map_err(|error| {
            js_err(Error::invalid_argument(format!(
                "invalid serialize options JSON: {error}"
            )))
        }),
    }
}

/// The crate version.
#[wasm_bindgen]
pub fn version() -> String {
    crate::VERSION.to_string()
}

/// The C ABI version.
#[wasm_bindgen]
pub fn abi_version() -> u32 {
    crate::ABI_VERSION
}

/// The engine name (`reptirs`).
#[wasm_bindgen]
pub fn engine_name() -> String {
    crate::ENGINE_NAME.to_string()
}

/// The capability manifest JSON (`moxml.engine-manifest/1`).
#[wasm_bindgen]
pub fn manifest_json() -> String {
    crate::manifest_json().to_string()
}

/// The default hazard limits JSON.
#[wasm_bindgen]
pub fn default_limits_json() -> String {
    crate::default_limits_json()
}

/// An RDF dataset handle exposed to JavaScript.
#[wasm_bindgen(js_name = RdfDataset)]
pub struct WasmDataset {
    inner: RdfDataset,
}

#[wasm_bindgen(js_class = RdfDataset)]
impl WasmDataset {
    /// Creates an empty dataset.
    #[wasm_bindgen(constructor)]
    pub fn new() -> WasmDataset {
        WasmDataset {
            inner: RdfDataset::new(),
        }
    }

    /// The number of quads.
    #[wasm_bindgen(getter)]
    pub fn len(&self) -> usize {
        self.inner.len()
    }

    /// Whether the dataset has no quads.
    #[wasm_bindgen(js_name = isEmpty)]
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    /// The deterministic dataset JSON (`RdfDataset::to_json_value`).
    #[wasm_bindgen(js_name = toJson)]
    pub fn to_json(&self) -> String {
        self.inner.to_json()
    }

    /// The prefix map as a JSON object.
    #[wasm_bindgen(js_name = prefixesJson)]
    pub fn prefixes_json(&self) -> String {
        serde_json::to_string(&self.inner.prefixes().to_json_value())
            .unwrap_or_else(|_| "{}".to_string())
    }

    /// Serializes the dataset as `format` (`n-quads`, `n-triples`, `turtle`,
    /// `trig`, `rdf-xml`, `json-ld`).
    pub fn serialize(&self, format: &str, options_json: Option<String>) -> Result<String, JsError> {
        let format = format_from(format)?;
        let options = serialize_options(options_json.as_deref())?;
        serialize::serialize_str(&self.inner, format, &options).map_err(js_err)
    }

    /// Serializes the dataset as N-Quads.
    #[wasm_bindgen(js_name = nquads)]
    pub fn nquads(&self) -> Result<String, JsError> {
        serialize::serialize_str(&self.inner, Format::NQuads, &SerializeOptions::default())
            .map_err(js_err)
    }
}

impl Default for WasmDataset {
    fn default() -> Self {
        Self::new()
    }
}

/// Parses `input` as `format` and returns a dataset handle.
#[wasm_bindgen]
pub fn parse(
    format: &str,
    input: &str,
    options_json: Option<String>,
) -> Result<WasmDataset, JsError> {
    let format = format_from(format)?;
    let options = parse_options(options_json.as_deref())?;
    let dataset = parse::parse_with(input.as_bytes(), format, &options).map_err(js_err)?;
    Ok(WasmDataset { inner: dataset })
}

/// Parses `input` as `format` and serializes the result as N-Quads.
#[wasm_bindgen(js_name = parseToNquads)]
pub fn parse_to_nquads(
    format: &str,
    input: &str,
    options_json: Option<String>,
) -> Result<String, JsError> {
    let format = format_from(format)?;
    let options = parse_options(options_json.as_deref())?;
    let dataset = parse::parse_with(input.as_bytes(), format, &options).map_err(js_err)?;
    serialize::serialize_str(&dataset, Format::NQuads, &SerializeOptions::default()).map_err(js_err)
}

/// Parses `input` as `format` and returns the deterministic dataset JSON.
#[wasm_bindgen(js_name = parseToJson)]
pub fn parse_to_json(
    format: &str,
    input: &str,
    options_json: Option<String>,
) -> Result<String, JsError> {
    let format = format_from(format)?;
    let options = parse_options(options_json.as_deref())?;
    let dataset = parse::parse_with(input.as_bytes(), format, &options).map_err(js_err)?;
    Ok(dataset.to_json())
}

/// Parses `input` from a `Uint8Array` as `format`.
#[wasm_bindgen(js_name = parseBytes)]
pub fn parse_bytes(
    format: &str,
    input: &[u8],
    options_json: Option<String>,
) -> Result<WasmDataset, JsError> {
    let format = format_from(format)?;
    let options = parse_options(options_json.as_deref())?;
    let dataset = parse::parse_with(input, format, &options).map_err(js_err)?;
    Ok(WasmDataset { inner: dataset })
}

/// Re-parses the dataset JSON from `dataset_json` and serializes it as
/// `format`.
#[wasm_bindgen(js_name = serializeDatasetJson)]
pub fn serialize_dataset_json(
    dataset_json: &str,
    format: &str,
    options_json: Option<String>,
) -> Result<String, JsError> {
    let format = format_from(format)?;
    let value: serde_json::Value = serde_json::from_str(dataset_json).map_err(|error| {
        js_err(Error::invalid_argument(format!(
            "invalid dataset JSON: {error}"
        )))
    })?;
    let dataset = crate::model::dataset_from_json(&value).map_err(js_err)?;
    let options = serialize_options(options_json.as_deref())?;
    serialize::serialize_str(&dataset, format, &options).map_err(js_err)
}

/// Expands a JSON-LD document to its expanded JSON-LD form.
#[wasm_bindgen(js_name = jsonldExpand)]
pub fn jsonld_expand(input: &str, options_json: Option<String>) -> Result<String, JsError> {
    let options = parse_options(options_json.as_deref())?;
    let expanded = jsonld::expand(
        input.as_bytes(),
        &options.jsonld,
        options.base_iri.as_deref(),
        &options.limits,
    )
    .map_err(js_err)?;
    serde_json::to_string(&expanded).map_err(|error| {
        js_err(Error::internal(format!(
            "expanded JSON serialization failed: {error}"
        )))
    })
}

/// Converts a JSON-LD document to RDF and returns the dataset handle.
#[wasm_bindgen(js_name = jsonldToRdf)]
pub fn jsonld_to_rdf(input: &str, options_json: Option<String>) -> Result<WasmDataset, JsError> {
    let options = parse_options(options_json.as_deref())?;
    let dataset = jsonld::to_rdf(
        input.as_bytes(),
        &options.jsonld,
        options.base_iri.as_deref(),
        &options.limits,
    )
    .map_err(js_err)?;
    Ok(WasmDataset { inner: dataset })
}

/// Converts a JSON-LD document to RDF and returns N-Quads text.
#[wasm_bindgen(js_name = jsonldToNquads)]
pub fn jsonld_to_nquads(input: &str, options_json: Option<String>) -> Result<String, JsError> {
    let dataset = jsonld_to_rdf(input, options_json)?;
    serialize::serialize_str(&dataset.inner, Format::NQuads, &SerializeOptions::default())
        .map_err(js_err)
}

fn shacl_options(options_json: Option<&str>) -> Result<crate::shacl::ShaclOptions, JsError> {
    match options_json {
        None | Some("") => Ok(crate::shacl::ShaclOptions::default()),
        Some(text) => serde_json::from_str(text).map_err(|error| {
            js_err(Error::invalid_argument(format!(
                "invalid SHACL options JSON: {error}"
            )))
        }),
    }
}

fn shex_options(options_json: Option<&str>) -> Result<crate::shex::ShexOptions, JsError> {
    match options_json {
        None | Some("") => Ok(crate::shex::ShexOptions::default()),
        Some(text) => serde_json::from_str(text).map_err(|error| {
            js_err(Error::invalid_argument(format!(
                "invalid ShEx options JSON: {error}"
            )))
        }),
    }
}

/// Validates a data graph against a SHACL shapes graph and returns the
/// structured report JSON.
#[wasm_bindgen(js_name = shaclValidate)]
pub fn shacl_validate(
    shapes: &str,
    shapes_format: &str,
    data: &str,
    data_format: &str,
    options_json: Option<String>,
) -> Result<String, JsError> {
    let shapes_format = format_from(shapes_format)?;
    let data_format = format_from(data_format)?;
    let options = shacl_options(options_json.as_deref())?;
    let report = crate::shacl::shacl_validate(
        shapes.as_bytes(),
        shapes_format,
        data.as_bytes(),
        data_format,
        &options,
    )
    .map_err(js_err)?;
    Ok(report.to_string())
}

/// Introspects a SHACL shapes graph and returns the structured shape JSON.
#[wasm_bindgen(js_name = shaclIntrospect)]
pub fn shacl_introspect(
    shapes: &str,
    shapes_format: &str,
    options_json: Option<String>,
) -> Result<String, JsError> {
    let shapes_format = format_from(shapes_format)?;
    let options = shacl_options(options_json.as_deref())?;
    let value = crate::shacl::shacl_introspect(shapes.as_bytes(), shapes_format, &options)
        .map_err(js_err)?;
    Ok(value.to_string())
}

/// Validates a data graph against a ShEx schema and shape map and returns
/// the structured report JSON.
#[wasm_bindgen(js_name = shexValidate)]
pub fn shex_validate(
    schema: &str,
    data: &str,
    data_format: &str,
    shapemap: &str,
    options_json: Option<String>,
) -> Result<String, JsError> {
    let data_format = format_from(data_format)?;
    let options = shex_options(options_json.as_deref())?;
    let value = crate::shex::shex_validate(
        schema.as_bytes(),
        data.as_bytes(),
        data_format,
        shapemap,
        &options,
    )
    .map_err(js_err)?;
    Ok(value.to_string())
}

/// Introspects a ShEx schema and returns the structured shape JSON.
#[wasm_bindgen(js_name = shexIntrospect)]
pub fn shex_introspect(schema: &str, options_json: Option<String>) -> Result<String, JsError> {
    let options = shex_options(options_json.as_deref())?;
    let value = crate::shex::shex_introspect(schema.as_bytes(), &options).map_err(js_err)?;
    Ok(value.to_string())
}
