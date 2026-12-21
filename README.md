# caii

The model and price catalogue importer for `cai` (letter `i`, import, of `corbet-ai`).

## What it does

Parses `models.dev` (`https://models.dev/api.json`) and `litellm`
(`model_prices_and_context_window.json`) catalogue JSON, merges them into
normalized `ModelRow` rows (vendor/model/family, context/output limits,
modalities, prices as decimal strings, currency, tool-call flag, per-source
provenance and per-field conflicts), skips malformed entries, and reports
counts via `import_with_report`.

## Library API

`import`, `import_with_report`, `ModelRow`, `ImportReport`, `ImportStats`,
`Error` — see the doc comments in [`src/lib.rs`](src/lib.rs).

## Binary usage

```sh
caii <models_dev.json> <litellm.json> <fetched_at>
```

JSONL rows on stdout, one summary line on stderr. Exit code `0` on success, `1`
on any error (including wrong usage).

Download both catalogues into a directory with:

```sh
./fetch.sh <dir>
```

## Build and checks

```sh
CARGO_TARGET_DIR="$PWD/target" cargo fmt --all -- --check
CARGO_TARGET_DIR="$PWD/target" cargo test --locked
CARGO_TARGET_DIR="$PWD/target" cargo clippy --all-targets --locked -- -D warnings
```

## Licence

LGPL-3.0-only WITH LGPL-3.0-linking-exception. See `LICENSE` and
`LICENSES/`.
