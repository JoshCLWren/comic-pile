#!/usr/bin/env python3
"""Single owner of "deployed revision" truth for ComicPile automation.

Precedence (highest first):

1. Platform alias API -- deployment truth. The Vercel production alias
   (``comic-pile.vercel.app``) currently points at a deployment; that
   deployment's verified commit SHA decides whether a revision is deployed.
2. Health endpoint build identity -- content truth. ``GET /api/v2/health``
   reports ``build.revision`` (from ``COMICPILE_SOURCE_REVISION``, stamped by
   ``build.rs`` from ``COMICPILE_BUILD_SHA`` or ``git rev-parse HEAD`` at
   build time); that is the code the serving instance actually runs.
3. Repository HEAD -- never deployment evidence. HEAD is only a trigger
   input (which SHA to deploy next); a HEAD difference alone proves nothing
   about what is serving.

``deployed_revision_verdict`` is the one function both deploy verification
(``.github/scripts/verify_vercel_production.py``) and the release-recovery
publication gate consume. Its verdict fields pin the divergence windows:

* ``deployed`` follows the alias only. In an alias-ahead-of-content window
  ``deployed`` is ``True`` (deploy verification passes) even though the
  serving instance still runs older code.
* ``publishable`` additionally requires the content revision to contain the
  target (ancestry retained for recovery: never publish a ledger row for
  code users are not yet serving). Recovery therefore waits in that window.
* An alias API error (``alias_error`` set, ``alias_revision`` unknown) is
  distinguished from a verified alias pointing elsewhere, and is
  fail-closed either way: ``deployed`` and ``publishable`` are ``False``.
"""

from __future__ import annotations

import json
import os
import urllib.error
import urllib.parse
import urllib.request
from collections.abc import Callable, Mapping
from dataclasses import dataclass

if __package__:
    from .release_recovery_core import (
        PRODUCTION_HEALTH_URL,
        SHA_PATTERN,
        AncestorCheck,
        RecoveryError,
        _read_url_json,
        production_revision,
    )
else:  # Imported as a top-level module beside release_recovery_core.
    from release_recovery_core import (  # ty:ignore[unresolved-import]
        PRODUCTION_HEALTH_URL,
        SHA_PATTERN,
        AncestorCheck,
        RecoveryError,
        _read_url_json,
        production_revision,
    )

PRODUCTION_ALIAS = "comic-pile.vercel.app"
EXPECTED_VERCEL_ORG = "JoshCLWren"
EXPECTED_VERCEL_REPO = "comic-pile"
VERCEL_API_BASE = "https://api.vercel.com"

# Backward-compatible names previously owned by verify_vercel_production.py.
EXPECTED_ORG = EXPECTED_VERCEL_ORG
EXPECTED_REPO = EXPECTED_VERCEL_REPO

AliasLoader = Callable[[], tuple[str | None, str | None]]
ContentLoader = Callable[[], str]


@dataclass(frozen=True)
class DeployedRevisionVerdict:
    """Structured deployed-revision verdict from the alias and health readers.

    Attributes:
        deployed: Alias-truth decision (see module precedence).
        alias_revision: Verified SHA the production alias points at, if any.
        content_revision: Healthy health-endpoint build revision, if any.
        target_revision: Revision the verdict was evaluated for, if supplied.
        alias_error: Safe alias-API failure detail; distinguished from a
            verified alias pointing at a different revision.
        content_error: Safe health-endpoint failure detail.
        alias_contains_target: Whether the alias revision is/equal-contains
            the target (ancestry when an ancestor check is supplied).
        content_contains_target: Whether the content revision contains the
            target.
        publishable: ``deployed`` plus content containment -- the recovery
            publication-gate decision. Deploy verification uses ``deployed``.
        evidence: Compact, payload-free evidence strings for logs/errors.
    """

    deployed: bool
    alias_revision: str | None
    content_revision: str | None
    target_revision: str | None
    alias_error: str | None
    content_error: str | None
    alias_contains_target: bool
    content_contains_target: bool
    publishable: bool
    evidence: tuple[str, ...]

    def for_target(
        self,
        target_revision: str | None,
        *,
        is_ancestor: AncestorCheck | None = None,
    ) -> DeployedRevisionVerdict:
        """Re-evaluate this evidence for one target via the shared function.

        Args:
            target_revision: Merge or deployment SHA to test containment for.
            is_ancestor: Optional ancestry check for non-equal revisions.

        Returns:
            A verdict for ``target_revision`` over the same evidence.
        """
        return deployed_revision_verdict(
            target_revision,
            alias_revision=self.alias_revision,
            content_revision=self.content_revision,
            alias_error=self.alias_error,
            content_error=self.content_error,
            is_ancestor=is_ancestor,
        )

    def is_publishable_for(
        self,
        target_revision: str | None,
        *,
        is_ancestor: AncestorCheck | None = None,
    ) -> bool:
        """Report whether this evidence is publishable for one target.

        Args:
            target_revision: Merge or deployment SHA to test.
            is_ancestor: Optional ancestry check for non-equal revisions.

        Returns:
            ``True`` when both readers contain the target (see ``publishable``).
        """
        return self.for_target(target_revision, is_ancestor=is_ancestor).publishable


def _contains(
    target_revision: str | None,
    revision: str | None,
    is_ancestor: AncestorCheck | None,
) -> bool:
    """Report whether ``revision`` is or ancestry-contains ``target_revision``.

    Args:
        target_revision: Revision being tested; ``None`` asks only whether a
            verified revision exists.
        revision: Candidate alias/content revision.
        is_ancestor: Optional ``(target, revision)`` ancestry check.

    Returns:
        ``True`` only on equality, a positive ancestry answer, or a
        revision-exists answer for a ``None`` target.
    """
    if revision is None:
        return False
    if target_revision is None or target_revision == revision:
        return True
    return is_ancestor is not None and is_ancestor(target_revision, revision)


def deployed_revision_verdict(
    target_revision: str | None,
    *,
    alias_revision: str | None,
    content_revision: str | None,
    alias_error: str | None = None,
    content_error: str | None = None,
    is_ancestor: AncestorCheck | None = None,
) -> DeployedRevisionVerdict:
    """Decide deployed/publishable from alias and content evidence.

    This is the single deployed-revision decision function. Precedence:
    the alias API is deployment truth (``deployed``), the health build
    identity is content truth (``content_contains_target``), and repository
    HEAD is never consulted -- callers pass HEAD only as ``target_revision``
    when asking whether that trigger SHA is deployed, which still requires
    alias/content evidence to answer ``True``.

    Args:
        target_revision: Expected deployment SHA, merge SHA to test for
            containment, or ``None`` to ask whether any verified alias
            deployment exists.
        alias_revision: Verified alias SHA, or ``None`` when unknown.
        content_revision: Healthy health-endpoint build SHA, or ``None``.
        alias_error: Safe alias failure detail (unknown), distinct from a
            verified alias pointing elsewhere (known not-deployed).
        content_error: Safe health failure detail.
        is_ancestor: Optional ancestry check; equality always counts.

    Returns:
        The structured verdict. Alias errors are fail-closed.
    """
    alias_contains = alias_error is None and _contains(target_revision, alias_revision, is_ancestor)
    content_contains = content_error is None and _contains(
        target_revision, content_revision, is_ancestor
    )
    deployed = alias_contains
    publishable = deployed and content_contains
    evidence = (
        f"alias_error={alias_error}"
        if alias_error is not None
        else f"alias_revision={alias_revision or 'unknown'}"
        + f",alias_contains_target={str(alias_contains).lower()}",
        f"content_error={content_error}"
        if content_error is not None
        else f"content_revision={content_revision or 'unknown'}"
        + f",content_contains_target={str(content_contains).lower()}",
        f"target_revision={target_revision or 'any'}",
    )
    return DeployedRevisionVerdict(
        deployed=deployed,
        alias_revision=alias_revision,
        content_revision=content_revision,
        target_revision=target_revision,
        alias_error=alias_error,
        content_error=content_error,
        alias_contains_target=alias_contains,
        content_contains_target=content_contains,
        publishable=publishable,
        evidence=evidence,
    )


FetchVerdict = Callable[[str | None], DeployedRevisionVerdict]


def single_revision_verdict(
    target_revision: str | None,
    revision: str,
    *,
    is_ancestor: AncestorCheck,
) -> DeployedRevisionVerdict:
    """Map a legacy single-revision injection onto both verdict evidences.

    Args:
        target_revision: Target being evaluated, if any.
        revision: The one revision a legacy ``fetch_revision`` double returns.
        is_ancestor: Injectable ancestry check.

    Returns:
        A verdict treating ``revision`` as both alias and content evidence.
        Production callers use ``fetch_verdict``/the default loader, which
        read the alias API and health identity separately.
    """
    return deployed_revision_verdict(
        target_revision,
        alias_revision=revision,
        content_revision=revision,
        is_ancestor=is_ancestor,
    )


def require_verdict_evidence(verdict: DeployedRevisionVerdict) -> None:
    """Fail closed when alias or content evidence is missing or erroneous.

    Args:
        verdict: Loaded deployed-revision verdict.

    Raises:
        RecoveryError: Either reader failed or returned no revision.
    """
    if (
        verdict.alias_error is not None
        or verdict.content_error is not None
        or verdict.alias_revision is None
        or verdict.content_revision is None
    ):
        raise RecoveryError("deployed revision unavailable: " + "; ".join(verdict.evidence))


def verified_alias_sha(payload: object, project_id: str) -> str | None:
    """Return the SHA only when Vercel confirms the exact live production target.

    Args:
        payload: Decoded Vercel alias/deployment payload.
        project_id: Expected Vercel project id.

    Returns:
        The verified commit SHA, or ``None`` for any unverified payload.
    """
    if not isinstance(payload, Mapping):
        return None
    deployment = payload.get("deployment", payload)
    if not isinstance(deployment, Mapping):
        return None
    project = deployment.get("project")
    actual_project_id = deployment.get("projectId")
    if actual_project_id is None and isinstance(project, Mapping):
        actual_project_id = project.get("id")
    if actual_project_id != project_id:
        return None
    if (deployment.get("readyState") or deployment.get("state")) != "READY":
        return None
    if deployment.get("target") != "production" or deployment.get("aliasError") is not None:
        return None
    aliases = deployment.get("alias")
    if not isinstance(aliases, list) or PRODUCTION_ALIAS not in aliases:
        return None
    meta = deployment.get("meta")
    if not isinstance(meta, Mapping):
        return None
    if (
        meta.get("githubCommitRef") != "main"
        or meta.get("githubOrg") != EXPECTED_VERCEL_ORG
        or meta.get("githubRepo") != EXPECTED_VERCEL_REPO
    ):
        return None
    sha = meta.get("githubCommitSha")
    if not isinstance(sha, str) or SHA_PATTERN.fullmatch(sha) is None:
        return None
    return sha


def _load_alias_revision(
    *,
    token: str,
    team_id: str,
    project_id: str,
) -> tuple[str | None, str | None]:
    """Load the verified alias revision, capturing failures as error text.

    Args:
        token: Vercel API token.
        team_id: Vercel team id query value.
        project_id: Expected Vercel project id.

    Returns:
        ``(verified_sha, None)`` on success, otherwise ``(None, error)``
        where error distinguishes transport/config failure (unknown) from a
        payload that did not verify.
    """
    if not token or not team_id or not project_id:
        return None, "alias configuration missing"
    url = (
        f"{VERCEL_API_BASE}/v13/deployments/"
        + urllib.parse.quote(PRODUCTION_ALIAS, safe="")
        + "?"
        + urllib.parse.urlencode({"teamId": team_id})
    )
    request = urllib.request.Request(
        url,
        headers={"Authorization": f"Bearer {token}", "Accept": "application/json"},
    )
    try:
        with urllib.request.urlopen(request, timeout=15) as response:
            payload = json.load(response)
    except urllib.error.HTTPError as exc:
        return None, f"alias API HTTP {exc.code}"
    except (OSError, ValueError) as exc:
        return None, f"alias API {type(exc).__name__}"
    sha = verified_alias_sha(payload, project_id)
    if sha is None:
        return None, "alias did not verify as READY production for expected project"
    return sha, None


def fetch_alias_revision(
    *,
    token: str,
    team_id: str,
    project_id: str,
) -> str | None:
    """Return the verified alias SHA, or ``None`` when not verified.

    Args:
        token: Vercel API token.
        team_id: Vercel team id query value.
        project_id: Expected Vercel project id.

    Returns:
        The verified alias SHA or ``None`` (fail-closed callers that need the
        error distinction should use ``fetch_deployed_revision_verdict``).
    """
    sha, _error = _load_alias_revision(token=token, team_id=team_id, project_id=project_id)
    return sha


def fetch_deployed_revision_verdict(
    target_revision: str | None,
    *,
    health_url: str = PRODUCTION_HEALTH_URL,
    fetch_health_json: Callable[[str], object] = _read_url_json,
    is_ancestor: AncestorCheck | None = None,
    vercel_token: str | None = None,
    vercel_team_id: str | None = None,
    vercel_project_id: str | None = None,
    load_alias_revision: AliasLoader | None = None,
    load_content_revision: ContentLoader | None = None,
) -> DeployedRevisionVerdict:
    """Load alias and content evidence and return the shared verdict.

    Args:
        target_revision: Expected/merge SHA, or ``None`` for any-alias.
        health_url: Production health URL (content truth).
        fetch_health_json: Injectable health JSON loader.
        is_ancestor: Optional ancestry check for non-equal targets.
        vercel_token: Vercel token; defaults to ``VERCEL_TOKEN``.
        vercel_team_id: Vercel team id; defaults to ``VERCEL_ORG_ID``.
        vercel_project_id: Vercel project id; defaults to
            ``VERCEL_PROJECT_ID``.
        load_alias_revision: Injectable ``() -> (sha, error)`` alias loader.
        load_content_revision: Injectable ``() -> sha`` content loader.

    Returns:
        A fail-closed verdict: loader failures are captured in
        ``alias_error``/``content_error`` and never raise.
    """

    def default_alias_loader() -> tuple[str | None, str | None]:
        """Load alias evidence from the Vercel environment configuration."""
        return _load_alias_revision(
            token=vercel_token if vercel_token is not None else os.getenv("VERCEL_TOKEN", ""),
            team_id=(
                vercel_team_id if vercel_team_id is not None else os.getenv("VERCEL_ORG_ID", "")
            ),
            project_id=(
                vercel_project_id
                if vercel_project_id is not None
                else os.getenv("VERCEL_PROJECT_ID", "")
            ),
        )

    alias_loader: AliasLoader = (
        default_alias_loader if load_alias_revision is None else load_alias_revision
    )
    alias_revision, alias_error = alias_loader()

    content_revision: str | None
    content_error: str | None
    if load_content_revision is not None:
        content_revision, content_error = load_content_revision(), None
    else:
        try:
            content_revision = production_revision(fetch_health_json(health_url))
            content_error = None
        except RecoveryError as exc:
            content_revision, content_error = None, str(exc)

    return deployed_revision_verdict(
        target_revision,
        alias_revision=alias_revision,
        content_revision=content_revision,
        alias_error=alias_error,
        content_error=content_error,
        is_ancestor=is_ancestor,
    )


__all__ = [
    "EXPECTED_ORG",
    "EXPECTED_REPO",
    "EXPECTED_VERCEL_ORG",
    "EXPECTED_VERCEL_REPO",
    "PRODUCTION_ALIAS",
    "VERCEL_API_BASE",
    "AliasLoader",
    "ContentLoader",
    "DeployedRevisionVerdict",
    "FetchVerdict",
    "deployed_revision_verdict",
    "fetch_alias_revision",
    "fetch_deployed_revision_verdict",
    "require_verdict_evidence",
    "single_revision_verdict",
    "verified_alias_sha",
]
