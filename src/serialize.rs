//! Serialization of [`RdfDataset`] values to the supported RDF syntaxes.

use std::collections::BTreeMap;

use oxjsonld::JsonLdSerializer;
use oxrdf::{GraphNameRef, QuadRef, TripleRef};
use oxrdfxml::RdfXmlSerializer;
use oxttl::nquads::NQuadsSerializer;
use oxttl::ntriples::NTriplesSerializer;
use oxttl::trig::TriGSerializer;
use oxttl::turtle::TurtleSerializer;
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::format::Format;
use crate::model::RdfDataset;

/// Options controlling serialization.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SerializeOptions {
    /// Prefixes to declare (Turtle, TriG, RDF/XML, JSON-LD). `None` uses
    /// the dataset's own prefix map.
    pub prefixes: Option<BTreeMap<String, String>>,
    /// Base IRI for the serializer (Turtle, TriG, RDF/XML, JSON-LD).
    pub base_iri: Option<String>,
}

impl SerializeOptions {
    /// Default options.
    pub fn new() -> Self {
        Self::default()
    }
}

fn effective_prefixes<'a>(
    dataset: &'a RdfDataset,
    options: &'a SerializeOptions,
) -> Vec<(String, String)> {
    match &options.prefixes {
        Some(prefixes) => prefixes
            .iter()
            .map(|(prefix, iri)| (prefix.clone(), iri.clone()))
            .collect(),
        None => dataset
            .prefixes()
            .iter()
            .map(|(prefix, iri)| (prefix.to_string(), iri.to_string()))
            .collect(),
    }
}

fn reject_named_graphs(dataset: &RdfDataset, format: Format) -> Result<()> {
    if dataset
        .iter()
        .any(|quad| !matches!(quad.graph_name, GraphNameRef::DefaultGraph))
    {
        return Err(Error::unsupported(
            "named_graphs_not_supported",
            format!(
                "{} cannot represent named graphs; serialize as n-quads, trig or json-ld instead",
                format.as_str()
            ),
        )
        .with_format(format.as_str()));
    }
    Ok(())
}

fn io_error(format: Format, error: impl std::fmt::Display) -> Error {
    Error::new(
        crate::error::ErrorCode::Io,
        "serialize_io",
        error.to_string(),
    )
    .with_format(format.as_str())
}

fn add_prefix<T>(builder: Result<T>, prefix: &str, iri: &str, format: Format) -> Result<T>
where
    T: PrefixBuilder,
{
    builder.and_then(|value| {
        value.add_prefix(prefix, iri).map_err(|error| {
            Error::invalid_argument(format!("invalid prefix {prefix:?} -> {iri:?}: {error}"))
                .with_format(format.as_str())
        })
    })
}

trait PrefixBuilder {
    fn add_prefix(self, prefix: &str, iri: &str) -> std::result::Result<Self, oxrdf::IriParseError>
    where
        Self: Sized;
}

impl PrefixBuilder for TurtleSerializer {
    fn add_prefix(
        self,
        prefix: &str,
        iri: &str,
    ) -> std::result::Result<Self, oxrdf::IriParseError> {
        self.with_prefix(prefix.to_string(), iri.to_string())
    }
}

impl PrefixBuilder for TriGSerializer {
    fn add_prefix(
        self,
        prefix: &str,
        iri: &str,
    ) -> std::result::Result<Self, oxrdf::IriParseError> {
        self.with_prefix(prefix.to_string(), iri.to_string())
    }
}

impl PrefixBuilder for RdfXmlSerializer {
    fn add_prefix(
        self,
        prefix: &str,
        iri: &str,
    ) -> std::result::Result<Self, oxrdf::IriParseError> {
        self.with_prefix(prefix.to_string(), iri.to_string())
    }
}

impl PrefixBuilder for JsonLdSerializer {
    fn add_prefix(
        self,
        prefix: &str,
        iri: &str,
    ) -> std::result::Result<Self, oxrdf::IriParseError> {
        self.with_prefix(prefix.to_string(), iri.to_string())
    }
}

/// Serializes `dataset` as `format`.
pub fn serialize(
    dataset: &RdfDataset,
    format: Format,
    options: &SerializeOptions,
) -> Result<Vec<u8>> {
    let prefixes = effective_prefixes(dataset, options);
    match format {
        Format::NQuads => {
            let mut serializer = NQuadsSerializer::new().for_writer(Vec::new());
            for quad in dataset.iter() {
                serializer
                    .serialize_quad(quad)
                    .map_err(|error| io_error(format, error))?;
            }
            Ok(serializer.finish())
        }
        Format::NTriples => {
            reject_named_graphs(dataset, format)?;
            let mut serializer = NTriplesSerializer::new().for_writer(Vec::new());
            for quad in dataset.iter() {
                serializer
                    .serialize_triple(triple_of(quad))
                    .map_err(|error| io_error(format, error))?;
            }
            Ok(serializer.finish())
        }
        Format::Turtle => {
            reject_named_graphs(dataset, format)?;
            let mut builder: Result<TurtleSerializer> = Ok(TurtleSerializer::new());
            for (prefix, iri) in &prefixes {
                builder = add_prefix(builder, prefix, iri, format);
            }
            let mut builder = builder?;
            if let Some(base) = &options.base_iri {
                builder = builder.with_base_iri(base.clone()).map_err(|error| {
                    Error::invalid_argument(format!("invalid base IRI {base:?}: {error}"))
                        .with_format(format.as_str())
                })?;
            }
            let mut serializer = builder.for_writer(Vec::new());
            for quad in dataset.iter() {
                serializer
                    .serialize_triple(triple_of(quad))
                    .map_err(|error| io_error(format, error))?;
            }
            serializer.finish().map_err(|error| io_error(format, error))
        }
        Format::TriG => {
            let mut builder: Result<TriGSerializer> = Ok(TriGSerializer::new());
            for (prefix, iri) in &prefixes {
                builder = add_prefix(builder, prefix, iri, format);
            }
            let mut builder = builder?;
            if let Some(base) = &options.base_iri {
                builder = builder.with_base_iri(base.clone()).map_err(|error| {
                    Error::invalid_argument(format!("invalid base IRI {base:?}: {error}"))
                        .with_format(format.as_str())
                })?;
            }
            let mut serializer = builder.for_writer(Vec::new());
            for quad in dataset.iter() {
                serializer
                    .serialize_quad(quad)
                    .map_err(|error| io_error(format, error))?;
            }
            serializer.finish().map_err(|error| io_error(format, error))
        }
        Format::RdfXml => {
            reject_named_graphs(dataset, format)?;
            let mut builder: Result<RdfXmlSerializer> = Ok(RdfXmlSerializer::new());
            for (prefix, iri) in &prefixes {
                builder = add_prefix(builder, prefix, iri, format);
            }
            let mut builder = builder?;
            if let Some(base) = &options.base_iri {
                builder = builder.with_base_iri(base.clone()).map_err(|error| {
                    Error::invalid_argument(format!("invalid base IRI {base:?}: {error}"))
                        .with_format(format.as_str())
                })?;
            }
            let mut serializer = builder.for_writer(Vec::new());
            for quad in dataset.iter() {
                serializer
                    .serialize_triple(triple_of(quad))
                    .map_err(|error| {
                        Error::unsupported(
                            "rdfxml_serialize",
                            format!("RDF/XML cannot serialize this triple: {error}"),
                        )
                        .with_format(format.as_str())
                    })?;
            }
            serializer.finish().map_err(|error| io_error(format, error))
        }
        Format::JsonLd => {
            let mut builder: Result<JsonLdSerializer> = Ok(JsonLdSerializer::new());
            for (prefix, iri) in &prefixes {
                builder = add_prefix(builder, prefix, iri, format);
            }
            let mut builder = builder?;
            if let Some(base) = &options.base_iri {
                builder = builder.with_base_iri(base.clone()).map_err(|error| {
                    Error::invalid_argument(format!("invalid base IRI {base:?}: {error}"))
                        .with_format(format.as_str())
                })?;
            }
            let mut serializer = builder.for_writer(Vec::new());
            for quad in dataset.iter() {
                serializer
                    .serialize_quad(quad)
                    .map_err(|error| io_error(format, error))?;
            }
            serializer.finish().map_err(|error| io_error(format, error))
        }
    }
}

fn triple_of(quad: QuadRef<'_>) -> TripleRef<'_> {
    TripleRef::new(quad.subject, quad.predicate, quad.object)
}

/// Serializes `dataset` as `format` into a UTF-8 string.
///
/// Every supported output syntax is UTF-8 text.
pub fn serialize_str(
    dataset: &RdfDataset,
    format: Format,
    options: &SerializeOptions,
) -> Result<String> {
    let bytes = serialize(dataset, format, options)?;
    String::from_utf8(bytes).map_err(|error| {
        Error::internal(format!("serializer produced invalid UTF-8: {error}"))
            .with_format(format.as_str())
    })
}
