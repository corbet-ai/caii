use std::process::Command;

use caii::{Error, ModelRow, import, import_with_report};

const MODELS_DEV_FIXTURE: &str = include_str!("fixtures/models_dev.json");
const LITELLM_FIXTURE: &str = include_str!("fixtures/litellm.json");
const FETCHED_AT: &str = "2026-12-20T00:00:00Z";

fn find_row<'a>(rows: &'a [ModelRow], vendor: &str, model: &str) -> &'a ModelRow {
    rows.iter()
        .find(|r| r.vendor == vendor && r.model == model)
        .unwrap_or_else(|| panic!("expected row ({vendor}, {model}) to exist"))
}

#[test]
fn imports_fixtures_merges_and_counts_malformed() {
    let report = import_with_report(MODELS_DEV_FIXTURE, LITELLM_FIXTURE, FETCHED_AT)
        .expect("fixture import should succeed");

    assert_eq!(report.stats.models_dev_parsed, 40);
    assert_eq!(report.stats.models_dev_skipped, 1);
    assert_eq!(report.stats.litellm_parsed, 40);
    assert_eq!(report.stats.litellm_skipped, 1);
    assert_eq!(report.stats.total_skipped(), 2);
    assert!(report.stats.merged_rows > 10);
    assert!(report.stats.conflict_rows > 0);
    assert_eq!(report.rows.len(), report.stats.output_rows);

    // Every row preserves the passed-in fetched_at verbatim and has currency USD.
    for row in &report.rows {
        assert_eq!(row.fetched_at, FETCHED_AT);
        assert_eq!(row.currency, "USD");
        assert!(!row.vendor.is_empty());
        assert!(!row.model.is_empty());
        assert!(!row.family.is_empty());
        assert!(!row.sources.is_empty());
    }

    // Malformed entries must be skipped, never emitted.
    assert!(
        report
            .rows
            .iter()
            .all(|r| r.model != "malformed-bad-cost" && r.model != "malformed-negative-price")
    );

    // Convenience `import` matches `import_with_report`.
    let rows_only =
        import(MODELS_DEV_FIXTURE, LITELLM_FIXTURE, FETCHED_AT).expect("import should succeed");
    assert_eq!(rows_only, report.rows);
}

#[test]
fn merges_matching_models_without_price_conflicts() {
    let rows = import(MODELS_DEV_FIXTURE, LITELLM_FIXTURE, FETCHED_AT).unwrap();

    let claude = find_row(&rows, "anthropic", "claude-opus-4-5-20251101");
    assert_eq!(claude.family, "claude-opus-4-5");
    assert_eq!(claude.price_input.as_deref(), Some("5"));
    assert_eq!(claude.price_output.as_deref(), Some("25"));
    assert_eq!(claude.price_cache_read.as_deref(), Some("0.5"));
    assert_eq!(claude.price_cache_write.as_deref(), Some("6.25"));
    assert_eq!(claude.tool_calls, Some(true));
    assert!(claude.sources.contains_key("models.dev"));
    assert!(claude.sources.contains_key("litellm"));
    assert!(!claude.conflicts.contains_key("price_input"));
    assert!(!claude.conflicts.contains_key("price_output"));

    let gpt = find_row(&rows, "openai", "gpt-5.4");
    assert_eq!(gpt.family, "gpt-5.4");
    assert_eq!(gpt.price_input.as_deref(), Some("2.5"));
    assert_eq!(gpt.price_output.as_deref(), Some("15"));
    assert_eq!(gpt.price_cache_read.as_deref(), Some("0.25"));
    assert!(gpt.sources.contains_key("models.dev"));
    assert!(gpt.sources.contains_key("litellm"));
    assert!(!gpt.conflicts.contains_key("price_input"));

    let codestral = find_row(&rows, "mistral", "codestral-2508");
    assert_eq!(codestral.family, "codestral");
    assert!(codestral.sources.contains_key("models.dev"));
    assert!(codestral.sources.contains_key("litellm"));
}

#[test]
fn records_price_conflicts_keeping_both_values() {
    let rows = import(MODELS_DEV_FIXTURE, LITELLM_FIXTURE, FETCHED_AT).unwrap();

    let gemini = find_row(&rows, "google", "gemini-2.5-pro");
    assert!(gemini.sources.contains_key("models.dev"));
    assert!(gemini.sources.contains_key("litellm"));

    let in_conflict = gemini
        .conflicts
        .get("price_input")
        .expect("gemini-2.5-pro should have price_input conflict");
    assert_eq!(
        in_conflict.get("models.dev"),
        Some(&serde_json::json!("1.5"))
    );
    assert_eq!(in_conflict.get("litellm"), Some(&serde_json::json!("1.25")));

    let out_conflict = gemini
        .conflicts
        .get("price_output")
        .expect("gemini-2.5-pro should have price_output conflict");
    assert_eq!(
        out_conflict.get("models.dev"),
        Some(&serde_json::json!("7.5"))
    );
    assert_eq!(out_conflict.get("litellm"), Some(&serde_json::json!("10")));

    let deepseek = find_row(&rows, "deepseek", "deepseek-v4-pro");
    let ds_in = deepseek
        .conflicts
        .get("price_input")
        .expect("deepseek-v4-pro should have price_input conflict");
    assert_eq!(ds_in.get("models.dev"), Some(&serde_json::json!("0.66")));
    assert_eq!(ds_in.get("litellm"), Some(&serde_json::json!("1.32")));
}

#[test]
fn handles_image_and_embedding_models() {
    let rows = import(MODELS_DEV_FIXTURE, LITELLM_FIXTURE, FETCHED_AT).unwrap();

    // Image model present in both catalogues.
    let img_both = find_row(&rows, "google", "gemini-2.5-flash-image");
    assert!(img_both.modalities_out.contains(&"image".to_string()));
    assert!(img_both.sources.contains_key("models.dev"));
    assert!(img_both.sources.contains_key("litellm"));

    // Image-generation-only model from LiteLLM.
    let img_lt = find_row(&rows, "openai", "low/1024-x-1024/gpt-image-1.5");
    assert_eq!(img_lt.family, "gpt-image-1.5");
    assert!(img_lt.modalities_out.contains(&"image".to_string()));

    // Embedding model from LiteLLM.
    let embed_lt = find_row(&rows, "openai", "text-embedding-3-small");
    assert_eq!(embed_lt.context_window, Some(8191));
    assert_eq!(embed_lt.price_input.as_deref(), Some("0.02"));
    assert_eq!(embed_lt.modalities_out, vec!["embedding".to_string()]);

    // Embedding model from models.dev.
    let embed_md = find_row(&rows, "huggingface", "Qwen/Qwen3-Embedding-8B");
    assert_eq!(embed_md.family, "qwen3-embedding-8b");
    assert!(embed_md.sources.contains_key("models.dev"));
}

#[test]
fn ignores_unknown_fields_and_roundtrips_json() {
    let md = r#"{
        "acme": {
            "id": "acme",
            "extra_vendor_field": [1, 2, 3],
            "models": {
                "acme-model-2026-05-01": {
                    "id": "acme-model-2026-05-01",
                    "unknown_nested": {"foo": "bar"},
                    "cost": {"input": 1.25, "output": 5, "future_tier": 99},
                    "limit": {"context": 32000, "output": 4096, "extra_limit": 1},
                    "modalities": {"input": ["text"], "output": ["text"], "other": true},
                    "tool_call": true
                }
            }
        }
    }"#;
    let lt = r#"{
        "sample_spec": {"litellm_provider": "docs", "max_input_tokens": "string"},
        "fallback_generalizations": {"rules": []},
        "acme/acme-model-2026-05-01": {
            "litellm_provider": "acme",
            "mode": "chat",
            "input_cost_per_token": 1.25e-6,
            "output_cost_per_token": 5e-6,
            "max_input_tokens": 32000,
            "max_output_tokens": 4096,
            "supports_function_calling": true,
            "totally_unknown_flag": "ignored"
        }
    }"#;

    let report = import_with_report(md, lt, "2026-06-01T12:00:00Z").unwrap();
    assert_eq!(report.stats.models_dev_skipped, 0);
    assert_eq!(report.stats.litellm_skipped, 0);
    assert_eq!(report.stats.litellm_metadata_skipped, 2);
    assert_eq!(report.rows.len(), 1);

    let row = &report.rows[0];
    assert_eq!(row.family, "acme-model");
    assert!(row.conflicts.is_empty());

    let serialized = serde_json::to_string(row).unwrap();
    let deserialized: ModelRow = serde_json::from_str(&serialized).unwrap();
    assert_eq!(*row, deserialized);
}

#[test]
fn entries_of_one_catalogue_that_disagree_are_both_kept() {
    let entry = |provider: &str, price: &str| {
        format!(
            r#"{{"litellm_provider":"{provider}","input_cost_per_token":{price},"max_input_tokens":8}}"#
        )
    };
    let litellm = |second: &str| {
        format!(
            r#"{{"bedrock/m":{},"m":{}}}"#,
            entry("bedrock", "0.000001"),
            entry("bedrock_converse", second)
        )
    };

    let report = import_with_report("{}", &litellm("0.000002"), FETCHED_AT).unwrap();
    let row = find_row(&report.rows, "amazon-bedrock", "m");
    let said: Vec<_> = row.conflicts["price_input"]
        .iter()
        .map(|(source, value)| (source.as_str(), value.as_str().unwrap()))
        .collect();
    assert_eq!(
        said,
        [("litellm", "1"), ("litellm:bedrock_converse/m", "2")]
    );
    assert_eq!(row.price_input.as_deref(), Some("1"));
    assert_eq!(row.conflicts.len(), 1);
    assert_eq!(report.stats.conflict_rows, 1);

    let report = import_with_report("{}", &litellm("0.000001"), FETCHED_AT).unwrap();
    assert!(report.rows[0].conflicts.is_empty());
    assert_eq!(report.stats.conflict_rows, 0);
}

#[test]
fn rejects_invalid_top_level_json_without_panicking() {
    assert!(matches!(
        import("not json", "{}", FETCHED_AT),
        Err(Error::Parse {
            catalogue: "models.dev",
            ..
        })
    ));
    assert!(matches!(
        import("{}", "not json", FETCHED_AT),
        Err(Error::Parse {
            catalogue: "litellm",
            ..
        })
    ));
    assert!(matches!(
        import("[]", "{}", FETCHED_AT),
        Err(Error::InvalidRoot {
            catalogue: "models.dev"
        })
    ));
    assert!(matches!(
        import("{}", "[]", FETCHED_AT),
        Err(Error::InvalidRoot {
            catalogue: "litellm"
        })
    ));
}

#[test]
fn binary_outputs_jsonl_and_one_line_stderr_summary() {
    let bin = env!("CARGO_BIN_EXE_caii");
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let md_path = format!("{manifest_dir}/tests/fixtures/models_dev.json");
    let lt_path = format!("{manifest_dir}/tests/fixtures/litellm.json");

    let output = Command::new(bin)
        .args([&md_path, &lt_path, FETCHED_AT])
        .output()
        .expect("failed to run caii binary");

    assert!(
        output.status.success(),
        "binary failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let stdout = String::from_utf8(output.stdout).expect("stdout must be UTF-8");
    let stderr = String::from_utf8(output.stderr).expect("stderr must be UTF-8");

    let lines: Vec<&str> = stdout.lines().collect();
    assert!(!lines.is_empty(), "expected non-zero JSONL output rows");
    for line in &lines {
        let parsed: ModelRow = serde_json::from_str(line).expect("each line must be valid JSON");
        assert_eq!(parsed.fetched_at, FETCHED_AT);
    }

    let stderr_lines: Vec<&str> = stderr.lines().collect();
    assert_eq!(
        stderr_lines.len(),
        1,
        "stderr summary must be exactly one line, got: {stderr:?}"
    );
    assert!(stderr_lines[0].contains(&format!("rows={}", lines.len())));
    assert!(stderr_lines[0].contains("models_dev_skipped=1"));
    assert!(stderr_lines[0].contains("litellm_skipped=1"));
}
