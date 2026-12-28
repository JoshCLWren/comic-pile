#!/usr/bin/env bash
# Load the catalog through the trusted database operations runner. It is data,
# so it is never written as a migration. The load is idempotent.
set -euo pipefail
if [[ $# -ne 3 || "$1" != --apply ]]; then
    echo "usage: $0 --apply <mirror checkout> <full commit SHA>" >&2
    exit 2
fi
mirror="$(cd "$2" && pwd)"
revision="$3"
root="$(cd "$(dirname "$0")/.." && pwd)"
tmp="$(mktemp)"
trap 'rm -f "$tmp"' EXIT
cargo run --quiet --locked --release --manifest-path "$root/Cargo.toml" \
    -p comicpile-roll-service --bin cbl_catalog_sql -- "$mirror" "$revision" > "$tmp"
url="${CBL_INGEST_DATABASE_URL:-${MIGRATE_DATABASE_URL:-}}"
if [[ -z "$url" ]]; then
    echo "Set CBL_INGEST_DATABASE_URL or MIGRATE_DATABASE_URL using the trusted runner." >&2
    exit 2
fi
PGAPPNAME="comicpile-sync-cbl-catalog" psql "$url" -X --set=ON_ERROR_STOP=1 --single-transaction --file="$tmp"
