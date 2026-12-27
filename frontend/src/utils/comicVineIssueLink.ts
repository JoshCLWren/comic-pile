export const COMICVINE_HOME_URL = 'https://comicvine.gamespot.com'
const COMICVINE_ISSUE_URL_PREFIX = `${COMICVINE_HOME_URL}/issue/`

/**
 * Normalize a confirmed ComicVine issue identifier to its canonical
 * `4000-<id>` path segment.
 *
 * Confirmed identities created through the identity endpoints store a bare
 * numeric id, while provider-imported identities already carry the `4000-`
 * issue prefix. Both shapes refer to the same ComicVine issue, so links must
 * normalize them without accepting arbitrary provider values.
 */
export function normalizeComicVineIssueId(value: string | null | undefined): string | null {
  const trimmed = value?.trim() ?? ''
  if (!trimmed) return null
  const match = /^(?:4000-)?([1-9]\d*)$/.exec(trimmed)
  return match ? `4000-${match[1]}` : null
}

/**
 * Canonical public ComicVine issue URL for a confirmed identity, or null when
 * the stored identifier is not a valid positive ComicVine issue id.
 */
export function comicVineIssueUrl(value: string | null | undefined): string | null {
  const normalized = normalizeComicVineIssueId(value)
  return normalized ? `${COMICVINE_ISSUE_URL_PREFIX}${normalized}/` : null
}
