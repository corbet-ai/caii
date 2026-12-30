//! Model and price catalogue importer (`models.dev` + `litellm`).

mod decimal;
mod market;
mod merge;
mod normalize;
mod parse;

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use crate::market::{Model, Price, Seller, models, squeezed, tail};
pub use crate::normalize::normalize_family;

/// Provenance recorded per source catalogue on a [`ModelRow`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogueSource {
    pub raw_vendor: String,
    pub raw_model: String,
    pub fields: Vec<String>,
}

/// Normalized, merged model and pricing row produced by [`import`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelRow {
    pub vendor: String,
    pub model: String,
    pub family: String,
    pub context_window: Option<u64>,
    pub max_output: Option<u64>,
    pub modalities_in: Vec<String>,
    pub modalities_out: Vec<String>,
    pub price_input: Option<String>,
    pub price_output: Option<String>,
    pub price_cache_read: Option<String>,
    pub price_cache_write: Option<String>,
    /// Prices for something other than tokens of text, in US dollars, under LiteLLM's names for
    /// them, such as `output_cost_per_image`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub unit_prices: BTreeMap<String, String>,
    pub currency: String,
    pub tool_calls: Option<bool>,
    /// The name models.dev gives this model at every seller, `maker/model`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canonical: Option<String>,
    /// The seller no longer offers it to new customers, or not at all.
    #[serde(default)]
    pub withdrawn: bool,
    /// Where the seller describes its models.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
    pub sources: BTreeMap<String, CatalogueSource>,
    pub conflicts: BTreeMap<String, BTreeMap<String, Value>>,
    pub fetched_at: String,
}

/// Counts gathered while importing both catalogues.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportStats {
    pub models_dev_parsed: usize,
    pub models_dev_skipped: usize,
    pub litellm_parsed: usize,
    pub litellm_skipped: usize,
    pub litellm_metadata_skipped: usize,
    pub output_rows: usize,
    pub merged_rows: usize,
    pub conflict_rows: usize,
}

impl ImportStats {
    /// Total malformed entries skipped across both catalogues.
    pub fn total_skipped(&self) -> usize {
        self.models_dev_skipped + self.litellm_skipped
    }
}

/// Full output of [`import_with_report`]: merged rows plus skip/merge counts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportReport {
    pub rows: Vec<ModelRow>,
    pub stats: ImportStats,
}

/// Errors returned when top-level catalogue JSON cannot be decoded.
#[derive(Debug)]
pub enum Error {
    Parse {
        catalogue: &'static str,
        source: serde_json::Error,
    },
    InvalidRoot {
        catalogue: &'static str,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Parse { catalogue, source } => {
                write!(f, "failed to parse {catalogue} JSON: {source}")
            }
            Error::InvalidRoot { catalogue } => {
                write!(f, "{catalogue} JSON root must be an object")
            }
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Parse { source, .. } => Some(source),
            Error::InvalidRoot { .. } => None,
        }
    }
}

/// Imports and merges `models.dev` and `litellm` catalogue JSON strings.
///
/// Unknown fields are ignored, malformed entries are skipped, and `fetched_at`
/// is stored verbatim without reading the system clock.
pub fn import(models_dev: &str, litellm: &str, fetched_at: &str) -> Result<Vec<ModelRow>, Error> {
    Ok(import_with_report(models_dev, litellm, fetched_at)?.rows)
}

/// Imports and merges both catalogues, returning both rows and counts of
/// parsed, merged, conflicting, and skipped entries.
pub fn import_with_report(
    models_dev: &str,
    litellm: &str,
    fetched_at: &str,
) -> Result<ImportReport, Error> {
    let md = parse::parse_models_dev(models_dev)?;
    let lt = parse::parse_litellm(litellm, fetched_at)?;

    let models_dev_parsed = md.entries.len();
    let models_dev_skipped = md.skipped_malformed;
    let litellm_parsed = lt.entries.len();
    let litellm_skipped = lt.skipped_malformed;
    let litellm_metadata_skipped = lt.skipped_metadata;

    let merged = merge::merge_catalogues(md.entries, lt.entries, fetched_at);
    let output_rows = merged.rows.len();

    Ok(ImportReport {
        rows: merged.rows,
        stats: ImportStats {
            models_dev_parsed,
            models_dev_skipped,
            litellm_parsed,
            litellm_skipped,
            litellm_metadata_skipped,
            output_rows,
            merged_rows: merged.merged_rows,
            conflict_rows: merged.conflict_rows,
        },
    })
}
