//! Parsers for `models.dev` and `litellm` JSON catalogues.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use crate::Error;
use crate::decimal::scale_json_number;
use crate::normalize::{normalize_vendor, strip_litellm_vendor_prefix};

pub(crate) const SRC_MODELS_DEV: &str = "models.dev";
pub(crate) const SRC_LITELLM: &str = "litellm";

#[derive(Debug, Clone)]
pub(crate) struct ParsedEntry {
    pub(crate) catalogue: &'static str,
    pub(crate) vendor: String,
    pub(crate) model: String,
    pub(crate) raw_vendor: String,
    pub(crate) raw_model: String,
    pub(crate) context_window: Option<u64>,
    pub(crate) max_output: Option<u64>,
    pub(crate) modalities_in: Vec<String>,
    pub(crate) modalities_out: Vec<String>,
    pub(crate) price_input: Option<String>,
    pub(crate) price_output: Option<String>,
    pub(crate) price_cache_read: Option<String>,
    pub(crate) price_cache_write: Option<String>,
    pub(crate) unit_prices: BTreeMap<String, String>,
    pub(crate) tool_calls: Option<bool>,
    pub(crate) canonical: Option<String>,
    pub(crate) withdrawn: bool,
    pub(crate) page: Option<String>,
}

pub(crate) struct ModelsDevParsed {
    pub(crate) entries: Vec<ParsedEntry>,
    pub(crate) skipped_malformed: usize,
}

pub(crate) struct LitellmParsed {
    pub(crate) entries: Vec<ParsedEntry>,
    pub(crate) skipped_malformed: usize,
    pub(crate) skipped_metadata: usize,
}

pub(crate) fn parse_models_dev(input: &str) -> Result<ModelsDevParsed, Error> {
    let root: Value = serde_json::from_str(input).map_err(|source| Error::Parse {
        catalogue: SRC_MODELS_DEV,
        source,
    })?;

    let vendors = root.as_object().ok_or(Error::InvalidRoot {
        catalogue: SRC_MODELS_DEV,
    })?;

    let mut entries = Vec::new();
    let mut skipped_malformed = 0usize;

    for (vendor_key, vendor_val) in vendors {
        let trimmed_vendor = vendor_key.trim();
        if trimmed_vendor.is_empty() {
            skipped_malformed += 1;
            continue;
        }
        let Some(vendor_obj) = vendor_val.as_object() else {
            skipped_malformed += 1;
            continue;
        };
        let Some(models_val) = vendor_obj.get("models") else {
            skipped_malformed += 1;
            continue;
        };
        let Some(models_obj) = models_val.as_object() else {
            skipped_malformed += 1;
            continue;
        };

        let canonical_vendor = normalize_vendor(trimmed_vendor);
        let page = vendor_obj.get("doc").and_then(Value::as_str);

        for (model_key, model_val) in models_obj {
            match parse_models_dev_entry(trimmed_vendor, &canonical_vendor, model_key, model_val) {
                Some(mut entry) => {
                    entry.page = page.map(String::from);
                    entries.push(entry);
                }
                None => skipped_malformed += 1,
            }
        }
    }

    Ok(ModelsDevParsed {
        entries,
        skipped_malformed,
    })
}

fn parse_models_dev_entry(
    raw_vendor: &str,
    canonical_vendor: &str,
    model_key: &str,
    model_val: &Value,
) -> Option<ParsedEntry> {
    let obj = model_val.as_object()?;

    let model_id = match obj.get("id") {
        None | Some(Value::Null) => model_key.trim(),
        Some(Value::String(s)) => s.trim(),
        Some(_) => return None,
    };
    if model_id.is_empty() {
        return None;
    }

    let (context_window, max_output) = match obj.get("limit") {
        None | Some(Value::Null) => (None, None),
        Some(Value::Object(lim)) => {
            let ctx = parse_opt_u64(lim.get("context"))?;
            let out = parse_opt_u64(lim.get("output"))?;
            (ctx, out)
        }
        Some(_) => return None,
    };

    let (modalities_in, modalities_out) = match obj.get("modalities") {
        None | Some(Value::Null) => (Vec::new(), Vec::new()),
        Some(Value::Object(m)) => {
            let m_in = parse_opt_string_vec(m.get("input"))?;
            let m_out = parse_opt_string_vec(m.get("output"))?;
            (m_in, m_out)
        }
        Some(_) => return None,
    };

    let (price_input, price_output, price_cache_read, price_cache_write) = match obj.get("cost") {
        None | Some(Value::Null) => (None, None, None, None),
        Some(Value::Object(cost)) => (
            parse_opt_price(cost.get("input"), 0)?,
            parse_opt_price(cost.get("output"), 0)?,
            parse_opt_price(cost.get("cache_read"), 0)?,
            parse_opt_price(cost.get("cache_write"), 0)?,
        ),
        Some(_) => return None,
    };

    let tool_calls = parse_opt_bool(obj.get("tool_call"))?;
    let canonical = match obj.get("canonical_model_id") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.trim().to_string()).filter(|s| !s.is_empty()),
        Some(_) => return None,
    };

    Some(ParsedEntry {
        catalogue: SRC_MODELS_DEV,
        vendor: canonical_vendor.to_string(),
        model: model_id.to_string(),
        raw_vendor: raw_vendor.to_string(),
        raw_model: model_key.to_string(),
        context_window,
        max_output,
        modalities_in,
        modalities_out,
        price_input,
        price_output,
        price_cache_read,
        price_cache_write,
        unit_prices: BTreeMap::new(),
        tool_calls,
        canonical,
        withdrawn: obj.get("status").and_then(Value::as_str) == Some("deprecated"),
        page: None,
    })
}

/// `fetched_at` tells which announced withdrawals have come true.
pub(crate) fn parse_litellm(input: &str, fetched_at: &str) -> Result<LitellmParsed, Error> {
    let root: Value = serde_json::from_str(input).map_err(|source| Error::Parse {
        catalogue: SRC_LITELLM,
        source,
    })?;

    let entries_map = root.as_object().ok_or(Error::InvalidRoot {
        catalogue: SRC_LITELLM,
    })?;

    let mut entries = Vec::new();
    let mut skipped_malformed = 0usize;
    let mut skipped_metadata = 0usize;

    for (entry_key, entry_val) in entries_map {
        if entry_key == "sample_spec" || entry_key == "fallback_generalizations" {
            skipped_metadata += 1;
            continue;
        }

        let Some(obj) = entry_val.as_object() else {
            skipped_malformed += 1;
            continue;
        };

        // Pure alias pointer entries in LiteLLM carry only `alias_of` and no provider.
        if obj.contains_key("alias_of") && !obj.contains_key("litellm_provider") {
            skipped_metadata += 1;
            continue;
        }

        match parse_litellm_entry(entry_key, obj) {
            Some(mut entry) => {
                let last_day = obj.get("deprecation_date").and_then(Value::as_str);
                entry.withdrawn = last_day.is_some_and(|day| is_past(day, fetched_at));
                entries.push(entry);
            }
            None => skipped_malformed += 1,
        }
    }

    Ok(LitellmParsed {
        entries,
        skipped_malformed,
        skipped_metadata,
    })
}

fn parse_litellm_entry(entry_key: &str, obj: &Map<String, Value>) -> Option<ParsedEntry> {
    let raw_provider = match obj.get("litellm_provider") {
        Some(Value::String(s)) if !s.trim().is_empty() => s.trim(),
        _ => return None,
    };

    let canonical_vendor = normalize_vendor(raw_provider);
    let model_id = strip_litellm_vendor_prefix(entry_key, raw_provider, &canonical_vendor);
    if model_id.is_empty() {
        return None;
    }

    let context_window = parse_opt_u64(obj.get("max_input_tokens"))?;
    let max_output = match parse_opt_u64(obj.get("max_output_tokens"))? {
        Some(v) => Some(v),
        None => parse_opt_u64(obj.get("max_tokens"))?,
    };

    let price_input = parse_opt_price(obj.get("input_cost_per_token"), 6)?;
    let price_output = parse_opt_price(obj.get("output_cost_per_token"), 6)?;
    let price_cache_read = parse_opt_price(obj.get("cache_read_input_token_cost"), 6)?;
    let price_cache_write = parse_opt_price(obj.get("cache_creation_input_token_cost"), 6)?;

    let tool_calls = match parse_opt_bool(obj.get("supports_function_calling"))? {
        Some(v) => Some(v),
        None => parse_opt_bool(obj.get("supports_tool_choice"))?,
    };

    let explicit_in = parse_opt_string_vec(obj.get("supported_modalities"))?;
    let explicit_out = parse_opt_string_vec(obj.get("supported_output_modalities"))?;

    let (modalities_in, modalities_out) = infer_litellm_modalities(obj, explicit_in, explicit_out)?;

    Some(ParsedEntry {
        catalogue: SRC_LITELLM,
        vendor: canonical_vendor,
        model: model_id,
        raw_vendor: raw_provider.to_string(),
        raw_model: entry_key.to_string(),
        context_window,
        max_output,
        modalities_in,
        modalities_out,
        price_input,
        price_output,
        price_cache_read,
        price_cache_write,
        unit_prices: unit_prices(obj),
        tool_calls,
        canonical: None,
        withdrawn: false,
        page: None,
    })
}

/// Whether the day `YYYY-MM-DD` has come at `now`, which begins with one. Anything else that
/// stands in the place of a day says nothing.
fn is_past(day: &str, now: &str) -> bool {
    let is_day = |s: &str| {
        s.len() == 10
            && s.bytes().enumerate().all(|(i, b)| match i {
                4 | 7 => b == b'-',
                _ => b.is_ascii_digit(),
            })
    };
    now.get(..10)
        .is_some_and(|today| is_day(today) && is_day(day) && day <= today)
}

/// What costs something other than by the token of text, such as `output_cost_per_image`. A field
/// that holds no plain number (a table by size, a note) is left out, and the entry stays: its
/// other prices are still right.
fn unit_prices(obj: &Map<String, Value>) -> BTreeMap<String, String> {
    obj.iter()
        .filter(|(field, _)| field.contains("_cost_per_") && !field.contains("_per_token"))
        .filter_map(|(field, value)| match value {
            Value::Number(n) => Some((field.clone(), scale_json_number(n, 0)?)),
            _ => None,
        })
        .collect()
}

fn infer_litellm_modalities(
    obj: &Map<String, Value>,
    explicit_in: Vec<String>,
    explicit_out: Vec<String>,
) -> Option<(Vec<String>, Vec<String>)> {
    let mode = match obj.get("mode") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.trim().to_ascii_lowercase()),
        Some(_) => return None,
    };

    let modalities_in = if !explicit_in.is_empty() {
        explicit_in
    } else {
        let mut inferred = Vec::new();
        match mode.as_deref() {
            Some(
                "chat" | "completion" | "responses" | "embedding" | "rerank" | "moderation"
                | "search" | "image_generation" | "video_generation" | "audio_speech" | "realtime",
            ) => inferred.push("text".to_string()),
            Some("audio_transcription") => inferred.push("audio".to_string()),
            Some("image_edit") => {
                inferred.push("image".to_string());
                inferred.push("text".to_string());
            }
            Some("ocr") => inferred.push("image".to_string()),
            _ => {}
        }

        if parse_opt_bool(obj.get("supports_vision"))? == Some(true) {
            inferred.push("image".to_string());
        }
        if parse_opt_bool(obj.get("supports_audio_input"))? == Some(true) {
            inferred.push("audio".to_string());
        }
        if parse_opt_bool(obj.get("supports_video_input"))? == Some(true) {
            inferred.push("video".to_string());
        }
        if parse_opt_bool(obj.get("supports_pdf_input"))? == Some(true) {
            inferred.push("pdf".to_string());
        }
        normalize_string_vec(inferred)
    };

    let modalities_out = if !explicit_out.is_empty() {
        explicit_out
    } else {
        let mut inferred = Vec::new();
        match mode.as_deref() {
            Some("chat" | "completion" | "responses" | "audio_transcription" | "ocr") => {
                inferred.push("text".to_string());
            }
            Some("image_generation" | "image_edit") => {
                inferred.push("image".to_string());
            }
            Some("video_generation") => {
                inferred.push("video".to_string());
            }
            Some("audio_speech") => {
                inferred.push("audio".to_string());
            }
            Some("embedding") => {
                inferred.push("embedding".to_string());
            }
            _ => {}
        }

        if parse_opt_bool(obj.get("supports_audio_output"))? == Some(true) {
            inferred.push("audio".to_string());
        }
        normalize_string_vec(inferred)
    };

    Some((modalities_in, modalities_out))
}

fn parse_opt_u64(val: Option<&Value>) -> Option<Option<u64>> {
    match val {
        None | Some(Value::Null) => Some(None),
        Some(Value::Number(n)) => n.as_u64().map(Some),
        Some(_) => None,
    }
}

fn parse_opt_bool(val: Option<&Value>) -> Option<Option<bool>> {
    match val {
        None | Some(Value::Null) => Some(None),
        Some(Value::Bool(b)) => Some(Some(*b)),
        Some(_) => None,
    }
}

fn parse_opt_price(val: Option<&Value>, scale_pow10: i32) -> Option<Option<String>> {
    match val {
        None | Some(Value::Null) => Some(None),
        Some(Value::Number(n)) => scale_json_number(n, scale_pow10).map(Some),
        Some(_) => None,
    }
}

fn parse_opt_string_vec(val: Option<&Value>) -> Option<Vec<String>> {
    match val {
        None | Some(Value::Null) => Some(Vec::new()),
        Some(Value::Array(arr)) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                let s = item.as_str()?;
                let trimmed = s.trim();
                if !trimmed.is_empty() {
                    out.push(trimmed.to_ascii_lowercase());
                }
            }
            Some(normalize_string_vec(out))
        }
        Some(_) => None,
    }
}

fn normalize_string_vec(mut items: Vec<String>) -> Vec<String> {
    items.sort();
    items.dedup();
    items
}
