# caii

The model and price catalogue importer for `cai` (letter `i`, import, of `corbet-ai`).

## What it does

Parses `models.dev` (`https://models.dev/api.json`) and `litellm`
(`model_prices_and_context_window.json`) catalogue JSON, merges them into
normalized `ModelRow` rows (vendor/model/family, context/output limits,
modalities, prices as decimal strings, currency, tool-call flag, the name
models.dev gives a model at every seller, whether the offer is withdrawn,
per-source provenance and per-field conflicts), skips malformed entries, and
reports counts via `import_with_report`.

`models` turns those rows round: one `Model` for each model on the market, with
what it reads and writes, its price, and everyone who sells it, the cheapest
first. A name a cloud has dressed up, such as `us.anthropic.claude-opus-5-5-v1:0`,
is recognised. What a model costs is what its maker asks; where the maker sells none or
names no price, what the seller in the middle asks. Models that write are priced
by the million tokens read and written, all others by the piece where a price
by the piece is given: a picture, a second of film, a million characters read
out.

## Library API

`import`, `import_with_report`, `ModelRow`, `ImportReport`, `ImportStats`,
`Error` — see the doc comments in [`src/lib.rs`](src/lib.rs). `models`, `Model`,
`Seller`, `Price`, and for comparing names `squeezed` and `tail`: see
[`src/market.rs`](src/market.rs).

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
