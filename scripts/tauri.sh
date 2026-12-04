#!/usr/bin/env bash
# Wrapper that runs the Tauri CLI with a clean native-build environment.
#
# This machine has a stray CFLAGS=-I/include and an older MacPorts rustc ahead
# of rustup on PATH, which breaks the bundled-SQLite C compile. We force the
# rustup toolchain, clear the bad C flags and point the compiler at the SDK.
set -euo pipefail

export PATH="$HOME/.cargo/bin:$PATH"
unset CFLAGS CPPFLAGS
if command -v xcrun >/dev/null 2>&1; then
  export SDKROOT="$(xcrun --show-sdk-path)"
fi
export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-11.0}"

exec npx @tauri-apps/cli "$@"
