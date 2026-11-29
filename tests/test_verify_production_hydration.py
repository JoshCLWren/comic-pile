"""Focused tests for the redacted production hydration acceptance probe (#5924)."""

from __future__ import annotations

from unittest.mock import patch

from scripts.verify_production_hydration import (
    HttpResult,
    build_evidence,
    creator_summary,
    evaluate_acceptance,
    extract_deployed_sha,
    is_sensitive_key,
    main,
    redact_json,
    redact_text,
    redact_url,
    validate_base_url,
)

SHA = "7b6dc082f48a2973adb4e73194dfa954ed133e94"


def test_redact_url_strips_userinfo_and_secret_query_values() -> None:
    """Credential-bearing URLs never survive redaction intact."""
    url = (
        "https://user:hunter2@comicvine.gamespot.com/api/issue/"
        "?api_key=SECRET&format=json&token=BEARERVALUE"
    )
    redacted = redact_url(url)
    assert "hunter2" not in redacted
    assert "SECRET" not in redacted
    assert "BEARERVALUE" not in redacted
    assert "<redacted>@comicvine.gamespot.com" in redacted
    assert "format=json" in redacted
    assert redact_url("not a url") == "<redacted>"


def test_redact_text_removes_bearer_and_secret_assignments() -> None:
    """Free-text diagnostics drop tokens, passwords and URLs with keys."""
    text = (
        'Authorization: Bearer abc.def123 request password="hunter2" '
        "probe https://comic-pile.vercel.app/api?api_key=LEAK&x=1"
    )
    redacted = redact_text(text)
    assert "hunter2" not in redacted
    assert "abc.def123" not in redacted
    assert "LEAK" not in redacted
    assert "Authorization=<redacted>" in redacted
    assert "password=<redacted>" in redacted


def test_redact_json_recurses_into_nested_secret_keys() -> None:
    """Nested secret fields are replaced while safe fields survive."""
    value = {
        "access_token": "TOKEN",
        "nested": [
            {"password": "PWD", "creators": [{"name": "Jamie Delano", "roles": ["Writer"]}]},
        ],
        "image_url": "https://example.test/cover.jpg?api_key=LEAK",
    }
    redacted = redact_json(value)
    assert isinstance(redacted, dict)
    assert redacted["access_token"] == "<redacted>"
    nested = redacted["nested"]
    assert isinstance(nested, list)
    first = nested[0]
    assert isinstance(first, dict)
    assert first["password"] == "<redacted>"
    assert first["creators"] == [{"name": "Jamie Delano", "roles": ["Writer"]}]
    assert "LEAK" not in str(redacted)


def test_is_sensitive_key_matches_only_credential_names() -> None:
    """The key filter catches credentials without hiding response data."""
    assert is_sensitive_key("api_key")
    assert is_sensitive_key("X-CSRF-Token")
    assert is_sensitive_key("password")
    assert not is_sensitive_key("metadata_status")
    assert not is_sensitive_key("story_arc_count")


def test_extract_deployed_sha_reads_and_validates_health_body() -> None:
    """Only a real git revision from the health probe is accepted."""
    assert extract_deployed_sha({"build": {"revision": SHA}}) == SHA
    for bad in ({}, {"build": {}}, {"build": {"revision": "not-a-sha"}}):
        try:
            extract_deployed_sha(bad)
        except RuntimeError:
            continue
        raise AssertionError(f"expected a rejection for {bad}")


def test_creator_summary_keeps_names_and_roles_without_secrets() -> None:
    """Creator evidence records names and roles but redacts embedded URLs."""
    summary = creator_summary(
        [
            {"name": "Jamie Delano", "roles": ["Writer", "Penciler"]},
            {"name": "", "roles": ["Writer"]},
            {"name": "https://x.test/p?api_key=LEAK", "roles": []},
        ]
    )
    assert summary[0] == {"name": "Jamie Delano", "roles": ["Writer", "Penciler"]}
    assert len(summary) == 2
    assert "LEAK" not in str(summary)


def _acceptance(**overrides: object) -> dict[str, object]:
    """Build a passing acceptance input set with optional overrides.

    Args:
        **overrides: Keyword values replacing the passing defaults.

    Returns:
        Check results from ``evaluate_acceptance``.
    """
    kwargs: dict[str, object] = {
        "deployed_sha": SHA,
        "expected_sha": SHA,
        "refresh_outcome": "complete",
        "refresh_elapsed_ms": 4200,
        "identity_before": "4000",
        "identity_after": "4000",
        "requested_identity": None,
        "action": "none",
        "cover_present": True,
        "credits": [{"name": "Jamie Delano", "roles": ["Writer"]}],
        "deep_metadata_present": True,
        "metadata_status": "complete",
    }
    kwargs.update(overrides)
    return evaluate_acceptance(
        deployed_sha=str(kwargs["deployed_sha"]),
        expected_sha=kwargs["expected_sha"] if kwargs["expected_sha"] is None else str(
            kwargs["expected_sha"]
        ),
        refresh_outcome=str(kwargs["refresh_outcome"]),
        refresh_elapsed_ms=int(kwargs["refresh_elapsed_ms"]),
        identity_before=str(kwargs["identity_before"]),
        identity_after=str(kwargs["identity_after"]),
        requested_identity=str(kwargs["requested_identity"]),
        action=str(kwargs["action"]),
        cover_present=bool(kwargs["cover_present"]),
        credits=list(kwargs["credits"]),
        deep_metadata_present=bool(kwargs["deep_metadata_present"]),
        metadata_status=str(kwargs["metadata_status"]),
    )


def test_evaluate_acceptance_passes_true_synchronous_hydration() -> None:
    """A real complete outcome with persisted credits and no remap passes."""
    checks = _acceptance()
    assert checks["all_passed"] is True
    assert checks["no_remap"] is True
    assert checks["no_cron_wait"] is True
    assert checks["provider_unavailable_cleared"] is True


def test_evaluate_acceptance_handles_map_and_remap_targets() -> None:
    """A map/remap is judged against the requested identity, not the old one."""
    checks = _acceptance(
        action="replace",
        requested_identity="98765",
        identity_before="4000",
        identity_after="98765",
    )
    assert checks["all_passed"] is True
    stale = _acceptance(
        action="replace",
        requested_identity="98765",
        identity_before="4000",
        identity_after="4000",
    )
    assert stale["no_remap"] is False
    assert stale["all_passed"] is False


def test_evaluate_acceptance_classifies_truthful_failures() -> None:
    """Failure classes remain visible and do not pass as success."""
    unavailable = _acceptance(refresh_outcome="provider_unavailable")
    assert unavailable["outcome_truthful"] is True
    assert unavailable["outcome_terminal"] is False
    assert unavailable["provider_unavailable_cleared"] is False
    assert unavailable["all_passed"] is False

    throttled = _acceptance(refresh_outcome="rate_limited")
    assert throttled["outcome_truthful"] is True
    assert throttled["provider_unavailable_cleared"] is True
    assert throttled["all_passed"] is False

    unknown = _acceptance(refresh_outcome="totally_made_up")
    assert unknown["outcome_truthful"] is False
    assert unknown["all_passed"] is False


def test_evaluate_acceptance_rejects_sha_mismatch_slow_retry_and_missing_data() -> None:
    """Evidence must match the deployed SHA and the reload contract."""
    assert _acceptance(expected_sha="0" * 40)["expected_sha_matched"] is False
    assert _acceptance(refresh_elapsed_ms=70_000)["no_cron_wait"] is False
    assert _acceptance(cover_present=False)["cover_persisted"] is False
    assert _acceptance(credits=[])["credits_persisted"] is False
    assert _acceptance(deep_metadata_present=False)["deep_metadata_persisted"] is False
    assert _acceptance(metadata_status="needs_hydration")["all_passed"] is False


def test_build_evidence_is_allow_listed_and_records_diagnostic_handoff() -> None:
    """Evidence contains no credentials and reports provider_unavailable truthfully."""
    retry = HttpResult(
        status=200,
        body={
            "issue_id": 42,
            "refreshed": False,
            "outcome": "provider_unavailable",
            "retry_after_seconds": None,
        },
        elapsed_ms=3100,
    )
    evidence = build_evidence(
        deployed_sha=SHA,
        expected_sha=SHA,
        issue_id=42,
        action="none",
        requested_identity=None,
        identity_before="4000",
        identity_after="4000",
        map_result=None,
        retry_result=retry,
        intelligence={
            "comicvine_issue_id": "4000",
            "image_url": "https://example.test/cover.jpg?api_key=LEAK",
            "creators": [{"name": "Jamie Delano", "roles": ["Writer"]}],
            "description": "A story",
            "story_arcs": [],
            "metadata_status": "complete",
            "csrf_token": "SECRET",
        },
        acceptance=evaluate_acceptance(
            deployed_sha=SHA,
            expected_sha=SHA,
            refresh_outcome="provider_unavailable",
            refresh_elapsed_ms=3100,
            identity_before="4000",
            identity_after="4000",
            requested_identity=None,
            action="none",
            cover_present=True,
            credits=[{"name": "Jamie Delano", "roles": ["Writer"]}],
            deep_metadata_present=True,
            metadata_status="complete",
        ),
    )
    safe = redact_json(evidence)
    serialized = str(safe)
    assert isinstance(safe, dict)
    assert "LEAK" not in serialized
    assert "SECRET" not in serialized
    assert safe["deployed_sha"] == SHA
    retry_evidence = safe["retry"]
    assert isinstance(retry_evidence, dict)
    assert retry_evidence["outcome"] == "provider_unavailable"
    reload_evidence = safe["reload"]
    assert isinstance(reload_evidence, dict)
    assert reload_evidence["creators"] == [{"name": "Jamie Delano", "roles": ["Writer"]}]
    handoff = safe["provider_unavailable_handoff"]
    assert isinstance(handoff, dict)
    assert handoff["cleared"] is False


def test_validate_base_url_rejects_cleartext_remote_origins() -> None:
    """Only HTTPS or an explicit localhost rehearsal is allowed."""
    assert validate_base_url("https://comic-pile.vercel.app/") == "https://comic-pile.vercel.app"
    assert validate_base_url("http://localhost:5173") == "http://localhost:5173"
    for bad in ("http://comic-pile.vercel.app", "ftp://example.test"):
        try:
            validate_base_url(bad)
        except RuntimeError:
            continue
        raise AssertionError(f"expected a rejection for {bad}")


def test_dry_run_makes_no_network_request() -> None:
    """Without the authorization flag the probe performs no HTTP calls."""
    with patch("scripts.verify_production_hydration.ApiClient") as client_class:
        code = main(["--evidence", ".cache/unused-evidence.json"])
    assert code == 2
    client_class.assert_not_called()
