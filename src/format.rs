//! RDF serialization formats served by reptirs.

use std::fmt;
use std::path::Path;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

/// The RDF syntaxes reptirs parses and serializes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Format {
    /// N-Quads (RDF 1.2 N-Quads, datasets).
    NQuads,
    /// N-Triples (RDF 1.2 N-Triples, default graph).
    NTriples,
    /// Turtle (RDF 1.2 Turtle, default graph).
    Turtle,
    /// TriG (RDF 1.2 TriG, datasets).
    TriG,
    /// RDF/XML (RDF 1.2 XML syntax).
    RdfXml,
    /// JSON-LD 1.1.
    JsonLd,
}

impl Format {
    /// Every format in declaration order.
    pub const ALL: [Format; 6] = [
        Format::NQuads,
        Format::NTriples,
        Format::Turtle,
        Format::TriG,
        Format::RdfXml,
        Format::JsonLd,
    ];

    /// The canonical format key (`n-quads`, `n-triples`, `turtle`, `trig`,
    /// `rdf-xml`, `json-ld`).
    pub fn as_str(self) -> &'static str {
        match self {
            Format::NQuads => "n-quads",
            Format::NTriples => "n-triples",
            Format::Turtle => "turtle",
            Format::TriG => "trig",
            Format::RdfXml => "rdf-xml",
            Format::JsonLd => "json-ld",
        }
    }

    /// The manifest format key this syntax belongs to: every non-JSON-LD
    /// RDF syntax is the `rdf` face; JSON-LD is the `jsonld` face.
    pub fn manifest_format(self) -> &'static str {
        match self {
            Format::JsonLd => "jsonld",
            _ => "rdf",
        }
    }

    /// The specification name.
    pub fn spec(self) -> &'static str {
        match self {
            Format::NQuads => "RDF 1.2 N-Quads",
            Format::NTriples => "RDF 1.2 N-Triples",
            Format::Turtle => "RDF 1.2 Turtle",
            Format::TriG => "RDF 1.2 TriG",
            Format::RdfXml => "RDF 1.2 XML Syntax",
            Format::JsonLd => "JSON-LD 1.1",
        }
    }

    /// The specification version (`1.2` for the RDF 1.2 syntaxes, `1.1`
    /// for JSON-LD; the RDF 1.1 syntaxes are accepted as subsets).
    pub fn spec_version(self) -> &'static str {
        match self {
            Format::JsonLd => "1.1",
            _ => "1.2",
        }
    }

    /// The IANA media type.
    pub fn media_type(self) -> &'static str {
        match self {
            Format::NQuads => "application/n-quads",
            Format::NTriples => "application/n-triples",
            Format::Turtle => "text/turtle",
            Format::TriG => "application/trig",
            Format::RdfXml => "application/rdf+xml",
            Format::JsonLd => "application/ld+json",
        }
    }

    /// The registered file extension (without a dot).
    pub fn extension(self) -> &'static str {
        match self {
            Format::NQuads => "nq",
            Format::NTriples => "nt",
            Format::Turtle => "ttl",
            Format::TriG => "trig",
            Format::RdfXml => "rdf",
            Format::JsonLd => "jsonld",
        }
    }

    /// Whether the syntax can carry named graphs (datasets).
    pub fn is_dataset_format(self) -> bool {
        matches!(self, Format::NQuads | Format::TriG | Format::JsonLd)
    }

    /// Whether the syntax can carry RDF 1.2 triple terms.
    pub fn supports_triple_terms(self) -> bool {
        matches!(
            self,
            Format::NQuads | Format::NTriples | Format::Turtle | Format::TriG | Format::RdfXml
        )
    }

    /// Parses a format name or alias (case-insensitive).
    ///
    /// Accepted aliases: `nquads`, `nq`, `ntriples`, `nt`, `ttl`, `rdf`,
    /// `xml`, `rdfxml`, `rdf/xml`, `jsonld`, `json-ld`, plus the media types.
    pub fn parse(name: &str) -> Option<Format> {
        let normalized = name.trim().to_ascii_lowercase();
        match normalized.as_str() {
            "n-quads" | "nquads" | "nq" | "application/n-quads" => Some(Format::NQuads),
            "n-triples" | "ntriples" | "nt" | "application/n-triples" => Some(Format::NTriples),
            "turtle" | "ttl" | "text/turtle" => Some(Format::Turtle),
            "trig" | "application/trig" => Some(Format::TriG),
            "rdf-xml" | "rdfxml" | "rdf/xml" | "rdf" | "xml" | "application/rdf+xml" => {
                Some(Format::RdfXml)
            }
            "json-ld" | "jsonld" | "application/ld+json" => Some(Format::JsonLd),
            _ => None,
        }
    }

    /// Parses a format from a file path extension.
    pub fn from_path(path: &Path) -> Option<Format> {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        match extension.as_str() {
            "nq" | "nquads" => Some(Format::NQuads),
            "nt" | "ntriples" => Some(Format::NTriples),
            "ttl" | "turtle" => Some(Format::Turtle),
            "trig" => Some(Format::TriG),
            "rdf" | "rdfxml" | "owl" | "xml" => Some(Format::RdfXml),
            "jsonld" | "json-ld" | "json" => Some(Format::JsonLd),
            _ => None,
        }
    }

    /// Parses a format from a media type (parameters like `; charset=utf-8`
    /// are ignored).
    pub fn from_media_type(media_type: &str) -> Option<Format> {
        let base = media_type.split(';').next().unwrap_or("").trim();
        Format::parse(base)
    }
}

impl fmt::Display for Format {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Format {
    type Err = Error;

    fn from_str(value: &str) -> Result<Self> {
        Format::parse(value)
            .ok_or_else(|| Error::unsupported_format(format!("unknown RDF format {value:?}")))
    }
}
