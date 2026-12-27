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
rendered_pid=
regression_pid=
rendered_output_dir=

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
  local pid
  for pid in "$rendered_pid" "$regression_pid"; do
    if [[ -n "$pid" ]]; then
      kill -TERM -- "-$pid" 2>/dev/null || true
      wait "$pid" 2>/dev/null || true
    fi
  done
  if [[ -n "$rendered_output_dir" ]]; then
    mkdir -p "$AUDIT_EVIDENCE_DIR/playwright"
    if ! cp -a "$rendered_output_dir/." "$AUDIT_EVIDENCE_DIR/playwright/" >>"$AUDIT_RUNNER_LOG" 2>&1; then
      echo "Warning: failed to copy rendered audit evidence from $rendered_output_dir" | tee -a "$AUDIT_RUNNER_LOG"
      if (( exit_code == 0 )); then exit_code=1; fi
      # Do not remove rendered_output_dir if copy failed, so artifacts remain inspectable.
      rendered_output_dir=
    fi
  fi
  echo "Stopping UI audit test stack ($AUDIT_PROJECT_NAME)..." | tee -a "$AUDIT_RUNNER_LOG"
  compose down --volumes --remove-orphans >>"$AUDIT_RUNNER_LOG" 2>&1 || true
  if [[ -n "$rendered_output_dir" ]]; then rm -rf -- "$rendered_output_dir"; fi
  exit "$exit_code"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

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

checkout_sha="$(git rev-parse HEAD)"
if [ -n "${UI_AUDIT_IMAGE:-}" ]; then
  : "${UI_AUDIT_IMAGE_ID:?Prepared UI audit images must provide the original image ID}"
  echo "Using prepared UI audit backend image (no build in audit startup)."
else
  UI_AUDIT_IMAGE="comicpile-ui-audit:local-${checkout_sha}-$$"
  build_started=$SECONDS
  docker build --file native/roll-service/Dockerfile.audit --tag "$UI_AUDIT_IMAGE" \
    --label "org.opencontainers.image.revision=$checkout_sha" .
  echo "Local UI audit backend build completed in $((SECONDS - build_started))s."
fi
export UI_AUDIT_IMAGE
image_id="$(docker image inspect --format '{{.Id}}' "$UI_AUDIT_IMAGE")"
image_sha="$(docker image inspect --format '{{index .Config.Labels "org.opencontainers.image.revision"}}' "$UI_AUDIT_IMAGE")"
if [[ "$image_sha" != "$checkout_sha" || "$image_id" != "${UI_AUDIT_IMAGE_ID:-$image_id}" ]]; then
  echo "UI audit image identity mismatch: checkout=$checkout_sha revision=$image_sha id=$image_id." >&2
  exit 1
fi
echo "UI audit backend image: tag=$UI_AUDIT_IMAGE revision=$image_sha id=$image_id"

echo "Starting isolated UI audit backend at $AUDIT_BASE_URL..."
compose_started=$SECONDS
compose up -d --no-build
echo "Compose startup completed in $((SECONDS - compose_started))s."
for service in migrate native-roll-test; do
  container_id="$(compose ps --all --quiet "$service")"
  container_image_id="$(docker container inspect --format '{{.Image}}' "$container_id")"
  if [[ "$container_image_id" != "$image_id" ]]; then
    echo "UI audit service $service used $container_image_id, expected $image_id." >&2
    exit 1
  fi
  echo "UI audit service $service started image id=$container_image_id"
done

echo "Waiting for UI audit backend readiness..."
deadline=$((SECONDS + AUDIT_READY_TIMEOUT_SECONDS))
until curl --fail --silent --show-error "$AUDIT_BASE_URL/api/v2/health" >/dev/null 2>&1; do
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
# Keep the four-worker ceiling: two rendered files and two P0 specs at a time.
# Tests inside one rendered file stay in order. These suites use separate
# browser contexts and fresh fixture accounts.
# Code that writes shared admin/catalog state does not belong in this overlap.
rendered_output_dir="$(mktemp -d "${TMPDIR:-/tmp}/comicpile-rendered-audit.XXXXXX")"
rendered_command=(env BASE_URL="$AUDIT_BASE_URL" "UI_AUDIT_PLAYWRIGHT_OUTPUT_DIR=$rendered_output_dir"
  pnpm --filter frontend exec playwright test
  --config=playwright.audit.config.ts)
regression_command=(env BASE_URL="$AUDIT_BASE_URL" "E2E_SELECTOR_PYTHON=$SELECTOR_PYTHON"
  node "$ROOT_DIR/frontend/scripts/e2e-regression.mjs" --scope p0 --skip-build)

# Which suites to run: `p0` on every PR, `rendered` nightly, `all` by default.
AUDIT_SUITES="${UI_AUDIT_SUITES:-all}"
case "$AUDIT_SUITES" in
  all|p0|rendered) ;;
  *) echo "UI_AUDIT_SUITES must be all, p0 or rendered; got '$AUDIT_SUITES'." >&2; exit 2 ;;
esac

browser_started=$SECONDS
rendered_status=0
regression_status=0
if [[ "$AUDIT_SUITES" == "p0" ]]; then
  echo "Running inventory P0 regression specs against the audit stack..."
  "${regression_command[@]}" || regression_status=$?
elif [[ "$AUDIT_SUITES" == "rendered" ]]; then
  echo "Running rendered Chromium UI audit..."
  "${rendered_command[@]}" || rendered_status=$?
elif [[ "${GITHUB_ACTIONS:-}" == "true" && "${REGRESSION_WORKERS:-}" == "4" ]] \
  && command -v setsid >/dev/null 2>&1; then
  echo "Running rendered and inventory P0 Chromium suites together (2+2 of 4 workers)."
  setsid "${rendered_command[@]}" --workers 2 &
  rendered_pid=$!
  setsid "${regression_command[@]}" --workers 2 &
  regression_pid=$!
  wait "$rendered_pid" || rendered_status=$?
  rendered_pid=
  wait "$regression_pid" || regression_status=$?
  regression_pid=
else
  echo "Running rendered Chromium UI audit..."
  "${rendered_command[@]}" || rendered_status=$?
  echo "Running inventory P0 regression specs against the audit stack..."
  "${regression_command[@]}" || regression_status=$?
fi

echo "Chromium browser phase completed in $((SECONDS - browser_started))s (rendered=$rendered_status, P0=$regression_status)."
echo "Rendered UI audit evidence: frontend/test-results/ui-audit/"
echo "P0 regression evidence: frontend/test-results/regression/"
if (( rendered_status != 0 && regression_status != 0 )); then
  exit 1
elif (( rendered_status != 0 )); then
  exit "$rendered_status"
else
  exit "$regression_status"
fi
