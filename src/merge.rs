//! Deterministic merging of parsed catalogue entries into `ModelRow`s.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::normalize::normalize_family;
use crate::parse::{ParsedEntry, SRC_LITELLM, SRC_MODELS_DEV};
use crate::{CatalogueSource, ModelRow};

/// Per field, what each source said.
type Conflicts = BTreeMap<String, BTreeMap<String, Value>>;

pub(crate) struct MergeOutput {
    pub(crate) rows: Vec<ModelRow>,
    pub(crate) merged_rows: usize,
    pub(crate) conflict_rows: usize,
}

pub(crate) fn merge_catalogues(
    models_dev_entries: Vec<ParsedEntry>,
    litellm_entries: Vec<ParsedEntry>,
    fetched_at: &str,
) -> MergeOutput {
    let md_map = deduplicate_catalogue(models_dev_entries);
    let lt_map = deduplicate_catalogue(litellm_entries);

    let mut all_keys: BTreeSet<(String, String)> = BTreeSet::new();
    all_keys.extend(md_map.keys().cloned());
    all_keys.extend(lt_map.keys().cloned());

    let mut rows = Vec::with_capacity(all_keys.len());
    let mut merged_rows = 0usize;
    let mut conflict_rows = 0usize;

    for key in all_keys {
        let row = match (md_map.get(&key), lt_map.get(&key)) {
            (Some(md), None) => single_row(&md.0, fetched_at),
            (None, Some(lt)) => single_row(&lt.0, fetched_at),
            (Some(md), Some(lt)) => {
                merged_rows += 1;
                merge_pair(&md.0, &lt.0, fetched_at)
            }
            (None, None) => continue,
        };
        let mut row = row;
        for (_, within) in [md_map.get(&key), lt_map.get(&key)].into_iter().flatten() {
            for (field, values) in within {
                let known = row.conflicts.entry(field.clone()).or_default();
                known.extend(values.clone());
            }
        }
        if !row.conflicts.is_empty() {
            conflict_rows += 1;
        }
        rows.push(row);
    }

    MergeOutput {
        rows,
        merged_rows,
        conflict_rows,
    }
}

/// Deduplicates entries within a single catalogue in deterministic order,
/// preferring exact vendor matches and filling missing fields from duplicates. Where a
/// duplicate says something else, both values are kept as a conflict.
fn deduplicate_catalogue(
    mut entries: Vec<ParsedEntry>,
) -> BTreeMap<(String, String), (ParsedEntry, Conflicts)> {
    entries.sort_by(|a, b| {
        let a_exact = a.raw_vendor.eq_ignore_ascii_case(&a.vendor);
        let b_exact = b.raw_vendor.eq_ignore_ascii_case(&b.vendor);
        a.vendor
            .cmp(&b.vendor)
            .then_with(|| a.model.cmp(&b.model))
            .then_with(|| b_exact.cmp(&a_exact))
            .then_with(|| a.raw_model.cmp(&b.raw_model))
    });

    let mut map: BTreeMap<(String, String), (ParsedEntry, Conflicts)> = BTreeMap::new();
    for entry in entries {
        let key = (entry.vendor.clone(), entry.model.clone());
        match map.get_mut(&key) {
            Some((kept, conflicts)) => {
                record_dropped(kept, &entry, conflicts);
                fill_missing(kept, &entry);
            }
            None => {
                map.insert(key, (entry, Conflicts::new()));
            }
        }
    }
    map
}

/// Note every field in which `other` differs from the entry kept in its place: the kept
/// value under the catalogue's name, the other under `catalogue:vendor/model`, as spelt there.
fn record_dropped(kept: &ParsedEntry, other: &ParsedEntry, conflicts: &mut Conflicts) {
    let ours = values(kept);
    let name = format!(
        "{}:{}/{}",
        other.catalogue, other.raw_vendor, other.raw_model
    );
    for (field, theirs) in values(other) {
        if let Some(our) = ours.get(field)
            && *our != theirs
        {
            let entry = conflicts.entry(field.to_string()).or_default();
            entry.insert(kept.catalogue.to_string(), our.clone());
            entry.insert(name.clone(), theirs);
        }
    }
}

/// The values an entry supplies, by field name.
fn values(entry: &ParsedEntry) -> BTreeMap<&'static str, Value> {
    let list = |v: &[String]| (!v.is_empty()).then(|| Value::from(v.to_vec()));
    let text = |v: &Option<String>| v.clone().map(Value::from);
    [
        ("context_window", entry.context_window.map(Value::from)),
        ("max_output", entry.max_output.map(Value::from)),
        ("modalities_in", list(&entry.modalities_in)),
        ("modalities_out", list(&entry.modalities_out)),
        ("price_input", text(&entry.price_input)),
        ("price_output", text(&entry.price_output)),
        ("price_cache_read", text(&entry.price_cache_read)),
        ("price_cache_write", text(&entry.price_cache_write)),
        ("tool_calls", entry.tool_calls.map(Value::from)),
    ]
    .into_iter()
    .filter_map(|(field, value)| Some((field, value?)))
    .collect()
}

fn fill_missing(target: &mut ParsedEntry, other: &ParsedEntry) {
    if target.context_window.is_none() {
        target.context_window = other.context_window;
    }
    if target.max_output.is_none() {
        target.max_output = other.max_output;
    }
    if target.modalities_in.is_empty() && !other.modalities_in.is_empty() {
        target.modalities_in = other.modalities_in.clone();
    }
    if target.modalities_out.is_empty() && !other.modalities_out.is_empty() {
        target.modalities_out = other.modalities_out.clone();
    }
    if target.price_input.is_none() {
        target.price_input = other.price_input.clone();
    }
    if target.price_output.is_none() {
        target.price_output = other.price_output.clone();
    }
    if target.price_cache_read.is_none() {
        target.price_cache_read = other.price_cache_read.clone();
    }
    if target.price_cache_write.is_none() {
        target.price_cache_write = other.price_cache_write.clone();
    }
    if target.tool_calls.is_none() {
        target.tool_calls = other.tool_calls;
    }
}

fn supplied_fields(entry: &ParsedEntry) -> Vec<String> {
    let mut fields = Vec::new();
    if entry.context_window.is_some() {
        fields.push("context_window".to_string());
    }
    if entry.max_output.is_some() {
        fields.push("max_output".to_string());
    }
    if !entry.modalities_in.is_empty() {
        fields.push("modalities_in".to_string());
    }
    if !entry.modalities_out.is_empty() {
        fields.push("modalities_out".to_string());
    }
    if entry.price_input.is_some() {
        fields.push("price_input".to_string());
    }
    if entry.price_output.is_some() {
        fields.push("price_output".to_string());
    }
    if entry.price_cache_read.is_some() {
        fields.push("price_cache_read".to_string());
    }
    if entry.price_cache_write.is_some() {
        fields.push("price_cache_write".to_string());
    }
    if entry.tool_calls.is_some() {
        fields.push("tool_calls".to_string());
    }
    fields
}

fn source_record(entry: &ParsedEntry) -> CatalogueSource {
    CatalogueSource {
        raw_vendor: entry.raw_vendor.clone(),
        raw_model: entry.raw_model.clone(),
        fields: supplied_fields(entry),
    }
}

fn single_row(entry: &ParsedEntry, fetched_at: &str) -> ModelRow {
    let mut sources = BTreeMap::new();
    sources.insert(entry.catalogue.to_string(), source_record(entry));

    ModelRow {
        vendor: entry.vendor.clone(),
        model: entry.model.clone(),
        family: normalize_family(&entry.model),
        context_window: entry.context_window,
        max_output: entry.max_output,
        modalities_in: entry.modalities_in.clone(),
        modalities_out: entry.modalities_out.clone(),
        price_input: entry.price_input.clone(),
        price_output: entry.price_output.clone(),
        price_cache_read: entry.price_cache_read.clone(),
        price_cache_write: entry.price_cache_write.clone(),
        currency: entry.currency.clone(),
        tool_calls: entry.tool_calls,
        sources,
        conflicts: BTreeMap::new(),
        fetched_at: fetched_at.to_string(),
    }
}

fn merge_pair(md: &ParsedEntry, lt: &ParsedEntry, fetched_at: &str) -> ModelRow {
    let mut sources = BTreeMap::new();
    sources.insert(SRC_MODELS_DEV.to_string(), source_record(md));
    sources.insert(SRC_LITELLM.to_string(), source_record(lt));

    let mut conflicts: BTreeMap<String, BTreeMap<String, Value>> = BTreeMap::new();

    let context_window = merge_opt_u64(
        "context_window",
        md.context_window,
        lt.context_window,
        &mut conflicts,
    );
    let max_output = merge_opt_u64("max_output", md.max_output, lt.max_output, &mut conflicts);
    let modalities_in = merge_vec(
        "modalities_in",
        &md.modalities_in,
        &lt.modalities_in,
        &mut conflicts,
    );
    let modalities_out = merge_vec(
        "modalities_out",
        &md.modalities_out,
        &lt.modalities_out,
        &mut conflicts,
    );
    let price_input = merge_opt_str(
        "price_input",
        &md.price_input,
        &lt.price_input,
        &mut conflicts,
    );
    let price_output = merge_opt_str(
        "price_output",
        &md.price_output,
        &lt.price_output,
        &mut conflicts,
    );
    let price_cache_read = merge_opt_str(
        "price_cache_read",
        &md.price_cache_read,
        &lt.price_cache_read,
        &mut conflicts,
    );
    let price_cache_write = merge_opt_str(
        "price_cache_write",
        &md.price_cache_write,
        &lt.price_cache_write,
        &mut conflicts,
    );
    let tool_calls = merge_opt_bool("tool_calls", md.tool_calls, lt.tool_calls, &mut conflicts);

    if md.currency != lt.currency {
        record_conflict(
            &mut conflicts,
            "currency",
            Value::String(md.currency.clone()),
            Value::String(lt.currency.clone()),
        );
    }

    ModelRow {
        vendor: md.vendor.clone(),
        model: md.model.clone(),
        family: normalize_family(&md.model),
        context_window,
        max_output,
        modalities_in,
        modalities_out,
        price_input,
        price_output,
        price_cache_read,
        price_cache_write,
        currency: md.currency.clone(),
        tool_calls,
        sources,
        conflicts,
        fetched_at: fetched_at.to_string(),
    }
}

fn record_conflict(conflicts: &mut Conflicts, field: &str, md_val: Value, lt_val: Value) {
    let mut pair = BTreeMap::new();
    pair.insert(SRC_MODELS_DEV.to_string(), md_val);
    pair.insert(SRC_LITELLM.to_string(), lt_val);
    conflicts.insert(field.to_string(), pair);
}

fn merge_opt_u64(
    field: &str,
    md: Option<u64>,
    lt: Option<u64>,
    conflicts: &mut BTreeMap<String, BTreeMap<String, Value>>,
) -> Option<u64> {
    match (md, lt) {
        (Some(a), Some(b)) => {
            if a != b {
                record_conflict(conflicts, field, Value::from(a), Value::from(b));
            }
            Some(a)
        }
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

fn merge_opt_str(
    field: &str,
    md: &Option<String>,
    lt: &Option<String>,
    conflicts: &mut BTreeMap<String, BTreeMap<String, Value>>,
) -> Option<String> {
    match (md, lt) {
        (Some(a), Some(b)) => {
            if a != b {
                record_conflict(
                    conflicts,
                    field,
                    Value::String(a.clone()),
                    Value::String(b.clone()),
                );
            }
            Some(a.clone())
        }
        (Some(a), None) => Some(a.clone()),
        (None, Some(b)) => Some(b.clone()),
        (None, None) => None,
    }
}

fn merge_opt_bool(
    field: &str,
    md: Option<bool>,
    lt: Option<bool>,
    conflicts: &mut BTreeMap<String, BTreeMap<String, Value>>,
) -> Option<bool> {
    match (md, lt) {
        (Some(a), Some(b)) => {
            if a != b {
                record_conflict(conflicts, field, Value::Bool(a), Value::Bool(b));
            }
            Some(a)
        }
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

fn merge_vec(
    field: &str,
    md: &[String],
    lt: &[String],
    conflicts: &mut BTreeMap<String, BTreeMap<String, Value>>,
) -> Vec<String> {
    match (!md.is_empty(), !lt.is_empty()) {
        (true, true) => {
            if md != lt {
                record_conflict(
                    conflicts,
                    field,
                    Value::Array(md.iter().cloned().map(Value::String).collect()),
                    Value::Array(lt.iter().cloned().map(Value::String).collect()),
                );
            }
            md.to_vec()
        }
        (true, false) => md.to_vec(),
        (false, true) => lt.to_vec(),
        (false, false) => Vec::new(),
    }
}
