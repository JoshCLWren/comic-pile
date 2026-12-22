#!/usr/bin/env bash
# Guard (#7659, part of #7590/#7592): no code references the old
# releases.provenance_json column name. Excludes append-only migration SQL and
# migration tests (which exercise historical migrations) and this guard itself.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
pattern='provenance_'"json"
matches=$(grep -rn --include='*.rs' --include='*.py' --include='*.ts' --include='*.tsx' --include='*.js' --include='*.mjs' --include='*.sql' --include='*.sh' \
  -e "$pattern" native/ scripts/ \
  | grep -v 'native/migrate/migrations/' \
  | grep -v 'native/migrate/tests/' \
  | grep -v 'scripts/check_no_provenance_json_refs.sh' || true)
if [ -n "$matches" ]; then
  echo "ERROR: old column name $pattern referenced outside migrations:" >&2
  echo "$matches" >&2
  exit 1
fi
echo "ok: no $pattern references in native/ scripts/ (excluding migrations and migration tests)"
