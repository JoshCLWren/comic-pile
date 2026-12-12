import type { CustomCBLEntry, ReadingListPredecessorChange } from '../services/api-custom-cbl'

/** Entry projection needed to summarize a Reading List wait confirmation. */
export type ConfirmationEntry = Pick<
  CustomCBLEntry,
  'issue_id' | 'thread_id' | 'series_name' | 'issue_number' | 'status' | 'skipped' | 'gate'
>

/** Compact, intent-first copy for one wait confirmation dialog. */
export interface WaitConfirmationSummary {
  /** One decision-oriented question naming the list and, when clear, the series. */
  headline: string
  /** What the edit does, in list-local terms. */
  intentLines: string[]
  /** Grouped consequences for waits outside the skipped/restored entries. */
  waitLines: string[]
  /** What the edit explicitly does not change. */
  cautionLines: string[]
}

export interface WaitConfirmationInput {
  /** Exact server-provided predecessor changes; never rendered row by row. */
  changes: readonly ReadingListPredecessorChange[]
  /** Entries after the pending edit. */
  entries: readonly ConfirmationEntry[]
  /** Entries before the pending edit. */
  previousEntries: readonly ConfirmationEntry[]
  /** Reader-facing Reading List name. */
  listName: string
  /** Distinguishes a save confirmation from an Undo confirmation. */
  direction?: 'save' | 'undo'
  /** Whether the pending edit also changes strict/loose mode. */
  modeChanged?: boolean
}

function countOf(count: number, singular: string, plural = `${singular}s`): string {
  return `${count} ${count === 1 ? singular : plural}`
}

function joinClauses(clauses: readonly string[]): string {
  if (clauses.length <= 1) return clauses[0] ?? ''
  if (clauses.length === 2) return `${clauses[0]} and ${clauses[1]}`
  return `${clauses.slice(0, -1).join(', ')}, and ${clauses[clauses.length - 1]}`
}

/**
 * Reader-facing series labels, disambiguated when two volumes share a name.
 *
 * The same `(run N)` convention as the series skip controls keeps a summary
 * from implying that two same-named volumes are one series.
 */
function seriesLabels(entries: readonly ConfirmationEntry[]): Map<number, string> {
  const namesByThread = new Map<number, string>()
  for (const entry of entries) {
    if (!namesByThread.has(entry.thread_id)) namesByThread.set(entry.thread_id, entry.series_name)
  }
  const nameCounts = new Map<string, number>()
  for (const name of namesByThread.values()) nameCounts.set(name, (nameCounts.get(name) ?? 0) + 1)
  const runsByName = new Map<string, number>()
  const labels = new Map<number, string>()
  for (const [threadId, name] of namesByThread) {
    if ((nameCounts.get(name) ?? 0) <= 1) {
      labels.set(threadId, name)
      continue
    }
    const run = (runsByName.get(name) ?? 0) + 1
    runsByName.set(name, run)
    labels.set(threadId, `${name} (run ${run})`)
  }
  return labels
}

interface SkipGroup {
  threadId: number
  label: string
  changed: ConfirmationEntry[]
  seriesEntries: ConfirmationEntry[]
  fullyInState: boolean
}

function groupBySeries(
  changed: readonly ConfirmationEntry[],
  entries: readonly ConfirmationEntry[],
  labels: Map<number, string>,
  fullyInState: (seriesEntries: readonly ConfirmationEntry[]) => boolean,
): SkipGroup[] {
  const changedByThread = new Map<number, ConfirmationEntry[]>()
  for (const entry of changed) {
    const group = changedByThread.get(entry.thread_id)
    if (group) group.push(entry)
    else changedByThread.set(entry.thread_id, [entry])
  }
  return Array.from(changedByThread.entries()).map(([threadId, group]) => {
    const seriesEntries = entries.filter((entry) => entry.thread_id === threadId)
    return {
      threadId,
      label: labels.get(threadId) ?? group[0]?.series_name ?? 'this series',
      changed: group,
      seriesEntries,
      fullyInState: fullyInState(seriesEntries),
    }
  })
}

function changeKind(change: ReadingListPredecessorChange): 'new' | 'cleared' | 'changed' {
  const before = change.before_issue_ids.length
  const after = change.after_issue_ids.length
  if (before === 0 && after > 0) return 'new'
  if (before > 0 && after === 0) return 'cleared'
  return 'changed'
}

/**
 * Summarize a wait confirmation without exposing per-issue dependency rows.
 *
 * The exact `changes` payload stays available to the caller for the confirmed
 * write; this function deliberately returns only bounded, grouped copy. The
 * output is capped by construction at three intent lines, three wait lines and
 * three caution lines so large diffs cannot turn the dialog into a report.
 *
 * @param input - Exact changes, before/after entries, list name and direction.
 * @returns Intent-first headline plus bounded grouped detail lines.
 */
export function summarizeWaitConfirmation(input: WaitConfirmationInput): WaitConfirmationSummary {
  const direction = input.direction ?? 'save'
  const next = input.entries
  const previous = input.previousEntries
  const nextById = new Map(next.map((entry) => [entry.issue_id, entry]))
  const previousById = new Map(previous.map((entry) => [entry.issue_id, entry]))
  const labels = seriesLabels(next.length > 0 ? next : previous)

  const newlySkipped = next.filter(
    (entry) => entry.skipped && !(previousById.get(entry.issue_id)?.skipped ?? false),
  )
  const restored = next.filter(
    (entry) => !entry.skipped && (previousById.get(entry.issue_id)?.skipped ?? false),
  )
  const skipGroups = groupBySeries(
    newlySkipped,
    next,
    labels,
    (seriesEntries) => seriesEntries.every((entry) => entry.skipped),
  )
  const restoreGroups = groupBySeries(
    restored,
    next,
    labels,
    (seriesEntries) => seriesEntries.every((entry) => !entry.skipped),
  )

  const listLabel = input.listName.trim() || 'this Reading List'
  const seriesHeadline = (groups: readonly SkipGroup[], verb: string): string => {
    if (groups.length === 1) return `${verb} ${groups[0]?.label ?? 'this series'} in ${listLabel}?`
    if (groups.length === 2) return `${verb} ${groups[0]?.label} and ${groups[1]?.label} in ${listLabel}?`
    return `${verb} ${groups.length} series in ${listLabel}?`
  }

  let headline: string
  if (newlySkipped.length > 0 && restored.length === 0) {
    headline = skipGroups.every((group) => group.fullyInState)
      ? seriesHeadline(skipGroups, 'Skip')
      : `Skip ${countOf(newlySkipped.length, 'entry', 'entries')} in ${listLabel}?`
  } else if (restored.length > 0 && newlySkipped.length === 0) {
    headline = restoreGroups.every((group) => group.fullyInState)
      ? seriesHeadline(restoreGroups, 'Restore')
      : `Restore ${countOf(restored.length, 'entry', 'entries')} in ${listLabel}?`
  } else if (newlySkipped.length > 0) {
    headline = `Change skipped entries in ${listLabel}?`
  } else if (restored.length > 0) {
    headline = `Restore ${countOf(restored.length, 'entry', 'entries')} in ${listLabel}?`
  } else {
    const allNewWaits = input.changes.length > 0
      && input.changes.every((change) => changeKind(change) === 'new')
    headline = allNewWaits
      ? `Review new waits in ${listLabel}?`
      : direction === 'undo'
        ? `Review restored waits in ${listLabel}?`
        : `Review waiting changes in ${listLabel}?`
  }

  const intentLines: string[] = []
  if (newlySkipped.length > 0) {
    const read = newlySkipped.filter((entry) => entry.status === 'read').length
    const unread = newlySkipped.length - read
    const detail = `${read} already read, ${unread} unread`
    if (skipGroups.length === 1) {
      const group = skipGroups[0]!
      const remaining = group.seriesEntries.filter((entry) => !entry.skipped).length
      const remainder = remaining > 0
        ? `; ${countOf(remaining, 'entry', 'entries')} in this series stay active`
        : ''
      intentLines.push(`${countOf(newlySkipped.length, 'entry', 'entries')} in this list will be skipped (${detail})${remainder}.`)
    } else {
      intentLines.push(`${countOf(newlySkipped.length, 'entry', 'entries')} across ${skipGroups.length} series will be skipped in this list (${detail}).`)
    }
  }
  if (restored.length > 0) {
    const read = restored.filter((entry) => entry.status === 'read').length
    const unread = restored.length - read
    intentLines.push(`${countOf(restored.length, 'entry', 'entries')} will stop being skipped (${read} already read, ${unread} unread).`)
  }

  const commonNext = next.filter((entry) => previousById.has(entry.issue_id))
  const commonPrevious = previous.filter((entry) => nextById.has(entry.issue_id))
  const orderPreserved = commonNext.length === commonPrevious.length
    && commonNext.every((entry, index) => entry.issue_id === commonPrevious[index]?.issue_id)
  const added = next.filter((entry) => !previousById.has(entry.issue_id)).length
  const removed = previous.filter((entry) => !nextById.has(entry.issue_id)).length

  if ((newlySkipped.length > 0 || restored.length > 0) && orderPreserved && added === 0 && removed === 0) {
    intentLines.push('The other entries keep their order.')
  }

  const editClauses: string[] = []
  if (added > 0) editClauses.push(`adds ${countOf(added, 'entry', 'entries')}`)
  if (removed > 0) editClauses.push(`removes ${countOf(removed, 'entry', 'entries')}`)
  if (!orderPreserved && added === 0 && removed === 0) editClauses.push('reorders the list')
  if (input.modeChanged) editClauses.push('changes the wait mode')
  const gateChanged = next.filter((entry) => {
    const before = previousById.get(entry.issue_id)
    return before !== undefined && before.gate !== entry.gate
  }).length
  if (gateChanged > 0) editClauses.push(`changes wait settings for ${countOf(gateChanged, 'entry', 'entries')}`)
  if (editClauses.length > 0) {
    intentLines.push(`${direction === 'undo' ? 'This restore also' : 'This save also'} ${joinClauses(editClauses)}.`)
  }

  const waitLines: string[] = []
  const affectedIds = new Set([...newlySkipped, ...restored].map((entry) => entry.issue_id))
  const otherChanges = input.changes.filter((change) => !affectedIds.has(change.issue_id))
  const newWaits = otherChanges.filter((change) => changeKind(change) === 'new').length
  const clearedWaits = otherChanges.filter((change) => changeKind(change) === 'cleared').length
  const changedWaits = otherChanges.filter((change) => changeKind(change) === 'changed').length
  if (newWaits > 0) waitLines.push(`${countOf(newWaits, 'other issue', 'other issues')} will gain new waits.`)
  if (clearedWaits > 0) waitLines.push(`${countOf(clearedWaits, 'other issue', 'other issues')} will no longer wait.`)
  if (changedWaits > 0) waitLines.push(`${countOf(changedWaits, 'other issue', 'other issues')} will have different waits.`)

  const cautionLines: string[] = []
  if (newlySkipped.length > 0) {
    cautionLines.push('Skipping only affects this Reading List; it does not remove issues from your queue or collection.')
  }
  if (restored.length > 0) {
    cautionLines.push('Restoring only affects this Reading List; it does not add issues to your queue or collection.')
  }
  cautionLines.push('Read history and ratings are not changed.')
  if (input.changes.length > 0) {
    cautionLines.push('Other titles can still wait on prerequisites set outside this list; this does not resolve them.')
  }

  return { headline, intentLines, waitLines, cautionLines }
}
