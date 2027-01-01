//! Hazard limits and deadline enforcement.
//!
//! Every parser, serializer and validator runs under a [`Limits`] value.
//! The defaults bound memory, CPU and recursion so untrusted input cannot
//! cause an unbounded allocation, an exponential algorithm or a hang. A
//! limit value of `0` means "unlimited" (except `max_depth` and
//! `max_recursion`, where `0` likewise disables the check).
//!
//! Limit refusals are structured [`crate::Error`] values with
//! `code = limit_exceeded`, `kind` and `limit` set to the limit's name,
//! and `limit_value` set to the configured value. The names below are the
//! same names used in the capability manifest's `limits` object and in
//! the conformance hazard vectors (`moxml/conformance#5`).

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::error::{Error, Result};

/// Maximum input size in bytes accepted by a single parse/validate call.
pub const MAX_INPUT_BYTES: usize = 64 * 1024 * 1024;
/// Maximum nesting depth walked by JSON-LD expansion and shape validation.
pub const MAX_DEPTH: usize = 128;
/// Maximum number of quads produced by one parse call.
pub const MAX_QUADS: usize = 5_000_000;
/// Maximum number of JSON-LD nodes visited by expansion.
pub const MAX_NODES: usize = 10_000_000;
/// Maximum JSON-LD remote-context chaining depth.
pub const MAX_CONTEXT_DEPTH: usize = 16;
/// Maximum SHACL/ShEx recursive shape evaluation depth.
pub const MAX_RECURSION: usize = 64;
/// Maximum validation results retained in a report.
pub const MAX_VALIDATION_RESULTS: usize = 10_000;
/// Wall-clock budget in milliseconds (`0` = unlimited).
pub const MAX_TIME_MS: u64 = 0;

/// Configurable hazard limits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    /// Maximum input size in bytes (`0` = unlimited).
    pub max_input_bytes: usize,
    /// Maximum nesting/reference depth (`0` = unlimited).
    pub max_depth: usize,
    /// Maximum quads produced by a parse (`0` = unlimited).
    pub max_quads: usize,
    /// Maximum JSON-LD nodes visited (`0` = unlimited).
    pub max_nodes: usize,
    /// Wall-clock budget in milliseconds (`0` = unlimited).
    pub max_time_ms: u64,
    /// Maximum SHACL/ShEx recursion depth (`0` = unlimited).
    pub max_recursion: usize,
    /// Maximum JSON-LD remote-context chaining depth (`0` = unlimited).
    pub max_context_depth: usize,
    /// Maximum results retained by a SHACL/ShEx validation (`0` = unlimited).
    pub max_validation_results: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_input_bytes: MAX_INPUT_BYTES,
            max_depth: MAX_DEPTH,
            max_quads: MAX_QUADS,
            max_nodes: MAX_NODES,
            max_time_ms: MAX_TIME_MS,
            max_recursion: MAX_RECURSION,
            max_context_depth: MAX_CONTEXT_DEPTH,
            max_validation_results: MAX_VALIDATION_RESULTS,
        }
    }
}

impl Limits {
    /// The default limits.
    pub fn new() -> Self {
        Self::default()
    }

    /// Refuses an input larger than `max_input_bytes`.
    pub fn check_input_len(&self, len: usize, format: Option<&str>) -> Result<()> {
        if self.max_input_bytes != 0 && len > self.max_input_bytes {
            let mut error = Error::limit(
                "max_input_bytes",
                self.max_input_bytes,
                format!(
                    "input of {len} bytes exceeds max_input_bytes ({})",
                    self.max_input_bytes
                ),
            );
            error.format = format.map(str::to_string);
            return Err(error);
        }
        Ok(())
    }

    /// Refuses a quad count past `max_quads`.
    pub fn check_quad_count(&self, count: usize, format: Option<&str>) -> Result<()> {
        if self.max_quads != 0 && count > self.max_quads {
            let mut error = Error::limit(
                "max_quads",
                self.max_quads,
                format!("quad count {count} exceeds max_quads ({})", self.max_quads),
            );
            error.format = format.map(str::to_string);
            return Err(error);
        }
        Ok(())
    }

    /// Refuses a depth past `max_depth`.
    pub fn check_depth(&self, depth: usize, format: Option<&str>) -> Result<()> {
        if self.max_depth != 0 && depth > self.max_depth {
            let mut error = Error::limit(
                "max_depth",
                self.max_depth,
                format!(
                    "nesting depth {depth} exceeds max_depth ({})",
                    self.max_depth
                ),
            );
            error.format = format.map(str::to_string);
            return Err(error);
        }
        Ok(())
    }

    /// Refuses a node count past `max_nodes`.
    pub fn check_node_count(&self, count: usize, format: Option<&str>) -> Result<()> {
        if self.max_nodes != 0 && count > self.max_nodes {
            let mut error = Error::limit(
                "max_nodes",
                self.max_nodes,
                format!("node count {count} exceeds max_nodes ({})", self.max_nodes),
            );
            error.format = format.map(str::to_string);
            return Err(error);
        }
        Ok(())
    }

    /// Refuses a recursion depth past `max_recursion`.
    pub fn check_recursion(&self, depth: usize) -> Result<()> {
        if self.max_recursion != 0 && depth > self.max_recursion {
            return Err(Error::limit(
                "max_recursion",
                self.max_recursion,
                format!(
                    "recursion depth {depth} exceeds max_recursion ({})",
                    self.max_recursion
                ),
            ));
        }
        Ok(())
    }

    /// Refuses a validation result count past `max_validation_results`.
    pub fn check_validation_results(&self, count: usize) -> Result<()> {
        if self.max_validation_results != 0 && count > self.max_validation_results {
            return Err(Error::limit(
                "max_validation_results",
                self.max_validation_results,
                format!(
                    "validation result count {count} exceeds max_validation_results ({})",
                    self.max_validation_results
                ),
            ));
        }
        Ok(())
    }

    /// The default limits as a JSON object.
    pub fn to_json_value(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or_else(|_| json!({}))
    }

    /// The default limits as a JSON string.
    pub fn to_json_string(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".to_string())
    }
}

/// The default limits as a static JSON string (names match the manifest's
/// `limits` names, with `_default` suffixes for the manifest aliases).
pub fn default_limits_json() -> String {
    Limits::default().to_json_string()
}

/// A wall-clock deadline derived from [`Limits::max_time_ms`].
///
/// On `wasm32-unknown-unknown` the standard library has no clock
/// (`Instant::now` panics), so the deadline is a no-op there; native and
/// WASI targets enforce the wall-clock budget.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
#[derive(Debug, Clone)]
pub struct Deadline {
    start: Instant,
    max_time_ms: u64,
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
impl Deadline {
    /// Starts a deadline from `limits`.
    pub fn new(limits: &Limits) -> Self {
        Self {
            start: Instant::now(),
            max_time_ms: limits.max_time_ms,
        }
    }

    /// Whether the deadline is unlimited.
    pub fn is_unlimited(&self) -> bool {
        self.max_time_ms == 0
    }

    /// Elapsed time since the deadline was created.
    pub fn elapsed(&self) -> Duration {
        self.start.elapsed()
    }

    /// Refuses once the elapsed time exceeds `max_time_ms`.
    pub fn check(&self) -> Result<()> {
        if self.max_time_ms == 0 {
            return Ok(());
        }
        let elapsed_ms = self.start.elapsed().as_millis() as u64;
        if elapsed_ms > self.max_time_ms {
            let mut error = Error::limit(
                "max_time_ms",
                self.max_time_ms as usize,
                format!("wall-clock budget of {} ms exceeded", self.max_time_ms),
            );
            error.limit_value = Some(self.max_time_ms);
            return Err(error);
        }
        Ok(())
    }
}

/// A wall-clock deadline (no-op on `wasm32-unknown-unknown`).
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
#[derive(Debug, Clone)]
pub struct Deadline {
    max_time_ms: u64,
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
impl Deadline {
    /// Starts a deadline from `limits`.
    pub fn new(limits: &Limits) -> Self {
        Self {
            max_time_ms: limits.max_time_ms,
        }
    }

    /// Whether the deadline is unlimited.
    pub fn is_unlimited(&self) -> bool {
        self.max_time_ms == 0
    }

    /// Elapsed time (always zero on `wasm32-unknown-unknown`).
    pub fn elapsed(&self) -> std::time::Duration {
        std::time::Duration::ZERO
    }

    /// No-op: `wasm32-unknown-unknown` has no wall clock; other limits
    /// (input bytes, quads, depth, nodes) still apply.
    pub fn check(&self) -> Result<()> {
        Ok(())
    }
}
