//! The stable C ABI (`libreptirs`) over reptirs.
//!
//! Every function is exported with C linkage from the crate cdylib; the
//! contract is documented in `include/reptirs.h` and mirrored by the Rust
//! tests in `tests/abi.rs` and the C smoke program in `tests/c/smoke.c`.
//!
//! * [`reptirs_abi_version`] returns [`crate::ABI_VERSION`].
//! * Opaque handles: [`ReptirsDataset`] (a parsed dataset) and
//!   [`ReptirsResult`] (a call result with a status and byte payload).
//! * Every fallible entry point clears the calling thread's last-error slot
//!   before running; on failure the slot carries the structured error
//!   ([`Error::to_json`]).
//! * No panic crosses the boundary: entry points run under
//!   `catch_unwind` and report `REPTIRS_ERROR_PANIC`.

#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::cell::RefCell;
use std::ffi::{c_char, c_int, CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr;
use std::sync::OnceLock;

use crate::error::{Error, ErrorCode, Result};
use crate::format::Format;
use crate::limits::Limits;
use crate::model::RdfDataset;
use crate::parse::ParseOptions;
use crate::serialize::SerializeOptions;

/// The C ABI version (mirrors `REPTIRS_ABI_VERSION` in the header).
pub const REPTIRS_ABI_VERSION: u32 = crate::manifest::ABI_VERSION;

/// Status codes returned across the C ABI (see `reptirs_status`).
pub const REPTIRS_OK: c_int = 0;
/// A required pointer was NULL, a length was invalid, a JSON option was
/// malformed, or an input was not valid UTF-8.
pub const REPTIRS_ERROR_INVALID_ARGUMENT: c_int = 1;
/// An unsupported format, option or construct was requested.
pub const REPTIRS_ERROR_UNSUPPORTED: c_int = 2;
/// Malformed input (syntax error, refused DTD, external entity).
pub const REPTIRS_ERROR_PARSE: c_int = 3;
/// A hazard limit was exceeded.
pub const REPTIRS_ERROR_LIMIT: c_int = 4;
/// An I/O error.
pub const REPTIRS_ERROR_IO: c_int = 5;
/// A JSON-LD processing or remote-context refusal.
pub const REPTIRS_ERROR_JSONLD: c_int = 6;
/// A SHACL/ShEx validation error.
pub const REPTIRS_ERROR_VALIDATION: c_int = 7;
/// An internal panic was caught at the ABI boundary.
pub const REPTIRS_ERROR_PANIC: c_int = 8;
/// An internal error.
pub const REPTIRS_ERROR_INTERNAL: c_int = 9;

fn status_for_code(code: ErrorCode) -> c_int {
    match code {
        ErrorCode::InvalidArgument => REPTIRS_ERROR_INVALID_ARGUMENT,
        ErrorCode::UnsupportedFormat | ErrorCode::Unsupported => REPTIRS_ERROR_UNSUPPORTED,
        ErrorCode::Parse => REPTIRS_ERROR_PARSE,
        ErrorCode::Io => REPTIRS_ERROR_IO,
        ErrorCode::LimitExceeded => REPTIRS_ERROR_LIMIT,
        ErrorCode::JsonLd | ErrorCode::JsonLdRemoteContext => REPTIRS_ERROR_JSONLD,
        ErrorCode::Validation => REPTIRS_ERROR_VALIDATION,
        ErrorCode::Panic => REPTIRS_ERROR_PANIC,
        ErrorCode::Internal => REPTIRS_ERROR_INTERNAL,
    }
}

thread_local! {
    static LAST_ERROR: RefCell<Option<CString>> = const { RefCell::new(None) };
}

fn clear_last_error() {
    LAST_ERROR.with(|slot| {
        *slot.borrow_mut() = None;
    });
}

fn set_last_error_text(text: &str) {
    let sanitized: String = text
        .chars()
        .map(|c| if c == '\0' { ' ' } else { c })
        .collect();
    let cstring =
        CString::new(sanitized).unwrap_or_else(|_| CString::new("error").expect("static"));
    LAST_ERROR.with(|slot| {
        *slot.borrow_mut() = Some(cstring);
    });
}

fn record_error(error: &Error) -> c_int {
    set_last_error_text(&error.to_json());
    status_for_code(error.code)
}

fn panic_error(message: &str) -> Error {
    Error::new(
        ErrorCode::Panic,
        "panic",
        format!("internal panic: {message}"),
    )
}

/// An opaque RDF dataset handle (`reptirs_dataset`).
pub struct ReptirsDataset {
    inner: RdfDataset,
}

/// An opaque call result handle (`reptirs_result`).
pub struct ReptirsResult {
    status: c_int,
    data: Vec<u8>,
    len: usize,
}

impl ReptirsResult {
    fn ok(payload: impl Into<Vec<u8>>) -> Self {
        let mut data = payload.into();
        let len = data.len();
        data.push(0);
        Self {
            status: REPTIRS_OK,
            data,
            len,
        }
    }

    fn error(error: &Error) -> Self {
        let mut data: Vec<u8> = error
            .to_json()
            .chars()
            .map(|c| if c == '\0' { ' ' } else { c })
            .collect::<String>()
            .into_bytes();
        let len = data.len();
        data.push(0);
        Self {
            status: status_for_code(error.code),
            data,
            len,
        }
    }

    fn from_result<T>(result: Result<T>, payload: impl FnOnce(T) -> Vec<u8>) -> Self {
        match result {
            Ok(value) => Self::ok(payload(value)),
            Err(error) => {
                set_last_error_text(&error.to_json());
                Self::error(&error)
            }
        }
    }
}

fn static_cstring(
    cell: &'static OnceLock<CString>,
    text: impl FnOnce() -> String,
) -> *const c_char {
    cell.get_or_init(|| {
        let value = text();
        CString::new(value.replace('\0', " ")).unwrap_or_else(|_| CString::new("").expect("static"))
    })
    .as_ptr()
}

fn format_from_c(format: *const c_char) -> Result<Format> {
    if format.is_null() {
        return Err(Error::invalid_argument("format must not be NULL"));
    }
    let text = unsafe { CStr::from_ptr(format) }
        .to_str()
        .map_err(|_| Error::invalid_argument("format is not valid UTF-8"))?;
    Format::parse(text)
        .ok_or_else(|| Error::unsupported_format(format!("unknown RDF format {text:?}")))
}

fn optional_cstr(pointer: *const c_char, what: &str) -> Result<Option<String>> {
    if pointer.is_null() {
        return Ok(None);
    }
    let text = unsafe { CStr::from_ptr(pointer) }
        .to_str()
        .map_err(|_| Error::invalid_argument(format!("{what} is not valid UTF-8")))?;
    Ok(Some(text.to_string()))
}

fn input_slice<'a>(data: *const u8, len: usize) -> Result<&'a [u8]> {
    if len == 0 {
        return Ok(&[]);
    }
    if data.is_null() {
        return Err(Error::invalid_argument(
            "data pointer is NULL with a non-zero length",
        ));
    }
    Ok(unsafe { std::slice::from_raw_parts(data, len) })
}

fn parse_options_from_json(options_json: Option<&str>) -> Result<ParseOptions> {
    match options_json {
        None | Some("") => Ok(ParseOptions::default()),
        Some(text) => serde_json::from_str::<ParseOptions>(text)
            .map_err(|error| Error::invalid_argument(format!("invalid options JSON: {error}"))),
    }
}

fn serialize_options_from_json(options_json: Option<&str>) -> Result<SerializeOptions> {
    match options_json {
        None | Some("") => Ok(SerializeOptions::default()),
        Some(text) => serde_json::from_str::<SerializeOptions>(text).map_err(|error| {
            Error::invalid_argument(format!("invalid serialize options JSON: {error}"))
        }),
    }
}

// ---------------------------------------------------------------------------
// Version, limits and manifest
// ---------------------------------------------------------------------------

/// Returns the C ABI version (`REPTIRS_ABI_VERSION`).
#[no_mangle]
pub extern "C" fn reptirs_abi_version() -> u32 {
    REPTIRS_ABI_VERSION
}

/// Returns the crate version as a static string (do not free).
#[no_mangle]
pub extern "C" fn reptirs_version() -> *const c_char {
    static SLOT: OnceLock<CString> = OnceLock::new();
    static_cstring(&SLOT, || crate::VERSION.to_string())
}

/// Returns the engine name (`reptirs`) as a static string (do not free).
#[no_mangle]
pub extern "C" fn reptirs_engine_name() -> *const c_char {
    static SLOT: OnceLock<CString> = OnceLock::new();
    static_cstring(&SLOT, || crate::ENGINE_NAME.to_string())
}

/// Returns the embedded capability manifest JSON as a static string.
#[no_mangle]
pub extern "C" fn reptirs_manifest_json() -> *const c_char {
    static SLOT: OnceLock<CString> = OnceLock::new();
    static_cstring(&SLOT, || crate::manifest_json().to_string())
}

/// Returns the default hazard limits JSON as a static string.
#[no_mangle]
pub extern "C" fn reptirs_default_limits_json() -> *const c_char {
    static SLOT: OnceLock<CString> = OnceLock::new();
    static_cstring(&SLOT, crate::default_limits_json)
}

/// Returns the name of a `reptirs_status` code, or `"unknown"`.
#[no_mangle]
pub extern "C" fn reptirs_error_code_name(status: c_int) -> *const c_char {
    let name: &'static str = match status {
        REPTIRS_OK => "ok",
        REPTIRS_ERROR_INVALID_ARGUMENT => "invalid_argument",
        REPTIRS_ERROR_UNSUPPORTED => "unsupported",
        REPTIRS_ERROR_PARSE => "parse",
        REPTIRS_ERROR_LIMIT => "limit_exceeded",
        REPTIRS_ERROR_IO => "io",
        REPTIRS_ERROR_JSONLD => "jsonld",
        REPTIRS_ERROR_VALIDATION => "validation",
        REPTIRS_ERROR_PANIC => "panic",
        REPTIRS_ERROR_INTERNAL => "internal",
        _ => "unknown",
    };
    // Every name is NUL-terminated.
    match name {
        "ok" => c"ok".as_ptr(),
        "invalid_argument" => c"invalid_argument".as_ptr(),
        "unsupported" => c"unsupported".as_ptr(),
        "parse" => c"parse".as_ptr(),
        "limit_exceeded" => c"limit_exceeded".as_ptr(),
        "io" => c"io".as_ptr(),
        "jsonld" => c"jsonld".as_ptr(),
        "validation" => c"validation".as_ptr(),
        "panic" => c"panic".as_ptr(),
        "internal" => c"internal".as_ptr(),
        _ => c"unknown".as_ptr(),
    }
}

// ---------------------------------------------------------------------------
// Dataset handles
// ---------------------------------------------------------------------------

/// Creates an empty dataset handle (free with [`reptirs_dataset_free`]).
#[no_mangle]
pub extern "C" fn reptirs_dataset_new() -> *mut ReptirsDataset {
    Box::into_raw(Box::new(ReptirsDataset {
        inner: RdfDataset::new(),
    }))
}

/// Frees a dataset handle; NULL is a no-op.
#[no_mangle]
pub extern "C" fn reptirs_dataset_free(dataset: *mut ReptirsDataset) {
    if !dataset.is_null() {
        let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
            drop(Box::from_raw(dataset));
        }));
    }
}

/// The number of quads in the dataset (0 for NULL).
#[no_mangle]
pub extern "C" fn reptirs_dataset_len(dataset: *const ReptirsDataset) -> usize {
    if dataset.is_null() {
        return 0;
    }
    unsafe { (*dataset).inner.len() }
}

/// Whether the dataset is empty (1 for empty or NULL).
#[no_mangle]
pub extern "C" fn reptirs_dataset_is_empty(dataset: *const ReptirsDataset) -> c_int {
    if dataset.is_null() {
        return 1;
    }
    i32::from(unsafe { (*dataset).inner.is_empty() })
}

/// Parses `data` as `format` into a new dataset handle.
///
/// `options_json` is an optional UTF-8 JSON object with the fields of the
/// Rust `ParseOptions` (`base_iri`, `prefixes`, `limits`, `allow_dtd`,
/// `jsonld`); NULL or "" selects the defaults.
///
/// Returns `REPTIRS_OK` on success (with `*out_dataset` set) or a status
/// code; on failure `*out_dataset` is NULL and the last-error slot carries
/// the structured error JSON.
#[no_mangle]
pub extern "C" fn reptirs_parse(
    format: *const c_char,
    data: *const u8,
    len: usize,
    options_json: *const c_char,
    out_dataset: *mut *mut ReptirsDataset,
) -> c_int {
    clear_last_error();
    let outcome = catch_unwind(AssertUnwindSafe(|| -> Result<()> {
        if out_dataset.is_null() {
            return Err(Error::invalid_argument("out_dataset must not be NULL"));
        }
        unsafe {
            *out_dataset = ptr::null_mut();
        }
        let format = format_from_c(format)?;
        let options_text = optional_cstr(options_json, "options_json")?;
        let options = parse_options_from_json(options_text.as_deref())?;
        let input = input_slice(data, len)?;
        let dataset = crate::parse::parse_with(input, format, &options)?;
        unsafe {
            *out_dataset = Box::into_raw(Box::new(ReptirsDataset { inner: dataset }));
        }
        Ok(())
    }));
    match outcome {
        Ok(Ok(())) => REPTIRS_OK,
        Ok(Err(error)) => record_error(&error),
        Err(payload) => {
            let message = panic_message(&payload);
            record_error(&panic_error(&message))
        }
    }
}

fn panic_message(payload: &Box<dyn std::any::Any + Send>) -> String {
    if let Some(text) = payload.downcast_ref::<&str>() {
        (*text).to_string()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "unknown panic".to_string()
    }
}

/// Serializes `dataset` as `format`, returning a result handle whose
/// payload is the serialized UTF-8 text (NUL-terminated at `len`).
#[no_mangle]
pub extern "C" fn reptirs_dataset_serialize(
    dataset: *const ReptirsDataset,
    format: *const c_char,
    options_json: *const c_char,
) -> *mut ReptirsResult {
    clear_last_error();
    let outcome = catch_unwind(AssertUnwindSafe(|| -> Result<Vec<u8>> {
        if dataset.is_null() {
            return Err(Error::invalid_argument("dataset must not be NULL"));
        }
        let format = format_from_c(format)?;
        let options_text = optional_cstr(options_json, "options_json")?;
        let options = serialize_options_from_json(options_text.as_deref())?;
        crate::serialize::serialize(unsafe { &(*dataset).inner }, format, &options)
    }));
    let result = match outcome {
        Ok(result) => ReptirsResult::from_result(result, |bytes| bytes),
        Err(payload) => {
            let error = panic_error(&panic_message(&payload));
            set_last_error_text(&error.to_json());
            ReptirsResult::error(&error)
        }
    };
    Box::into_raw(Box::new(result))
}

/// Returns the deterministic dataset JSON (see `RdfDataset::to_json_value`).
#[no_mangle]
pub extern "C" fn reptirs_dataset_to_json(dataset: *const ReptirsDataset) -> *mut ReptirsResult {
    clear_last_error();
    let outcome = catch_unwind(AssertUnwindSafe(|| -> Result<Vec<u8>> {
        if dataset.is_null() {
            return Err(Error::invalid_argument("dataset must not be NULL"));
        }
        Ok(unsafe { (*dataset).inner.to_json().into_bytes() })
    }));
    let result = match outcome {
        Ok(result) => ReptirsResult::from_result(result, |bytes| bytes),
        Err(payload) => {
            let error = panic_error(&panic_message(&payload));
            set_last_error_text(&error.to_json());
            ReptirsResult::error(&error)
        }
    };
    Box::into_raw(Box::new(result))
}

/// Expands a JSON-LD document to its expanded JSON-LD form.
///
/// `options_json` accepts the `base_iri`, `limits` and `jsonld` fields of
/// `ParseOptions` (static context map and processing mode); no loader hook
/// is available across the C ABI, so remote contexts are refused.
#[no_mangle]
pub extern "C" fn reptirs_jsonld_expand(
    data: *const u8,
    len: usize,
    options_json: *const c_char,
) -> *mut ReptirsResult {
    clear_last_error();
    let outcome = catch_unwind(AssertUnwindSafe(|| -> Result<Vec<u8>> {
        let options_text = optional_cstr(options_json, "options_json")?;
        let options = parse_options_from_json(options_text.as_deref())?;
        let input = input_slice(data, len)?;
        let expanded = crate::jsonld::expand(
            input,
            &options.jsonld,
            options.base_iri.as_deref(),
            &options.limits,
        )?;
        serde_json::to_vec(&expanded).map_err(|error| {
            Error::internal(format!("expanded JSON serialization failed: {error}"))
        })
    }));
    let result = match outcome {
        Ok(result) => ReptirsResult::from_result(result, |bytes| bytes),
        Err(payload) => {
            let error = panic_error(&panic_message(&payload));
            set_last_error_text(&error.to_json());
            ReptirsResult::error(&error)
        }
    };
    Box::into_raw(Box::new(result))
}

// ---------------------------------------------------------------------------
// Result handles
// ---------------------------------------------------------------------------

/// The status code of a result (`REPTIRS_OK` on success).
#[no_mangle]
pub extern "C" fn reptirs_result_status(result: *const ReptirsResult) -> c_int {
    if result.is_null() {
        return REPTIRS_ERROR_INVALID_ARGUMENT;
    }
    unsafe { (*result).status }
}

/// Returns the borrowed payload pointer; valid until `reptirs_result_free`.
///
/// The payload is UTF-8 bytes of length `*out_len` (when `out_len` is not
/// NULL), always followed by a NUL byte at index `*out_len` (not counted).
/// On failure the payload is the structured error JSON.
#[no_mangle]
pub extern "C" fn reptirs_result_data(
    result: *const ReptirsResult,
    out_len: *mut usize,
) -> *const c_char {
    if result.is_null() {
        if !out_len.is_null() {
            unsafe {
                *out_len = 0;
            }
        }
        return ptr::null();
    }
    let result = unsafe { &*result };
    if !out_len.is_null() {
        unsafe {
            *out_len = result.len;
        }
    }
    result.data.as_ptr().cast()
}

/// The payload length in bytes.
#[no_mangle]
pub extern "C" fn reptirs_result_len(result: *const ReptirsResult) -> usize {
    if result.is_null() {
        return 0;
    }
    unsafe { (*result).len }
}

/// Frees a result handle; NULL is a no-op.
#[no_mangle]
pub extern "C" fn reptirs_result_free(result: *mut ReptirsResult) {
    if !result.is_null() {
        let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
            drop(Box::from_raw(result));
        }));
    }
}

// ---------------------------------------------------------------------------
// Last error and string ownership
// ---------------------------------------------------------------------------

/// Returns a newly allocated copy of the calling thread's last error as
/// human-readable text, or NULL when no error is set. Free with
/// [`reptirs_string_free`].
#[no_mangle]
pub extern "C" fn reptirs_last_error() -> *mut c_char {
    LAST_ERROR.with(|slot| {
        let borrowed = slot.borrow();
        let Some(cstring) = borrowed.as_ref() else {
            return ptr::null_mut();
        };
        let message = cstring
            .to_str()
            .ok()
            .map(|text| parsed_message(text).unwrap_or_else(|| text.to_string()))
            .unwrap_or_else(|| "error".to_string());
        CString::new(message)
            .map(CString::into_raw)
            .unwrap_or(ptr::null_mut())
    })
}

/// Returns a newly allocated copy of the calling thread's last error as
/// structured JSON, or NULL when no error is set. Free with
/// [`reptirs_string_free`].
#[no_mangle]
pub extern "C" fn reptirs_last_error_json() -> *mut c_char {
    LAST_ERROR.with(|slot| match &*slot.borrow() {
        None => ptr::null_mut(),
        Some(cstring) => cstring.to_owned().into_raw(),
    })
}

fn parsed_message(json: &str) -> Option<String> {
    serde_json::from_str::<serde_json::Value>(json)
        .ok()
        .and_then(|value| {
            value
                .get("message")
                .and_then(|m| m.as_str())
                .map(str::to_string)
        })
}

/// Frees a string returned by `reptirs_last_error` /
/// `reptirs_last_error_json`; NULL is a no-op.
#[no_mangle]
pub extern "C" fn reptirs_string_free(text: *mut c_char) {
    if !text.is_null() {
        let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
            drop(CString::from_raw(text));
        }));
    }
}

/// The default hazard limits as a parsed `Limits` value (Rust helper for
/// bindings; not exported to C).
pub fn default_limits() -> Limits {
    Limits::default()
}
// ---------------------------------------------------------------------------
// SHACL and ShEx validation / introspection
// ---------------------------------------------------------------------------

fn shacl_options_from_json(options_json: Option<&str>) -> Result<crate::shacl::ShaclOptions> {
    match options_json {
        None | Some("") => Ok(crate::shacl::ShaclOptions::default()),
        Some(text) => serde_json::from_str::<crate::shacl::ShaclOptions>(text).map_err(|error| {
            Error::invalid_argument(format!("invalid SHACL options JSON: {error}"))
        }),
    }
}

fn shex_options_from_json(options_json: Option<&str>) -> Result<crate::shex::ShexOptions> {
    match options_json {
        None | Some("") => Ok(crate::shex::ShexOptions::default()),
        Some(text) => serde_json::from_str::<crate::shex::ShexOptions>(text).map_err(|error| {
            Error::invalid_argument(format!("invalid ShEx options JSON: {error}"))
        }),
    }
}

fn abi_result<T>(
    run: impl FnOnce() -> Result<T>,
    payload: impl FnOnce(T) -> Vec<u8>,
) -> *mut ReptirsResult {
    clear_last_error();
    let outcome = catch_unwind(AssertUnwindSafe(run));
    let result = match outcome {
        Ok(Ok(value)) => {
            let bytes = payload(value);
            ReptirsResult::ok(bytes)
        }
        Ok(Err(error)) => {
            set_last_error_text(&error.to_json());
            ReptirsResult::error(&error)
        }
        Err(panic_payload) => {
            let error = panic_error(&panic_message(&panic_payload));
            set_last_error_text(&error.to_json());
            ReptirsResult::error(&error)
        }
    };
    Box::into_raw(Box::new(result))
}

/// Validates a data graph against a SHACL shapes graph (in-memory native
/// mode; SHACL-SPARQL constraints evaluated in memory, `SERVICE` refused).
///
/// Both graphs are `(pointer, length)` byte pairs with a format name; the
/// payload is the structured validation report JSON
/// (`{"format":"shacl","version":"1.2","conforms":bool,"counts":{...},
/// "results":[...]}`).
#[no_mangle]
pub extern "C" fn reptirs_shacl_validate(
    shapes_format: *const c_char,
    shapes: *const u8,
    shapes_len: usize,
    data_format: *const c_char,
    data: *const u8,
    data_len: usize,
    options_json: *const c_char,
) -> *mut ReptirsResult {
    abi_result(
        || {
            let shapes_format = format_from_c(shapes_format)?;
            let data_format = format_from_c(data_format)?;
            let options_text = optional_cstr(options_json, "options_json")?;
            let options = shacl_options_from_json(options_text.as_deref())?;
            let shapes = input_slice(shapes, shapes_len)?;
            let data = input_slice(data, data_len)?;
            let value =
                crate::shacl::shacl_validate(shapes, shapes_format, data, data_format, &options)?;
            serde_json::to_vec(&value).map_err(|error| {
                Error::internal(format!("SHACL report serialization failed: {error}"))
            })
        },
        |bytes| bytes,
    )
}

/// Introspects a SHACL shapes graph and returns the structured shape JSON.
#[no_mangle]
pub extern "C" fn reptirs_shacl_introspect(
    shapes_format: *const c_char,
    shapes: *const u8,
    shapes_len: usize,
    options_json: *const c_char,
) -> *mut ReptirsResult {
    abi_result(
        || {
            let shapes_format = format_from_c(shapes_format)?;
            let options_text = optional_cstr(options_json, "options_json")?;
            let options = shacl_options_from_json(options_text.as_deref())?;
            let shapes = input_slice(shapes, shapes_len)?;
            let value = crate::shacl::shacl_introspect(shapes, shapes_format, &options)?;
            serde_json::to_vec(&value).map_err(|error| {
                Error::internal(format!("SHACL introspection serialization failed: {error}"))
            })
        },
        |bytes| bytes,
    )
}

/// Validates an RDF data graph against a ShEx schema and shape map.
///
/// The payload is the structured validation report JSON
/// (`{"format":"shex","version":"2.1","conforms":bool,"counts":{...},
/// "results":[...]}`).
#[no_mangle]
pub extern "C" fn reptirs_shex_validate(
    schema: *const u8,
    schema_len: usize,
    data_format: *const c_char,
    data: *const u8,
    data_len: usize,
    shapemap: *const u8,
    shapemap_len: usize,
    options_json: *const c_char,
) -> *mut ReptirsResult {
    abi_result(
        || {
            let data_format = format_from_c(data_format)?;
            let options_text = optional_cstr(options_json, "options_json")?;
            let options = shex_options_from_json(options_text.as_deref())?;
            let schema_bytes = input_slice(schema, schema_len)?;
            let data_bytes = input_slice(data, data_len)?;
            let shapemap_bytes = input_slice(shapemap, shapemap_len)?;
            let shapemap = std::str::from_utf8(shapemap_bytes)
                .map_err(|_| Error::invalid_argument("shapemap is not valid UTF-8"))?;
            let value = crate::shex::shex_validate(
                schema_bytes,
                data_bytes,
                data_format,
                shapemap,
                &options,
            )?;
            serde_json::to_vec(&value).map_err(|error| {
                Error::internal(format!("ShEx report serialization failed: {error}"))
            })
        },
        |bytes| bytes,
    )
}

/// Introspects a ShEx schema and returns the structured shape JSON.
#[no_mangle]
pub extern "C" fn reptirs_shex_introspect(
    schema: *const u8,
    schema_len: usize,
    options_json: *const c_char,
) -> *mut ReptirsResult {
    abi_result(
        || {
            let options_text = optional_cstr(options_json, "options_json")?;
            let options = shex_options_from_json(options_text.as_deref())?;
            let schema_bytes = input_slice(schema, schema_len)?;
            let value = crate::shex::shex_introspect(schema_bytes, &options)?;
            serde_json::to_vec(&value).map_err(|error| {
                Error::internal(format!("ShEx introspection serialization failed: {error}"))
            })
        },
        |bytes| bytes,
    )
}
