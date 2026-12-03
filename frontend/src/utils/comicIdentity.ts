import type {
  ComicVineComicPileMatch,
  ComicVineIssueIntelligence,
  ComicVineRelatedIssue,
} from '../services/api-comicvine'

export interface ComicIdentity {
  primary: string
  secondary: string | null
}

/**
 * Collect the canonical issue ids referenced by an exact issue's related
 * metadata, in provider order.
 */
export function collectRelatedIssueIds(
  metadata: ComicVineIssueIntelligence | null | undefined,
): number[] {
  if (!metadata) return []
  const ids: number[] = []
  const collect = (related: ComicVineRelatedIssue) => {
    for (const match of related.comicpile_matches) ids.push(match.issue_id)
  }
  for (const arc of metadata.story_arcs) {
    for (const related of arc.related_issues) collect(related)
  }
  for (const group of metadata.related_characters ?? []) {
    for (const related of group.related_issues) collect(related)
  }
  for (const group of metadata.related_teams ?? []) {
    for (const related of group.related_issues) collect(related)
  }
  for (const group of metadata.related_creators ?? []) {
    for (const related of group.related_issues) collect(related)
  }
  return ids
}

/**
 * Attempts to extract a series name from a ComicPile thread title.
 *
 * Thread titles follow the pattern "Series Name #N". This returns
 * everything before the last ` #` segment, or null when the title
 * doesn't match the expected pattern.
 */
function seriesNameFromThreadTitle(title: string): string | null {
  const hashIndex = title.lastIndexOf(' #')
  if (hashIndex <= 0) return null
  const candidate = title.slice(0, hashIndex).trim()
  return candidate.length > 0 ? candidate : null
}

/**
 * Extracts the canonical comic identity from a ComicVine related issue.
 * Primary format: "Series Name #125"
 * Secondary: Issue title (if available)
 * Falls back to ComicVine issue ID when no human-readable identity exists;
 * shows a neutral label only when even the provider ID is unavailable.
 *
 * When `series_name` is missing but comicpile matches exist, the series name
 * is recovered from the thread title (e.g. "Annihilation: Nova #1" → "Annihilation: Nova").
 */
export function extractComicIdentity(
  issue: ComicVineRelatedIssue,
  matches?: ComicVineComicPileMatch[],
): ComicIdentity {
  let seriesName = issue.series_name?.trim() || ''
  const issueNumber = issue.issue_number?.trim() || ''
  const title = issue.name?.trim() || null

  if (!seriesName && issueNumber && matches && matches.length > 0) {
    const fromThread = seriesNameFromThreadTitle(matches[0].thread_title)
    if (fromThread) seriesName = fromThread
  }

  let primary: string
  if (seriesName && issueNumber) {
    primary = `${seriesName} #${issueNumber}`
  } else if (seriesName) {
    primary = seriesName
  } else if (issueNumber) {
    primary = `#${issueNumber}`
  } else if (title) {
    primary = title
  } else if (issue.comicvine_issue_id) {
    primary = `ComicVine issue ${issue.comicvine_issue_id}`
  } else {
    primary = 'Untitled ComicVine issue'
  }

  return {
    primary,
    secondary: title && title !== primary ? title : null,
  }
}

/**
 * Determines the display state for a story-arc member.
 */
export type MemberState = 'read' | 'unread' | 'missing'

export function getMemberState(issue: ComicVineRelatedIssue): MemberState {
  if (issue.comicpile_matches.length === 0) {
    return 'missing'
  }
  if (issue.comicpile_matches.some((m) => m.status === 'unread')) {
    return 'unread'
  }
  return 'read'
}

/**
 * Gets the state label for display.
 */
export function getStateLabel(state: MemberState): string {
  switch (state) {
    case 'read':
      return 'Read'
    case 'unread':
      return 'Unread'
    case 'missing':
      return 'Not in ComicPile'
  }
}

/**
 * Normalizes a story-arc display name.
 * Strips common redundant suffixes, collapses whitespace, and title-cases
 * the result for consistent presentation.
 */
export function normalizeArcName(name: string): string {
  let normalized = name.trim()
  normalized = normalized.replace(/\s*\(storyline\)\s*$/i, '')
  normalized = normalized.replace(/\s*\(collect(?:ion|ed)\)\s*$/i, '')
  normalized = normalized.replace(/\s*\(trade paperback\)\s*$/i, '')
  normalized = normalized.replace(/\s*\(hardcover\)\s*$/i, '')
  normalized = normalized.replace(/\s*\(omnibus\)\s*$/i, '')
  normalized = normalized.replace(/\s{2,}/g, ' ')
  return normalized.trim()
}

/**
 * Gets the state color class for display.
 */
export function getStateColorClass(state: MemberState): string {
  switch (state) {
    case 'read':
      return 'text-[var(--theme-success)]'
    case 'unread':
      return 'text-[var(--theme-comic-accent)]'
    case 'missing':
      return 'text-[var(--theme-error)]'
  }
}

export interface ArcNeighborAnchors {
  anchorBeforeThreadId: number | null
  anchorAfterThreadId: number | null
}

/**
 * Finds the story-arc neighbors surrounding a missing member.
 *
 * Walks outward from `missingIndex` through the arc's canonical issue order
 * and returns the first present member's ComicPile thread ID on each side.
 * These anchors let the import flow insert the new thread between the
 * surrounding arc members instead of blindly appending. Members with no
 * ComicPile match (or matches without a thread) are skipped.
 */
export function computeArcNeighborAnchors(
  relatedIssues: ComicVineRelatedIssue[],
  missingIndex: number,
): ArcNeighborAnchors {
  const firstThreadId = (issue: ComicVineRelatedIssue): number | null =>
    issue.comicpile_matches.find((match) => Number.isFinite(match.thread_id))?.thread_id ?? null

  let anchorBeforeThreadId: number | null = null
  for (let i = missingIndex - 1; i >= 0; i--) {
    const threadId = firstThreadId(relatedIssues[i])
    if (threadId !== null) {
      anchorBeforeThreadId = threadId
      break
    }
  }

  let anchorAfterThreadId: number | null = null
  for (let i = missingIndex + 1; i < relatedIssues.length; i++) {
    const threadId = firstThreadId(relatedIssues[i])
    if (threadId !== null) {
      anchorAfterThreadId = threadId
      break
    }
  }

  return { anchorBeforeThreadId, anchorAfterThreadId }
}