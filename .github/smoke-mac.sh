#!/bin/bash
set -euo pipefail
cd "$1"
file=WonRun-v0.1.3-macos-arm64.zip
shasum -a 256 -c "$file.sha256"
if [[ -n "${EXPECTED_SHA:-}" ]]; then
  echo "$EXPECTED_SHA  $file" | shasum -a 256 -c -
fi
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
ditto -x -k "$file" "$tmp"
app="$tmp/WonRun.app"
bin="$app/Contents/MacOS/WonRun"
test "$(stat -f %Lp "$bin")" = 755
test "$(lipo -archs "$bin")" = arm64
codesign --verify --deep --strict "$app"
"$bin" --smoke
