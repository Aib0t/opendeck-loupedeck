#!/usr/bin/env bash
set -euo pipefail

PLUGIN_ID="com.aibot.plugins.opendeck-loupedeck-debug.sdPlugin"
TARGET="x86_64-unknown-linux-gnu"
ZIP_NAME="opendeck-loupedeck-debug-linux.sdPlugin.zip"

cargo build --target "$TARGET" --target-dir target/plugin-linux

rm -rf "build/$PLUGIN_ID"
mkdir -p "build/$PLUGIN_ID"

cp -r assets "build/$PLUGIN_ID/"
cp manifest.debug.json "build/$PLUGIN_ID/manifest.json"
cp "target/plugin-linux/$TARGET/debug/opendeck-loupedeck" \
  "build/$PLUGIN_ID/opendeck-loupedeck-linux"

(
  cd build
  rm -f "$ZIP_NAME"
  zip -qr "$ZIP_NAME" "$PLUGIN_ID"
)

echo "Wrote build/$ZIP_NAME"
