#!/usr/bin/env bash
set -euo pipefail

if [ "$#" -ne 1 ] || [ -z "$1" ]; then
    echo "Usage: $0 <dir>" >&2
    exit 1
fi

DIR="$1"
mkdir -p "$DIR"

curl --fail --silent --show-error --location --max-time 120 \
    "https://models.dev/api.json" \
    -o "$DIR/models_dev.json"

curl --fail --silent --show-error --location --max-time 120 \
    "https://raw.githubusercontent.com/BerriAI/litellm/main/model_prices_and_context_window.json" \
    -o "$DIR/litellm.json"
