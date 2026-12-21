use std::env;
use std::fs;
use std::io::{self, BufWriter, Write};
use std::process::ExitCode;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("error: {msg}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = env::args().collect();
    if args.len() != 4 {
        let bin = args.first().map(String::as_str).unwrap_or("caii-import");
        return Err(format!(
            "usage: {bin} <models_dev.json> <litellm.json> <fetched_at>"
        ));
    }

    let models_dev_path = &args[1];
    let litellm_path = &args[2];
    let fetched_at = &args[3];

    let models_dev_raw = fs::read_to_string(models_dev_path)
        .map_err(|e| format!("failed to read {models_dev_path}: {e}"))?;
    let litellm_raw = fs::read_to_string(litellm_path)
        .map_err(|e| format!("failed to read {litellm_path}: {e}"))?;

    let report = caii::import_with_report(&models_dev_raw, &litellm_raw, fetched_at)
        .map_err(|e| e.to_string())?;

    let stdout = io::stdout();
    let mut out = BufWriter::new(stdout.lock());
    for row in &report.rows {
        serde_json::to_writer(&mut out, row).map_err(|e| format!("serialization failed: {e}"))?;
        out.write_all(b"\n")
            .map_err(|e| format!("write to stdout failed: {e}"))?;
    }
    out.flush()
        .map_err(|e| format!("flush to stdout failed: {e}"))?;

    let s = &report.stats;
    eprintln!(
        "rows={} merged={} conflicts={} models_dev_parsed={} models_dev_skipped={} litellm_parsed={} litellm_skipped={} litellm_metadata_skipped={}",
        s.output_rows,
        s.merged_rows,
        s.conflict_rows,
        s.models_dev_parsed,
        s.models_dev_skipped,
        s.litellm_parsed,
        s.litellm_skipped,
        s.litellm_metadata_skipped
    );

    Ok(())
}
