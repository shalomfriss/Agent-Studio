#!/usr/bin/env bash
# Run the full test suite (Rust control-plane/harness + frontend) with the same
# clean native-build environment the Tauri wrapper uses.
set -euo pipefail
cd "$(dirname "$0")/.."

export PATH="$HOME/.cargo/bin:$PATH"
unset CFLAGS CPPFLAGS
if command -v xcrun >/dev/null 2>&1; then
  export SDKROOT="$(xcrun --show-sdk-path)"
fi
export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-11.0}"

echo "== Rust tests =="
( cd src-tauri && cargo test )

echo "== Frontend typecheck + unit tests =="
npx tsc --noEmit
npx vitest run
