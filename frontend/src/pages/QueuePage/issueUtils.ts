import type { Issue } from '../../types'
import type { IssueEditAliasOffer, IssueEditPreviewResponse } from '../../services/api-issues'
import type { IssueMutation } from './types'

export function reorderIssuesForDrop(
  issues: Issue[],
  draggedIssueId: number,
  targetIssueId: number
): Issue[] {
  const draggedIndex = issues.findIndex((issue) => issue.id === draggedIssueId)
  const targetIndex = issues.findIndex((issue) => issue.id === targetIssueId)

  if (draggedIndex === -1 || targetIndex === -1 || draggedIndex === targetIndex) {
    return issues
  }

  const nextIssues = [...issues]
  const draggedIssue = nextIssues.splice(draggedIndex, 1)[0]
  const targetIndexAfterRemoval = nextIssues.findIndex((issue) => issue.id === targetIssueId)
  nextIssues.splice(targetIndexAfterRemoval + 1, 0, draggedIssue)
  return nextIssues
}

export function moveIssueByStep(
  issues: Issue[],
  issueId: number,
  direction: 'up' | 'down'
): Issue[] {
  const issueIndex = issues.findIndex((issue) => issue.id === issueId)
  if (issueIndex === -1) {
    return issues
  }

  const targetIndex = direction === 'up' ? issueIndex - 1 : issueIndex + 1
  if (targetIndex < 0 || targetIndex >= issues.length) {
    return issues
  }

  const nextIssues = [...issues]
  const movedIssue = nextIssues.splice(issueIndex, 1)[0]
  nextIssues.splice(targetIndex, 0, movedIssue)
  return nextIssues
}

export function normalizeIssueOrder(issues: Issue[], issueIds: number[]): number[] {
  const existingIssueIds = new Set(issues.map((issue) => issue.id))
  const normalizedIssueIds: number[] = []
  const seenIssueIds = new Set<number>()

  for (const issueId of issueIds) {
    if (!existingIssueIds.has(issueId) || seenIssueIds.has(issueId)) {
      continue
    }
    normalizedIssueIds.push(issueId)
    seenIssueIds.add(issueId)
  }

  for (const issue of issues) {
    if (!seenIssueIds.has(issue.id)) {
      normalizedIssueIds.push(issue.id)
    }
  }

  return normalizedIssueIds
}

export function applyIssueMutation(issues: Issue[], mutation: IssueMutation): Issue[] {
  switch (mutation.type) {
    case 'toggle':
      return issues.map((issue) => (
        issue.id === mutation.issueId
          ? {
              ...issue,
              status: mutation.nextStatus,
              read_at: mutation.nextStatus === 'read' ? new Date().toISOString() : null,
            }
          : issue
      ))
    case 'delete':
      return issues.filter((issue) => issue.id !== mutation.issueId)
    case 'reorder': {
      const normalizedIssueIds = normalizeIssueOrder(issues, mutation.issueIds)
      const issueMap = new Map(issues.map((issue) => [issue.id, issue]))
      return normalizedIssueIds
        .map((issueId) => issueMap.get(issueId))
        .filter((issue): issue is Issue => issue !== undefined)
    }
    case 'create':
      // Create mutations don't alter the local list optimistically; pending
      // creates are displayed separately via getPendingCreates(). The server
      // response on flush provides the real issues.
      return issues
  }
}

export function applyIssueMutations(issues: Issue[], mutations: IssueMutation[]): Issue[] {
  return mutations.reduce((currentIssues, mutation) => applyIssueMutation(currentIssues, mutation), issues)
}

export function getPendingIssueIds(mutations: IssueMutation[], type: 'delete' | 'toggle'): Set<number> {
  const pendingIssueIds = new Set<number>()

  for (const mutation of mutations) {
    if (mutation.type === type) {
      pendingIssueIds.add(mutation.issueId)
    }
  }

  return pendingIssueIds
}

/** Pending create ranges in the mutation queue, for draft-mode display. */
export function getPendingCreates(mutations: IssueMutation[]): string[] {
  const ranges: string[] = []
  for (const mutation of mutations) {
    if (mutation.type === 'create') {
      ranges.push(mutation.issueRange)
    }
  }
  return ranges
}

/** Requested numbers the server offered as aliases and the reader accepted. */
export function acceptedAliasOffers(
  response: IssueEditPreviewResponse,
  accepted: string[],
): IssueEditAliasOffer[] {
  return (response.alias_offers ?? []).filter(
    (offer) => accepted.includes(offer.requested_issue_number),
  )
}

/**
 * Explanation for a confirmed preview whose only requested numbers were
 * accepted aliases, or `null` when something is still created (#6596).
 *
 * Accepting an alias is a source-preserving no-op: the number keeps its
 * identity mapping in the series that already holds it, so no issue is created
 * here. Queueing the create anyway staged a "+1 (pending)" chip for an issue
 * Save could never produce, which left the accepted alias invisible in the
 * thread and missing from Edit Series. Report what actually happened instead.
 */
export function acceptedAliasSkipNotice(
  response: IssueEditPreviewResponse,
  accepted: string[],
  addedIssueNumbers: string[],
): string | null {
  const offers = acceptedAliasOffers(response, accepted)
  if (offers.length === 0 || addedIssueNumbers.length > 0) {
    return null
  }
  const detail = offers
    .map(
      (offer) =>
        `#${offer.requested_issue_number} stays in ${offer.series_title} #${offer.existing_issue_number}`,
    )
    .join('; ')
  return (
    `Nothing was added to this series. ${detail}. The accepted alias skips the number ` +
    'instead of creating a hidden issue, so there is nothing to save or remove here.'
  )
}
