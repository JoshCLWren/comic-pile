import type { CustomCBL, ReplacementPreviewResponse } from '../services/api-custom-cbl'
import { messageFor } from '../components/customCBLBuilderHelpers'
import {
  parseCommittedSelections,
  parseDecisionMap,
  type CblDecisionMap,
} from './cblAdoptionOwnership'
import type { SavedReplacementChoices } from './readingListReplacementModel'
import { decodeCustomCBLError } from './readingListAuthoring'

/** Server-issued snapshot that Undo restores; never a client-side list rewrite. */
export interface ReplacementUndoSnapshot {
  listId: number
  snapshotId: number
  expectedUpdatedAt: string
}

/**
 * A commit navigates back to the exact owned list editor, remounting the
 * builder. Keep the server-issued snapshot in module scope keyed by list ID so
 * Undo survives that navigation instead of depending on component state alone.
 * The server still owns the authoritative version guard at Undo time.
 */
const undoSnapshotsByList = new Map<number, ReplacementUndoSnapshot>()

/** Remember the snapshot returned by a committed replacement. */
export function rememberReplacementUndo(snapshot: ReplacementUndoSnapshot): void {
  undoSnapshotsByList.set(snapshot.listId, snapshot)
}

/** Read the snapshot for one owned list after an editor remount. */
export function readReplacementUndo(listId: number | null): ReplacementUndoSnapshot | null {
  return listId === null ? null : undoSnapshotsByList.get(listId) ?? null
}

/** Drop a snapshot after Undo, a stale guard, or an explicit list change. */
export function forgetReplacementUndo(listId: number | null): void {
  if (listId !== null) undoSnapshotsByList.delete(listId)
}

/** Stable retry key so a concurrent or retried submit cannot commit twice. */
export function newIdempotencyKey(): string {
  const random = globalThis.crypto?.randomUUID?.()
  return random ?? `${Date.now()}-${Math.random().toString(36).slice(2)}`
}

/**
 * Identity of one reviewed replacement preview.
 *
 * The panel's checkboxes and manual-removal consent describe one exact source
 * revision and owned-list version. A refetch that changes those fields must
 * remount the review and cannot be committed with choices made against the old
 * preview, even when the ordered issue IDs are unchanged.
 */
export function replacementReviewVersion(preview: ReplacementPreviewResponse | null): string {
  if (!preview) return ''
  const before = preview.before
    .map((entry) => `${entry.issue_id}:${entry.manual === true}:${entry.gate}:${entry.skipped}`)
    .join(',')
  const after = preview.after
    .map((entry) =>
      `${entry.issue_id}:${entry.manual === true}:${entry.saved === true}:${entry.gate}:${entry.skipped}`,
    )
    .join(',')
  return [
    preview.target_list_id,
    preview.source_list_id,
    preview.content_hash,
    preview.revision_sha,
    preview.expected_updated_at,
    before,
    after,
  ].join('|')
}

/** Named owner contract for the reviewed checklist choices sent with a commit. */
interface CommittedReplacementDecisions {
  series_decisions: CblDecisionMap
  entry_decisions: CblDecisionMap
}

/**
 * Reuse the exact checklist choices already committed by the source-linked
 * Add/Update flow so a replacement does not silently reset them. The stored
 * document is decoded at its I/O boundary; no caller sees raw JSON values.
 */
export function committedReplacementDecisions(list: CustomCBL | null) {
  const selections = parseCommittedSelections(list?.selections)
  const decisions = {
    series_decisions: parseDecisionMap(selections?.series_decisions),
    entry_decisions: parseDecisionMap(selections?.entry_decisions),
  } satisfies CommittedReplacementDecisions
  return decisions
}

/** Decode the full saved checklist document for the review panel's initial state. */
export function savedReplacementChoices(list: CustomCBL | null): SavedReplacementChoices {
  const selections = parseCommittedSelections(list?.selections)
  return {
    entry_decisions: parseDecisionMap(selections?.entry_decisions),
    series_overrides: parseDecisionMap(selections?.series_overrides),
    series_decisions: parseDecisionMap(selections?.series_decisions),
  }
}

/** Explicit reader-facing text for a structured replacement failure. */
export function replacementErrorMessage(error: unknown): string {
  const detail = decodeCustomCBLError(error)
  switch (detail.code) {
    case 'reading_list_replacement_stale':
      return 'This Reading List changed after you reviewed it. Reopen the replacement review before saving.'
    case 'cbl_source_revision_stale':
      return 'The chosen CBL source changed after you reviewed it. Reopen the replacement review before saving.'
    case 'manual_entry_removal_requires_confirmation':
      return 'Saved entries would be dropped. Check “Remove saved entries not in this CBL” to confirm.'
    case 'replacement_idempotency_conflict':
      return 'This replacement was already submitted. Reopen the review to see what was saved.'
    case 'replacement_undo_stale':
      return 'Undo is no longer available because this Reading List changed after the replacement. Nothing was changed.'
    case 'reading_list_replacement_not_found':
    case 'replacement_snapshot_not_found':
      return 'No reversible replacement snapshot is available for this Reading List.'
    default:
      return messageFor(error, 'Unable to replace this Reading List from the chosen CBL.')
  }
}
