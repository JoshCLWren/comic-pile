#!/usr/bin/env bash
set -Eeuo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
COMPOSE_FILE="$ROOT_DIR/docker-compose.ui-audit.yml"
AUDIT_API_PORT="${AUDIT_API_PORT:-8002}"
AUDIT_PROJECT_NAME="${AUDIT_PROJECT_NAME:-comic-pile-ui-audit-$$}"
AUDIT_BASE_URL="http://127.0.0.1:${AUDIT_API_PORT}"
AUDIT_READY_TIMEOUT_SECONDS="${AUDIT_READY_TIMEOUT_SECONDS:-120}"
AUDIT_EVIDENCE_DIR="$ROOT_DIR/frontend/test-results/ui-audit"
AUDIT_RUNNER_LOG="$AUDIT_EVIDENCE_DIR/runner.log"
AUDIT_INGRESS_CONF="$AUDIT_EVIDENCE_DIR/ingress.conf"

export E2E_API_PORT="$AUDIT_API_PORT"
# The browser needs only the API on the host. Publishing just the container
# port asks Docker to choose ephemeral host ports for these dependencies.
export E2E_POSTGRES_PUBLISH="${E2E_POSTGRES_PUBLISH:-5432}"
export E2E_REDIS_PUBLISH="${E2E_REDIS_PUBLISH:-6379}"

compose() {
  docker compose --project-name "$AUDIT_PROJECT_NAME" -f "$COMPOSE_FILE" "$@"
}

cleanup() {
  local exit_code=$?
  trap - EXIT INT TERM
  echo "Stopping UI audit test stack ($AUDIT_PROJECT_NAME)..." | tee -a "$AUDIT_RUNNER_LOG"
  compose down --volumes --remove-orphans >>"$AUDIT_RUNNER_LOG" 2>&1 || true
  exit "$exit_code"
}
trap cleanup EXIT INT TERM

command -v docker >/dev/null 2>&1 || {
  echo "UI audit requires Docker with Compose support." >&2
  exit 1
}
command -v pnpm >/dev/null 2>&1 || {
  echo "UI audit requires pnpm." >&2
  exit 1
}
command -v curl >/dev/null 2>&1 || {
  echo "UI audit requires curl for backend readiness checks." >&2
  exit 1
}

cd "$ROOT_DIR"
mkdir -p "$AUDIT_EVIDENCE_DIR"
# Docker must not create the bind-mount target as root: the frontend build
# writes here after the audit stack starts.
mkdir -p "$ROOT_DIR/static/react"
export UI_AUDIT_INGRESS_CONF="$AUDIT_INGRESS_CONF"
node scripts/generate_ui_audit_ingress.mjs vercel.json "$AUDIT_INGRESS_CONF"
: > "$AUDIT_RUNNER_LOG"
exec > >(tee -a "$AUDIT_RUNNER_LOG") 2>&1

echo "Starting isolated UI audit backend at $AUDIT_BASE_URL..."
# CI can point the image build at a warm BuildKit cache via
# UI_AUDIT_BAKE_CACHE_FROM / UI_AUDIT_BAKE_CACHE_TO (the ui-audit job sets
# both from the same GHA scope the cache-warm step uses). The warm step's
# layers are only imported into that step's builder, and its image is
# never loaded into the daemon, so a plain `compose up --build` starts
# from an empty local cache and recompiles the Rust service. Building
# the two buildable services through Bake with the cache first loads the
# images (and builder cache) locally; the compose build below then hits
# them. Without the env vars (local runs) nothing changes.
if [ -n "${UI_AUDIT_BAKE_CACHE_FROM:-}" ]; then
  bake_cache_args=(--set "*.cache-from=${UI_AUDIT_BAKE_CACHE_FROM}")
  if [ -n "${UI_AUDIT_BAKE_CACHE_TO:-}" ]; then
    bake_cache_args+=(--set "*.cache-to=${UI_AUDIT_BAKE_CACHE_TO}")
  fi
  COMPOSE_PROJECT_NAME="$AUDIT_PROJECT_NAME" docker buildx bake \
    -f "$COMPOSE_FILE" \
    --set '*.output=type=docker' \
    "${bake_cache_args[@]}" \
    migrate native-roll-test
fi
compose up -d --build

echo "Waiting for UI audit backend readiness..."
deadline=$((SECONDS + AUDIT_READY_TIMEOUT_SECONDS))
until curl --fail --silent --show-error "$AUDIT_BASE_URL/health" >/dev/null 2>&1; do
  if (( SECONDS >= deadline )); then
    echo "UI audit backend did not become ready within ${AUDIT_READY_TIMEOUT_SECONDS}s."
    echo "Compose status:"
    compose ps || true
    echo "API logs:"
    compose logs api-test || true
    exit 1
  fi
  sleep 2
done

echo "UI audit backend is ready."
echo "Waiting for the native Rust Roll v2 ingress (expecting unauthenticated 401)..."
until [ "$(curl --silent --output /dev/null --write-out '%{http_code}' "$AUDIT_BASE_URL/api/v2/roll/die-state" || true)" = "401" ]; do
  if (( SECONDS >= deadline )); then
    echo "Native Rust Roll v2 ingress did not become ready."
    compose ps || true
    compose logs native-roll-test ui-audit-ingress || true
    exit 1
  fi
  sleep 2
done
echo "Native Rust Roll v2 ingress is ready."
echo "Building frontend..."
# This is a throwaway, test-only build; emit the devtools dice-playground
# page so inventory specs that navigate to it can run against this stack.
# Production builds never set BUILD_DICE_PLAYGROUND and never ship it.
BUILD_DICE_PLAYGROUND=1 pnpm --filter frontend run build

echo "Running rendered Chromium UI audit..."
BASE_URL="$AUDIT_BASE_URL" \
  pnpm --filter frontend exec playwright test \
    --config=playwright.audit.config.ts \
    --workers=1

echo "Running inventory P0 regression specs against the audit stack..."
# One selector drives both this PR lane and the scheduled regression lane:
# scripts/e2e-regression.mjs resolves the P0 scope through
# scripts/e2e_regression_select.py (the same selector the nightly lane uses)
# and writes the shared selection artifact to
# frontend/test-results/regression/selection.json.
SELECTOR_PYTHON="${E2E_SELECTOR_PYTHON:-}"
if [ -z "$SELECTOR_PYTHON" ]; then
  if [ -x "$ROOT_DIR/.venv/bin/python" ]; then
    SELECTOR_PYTHON="$ROOT_DIR/.venv/bin/python"
  else
    SELECTOR_PYTHON="python3"
  fi
fi
# The shared runner spawns the selector with cwd=frontend/, so a relative
# E2E_SELECTOR_PYTHON (e.g. ".venv/bin/python" from CI) would resolve under
# frontend/ and fail with ENOENT. Absolutize relative paths against the
# repository root before handing them to the runner.
case "$SELECTOR_PYTHON" in
  /*) ;;
  *) SELECTOR_PYTHON="$ROOT_DIR/$SELECTOR_PYTHON" ;;
esac
BASE_URL="$AUDIT_BASE_URL" \
E2E_SELECTOR_PYTHON="$SELECTOR_PYTHON" \
  node "$ROOT_DIR/frontend/scripts/e2e-regression.mjs" --scope p0 --skip-build

echo "Rendered UI audit completed. Evidence: frontend/test-results/ui-audit/"
echo "P0 regression evidence: frontend/test-results/regression/"
