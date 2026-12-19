#!/usr/bin/env bash
# npm does not retry a registry tarball 404. A newly published dependency can
# appear in the registry metadata before its tarball reaches the runner's edge.
set -euo pipefail
log="$(mktemp)"
trap 'rm -f "$log"' EXIT
for delay in 30 90 0; do
  if npm install --global "vercel@${1:?expected a pinned CLI version}" 2>&1 | tee "$log"; then
    exit 0
  else
    status=$?
  fi
  if [[ "$delay" == 0 ]] || ! grep -Eq '^npm (error|ERR!) 404 Not Found - GET https://registry\.npmjs\.org/[^[:space:]]+\.tgz([[:space:]]|$)' "$log"; then
    exit "$status"
  fi
  echo "Registry tarball returned 404; retrying CLI installation in ${delay}s." >&2
  sleep "$delay"
done
