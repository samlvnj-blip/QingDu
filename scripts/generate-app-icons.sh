#!/usr/bin/env bash
set -euo pipefail

if [[ $# -ne 1 ]]; then
  echo "Usage: $0 approved-square-icon.png-or-svg" >&2
  exit 2
fi

source_icon="$1"
if [[ -L "$source_icon" || ! -f "$source_icon" ]]; then
  echo "Icon source must be a regular, non-symlink file." >&2
  exit 1
fi
if [[ "$(shasum -a 256 "$source_icon" | awk '{print $1}')" == "9f5c15f5bc9f72f2043dc0d6e30ee95d08241637bf49256c37714418b83faa0b" ]]; then
  echo "The input bytes match the retired synthetic placeholder and cannot be used as the product icon." >&2
  exit 1
fi

repo_root="$(cd "$(dirname "$0")/.." && pwd -P)"
cd "$repo_root"
node_modules/.bin/tauri icon "$source_icon" --output src-tauri/icons
for output in src-tauri/icons/icon.png src-tauri/icons/icon.ico src-tauri/icons/icon.icns \
  src-tauri/icons/32x32.png src-tauri/icons/128x128.png src-tauri/icons/128x128@2x.png; do
  if [[ ! -s "$output" ]]; then
    echo "Tauri icon generation did not produce $output" >&2
    exit 1
  fi
done
echo "Generated platform icons under src-tauri/icons. Review dimensions and record source permissions before staging."
