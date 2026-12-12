#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
version=${1:-latest}
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
bun docs.mjs "$out" "$version"
upload() {
  node node_modules/wrangler/bin/wrangler.js r2 object put "lynx-docs/$1" --file "$out/$1" --remote
}
if [[ -d "$out/$version/assets" ]]; then
  while IFS= read -r -d '' file; do
    upload "${file#"$out/"}"
  done < <(find "$out/$version/assets" -type f -print0)
fi
upload "$version.json"
if [[ "$version" == latest ]]; then
  upload changelog.json
fi
