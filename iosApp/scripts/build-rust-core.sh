#!/bin/sh
# Xcode build phase: builds the Rust core static library for the current platform.
set -eu
case "$PLATFORM_NAME" in
  iphoneos) TARGET=aarch64-apple-ios ;;
  iphonesimulator) TARGET=aarch64-apple-ios-sim ;;
  *) echo "error: unsupported platform $PLATFORM_NAME" >&2; exit 1 ;;
esac
ROOT="$SRCROOT/.."
"$ROOT/scripts/fetch-pdfium.sh"
# Xcode's environment (SDKROOT, arch flags) breaks host-side build scripts; build in a clean one.
# Always release: the debug core is too slow to draw with.
env -i HOME="$HOME" PATH="$HOME/.cargo/bin:/usr/bin:/bin:/usr/sbin:/sbin" DEVELOPER_DIR="$DEVELOPER_DIR" \
  IPHONEOS_DEPLOYMENT_TARGET=17.0 \
  cargo build --manifest-path "$ROOT/core/Cargo.toml" --release --target "$TARGET"
