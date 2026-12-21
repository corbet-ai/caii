#!/usr/bin/env bash
# The files of a caii release, made by the release run (`cidr release build`; the tests ran on the commit):
#   caii-import   one static x86_64 Linux binary (musl, linked by the toolchain's own rust-lld), named
#                 caii-import-v<version>-x86_64-unknown-linux-musl. It reads two local catalogue
#                 JSON files and a fetched_at string, and needs no network at run time.
# The version and the output directory come from the release run; promotion adds SHA256SUMS.
set -euo pipefail
umask 022
: "${CIDR_RELEASE_DIR:?run by cidr release build}"
: "${CIDR_RELEASE_VERSION:?run by cidr release build}"
target=x86_64-unknown-linux-musl
# cidr hands one program per build (`CIDR_RELEASE_PROGRAM` is that program's name in .ci/release.toml); only it is built.
# A standalone or declared-check run has no program handed over: then this, the only program, is built.
if [ -n "${CIDR_RELEASE_PROGRAM:-}" ] && [ "$CIDR_RELEASE_PROGRAM" != "caii" ]; then echo "CIDR_RELEASE_PROGRAM=$CIDR_RELEASE_PROGRAM names no released program" >&2; exit 1; fi
root=$(git rev-parse --show-toplevel)
work=$(mktemp -d)
trap 'rm -r "$work"' EXIT
git -C "$root" archive HEAD | tar -x -C "$work"
export CARGO_TARGET_DIR="$work/target"
# No compiler cache or wrapper of the job's environment may touch the release's bytes: the same commit must give the same file on any
# machine (a rebuild by a reviewer compares the checksum).
export RUSTC_WRAPPER='' RUSTC_WORKSPACE_WRAPPER='' CARGO_BUILD_RUSTC_WRAPPER='' CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER=''
# The runner slot's cache profile sets CARGO_INCREMENTAL=1, which lays the code out differently: the release is never incremental.
export CARGO_INCREMENTAL=0

# The locked sources are fetched first, so that every directory the build reads from exists when the path prefixes are listed below
# (a cargo home that has never built this tree holds none of them yet, and its paths would stay in the binary).
(cd "$work" && cargo fetch --locked --target "$target")

sysroot=$(rustc --print sysroot)
host=$(rustc -vV | sed -n 's/^host: //p')
cargo_home=${CARGO_HOME:-$HOME/.cargo}
# Build paths end up in panic messages: map every local prefix to a neutral one, so the binary names no machine.
remap=(--remap-path-prefix="$work=/src" --remap-path-prefix="$sysroot=/rustc")
for src in "$cargo_home"/registry/src/*/ "$cargo_home"/git/checkouts/; do
  [ -d "$src" ] && remap+=(--remap-path-prefix="${src%/}=/cargo")
done
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER="$sysroot/lib/rustlib/$host/bin/rust-lld"
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_RUSTFLAGS="-C linker-flavor=ld.lld -C target-feature=+crt-static -C strip=symbols ${remap[*]}"

grep -q "^version = \"$CIDR_RELEASE_VERSION\"$" "$work/Cargo.toml" || { echo "Cargo.toml does not say version $CIDR_RELEASE_VERSION" >&2; exit 1; }
cd "$work"
cargo build --locked --release --target "$target"
out="$CIDR_RELEASE_DIR/caii-import-v${CIDR_RELEASE_VERSION}-$target"
install -m 0755 "$CARGO_TARGET_DIR/$target/release/caii-import" "$out"
# A release binary must be static and carry no build path.
file -b "$out" | grep -q 'static' || { echo "$out is not statically linked: $(file -b "$out")" >&2; exit 1; }
if grep -a -q -E "$work|$cargo_home|$sysroot" "$out"; then echo "a build path is left in $out" >&2; exit 1; fi
# caii-import has no --help flag (usage errors exit 1): start it on the fixture catalogues instead.
env -i "$out" tests/fixtures/models_dev.json tests/fixtures/litellm.json 2026-12-20T00:00:00Z >/dev/null || { echo "$out does not run on the fixtures" >&2; exit 1; }
