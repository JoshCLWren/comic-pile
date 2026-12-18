#!/usr/bin/env bash
# Configure GitHub HTTPS auth for git from the GITHUB_TOKEN secret.
#
# The credential helper reads GITHUB_TOKEN from the environment when git runs,
# so no token value is written to disk. Safe to run again in every session.
set -euo pipefail

if [ -z "${GITHUB_TOKEN:-}" ]; then
    echo "GITHUB_TOKEN is not set. Add it as a project secret, then rerun this script." >&2
    exit 1
fi

git config --global credential.https://github.com.helper \
    '!f() { if [ -z "$GITHUB_TOKEN" ]; then exit 1; fi; echo username=x-access-token; echo "password=$GITHUB_TOKEN"; }; f'

echo "GitHub HTTPS auth is configured from GITHUB_TOKEN."
