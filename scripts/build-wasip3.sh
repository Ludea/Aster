#!/usr/bin/env bash
set -euo pipefail

: "${WASI_SDK_PATH:?Set WASI_SDK_PATH to wasi-sdk 34 or newer}"

LINKER="$WASI_SDK_PATH/bin/wasm32-wasip3-clang"
SYSROOT="$WASI_SDK_PATH/share/wasi-sysroot/experimental-coop-threads"

if [[ ! -x "$LINKER" ]]; then
  echo "WASI linker not found: $LINKER" >&2
  exit 1
fi

if [[ ! -d "$SYSROOT" ]]; then
  echo "Cooperative-threading sysroot not found: $SYSROOT" >&2
  exit 1
fi

rustup target add wasm32-wasip3 --toolchain nightly
export CARGO_TARGET_WASM32_WASIP3_LINKER="$LINKER"
export CARGO_TARGET_WASM32_WASIP3_RUSTFLAGS="-Clink-self-contained=n -Clink-arg=--sysroot=$SYSROOT -Clink-arg=-Wl,--export=cabi_realloc --cfg=tokio_unstable"

cargo +nightly build --release --target wasm32-wasip3 -p aster-api "$@"
