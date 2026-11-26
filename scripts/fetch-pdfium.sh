#!/usr/bin/env bash
# Downloads pinned prebuilt PDFium (bblanchon/pdfium-binaries) into third_party/pdfium/<platform>/.
# Every archive is verified against a pinned SHA-256; a mismatch aborts without extracting.
set -euo pipefail
RELEASE="chromium%2F8193"
ROOT="$(cd "$(dirname "$0")/.." && pwd)/third_party/pdfium"
mkdir -p "$ROOT"
PLATFORMS="android-arm64:669a927863bb2b2d827ed928dee7badef7c3ee2d42693a3d6b19d7e170e78768
android-x64:a3e1089adbd6a2bf7ad2cd33335eb00699bd66ce39568515d1eba037b4c3cfcc
ios-device-arm64:463c9e5bde4d57c5cb350633cc09e47f97ecdda7d426069cfa4c3e46359f91d8
ios-simulator-arm64:1ca4caef1d2d62df5f3743085745bee3bb4101d9643a14291755737e184f6d7e
mac-arm64:c300f2e27aa33b08d68ca0170491a0d99197eea932f63b817d57745d0ab22ca0"
for entry in $PLATFORMS; do
  p="${entry%%:*}"; sha="${entry##*:}"
  tgz="$ROOT/$p.tgz"
  if [ -d "$ROOT/$p/lib" ] && [ -f "$tgz" ] && [ "$(shasum -a 256 "$tgz" | cut -d' ' -f1)" = "$sha" ]; then
    continue
  fi
  if [ ! -f "$tgz" ] || [ "$(shasum -a 256 "$tgz" | cut -d' ' -f1)" != "$sha" ]; then
    echo "fetching pdfium $p"
    curl -fL --retry 3 --retry-delay 2 --max-time 300 -o "$tgz.partial" \
      "https://github.com/bblanchon/pdfium-binaries/releases/download/$RELEASE/pdfium-$p.tgz"
    mv "$tgz.partial" "$tgz"
  fi
  actual="$(shasum -a 256 "$tgz" | cut -d' ' -f1)"
  if [ "$actual" != "$sha" ]; then
    echo "error: checksum mismatch for $p (expected $sha, got $actual)" >&2
    rm -f "$tgz"; exit 1
  fi
  rm -rf "$ROOT/$p"; mkdir -p "$ROOT/$p"
  tar -xzf "$tgz" -C "$ROOT/$p"
done
echo "pdfium ready in $ROOT"
