import type {
  CustomCBLEntry,
  CustomCBLIssueSearchResult,
  CustomCBL,
  CustomCBLWrite,
  ReadingListEntryIntent,
  ReadingListGate,
  ReadingListMode,
  ReadingListPredecessorChange,
} from '../services/api-custom-cbl'
import { decodeCustomCBLError, describeCyclePath, type CustomCBLErrorDetail } from '../utils/readingListAuthoring'
import { getApiErrorStatus } from '../utils/apiError'

const DEFAULT_GATE: ReadingListGate = 'none'
/** Default reading mode a new or mode-less persisted list is treated as. */
export const DEFAULT_MODE: ReadingListMode = 'loose'

export function normalizePositions(entries: CustomCBLEntry[]): CustomCBLEntry[] {
  return entries.map((entry, position) => ({
    ...entry,
    position,
    is_checkpoint: Boolean(entry.is_checkpoint),
    skipped: Boolean(entry.skipped),
    gate: entry.gate ?? DEFAULT_GATE,
  }))
}

export function draftEntry(result: CustomCBLIssueSearchResult, position: number): CustomCBLEntry {
  return {
    id: -result.issue_id,
    position,
    issue_id: result.issue_id,
    thread_id: result.thread_id,
    series_name: result.series_name,
    issue_number: result.issue_number,
    status: result.status,
    is_checkpoint: false,
    gate: DEFAULT_GATE,
    skipped: false,
  }
}

/**
 * Adopt a committed direct read/unread into staged Reading List entries.
 *
 * A direct issue write changes global read state, not the list record. The
 * editor deliberately keeps its seeded draft instead of re-seeding from a
 * background detail refetch, so only the read status may be reconciled here;
 * gate, skip, checkpoint, order and unsaved intent remain editor-owned.
 *
 * @param entries - Currently staged entries.
 * @param issueId - Canonical issue id from the committed direct receipt.
 * @param status - Committed read status (`read` or `unread`).
 * @returns The original array when nothing changes, otherwise a copy with the
 * reconciled status.
 */
export function reconcileEntryReadStatus(
  entries: CustomCBLEntry[],
  issueId: number,
  status: string,
): CustomCBLEntry[] {
  if (status !== 'read' && status !== 'unread') return entries
  if (!entries.some((entry) => entry.issue_id === issueId && entry.status !== status)) return entries
  return entries.map((entry) => entry.issue_id === issueId ? { ...entry, status } : entry)
}

export function sameEntries(left: CustomCBLEntry[], right: CustomCBLEntry[]): boolean {
  return (
    left.length === right.length &&
    left.every((entry, index) => {
      const other = right[index]
      return (
        other !== undefined &&
        entry.issue_id === other.issue_id &&
        entry.gate === (other.gate ?? DEFAULT_GATE) &&
        entry.skipped === (other.skipped ?? false) &&
        Boolean(entry.is_checkpoint) === Boolean(other.is_checkpoint)
      )
    })
  )
}

/**
 * Reconcile server-owned series titles into an in-progress draft (#5862).
 *
 * A Thread rename committed in another tab changes `series_name` on the
 * Reading List's entries. Draft order, gates, and skips are local edits, so
 * only the display title is replaced from fresh server data; returning the
 * original array when nothing changed avoids needless re-renders.
 */
export function reconcileEntryTitles(
  local: CustomCBLEntry[],
  server: readonly CustomCBLEntry[],
): CustomCBLEntry[] {
  const titles = new Map<number, string>()
  for (const entry of server) titles.set(entry.issue_id, entry.series_name)
  let changed = false
  const next = local.map((entry) => {
    const title = titles.get(entry.issue_id)
    if (title === undefined || title === entry.series_name) return entry
    changed = true
    return { ...entry, series_name: title }
  })
  return changed ? next : local
}

export function checkpointTargetsFor(entries: readonly CustomCBLEntry[]): Record<number, number[]> | null {
  const targets: Record<number, number[]> = {}
  for (const entry of entries) {
    const values = entry.checkpoint_target_issue_ids
    if (entry.is_checkpoint && values && values.length > 0) {
      targets[entry.issue_id] = [...values]
    }
  }
  return Object.keys(targets).length > 0 ? targets : null
}

export function buildWritePayload(
  name: string,
  description: string,
  mode: ReadingListMode,
  entries: CustomCBLEntry[],
  confirmed: ReadingListPredecessorChange[] | null,
  checkpointTargets: Record<number, number[]> | null = null,
  expectedUpdatedAt: string | null = null,
): CustomCBLWrite {
  const issueIds: number[] = []
  const checkpointIds: number[] = []
  const entryIntents: Record<number, ReadingListEntryIntent> = {}
  for (const entry of entries) {
    issueIds.push(entry.issue_id)
    if (entry.is_checkpoint) checkpointIds.push(entry.issue_id)
    entryIntents[entry.issue_id] = { gate: entry.gate, skipped: entry.skipped }
  }
  const payload: CustomCBLWrite = {
    name: name.trim(),
    description: description.trim() || null,
    mode,
    issue_ids: issueIds,
    entry_intents: entryIntents,
    checkpoint_issue_ids: checkpointIds,
  }
  if (confirmed) payload.confirmed_predecessor_changes = confirmed
  const targets = checkpointTargets ?? checkpointTargetsFor(entries)
  if (targets) payload.checkpoint_targets = targets
  if (expectedUpdatedAt) payload.expected_updated_at = expectedUpdatedAt
  return payload
}

export function messageFor(error: unknown, fallback: string): string {
  const detail = decodeCustomCBLError(error)
  if (detail.message) return detail.message
  if (error instanceof Error && error.message) return error.message
  return fallback
}


export interface SemanticPreviewChange {
  issueId: number
  label: string
  isNew: boolean
  moved: boolean
  oldPosition: number | null
  newPosition: number
  oldPrev: string | null
  newPrev: string | null
  oldWait: string[]
  newWait: string[]
}

export interface SemanticPreview {
  changed: SemanticPreviewChange[]
  totalChanged: number
  oldFirstUnread: string | null
  newFirstUnread: string | null
}

export function computeSemanticPreview(
  entries: CustomCBLEntry[],
  persisted: CustomCBL | null,
  dirty: boolean,
  requirements: Map<number, number[]>,
  persistedRequirements: Map<number, number[]>,
): SemanticPreview | null {
  if (!persisted || !dirty) return null
  const oldEntries = persisted.entries
  const oldIndexById = new Map(oldEntries.map((entry, index) => [entry.issue_id, index]))
  const oldFirstUnread = oldEntries.find((entry) => !entry.skipped && entry.status === 'unread')
  const newFirstUnread = entries.find((entry) => !entry.skipped && entry.status === 'unread')
  const labelFor = (issueId: number): string => {
    const entry = entries.find((candidate) => candidate.issue_id === issueId)
      ?? oldEntries.find((candidate) => candidate.issue_id === issueId)
    return entry ? `${entry.series_name} #${entry.issue_number}` : `Issue #${issueId}`
  }
  const changed = entries.flatMap((entry, index) => {
    const oldIndex = oldIndexById.get(entry.issue_id)
    const oldEntry = oldIndex !== undefined ? oldEntries[oldIndex] : undefined
    const isNew = !oldEntry
    const moved = oldIndex !== undefined && oldIndex !== index
    const waitChanged = JSON.stringify(requirements.get(entry.issue_id) ?? []) !== JSON.stringify(persistedRequirements.get(entry.issue_id) ?? [])
    const gateChanged = oldEntry ? (oldEntry.gate ?? DEFAULT_GATE) !== entry.gate || Boolean(oldEntry.skipped) !== entry.skipped : false
    if (!isNew && !moved && !waitChanged && !gateChanged) return []
    const oldPrev = oldIndex !== undefined && oldIndex > 0 ? oldEntries[oldIndex - 1] : null
    const newPrev = index > 0 ? entries[index - 1] : null
    return [{
      issueId: entry.issue_id,
      label: `${entry.series_name} #${entry.issue_number}`,
      isNew,
      moved,
      oldPosition: oldIndex !== undefined ? oldIndex + 1 : null,
      newPosition: index + 1,
      oldPrev: oldPrev ? `${oldPrev.series_name} #${oldPrev.issue_number}` : null,
      newPrev: newPrev ? `${newPrev.series_name} #${newPrev.issue_number}` : null,
      oldWait: (persistedRequirements.get(entry.issue_id) ?? []).map(labelFor),
      newWait: (requirements.get(entry.issue_id) ?? []).map(labelFor),
    }]
  })
  return {
    changed: changed.slice(0, 20),
    totalChanged: changed.length,
    oldFirstUnread: oldFirstUnread ? `${oldFirstUnread.series_name} #${oldFirstUnread.issue_number}` : null,
    newFirstUnread: newFirstUnread ? `${newFirstUnread.series_name} #${newFirstUnread.issue_number}` : null,
  }
}

export function moveEntryRelativeToEntry(
  entries: CustomCBLEntry[],
  sourceIndex: number,
  targetPosition: number,
  placement: 'before' | 'after',
): { entries: CustomCBLEntry[]; finalIndex: number } | null {
  if (!Number.isSafeInteger(targetPosition) || targetPosition < 1 || targetPosition > entries.length) return null
  if (sourceIndex < 0 || sourceIndex >= entries.length) return null
  const targetIndex = targetPosition - 1
  if (sourceIndex === targetIndex) return null
  const next = [...entries]
  const [moved] = next.splice(sourceIndex, 1)
  if (!moved) return null
  let insertAtIndex = targetIndex
  if (sourceIndex < targetIndex) insertAtIndex = targetIndex - 1
  if (placement === 'after') insertAtIndex += 1
  insertAtIndex = Math.max(0, Math.min(next.length, insertAtIndex))
  next.splice(insertAtIndex, 0, moved)
  const finalIndex = Math.max(0, Math.min(entries.length - 1, insertAtIndex))
  return { entries: normalizePositions(next), finalIndex }
}

export function findMatchedEntries(entries: CustomCBLEntry[], query: string): { entry: CustomCBLEntry; index: number }[] {
  const normalized = query.trim()
  const position = Number(normalized)
  const positionMatchEnabled = Number.isSafeInteger(position)
  return entries.flatMap((entry, index) => {
    const label = `${entry.series_name} #${entry.issue_number}`
    const matches = !normalized || (positionMatchEnabled && position === index + 1) || label.toLocaleLowerCase().includes(normalized.toLocaleLowerCase())
    return matches ? [{ entry, index }] : []
  })
}

/** One windowed page of the matched entry list. */
export interface EntryPage {
  /** Every entry matching the current filter text, in list order. */
  matchedEntries: { entry: CustomCBLEntry; index: number }[]
  /** Total number of pages, at least one. */
  pageCount: number
  /** The requested page clamped to the last available page. */
  currentPage: number
  /** The entries shown on the current page. */
  visibleEntries: { entry: CustomCBLEntry; index: number }[]
}

/**
 * One windowed page of the matched entry list.
 *
 * @param entries - Draft entries in their current order.
 * @param query - Current entry filter text.
 * @param page - Requested zero-based page, clamped to the last available one.
 * @param pageSize - Entries shown per page.
 * @returns The matches, the page count, the clamped page and its visible rows.
 */
export function paginateEntries(
  entries: CustomCBLEntry[],
  query: string,
  page: number,
  pageSize: number,
): EntryPage {
  const matchedEntries = findMatchedEntries(entries, query)
  const pageCount = Math.max(1, Math.ceil(matchedEntries.length / pageSize))
  const currentPage = Math.min(page, pageCount - 1)
  const visibleEntries = matchedEntries.slice(currentPage * pageSize, (currentPage + 1) * pageSize)
  return { matchedEntries, pageCount, currentPage, visibleEntries }
}

/**
 * Whether the draft differs from the persisted list in the fields a shared
 * definition owns (#6291): name, description, mode, and the authored shape of
 * every entry (issue, position, checkpoint, targets, gate).
 *
 * Personal-only changes — a skipped flag on an otherwise identical list — are
 * not authored changes, so they keep using the reader's own save path.
 *
 * @param name - Draft list name.
 * @param description - Draft description.
 * @param mode - Draft reading mode.
 * @param entries - Draft entries in their current order.
 * @param persisted - Server-backed list the draft started from, if loaded.
 * @returns True when saving must go through the shared-definition edit path.
 */
export function hasAuthoredChanges(
  name: string,
  description: string,
  mode: ReadingListMode,
  entries: CustomCBLEntry[],
  persisted: CustomCBL | null,
): boolean {
  if (!persisted) return false
  if (
    name.trim() !== persisted.name ||
    (description.trim() || '') !== (persisted.description ?? '') ||
    mode !== (persisted.mode ?? DEFAULT_MODE) ||
    entries.length !== persisted.entries.length
  ) {
    return true
  }
  return entries.some((entry, index) => {
    const saved = persisted.entries[index]
    return (
      !saved ||
      saved.issue_id !== entry.issue_id ||
      saved.gate !== entry.gate ||
      Boolean(saved.is_checkpoint) !== Boolean(entry.is_checkpoint) ||
      JSON.stringify(saved.checkpoint_target_issue_ids ?? []) !== JSON.stringify(entry.checkpoint_target_issue_ids ?? []) ||
      saved.position !== entry.position
    )
  })
}

/**
 * Display label for one draft entry: `series #number`.
 *
 * @param entry - The draft entry being labeled.
 * @returns Reader-facing label used by name lookups and cycle paths.
 */
export function entryLabel(entry: CustomCBLEntry): string {
  return `${entry.series_name} #${entry.issue_number}`
}

/**
 * Map each draft entry's issue id to its display label.
 *
 * @param entries - Draft entries in their current order.
 * @returns Issue id to label map used by cycle paths and entry names.
 */
export function entryNamesFor(entries: CustomCBLEntry[]): Map<number, string> {
  const names = new Map<number, string>()
  for (const entry of entries) names.set(entry.issue_id, entryLabel(entry))
  return names
}

/**
 * Thread links offered next to a create-time cycle failure.
 *
 * Every edge that carries a reader-owned prerequisite origin can name the
 * issue a reader must review; unrelated edges link nowhere.
 *
 * @param createErrorDetail - Decoded create failure, or null when it is not a cycle.
 * @returns Thread id to issue-name pairs to render as review links.
 */
export function cycleEditorLinksFor(createErrorDetail: CustomCBLErrorDetail | null): Map<number, string> {
  const links = new Map<number, string>()
  if (createErrorDetail?.code !== 'reading_list_cycle') return links
  for (const edge of createErrorDetail.cyclePath) {
    if (!edge.prerequisite_origin) continue
    if (edge.source_thread_id && edge.source_issue_name) links.set(edge.source_thread_id, edge.source_issue_name)
    if (edge.target_thread_id && edge.target_issue_name) links.set(edge.target_thread_id, edge.target_issue_name)
  }
  return links
}

/** Reader-facing structured outcomes decoded from one failed save. */
export interface StructuredSaveFeedback {
  /** Wait changes the reader must confirm before the save can be retried. */
  confirmationChanges: ReadingListPredecessorChange[] | null
  /** The failed cycle rendered with the reader's own issue names. */
  cycleError: string | null
  /** The stale-write message asking the reader to refresh and reapply. */
  staleWriteError: string | null
}

/**
 * Structured feedback decoded from one failed save.
 *
 * A wait-confirmation failure lists the changes to confirm, a cycle failure
 * renders the cycle with the reader's own issue names, and a stale-write
 * failure asks the reader to refresh before reapplying.
 *
 * @param saveErrorDetail - Decoded save failure, or null when none is stored.
 * @param entryNames - Issue id to label map used to name cycle members.
 * @returns The three reader-facing structured outcomes for the failed save.
 */
export function structuredSaveFeedback(
  saveErrorDetail: CustomCBLErrorDetail | null,
  entryNames: Map<number, string>,
): StructuredSaveFeedback {
  if (saveErrorDetail?.code === 'reading_list_predecessor_confirmation_required' && saveErrorDetail.predecessorChanges.length > 0) {
    return {
      confirmationChanges: saveErrorDetail.predecessorChanges,
      cycleError: null,
      staleWriteError: null,
    }
  }
  if (saveErrorDetail?.code === 'reading_list_cycle') {
    const resolveName = (issueId: number) => entryNames.get(issueId) ?? `Issue #${issueId}`
    return {
      confirmationChanges: null,
      cycleError: describeCyclePath(saveErrorDetail.cyclePath, resolveName),
      staleWriteError: null,
    }
  }
  if (saveErrorDetail?.code === 'reading_list_stale_write') {
    return {
      confirmationChanges: null,
      cycleError: null,
      staleWriteError:
        saveErrorDetail.message ?? 'This Reading List changed since you loaded it. Refresh to review the latest version, then reapply your edit.',
    }
  }
  return { confirmationChanges: null, cycleError: null, staleWriteError: null }
}

/**
 * Reader-facing text for a failed shared-definition save (#6291).
 *
 * An unauthorized edit is a permission failure, a stale `expected_revision` is
 * a revision conflict, and anything else keeps the server's message; the codes
 * are read from the decoded CBL error so a reader never sees a raw status.
 *
 * @param error - Save failure, or null when the last shared save succeeded.
 * @returns The message to show, or null when there is nothing to report.
 */
export function describeSharedDefinitionSaveError(error: Error | null): string | null {
  if (!error) return null
  if (
    getApiErrorStatus(error) === 403 ||
    /authority|permission|forbidden/i.test(messageFor(error, ''))
  ) {
    return 'You do not have permission to edit this shared CBL definition.'
  }
  if (
    getApiErrorStatus(error) === 409 ||
    decodeCustomCBLError(error).code === 'reading_list_stale_write' ||
    /revision|stale|conflict/i.test(messageFor(error, ''))
  ) {
    return 'This shared definition changed since you loaded it. Reload the latest revision, then reapply your edit.'
  }
  return messageFor(error, 'Unable to save shared CBL definition.')
}
