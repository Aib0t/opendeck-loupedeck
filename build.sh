#!/usr/bin/env bash
set -euo pipefail

PLUGIN_ID="com.aibot.plugins.opendeck-loupedeck.sdPlugin"
LINUX_TARGET="x86_64-unknown-linux-gnu"
MAC_TARGET="universal2-apple-darwin"
WIN_TARGET="x86_64-pc-windows-gnu"
ZIP_NAME="opendeck-loupedeck.plugin.zip"

cargo build --release --target "$LINUX_TARGET" --target-dir target/plugin-linux

docker run --rm -i \
  -v "$(pwd):/io" \
  -w /io \
  ghcr.io/rust-cross/cargo-zigbuild:latest \
  cargo zigbuild --release --target "$MAC_TARGET" --target-dir target/plugin-mac

cargo build --release --target "$WIN_TARGET" --target-dir target/plugin-win

rm -rf "build/$PLUGIN_ID"
mkdir -p "build/$PLUGIN_ID"

cp -r assets "build/$PLUGIN_ID/"
cp manifest.json "build/$PLUGIN_ID/manifest.json"
cp "target/plugin-linux/$LINUX_TARGET/release/opendeck-loupedeck" \
  "build/$PLUGIN_ID/opendeck-loupedeck-linux"
cp "target/plugin-mac/$MAC_TARGET/release/opendeck-loupedeck" \
  "build/$PLUGIN_ID/opendeck-loupedeck-mac"
cp "target/plugin-win/$WIN_TARGET/release/opendeck-loupedeck.exe" \
  "build/$PLUGIN_ID/opendeck-loupedeck-win.exe"

(
  cd build
  rm -f "$ZIP_NAME"
  zip -qr "$ZIP_NAME" "$PLUGIN_ID"
)

echo "Wrote build/$ZIP_NAME"
