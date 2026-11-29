#!/usr/bin/env python3
r"""Owner-authorized production acceptance probe for synchronous hydration (#5924).

This script is the exact verification procedure for the final #5840 acceptance
gate. It uses only deployed v2 HTTP endpoints and never reads or writes a
database directly. Credentials are read from the owner session environment, are
never accepted as command-line arguments, and are never printed or written to
the evidence file.

The probe performs a real authenticated map or remap when requested, then the
reader's explicit Retry (``metadata:refresh``), and reloads the confirmed
identity and exact-issue intelligence to prove that cover, creator names and
roles, and available deep metadata survived the request, that the confirmed
identity was not remapped, and that the outcome came back inside the HTTP call
with no scheduler wait. It records the exact deployed SHA from the health probe.

Usage (owner-authorized production session only)::

    COMICPILE_USERNAME=... COMICPILE_PASSWORD=... \\
    COMICPILE_ISSUE_ID=... python3 scripts/verify_production_hydration.py \\
      --i-have-owner-authorization --evidence .cache/production-hydration-evidence.json

Without ``--i-have-owner-authorization`` the script prints only a redacted plan
and performs no network request. Evidence is allow-listed and redacted; a
``provider_unavailable`` outcome is reported as a precise diagnostic handoff,
never as a cleared class or a mock success.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from dataclasses import dataclass
from http.cookiejar import CookieJar

DEFAULT_BASE_URL = "https://comic-pile.vercel.app"
DEFAULT_EVIDENCE_PATH = ".cache/production-hydration-evidence.json"
EVIDENCE_SCHEMA = "comic-pile-production-hydration-evidence/v1"
REDACTED = "<redacted>"
REQUEST_TIMEOUT_SECONDS = 45.0
MAX_RESPONSE_BYTES = 1_048_576
# The Retry is a single bounded HTTP request. A response inside this window is
# direct evidence that no cron/dispatch wait was involved.
MAX_REFRESH_MS = 65_000

KNOWN_OUTCOMES = frozenset(
    {
        "complete",
        "no_credits",
        "not_confirmed",
        "provider_not_configured",
        "provider_unavailable",
        "rate_limited",
        "timeout",
        "invalid_response",
        "persist_failed",
    }
)
TERMINAL_SUCCESS = frozenset({"complete", "no_credits"})
SHA_RE = re.compile(r"^[0-9a-f]{7,64}$")
SENSITIVE_KEY_RE = re.compile(
    r"(?:^|[_\-.])(?:password|passwd|secret|token|api[_-]?key|apikey|key|"
    r"credential|cookie|authorization|signature|sig|username|auth)(?:$|[_\-.])",
    re.IGNORECASE,
)
SENSITIVE_ASSIGNMENT_RE = re.compile(
    r"([A-Za-z0-9_.-]*(?:password|passwd|secret|token|api[_-]?key|apikey|"
    r"credential|cookie|authorization|signature|username)[A-Za-z0-9_.-]*)"
    r"\s*[:=]\s*(\"[^\"]*\"|'[^']*'|(?:Bearer\s+)?[^\s,;&}]+)",
    re.IGNORECASE,
)
BEARER_RE = re.compile(r"(?i)(bearer\s+)[A-Za-z0-9._~+/=-]+")
URL_RE = re.compile(r"https?://[^\s\"'<>)\]}]+")
ACTION_CHOICES = ("confirm", "replace", "none")


class VerificationError(RuntimeError):
    """A verification step failed or produced an unusable response."""


@dataclass(frozen=True)
class HttpResult:
    """One HTTP response reduced to redacted, allow-listed facts.

    Attributes:
        status: HTTP status code from the deployed endpoint.
        body: Parsed JSON body, or a redacted diagnostic mapping.
        elapsed_ms: Wall-clock milliseconds spent inside the HTTP request.
    """

    status: int
    body: object
    elapsed_ms: int


def as_mapping(value: object) -> dict[str, object]:
    """Return ``value`` as a string-keyed mapping, or an empty mapping.

    Args:
        value: A decoded JSON value.

    Returns:
        A new dict with string keys, or an empty dict for non-object values.
    """
    if isinstance(value, dict):
        return {str(key): item for key, item in value.items()}
    return {}


def as_list(value: object) -> list[object]:
    """Return ``value`` as a list, or an empty list.

    Args:
        value: A decoded JSON value.

    Returns:
        The list contents, or an empty list for non-list values.
    """
    return list(value) if isinstance(value, list) else []


def as_str(value: object) -> str:
    """Return ``value`` when it is a string, otherwise an empty string.

    Args:
        value: A decoded JSON value.

    Returns:
        The original string, or an empty string.
    """
    return value if isinstance(value, str) else ""


def is_sensitive_key(key: str) -> bool:
    """Return whether a field name denotes a secret or credential.

    Args:
        key: A JSON field name or URL query parameter name.

    Returns:
        True when the field must never be emitted in evidence.
    """
    return SENSITIVE_KEY_RE.search(key) is not None


def redact_url(url: str) -> str:
    """Strip userinfo, sensitive query parameters and fragments from one URL.

    Args:
        url: A URL captured from a response payload or diagnostic.

    Returns:
        A URL safe to record in evidence, or a redaction marker.
    """
    try:
        parts = urllib.parse.urlsplit(url)
        hostname = parts.hostname
    except ValueError:
        return REDACTED
    if not hostname:
        return REDACTED
    netloc = hostname
    if parts.port is not None:
        netloc = f"{netloc}:{parts.port}"
    if parts.username is not None:
        netloc = f"{REDACTED}@{netloc}"
    query = urllib.parse.parse_qsl(parts.query, keep_blank_values=True)
    safe_query = urllib.parse.urlencode(
        [(name, REDACTED if is_sensitive_key(name) else value) for name, value in query]
    )
    fragment = REDACTED if parts.fragment else ""
    return urllib.parse.urlunsplit((parts.scheme, netloc, parts.path, safe_query, fragment))


def redact_text(text: str) -> str:
    """Redact URLs, bearer credentials and secret assignments in free text.

    Args:
        text: An arbitrary string that may carry credential material.

    Returns:
        A string safe to print or write to an evidence file.
    """
    redacted = URL_RE.sub(lambda match: redact_url(match.group(0)), text)
    redacted = BEARER_RE.sub(lambda match: f"{match.group(1)}{REDACTED}", redacted)
    return SENSITIVE_ASSIGNMENT_RE.sub(lambda match: f"{match.group(1)}={REDACTED}", redacted)


def redact_json(value: object) -> object:
    """Recursively redact secret-bearing keys and strings in a JSON-like value.

    Args:
        value: A decoded JSON value.

    Returns:
        A structurally equivalent value with all secret material replaced.
    """
    if isinstance(value, dict):
        return {
            str(key): REDACTED if is_sensitive_key(str(key)) else redact_json(item)
            for key, item in value.items()
        }
    if isinstance(value, list):
        return [redact_json(item) for item in value]
    if isinstance(value, tuple):
        return [redact_json(item) for item in value]
    if isinstance(value, str):
        return redact_text(value)
    return value


def extract_deployed_sha(health: object) -> str:
    """Read and validate the exact deployed revision from the health probe.

    Args:
        health: Decoded ``GET /api/v2/health`` response body.

    Returns:
        The exact deployed git revision.

    Raises:
        VerificationError: When no usable ``build.revision`` was returned.
    """
    build = as_mapping(as_mapping(health).get("build"))
    revision = as_str(build.get("revision"))
    if SHA_RE.fullmatch(revision) is None:
        raise VerificationError("health probe did not return a usable build.revision")
    return revision


def creator_summary(value: object) -> list[dict[str, object]]:
    """Return redacted creator name/role pairs from exact-issue intelligence.

    Args:
        value: The ``creators`` array of a ComicVine intelligence response.

    Returns:
        One mapping per named creator with its non-empty roles.
    """
    creators: list[dict[str, object]] = []
    for item in as_list(value):
        entry = as_mapping(item)
        name = redact_text(as_str(entry.get("name")))
        roles = [
            role for role in (redact_text(as_str(role)) for role in as_list(entry.get("roles")))
            if role
        ]
        if name:
            creators.append({"name": name, "roles": roles})
    return creators


def evaluate_acceptance(
    *,
    deployed_sha: str,
    expected_sha: str | None,
    refresh_outcome: str,
    refresh_elapsed_ms: int,
    identity_before: str | None,
    identity_after: str | None,
    requested_identity: str | None,
    action: str,
    cover_present: bool,
    credits: list[dict[str, object]],
    deep_metadata_present: bool,
    metadata_status: str,
) -> dict[str, object]:
    """Evaluate the closure-critical acceptance checks without network access.

    Args:
        deployed_sha: Exact revision reported by the live health probe.
        expected_sha: Owner-supplied expected revision, when supplied.
        refresh_outcome: Outcome of the explicit ``metadata:refresh`` retry.
        refresh_elapsed_ms: Wall-clock duration of that one HTTP request.
        identity_before: Confirmed provider id before map/remap, if any.
        identity_after: Confirmed provider id after the retry.
        requested_identity: Provider id requested by map/remap, if any.
        action: One of ``confirm``, ``replace`` or ``none``.
        cover_present: Whether the reloaded intelligence carries a cover URL.
        credits: Redacted creator name/role pairs from the reload.
        deep_metadata_present: Whether description or story arcs were stored.
        metadata_status: Reloaded ``metadata_status`` value.

    Returns:
        Allow-listed check results plus an overall ``all_passed`` verdict.
    """
    target = requested_identity if action != "none" else identity_before
    no_remap = target is not None and identity_after == target
    checks: dict[str, object] = {
        "deployed_sha_recorded": bool(deployed_sha),
        "expected_sha_matched": expected_sha is None or deployed_sha == expected_sha,
        "outcome_truthful": refresh_outcome in KNOWN_OUTCOMES,
        "outcome_terminal": refresh_outcome in TERMINAL_SUCCESS,
        "no_remap": no_remap,
        "no_cron_wait": refresh_elapsed_ms <= MAX_REFRESH_MS,
        "cover_persisted": cover_present,
        "credits_persisted": bool(credits)
        and any(bool(as_list(credit.get("roles"))) for credit in credits),
        "deep_metadata_persisted": deep_metadata_present and metadata_status == "complete",
        "provider_unavailable_cleared": refresh_outcome != "provider_unavailable",
    }
    checks["all_passed"] = all(
        bool(value) for key, value in checks.items() if key != "all_passed"
    )
    return checks


class ApiClient:
    """Minimal JSON HTTP client with double-submit CSRF and bearer auth."""

    def __init__(self, base_url: str, timeout: float = REQUEST_TIMEOUT_SECONDS) -> None:
        """Configure the client for one deployed origin.

        Args:
            base_url: Deployed production origin.
            timeout: Per-request timeout in seconds.
        """
        self._base_url = base_url.rstrip("/")
        self._timeout = timeout
        self._jar = CookieJar()
        self._opener = urllib.request.build_opener(
            urllib.request.HTTPCookieProcessor(self._jar)
        )
        self._access_token: str | None = None
        self._csrf_token: str | None = None

    def prepare(self) -> None:
        """Fetch the CSRF token and authenticate with environment credentials.

        Raises:
            VerificationError: When the session cannot be established.
        """
        csrf = self.request("GET", "/api/v2/auth/csrf")
        self._csrf_token = as_str(as_mapping(csrf.body).get("csrf_token"))
        if not self._csrf_token:
            raise VerificationError("CSRF endpoint did not return a token")
        username = os.environ.get("COMICPILE_USERNAME", "")
        password = os.environ.get("COMICPILE_PASSWORD", "")
        if not username or not password:
            raise VerificationError(
                "COMICPILE_USERNAME and COMICPILE_PASSWORD must be set in the owner session"
            )
        login = self.request(
            "POST",
            "/api/v2/auth/login",
            {"username": username, "password": password},
            csrf=False,
        )
        token = as_str(as_mapping(login.body).get("access_token"))
        if not token:
            raise VerificationError(f"login failed with HTTP {login.status}")
        self._access_token = token

    def request(
        self,
        method: str,
        path: str,
        payload: dict[str, object] | None = None,
        *,
        csrf: bool | None = None,
    ) -> HttpResult:
        """Issue one bounded JSON request and return redacted facts.

        Args:
            method: HTTP method.
            path: Deployed v2 path beginning with ``/``.
            payload: Optional JSON request body.
            csrf: Force (True) or suppress (False) the CSRF header.

        Returns:
            The status, decoded body and elapsed time of the response.

        Raises:
            VerificationError: On transport failure or an oversized body.
        """
        headers: dict[str, str] = {"Accept": "application/json"}
        data: bytes | None = None
        if payload is not None:
            data = json.dumps(payload).encode("utf-8")
            headers["Content-Type"] = "application/json"
        if self._access_token is not None:
            headers["Authorization"] = f"Bearer {self._access_token}"
        if (
            csrf is not False
            and method in {"POST", "PUT", "PATCH", "DELETE"}
            and self._csrf_token is not None
        ):
            headers["X-CSRF-Token"] = self._csrf_token
        request = urllib.request.Request(
            f"{self._base_url}{path}", data=data, headers=headers, method=method
        )
        started = time.monotonic()
        try:
            with self._opener.open(request, timeout=self._timeout) as response:
                status = response.status
                raw = response.read(MAX_RESPONSE_BYTES + 1)
        except urllib.error.HTTPError as error:
            status = error.code
            raw = error.read(MAX_RESPONSE_BYTES + 1)
        except (urllib.error.URLError, TimeoutError, OSError) as error:
            raise VerificationError(
                f"{method} {path} failed: {redact_text(str(error))}"
            ) from error
        elapsed_ms = int((time.monotonic() - started) * 1000)
        if len(raw) > MAX_RESPONSE_BYTES:
            raise VerificationError(f"{method} {path} returned an oversized body")
        body: object = {}
        if raw:
            try:
                body = json.loads(raw.decode("utf-8"))
            except (UnicodeDecodeError, json.JSONDecodeError):
                body = {"detail": redact_text(raw.decode("utf-8", errors="replace")[:500])}
        return HttpResult(status=status, body=body, elapsed_ms=elapsed_ms)


def require_success(result: HttpResult, step: str) -> object:
    """Return a response body only when the step returned HTTP 200.

    Args:
        result: HTTP result to check.
        step: Human-readable step name for the diagnostic.

    Returns:
        The decoded response body.

    Raises:
        VerificationError: When the step did not return HTTP 200.
    """
    if result.status != 200:
        detail = redact_text(as_str(as_mapping(result.body).get("detail")))
        raise VerificationError(f"{step} returned HTTP {result.status}: {detail}")
    return result.body


def build_evidence(
    *,
    deployed_sha: str,
    expected_sha: str | None,
    issue_id: int,
    action: str,
    requested_identity: str | None,
    identity_before: str | None,
    identity_after: str | None,
    map_result: HttpResult | None,
    retry_result: HttpResult,
    intelligence: object,
    acceptance: dict[str, object],
) -> dict[str, object]:
    """Assemble an allow-listed, redacted evidence document.

    Args:
        deployed_sha: Exact revision from the health probe.
        expected_sha: Owner-supplied expected revision, when supplied.
        issue_id: Affected ComicPile issue id.
        action: Map/remap action performed, if any.
        requested_identity: Provider id requested by map/remap, if any.
        identity_before: Confirmed provider id before the run.
        identity_after: Confirmed provider id after the retry.
        map_result: Optional map/remap HTTP result.
        retry_result: Explicit Retry HTTP result.
        intelligence: Decoded reloaded issue-intelligence body.
        acceptance: Check results from :func:`evaluate_acceptance`.

    Returns:
        A JSON-serializable evidence document containing no credentials.
    """
    intel = as_mapping(intelligence)
    retry = as_mapping(retry_result.body)
    retry_outcome = as_str(retry.get("outcome"))
    cover = redact_url(as_str(intel.get("image_url")))
    credits = creator_summary(intel.get("creators"))
    description = as_str(intel.get("description"))
    arcs = as_list(intel.get("story_arcs"))
    metadata_status = as_str(intel.get("metadata_status"))
    map_evidence: object = None
    if map_result is not None:
        mapped = as_mapping(map_result.body)
        hydration = as_mapping(mapped.get("metadata_hydration"))
        map_evidence = {
            "http_status": map_result.status,
            "outcome": as_str(hydration.get("outcome")) or None,
            "retry_after_seconds": hydration.get("retry_after_seconds"),
        }
    evidence: dict[str, object] = {
        "schema": EVIDENCE_SCHEMA,
        "captured_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "deployed_sha": deployed_sha,
        "expected_sha": expected_sha,
        "issue_id": issue_id,
        "action": action,
        "requested_identity": requested_identity,
        "confirmed_identity_before": identity_before,
        "confirmed_identity_after": identity_after,
        "map_or_remap": map_evidence,
        "retry": {
            "http_status": retry_result.status,
            "outcome": retry_outcome,
            "refreshed": retry.get("refreshed") is True,
            "retry_after_seconds": retry.get("retry_after_seconds"),
            "elapsed_ms": retry_result.elapsed_ms,
        },
        "reload": {
            "comicvine_issue_id": redact_text(as_str(intel.get("comicvine_issue_id"))),
            "cover_present": bool(cover),
            "creators": credits,
            "deep_metadata_present": bool(description) or bool(arcs),
            "story_arc_count": len(arcs),
            "metadata_status": metadata_status,
        },
        "acceptance": acceptance,
    }
    if retry_outcome == "provider_unavailable":
        evidence["provider_unavailable_handoff"] = {
            "cleared": False,
            "diagnostic": {
                "outcome": retry_outcome,
                "deployed_sha": deployed_sha,
                "issue_id": issue_id,
                "retry_after_seconds": retry.get("retry_after_seconds"),
            },
        }
    return evidence


def validate_base_url(base_url: str) -> str:
    """Validate that the probe targets HTTPS or an explicit local rehearsal.

    Args:
        base_url: Deployed origin from the environment.

    Returns:
        The normalized base URL.

    Raises:
        VerificationError: When the origin would expose credentials in cleartext.
    """
    parts = urllib.parse.urlsplit(base_url)
    if parts.scheme == "https" and parts.hostname:
        return base_url.rstrip("/")
    if parts.scheme == "http" and parts.hostname in {"localhost", "127.0.0.1"}:
        return base_url.rstrip("/")
    raise VerificationError("COMICPILE_BASE_URL must be HTTPS (or an explicit localhost rehearsal)")


def issue_path(base_url: str) -> str:
    """Return a host-only description of the target without credentials.

    Args:
        base_url: Deployed origin.

    Returns:
        A redacted origin safe to print in a plan.
    """
    return redact_url(f"{base_url}/")


def parse_args(argv: list[str] | None) -> argparse.Namespace:
    """Parse command-line arguments.

    Args:
        argv: Explicit argument list, or None for process arguments.

    Returns:
        Parsed arguments.
    """
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--i-have-owner-authorization",
        action="store_true",
        help="Required to perform any network request against production",
    )
    parser.add_argument(
        "--evidence",
        default=DEFAULT_EVIDENCE_PATH,
        help=f"Redacted evidence output path (default: {DEFAULT_EVIDENCE_PATH})",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    """Run the owner-authorized acceptance probe.

    Args:
        argv: Explicit argument list, or None for process arguments.

    Returns:
        Process exit code: 0 when every check passes, 1 on a truthful failure,
        and 2 when authorization or a local precondition is missing.
    """
    args = parse_args(argv)
    try:
        base_url = validate_base_url(os.environ.get("COMICPILE_BASE_URL", DEFAULT_BASE_URL))
    except VerificationError as error:
        print(f"Refusing to run: {error}", file=sys.stderr)
        return 2
    if not args.i_have_owner_authorization:
        print("Dry run: no network request made. Owner authorization is required.")
        print(f"Origin: {issue_path(base_url)}")
        print("Credential sources: COMICPILE_USERNAME / COMICPILE_PASSWORD (environment only)")
        print("Checks: health SHA, map/remap, explicit Retry, identity reload, issue reload")
        print("Evidence: allow-listed and redacted; never contains credentials")
        return 2
    try:
        issue_id = int(os.environ.get("COMICPILE_ISSUE_ID", ""))
        if issue_id <= 0:
            raise ValueError("issue id must be positive")
    except ValueError:
        print("Refusing to run: COMICPILE_ISSUE_ID must be a positive integer", file=sys.stderr)
        return 2
    action = os.environ.get("COMICPILE_IDENTITY_ACTION", "none").strip().lower()
    if action not in ACTION_CHOICES:
        print(
            f"Refusing to run: COMICPILE_IDENTITY_ACTION must be one of {ACTION_CHOICES}",
            file=sys.stderr,
        )
        return 2
    requested_identity = os.environ.get("COMICPILE_COMICVINE_ISSUE_ID", "").strip() or None
    if action != "none" and requested_identity is None:
        print(
            "Refusing to run: map/remap requires COMICPILE_COMICVINE_ISSUE_ID",
            file=sys.stderr,
        )
        return 2
    expected_sha = os.environ.get("COMICPILE_EXPECTED_SHA", "").strip() or None

    client = ApiClient(base_url)
    try:
        client.prepare()
        health = require_success(client.request("GET", "/api/v2/health"), "health probe")
        deployed_sha = extract_deployed_sha(health)
        issue_base = f"/api/v2/comicvine/issues/{issue_id}"
        identity_path = f"{issue_base}/identity"
        before = require_success(client.request("GET", identity_path), "identity read")
        identity_before = as_str(as_mapping(before).get("comicvine_issue_id")) or None
        map_result: HttpResult | None = None
        if action != "none" and requested_identity is not None:
            provider_id = int(requested_identity)
            map_path = f"{identity_path}:{action}"
            map_result = client.request("POST", map_path, {"comicvine_issue_id": provider_id})
            require_success(map_result, "map/remap")
        retry_result = client.request("POST", f"{issue_base}/metadata:refresh")
        require_success(retry_result, "explicit Retry")
        after = require_success(client.request("GET", identity_path), "identity reload")
        identity_after = as_str(as_mapping(after).get("comicvine_issue_id")) or None
        intelligence = require_success(
            client.request("GET", f"/api/v2/issues/{issue_id}/comicvine"),
            "issue intelligence reload",
        )
    except (VerificationError, ValueError) as error:
        print(f"Verification failed: {error}", file=sys.stderr)
        return 1

    intel = as_mapping(intelligence)
    retry = as_mapping(retry_result.body)
    credits = creator_summary(intel.get("creators"))
    cover = redact_url(as_str(intel.get("image_url")))
    deep_metadata_present = bool(as_str(intel.get("description"))) or bool(
        as_list(intel.get("story_arcs"))
    )
    acceptance = evaluate_acceptance(
        deployed_sha=deployed_sha,
        expected_sha=expected_sha,
        refresh_outcome=as_str(retry.get("outcome")),
        refresh_elapsed_ms=retry_result.elapsed_ms,
        identity_before=identity_before,
        identity_after=identity_after,
        requested_identity=requested_identity,
        action=action,
        cover_present=bool(cover),
        credits=credits,
        deep_metadata_present=deep_metadata_present,
        metadata_status=as_str(intel.get("metadata_status")),
    )
    evidence = build_evidence(
        deployed_sha=deployed_sha,
        expected_sha=expected_sha,
        issue_id=issue_id,
        action=action,
        requested_identity=requested_identity,
        identity_before=identity_before,
        identity_after=identity_after,
        map_result=map_result,
        retry_result=retry_result,
        intelligence=intelligence,
        acceptance=acceptance,
    )
    evidence_path = os.path.abspath(args.evidence)
    os.makedirs(os.path.dirname(evidence_path), exist_ok=True)
    with open(evidence_path, "w", encoding="utf-8") as handle:
        json.dump(redact_json(evidence), handle, indent=2, sort_keys=True)
        handle.write("\n")
    passed = bool(acceptance["all_passed"])
    print(f"Deployed SHA: {deployed_sha}")
    print(f"Retry outcome: {as_str(retry.get('outcome'))}")
    print(f"Acceptance: {'PASS' if passed else 'FAIL'}")
    print(f"Redacted evidence: {evidence_path}")
    if as_str(retry.get("outcome")) == "provider_unavailable":
        print(
            "Diagnostic handoff: provider_unavailable was NOT cleared; "
            "see provider_unavailable_handoff in the evidence file."
        )
    return 0 if passed else 1


if __name__ == "__main__":
    raise SystemExit(main())
