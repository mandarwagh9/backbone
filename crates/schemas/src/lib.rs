//! Document formats shared by every Backbone crate.
//!
//! The probe writes a [`Profile`], the catalog is a [`Catalog`], and the planner turns the two
//! into a [`Plan`]. Each document carries a `schema` string such as `backbone.profile/1`. The
//! number changes only when an old reader would misread a new document. Adding an optional field
//! does not change it, and readers ignore fields they do not know.

mod catalog;
mod plan;
mod profile;

pub use catalog::*;
pub use plan::*;
pub use profile::*;

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::fmt;

/// What a model can do for the user.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Ability {
    /// Text in, text out.
    Text,
    /// Images and text in, text out.
    Vision,
    /// Text in, image out.
    Image,
}

impl Ability {
    pub const ALL: [Ability; 3] = [Ability::Text, Ability::Vision, Ability::Image];
}

impl fmt::Display for Ability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Ability::Text => "text",
            Ability::Vision => "vision",
            Ability::Image => "image",
        })
    }
}

/// A top-level document with a version marker.
pub trait Document: Serialize + DeserializeOwned {
    const SCHEMA: &'static str;

    fn from_json(text: &str) -> Result<Self, DocumentError> {
        #[derive(Deserialize)]
        struct Marker {
            schema: String,
        }
        // Check the version first, so a newer document gives a clear message instead of a
        // confusing complaint about one of its fields.
        let marker: Marker = serde_json::from_str(text).map_err(DocumentError::Json)?;
        if marker.schema != Self::SCHEMA {
            return Err(DocumentError::WrongSchema { expected: Self::SCHEMA, found: marker.schema });
        }
        serde_json::from_str(text).map_err(DocumentError::Json)
    }

    fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("document types always serialize")
    }
}

#[derive(Debug)]
pub enum DocumentError {
    Json(serde_json::Error),
    WrongSchema { expected: &'static str, found: String },
}

impl fmt::Display for DocumentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DocumentError::Json(e) => write!(f, "not a valid document: {e}"),
            DocumentError::WrongSchema { expected, found } => {
                write!(f, "expected a {expected} document, found {found}")
            }
        }
    }
}

impl std::error::Error for DocumentError {}
