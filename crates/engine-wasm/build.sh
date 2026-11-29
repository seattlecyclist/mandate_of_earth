#!/usr/bin/env bash
# Build the engine for the browser: crates/engine-wasm/dist/mandate_engine.wasm (about 500 KB).
# Usage: crates/engine-wasm/build.sh [out-dir]   (default dist/)
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
out=${1:-$here/dist}
# Reproducible bytes: panic messages embed source paths, so map the checkout, cargo home and toolchain to fixed names (CI compares this build to the committed one).
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$root=/src --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=$(rustc --print sysroot)=/rustc"
rustup target add wasm32-unknown-unknown >/dev/null 2>&1 || true
CARGO_PROFILE_RELEASE_OPT_LEVEL=s CARGO_PROFILE_RELEASE_LTO=true CARGO_PROFILE_RELEASE_STRIP=true \
CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 CARGO_PROFILE_RELEASE_PANIC=abort \
  cargo build --manifest-path "$root/Cargo.toml" -p mandate-engine-wasm --target wasm32-unknown-unknown --release --locked \
    ${WASM_TARGET_DIR:+--target-dir "$WASM_TARGET_DIR"}
mkdir -p "$out"
cp "${WASM_TARGET_DIR:-$root/target}/wasm32-unknown-unknown/release/mandate_engine_wasm.wasm" "$out/mandate_engine.wasm"
cp "$here/js/mandate-engine.js" "$out/mandate-engine.js"
ls -l "$out"
