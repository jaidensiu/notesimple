#!/bin/sh
# Xcode build phase: copies and signs the prebuilt PDFium framework into the app bundle.
set -eu
case "$PLATFORM_NAME" in
  iphoneos) P=ios-device-arm64 ;;
  iphonesimulator) P=ios-simulator-arm64 ;;
  *) echo "error: unsupported platform $PLATFORM_NAME" >&2; exit 1 ;;
esac
SRC="$SRCROOT/../third_party/pdfium/$P/lib/pdfium.framework"
DST="$TARGET_BUILD_DIR/$FRAMEWORKS_FOLDER_PATH"
[ -d "$SRC" ] || { echo "error: $SRC missing; run scripts/fetch-pdfium.sh" >&2; exit 1; }
mkdir -p "$DST"
rm -rf "$DST/pdfium.framework"
cp -R "$SRC" "$DST/"
if [ -n "${EXPANDED_CODE_SIGN_IDENTITY:-}" ]; then
  codesign --force --sign "$EXPANDED_CODE_SIGN_IDENTITY" --timestamp=none "$DST/pdfium.framework"
fi
