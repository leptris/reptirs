//! The engine capability manifest (schema `moxml.engine-manifest/1`).
//!
//! The manifest file is `data/engine-manifest.json`; it is embedded in the
//! crate, exposed through [`manifest_json`] (and through the C ABI
//! `reptirs_manifest_json` and the wasm `manifest_json` export), and
//! validated by [`EngineManifest::parse`] with the same contract the
//! moxml-rs engine registry enforces.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

/// The capability-manifest schema identifier.
pub const MANIFEST_SCHEMA: &str = "moxml.engine-manifest/1";
/// The engine SPI generation this engine implements.
pub const SPI_VERSION: u32 = 1;
/// The C ABI generation this engine targets (`include/reptirs.h`).
pub const ABI_VERSION: u32 = 1;
/// The engine name.
pub const ENGINE_NAME: &str = "reptirs";
/// The conformance corpus pin the manifest declares.
pub const CORPUS_TAG: &str =
    "w3c-rdf-tests-d50a268+jsonld-api-fd4f7eb+data-shapes-4a16a16+shexTest-1d01117+moxml-conformance-0.1.0";

/// The embedded manifest JSON.
pub const MANIFEST_JSON: &str = include_str!("../data/engine-manifest.json");

/// One format face with its specification version and feature names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormatCapability {
    /// Format key (`rdf`, `jsonld`, `shacl`, `shex`).
    pub format: String,
    /// Specification name.
    pub spec: String,
    /// Specification version.
    pub spec_version: String,
    /// Feature names.
    #[serde(default)]
    pub features: Vec<String>,
}

/// An engine capability manifest (schema [`MANIFEST_SCHEMA`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineManifest {
    /// Schema identifier; must equal [`MANIFEST_SCHEMA`].
    pub schema: String,
    /// Engine name; must equal [`ENGINE_NAME`].
    pub name: String,
    /// Implementation language (`rust`).
    pub implementation: String,
    /// Engine SPI generation; must equal [`SPI_VERSION`].
    pub spi_version: u32,
    /// C ABI generation.
    pub abi_version: u32,
    /// Minimum engine version the binding was verified against.
    pub engine_version_min: String,
    /// Rust binding crate name.
    #[serde(default)]
    pub crate_name: Option<String>,
    /// Format faces.
    pub formats: Vec<FormatCapability>,
    /// Engine-wide features.
    #[serde(default)]
    pub features: Vec<String>,
    /// Declared limits.
    #[serde(default)]
    pub limits: BTreeMap<String, u64>,
    /// Conformance-corpus tag pinned by this release.
    #[serde(default)]
    pub corpus_tag: Option<String>,
    /// Optional build metadata.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build: Option<BTreeMap<String, String>>,
}

fn valid_manifest_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn valid_format_key(format: &str) -> bool {
    !format.is_empty()
        && format
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

impl EngineManifest {
    /// Parses and validates a manifest from JSON.
    pub fn parse(json: &str) -> Result<Self> {
        let manifest: Self = serde_json::from_str(json)
            .map_err(|error| Error::invalid_argument(format!("invalid manifest JSON: {error}")))?;
        manifest.validate()?;
        Ok(manifest)
    }

    /// Validates the manifest against the `moxml.engine-manifest/1` contract.
    pub fn validate(&self) -> Result<()> {
        if self.schema != MANIFEST_SCHEMA {
            return Err(Error::invalid_argument(format!(
                "unsupported manifest schema {:?} (expected {:?})",
                self.schema, MANIFEST_SCHEMA
            )));
        }
        if self.spi_version != SPI_VERSION {
            return Err(Error::invalid_argument(format!(
                "manifest declares engine SPI {}, this registry speaks SPI {SPI_VERSION}",
                self.spi_version
            )));
        }
        if !valid_manifest_name(&self.name) {
            return Err(Error::invalid_argument(format!(
                "invalid engine name {:?}",
                self.name
            )));
        }
        if self.implementation != "rust" {
            return Err(Error::invalid_argument(format!(
                "implementation must be \"rust\" for reptirs, found {:?}",
                self.implementation
            )));
        }
        if self.formats.is_empty() {
            return Err(Error::invalid_argument("manifest declares no format faces"));
        }
        let mut seen = std::collections::BTreeSet::new();
        for capability in &self.formats {
            if !valid_format_key(&capability.format) {
                return Err(Error::invalid_argument(format!(
                    "invalid format key {:?}",
                    capability.format
                )));
            }
            if !seen.insert(capability.format.as_str()) {
                return Err(Error::invalid_argument(format!(
                    "format {:?} is declared more than once",
                    capability.format
                )));
            }
        }
        if self.abi_version != ABI_VERSION {
            return Err(Error::invalid_argument(format!(
                "manifest declares ABI {}, this crate implements ABI {ABI_VERSION}",
                self.abi_version
            )));
        }
        Ok(())
    }

    /// Whether the manifest declares the format face.
    pub fn supports(&self, format: &str) -> bool {
        self.formats
            .iter()
            .any(|capability| capability.format == format)
    }

    /// The capability for `format`.
    pub fn capability(&self, format: &str) -> Option<&FormatCapability> {
        self.formats
            .iter()
            .find(|capability| capability.format == format)
    }

    /// Whether `feature` is declared for `format` (or engine-wide).
    pub fn supports_feature(&self, format: &str, feature: &str) -> bool {
        let Some(capability) = self.capability(format) else {
            return false;
        };
        capability.features.iter().any(|f| f == feature)
            || self.features.iter().any(|f| f == feature)
    }
}

/// The embedded manifest JSON.
pub fn manifest_json() -> &'static str {
    MANIFEST_JSON
}

/// The parsed and validated embedded manifest.
pub fn manifest() -> &'static EngineManifest {
    static SLOT: OnceLock<EngineManifest> = OnceLock::new();
    SLOT.get_or_init(|| {
        EngineManifest::parse(MANIFEST_JSON).expect("embedded engine manifest is valid")
    })
}

/// The manifest as a JSON value.
pub fn manifest_value() -> serde_json::Value {
    serde_json::to_value(manifest()).unwrap_or_else(|_| serde_json::json!({}))
}
