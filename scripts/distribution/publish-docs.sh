#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
version=${1:-latest}
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
bun docs.mjs "$out" "$version"
upload() {
  if [[ -z "${GITHUB_ACTIONS:-}" && -z "${DOCS_KEY_ID:-}" ]]; then
    node node_modules/wrangler/bin/wrangler.js r2 object put "lynx-docs/$1" --file "$out/$1" --remote
    return
  fi
  # R2 bucket-scoped credentials use the S3 endpoint. Never fall back to the release token in CI.
  : "${DOCS_KEY_ID:?Missing docs access key}" "${DOCS_TOKEN:?Missing docs token}" "${CLOUDFLARE_ACCOUNT_ID:?Missing account}"
  KEY="$1" FILE="$out/$1" bun -e '
    const { DOCS_KEY_ID, DOCS_TOKEN, CLOUDFLARE_ACCOUNT_ID, KEY, FILE } = process.env;
    const client = new Bun.S3Client({
      endpoint: "https://" + CLOUDFLARE_ACCOUNT_ID + ".r2.cloudflarestorage.com",
      region: "auto",
      bucket: "lynx-docs",
      accessKeyId: DOCS_KEY_ID,
      secretAccessKey: new Bun.CryptoHasher("sha256").update(DOCS_TOKEN).digest("hex"),
    });
    await client.write(KEY, Bun.file(FILE));
    console.log("Uploaded " + KEY);
  '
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
