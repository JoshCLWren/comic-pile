# ruff: noqa: E402, F401, F403, F405
"""Release recovery helper module."""
from __future__ import annotations

import sys
from pathlib import Path
_ROOT = Path(__file__).resolve().parents[1]
if str(_ROOT) not in sys.path:
    sys.path.insert(0, str(_ROOT))

from scripts.release_recovery_common import (
    AncestorCheck,
    Callable,
    CoverageLookup,
    DEFAULT_LOOKBACK_HOURS,
    DISCOVERY_PAGE_SIZE,
    FetchJson,
    GITHUB_API_BASE,
    JsonObject,
    LedgerLookup,
    MAX_ANCHOR_AGE_HOURS,
    MAX_ANCHOR_DISCOVERY_PAGES,
    MAX_CANDIDATE_BYTES,
    MAX_DISCOVERY_PAGES,
    MAX_LOOKBACK_HOURS,
    NATIVE_BUILD_PACKAGE,
    PRODUCTION_HEALTH_URL,
    Path,
    RecoveryError,
    SHA_PATTERN,
    SelectionError,
    Sequence,
    Source,
    TEST_DIRECTORY_SEGMENTS,
    TEST_FILE_PATTERN,
    UTC,
    _ROOT,
    _as_object,
    _parse_timestamp,
    annotations,
    argparse,
    copy,
    dataclass,
    datetime,
    importlib,
    json,
    os,
    parse_anchor,
    re,
    subprocess,
    sys,
    timedelta,
    urllib,
)  # noqa: F401

def _read_json(request: urllib.request.Request, source: str) -> object:
    """Perform one bounded JSON GET.

    Args:
        request: Fully prepared request.
        source: Safe, human-readable request kind.

    Returns:
        The decoded JSON payload.

    Raises:
        RecoveryError: The request failed or did not return valid JSON.
    """
    try:
        with urllib.request.urlopen(request, timeout=30) as response:
            return json.loads(response.read().decode())
    except urllib.error.HTTPError as exc:
        raise RecoveryError(f"{source} request failed: HTTP {exc.code}") from exc
    except (urllib.error.URLError, TimeoutError) as exc:
        raise RecoveryError(f"{source} request failed: {type(exc).__name__}") from exc
    except (UnicodeDecodeError, json.JSONDecodeError) as exc:
        raise RecoveryError(f"{source} returned invalid JSON") from exc


def _read_url_json(url: str) -> object:
    """Read one JSON document from an absolute URL.

    Args:
        url: Absolute HTTP URL.

    Returns:
        The decoded JSON payload.
    """
    return _read_json(
        urllib.request.Request(url, headers={"Accept": "application/json"}),
        "Production health",
    )


def _github_request(
    url: str,
    *,
    read_json: Callable[[urllib.request.Request, str], object] | None = None,
) -> object:
    """Read one absolute GitHub REST URL with the workflow token when available.

    Args:
        url: Absolute URL under the GitHub API base.
        read_json: Injectable loader for the fully constructed HTTP request.

    Returns:
        The decoded GitHub response.

    Raises:
        RecoveryError: The URL is outside the GitHub API base.
    """
    if not url.startswith(f"{GITHUB_API_BASE}/"):
        raise RecoveryError("GitHub API request must target the GitHub API base")
    default_read_json = _read_json
    try:
        import scripts.release_recovery as _facade

        default_read_json = getattr(_facade, "_read_json", default_read_json)
    except Exception:  # pragma: no cover - import ordering fallback
        pass
    loader = default_read_json if read_json is None else read_json
    headers = {
        "Accept": "application/vnd.github+json",
        "User-Agent": "ComicPile-release-recovery",
        "X-GitHub-Api-Version": "2022-11-28",
    }
    token = os.getenv("GH_TOKEN", "").strip()
    if token:
        headers["Authorization"] = f"Bearer {token}"
    return loader(urllib.request.Request(url, headers=headers), "GitHub API")


def _repository_parts(repository: str) -> tuple[str, str]:
    """Split and URL-quote an ``owner/name`` repository identifier.

    Args:
        repository: ``owner/name`` repository identifier.

    Returns:
        The quoted owner and name.

    Raises:
        RecoveryError: The identifier is not in ``owner/name`` form.
    """
    parts = repository.split("/")
    if len(parts) != 2 or not all(parts):
        raise RecoveryError("repository must use owner/name form")
    return (
        urllib.parse.quote(parts[0], safe=""),
        urllib.parse.quote(parts[1], safe=""),
    )


def _source_from_pull(item: object) -> Source | None:
    """Build a merged main source from a pull payload, or ``None``.

    Args:
        item: One GitHub pull response item.

    Returns:
        The exact source identity when the pull has usable provenance.
    """
    if not isinstance(item, dict):
        return None
    base = item.get("base")
    number = item.get("number")
    merged_at = item.get("merged_at")
    merge_sha = item.get("merge_commit_sha")
    title = item.get("title")
    if not isinstance(base, dict) or base.get("ref") != "main":
        return None
    if (
        not isinstance(number, int)
        or isinstance(number, bool)
        or number < 1
        or not isinstance(merged_at, str)
        or not isinstance(merge_sha, str)
        or SHA_PATTERN.fullmatch(merge_sha) is None
        or not isinstance(title, str)
    ):
        return None
    return Source(number, merged_at, merge_sha, title)


def _fetch_one(
    repository: str,
    number: int,
    request_json: FetchJson = _github_request,
) -> Source:
    """Fetch the exact source identity for one merged pull request.

    Args:
        repository: ``owner/name`` repository identifier.
        number: Pull request number.
        request_json: Injectable JSON loader.

    Returns:
        The merged source identity.

    Raises:
        RecoveryError: The pull is not a merged main PR with valid provenance.
    """
    owner, name = _repository_parts(repository)
    source = _source_from_pull(
        request_json(f"{GITHUB_API_BASE}/repos/{owner}/{name}/pulls/{number}")
    )
    if source is None:
        raise RecoveryError(
            f"PR #{number} is not a merged main PR with valid source provenance"
        )
    return source


def _discover(
    repository: str,
    *,
    since_hours: int,
    request_json: FetchJson = _github_request,
    since: datetime | None = None,
) -> list[Source]:
    """List merged main pull requests inside a bounded recent window.

    Args:
        repository: ``owner/name`` repository identifier.
        since_hours: Lookback in hours, bounded to 1..168. Used only when an
            explicit ``since`` anchor is not supplied.
        request_json: Injectable JSON loader.
        since: Explicit bounded window anchor. When present, it replaces the
            relative lookback cutoff so an older gap stays reachable.

    Returns:
        Merged sources ordered oldest first.

    Raises:
        RecoveryError: The window exceeded its page bound.
    """
    if since_hours < 1 or since_hours > MAX_LOOKBACK_HOURS:
        raise RecoveryError(
            f"recovery lookback must be between 1 and {MAX_LOOKBACK_HOURS} hours"
        )
    if since is not None and since.tzinfo is None:
        raise RecoveryError("recovery anchor must include a timezone")
    cutoff = since if since is not None else datetime.now(UTC) - timedelta(hours=since_hours)
    owner, name = _repository_parts(repository)
    merged: dict[int, Source] = {}
    page_limit = (
        MAX_ANCHOR_DISCOVERY_PAGES if since is not None else MAX_DISCOVERY_PAGES
    )
    for page in range(1, page_limit + 1):
        params = {
            "state": "closed",
            "base": "main",
            "sort": "updated",
            "direction": "desc",
            "per_page": DISCOVERY_PAGE_SIZE,
            "page": page,
        }
        if since is not None:
            # Server-side updated_at filtering keeps the anchored window inside
            # its age bound and avoids paging through unrelated older PRs.
            params["since"] = since.isoformat()
        query = urllib.parse.urlencode(params)
        result = request_json(f"{GITHUB_API_BASE}/repos/{owner}/{name}/pulls?{query}")
        if not isinstance(result, list):
            raise RecoveryError("GitHub pull discovery response must be a list")
        last_updated: datetime | None = None
        for item in result:
            source = _source_from_pull(item)
            if source is not None and _parse_timestamp(source.merged_at) >= cutoff:
                merged[source.number] = source
            if isinstance(item, dict) and isinstance(item.get("updated_at"), str):
                last_updated = _parse_timestamp(str(item["updated_at"]))
        if len(result) < DISCOVERY_PAGE_SIZE or (
            last_updated is not None and last_updated <= cutoff
        ):
            break
    else:
        boundary = "bounded anchor window" if since is not None else "bounded lookback"
        raise RecoveryError(
            f"merged-PR discovery exceeded its {boundary}; no source selected"
        )
    return sorted(
        merged.values(),
        key=lambda source: (_parse_timestamp(source.merged_at), source.number),
    )


def production_revision(payload: object) -> str:
    """Return the native production revision from a healthy identity response.

    Args:
        payload: Decoded ``/api/v2/health`` response.

    Returns:
        The deployed revision SHA.

    Raises:
        RecoveryError: The response is not a healthy native build identity.
    """
    body = _as_object(payload, "production health response")
    if body.get("status") != "ok":
        raise RecoveryError("production health response is not healthy")
    build = _as_object(body.get("build"), "production build identity")
    if build.get("package") != NATIVE_BUILD_PACKAGE:
        raise RecoveryError("production health response lacks the native build identity")
    revision = build.get("revision")
    if not isinstance(revision, str) or SHA_PATTERN.fullmatch(revision) is None:
        raise RecoveryError("production health response lacks a valid deployed revision")
    return revision


def fetch_production_revision(
    health_url: str = PRODUCTION_HEALTH_URL,
    fetch_json: FetchJson = _read_url_json,
) -> str:
    """Read the live production revision from the public health endpoint.

    Args:
        health_url: Production health URL.
        fetch_json: Injectable JSON loader.

    Returns:
        The deployed revision SHA.
    """
    return production_revision(fetch_json(health_url))


def git_is_ancestor(ancestor: str, descendant: str) -> bool:
    """Report whether one git commit is contained in another.

    Args:
        ancestor: Candidate merge commit SHA.
        descendant: Deployed revision SHA.

    Returns:
        ``True`` when the merge is in the deployed revision.

    Raises:
        RecoveryError: Git could not answer the ancestry question.
    """
    result = subprocess.run(
        ["git", "merge-base", "--is-ancestor", ancestor, descendant],
        check=False,
        capture_output=True,
        text=True,
        timeout=30,
    )
    if result.returncode == 0:
        return True
    if result.returncode == 1:
        return False
    raise RecoveryError(f"git ancestry check failed: {result.stderr.strip()[:300]}")


def deployed_sources(
    sources: Sequence[Source],
    live_sha: str,
    is_ancestor: AncestorCheck = git_is_ancestor,
) -> list[Source]:
    """Keep only merged PRs contained in the actual live production revision.

    Args:
        sources: Merged sources from a bounded discovery pass.
        live_sha: Deployed revision SHA.
        is_ancestor: Injectable ancestry check.

    Returns:
        Deployed sources in their original order.
    """
    return [source for source in sources if is_ancestor(source.merge_commit_sha, live_sha)]


def verify_deployed(
    merge_sha: str,
    *,
    health_url: str = PRODUCTION_HEALTH_URL,
    fetch_revision: Callable[[str], str] = fetch_production_revision,
    is_ancestor: AncestorCheck = git_is_ancestor,
) -> str:
    """Re-prove a merge is live in production before using a database credential.

    Args:
        merge_sha: Merge commit SHA being published.
        health_url: Production health URL.
        fetch_revision: Injectable deployed-revision loader.
        is_ancestor: Injectable ancestry check.

    Returns:
        The deployed revision SHA.

    Raises:
        RecoveryError: Production is unhealthy or no longer contains the merge.
    """
    live_sha = fetch_revision(health_url)
    if not is_ancestor(merge_sha, live_sha):
        raise RecoveryError(
            f"merge {merge_sha} is not contained in deployed revision {live_sha}"
        )
    return live_sha



__all__ = [name for name in globals() if not name.startswith("__")]
