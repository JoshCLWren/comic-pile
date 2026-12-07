import type { ReplaceEntry, ReplacementConfirmIntent } from '../components/cblReplaceReviewModel'
import type {
  CustomCBL,
  ReplacementCommitPayload,
  ReplacementEntryIntent,
  ReplacementPreviewResult,
} from '../services/api-custom-cbl'
import { decodeCustomCBLError } from './readingListAuthoring'

/** Everything the transactional commit needs from the reviewed replacement. */
interface ReplacementCommitInput {
  /** The exact owned Reading List that was reviewed. */
  list: CustomCBL
  /** Server preview whose version and source tokens guard the commit. */
  preview: ReplacementPreviewResult
  /** Stable global CBL source identity chosen for the replacement. */
  sourceListId: number
  /** Reader-confirmed membership and manual-removal consent. */
  intent: ReplacementConfirmIntent
  /** Reviewed "after" rows; source rows carry the CBL entry identity. */
  reviewedEntries: ReplaceEntry[]
}

/**
 * Hash a string to a short stable token (cyrb53).
 *
 * @param text - Text to hash.
 * @returns A 53-bit hash rendered in base 36.
 */
function stableHash(text: string): string {
  let h1 = 0xdeadbeef
  let h2 = 0x41c6ce57
  for (let index = 0; index < text.length; index += 1) {
    const code = text.charCodeAt(index)
    h1 = Math.imul(h1 ^ code, 2654435761)
    h2 = Math.imul(h2 ^ code, 1597334677)
  }
  h1 = Math.imul(h1 ^ (h1 >>> 16), 2246822507) ^ Math.imul(h2 ^ (h2 >>> 13), 3266489909)
  h2 = Math.imul(h2 ^ (h2 >>> 16), 2246822507) ^ Math.imul(h1 ^ (h1 >>> 13), 3266489909)
  return (4294967296 * (2097151 & h2) + (h1 >>> 0)).toString(36)
}

/**
 * Derive the idempotency key for one reviewed commit attempt.
 *
 * The key is a pure function of the reviewed commit, so a retry or a
 * concurrent double submit of the same review replays the first result, while
 * a different review (or the same review after the list moved on) gets a new
 * key.
 *
 * @param listId - Exact owned Reading List ID.
 * @param sourceListId - Chosen global CBL source ID.
 * @param preview - Preview carrying the version and source tokens.
 * @param intent - Reviewed membership and manual-removal consent.
 * @returns A stable key for this exact reviewed commit attempt.
 */
export function replacementIdempotencyKey(
  listId: number,
  sourceListId: number,
  preview: ReplacementPreviewResult,
  intent: ReplacementConfirmIntent,
): string {
  const fingerprint = [
    listId,
    sourceListId,
    preview.content_hash,
    preview.revision_sha,
    preview.expected_updated_at,
    intent.confirmManualRemovals ? 'drop-manual' : 'keep-manual',
    intent.selectedIssueIds.join(','),
  ].join('|')
  return `replace-${listId}-${stableHash(fingerprint)}`
}

/**
 * Build the v2 commit body from the reviewed replacement.
 *
 * Source provenance and the version guard come from the server preview the
 * reader saw. Saved gating intents are retained for every surviving entry, and
 * each reviewed source row records the reader's include/exclude choice.
 * Overlap decisions are left unset so the server keeps the list's saved ones.
 *
 * @param input - Reviewed replacement and its server preview tokens.
 * @returns The exact commit request body.
 */
export function buildReplacementCommitPayload(
  input: ReplacementCommitInput,
): ReplacementCommitPayload {
  const { list, preview, sourceListId, intent, reviewedEntries } = input
  const saved = new Map(list.entries.map((entry) => [entry.issue_id, entry]))
  const entryIntents: Record<number, ReplacementEntryIntent> = {}
  for (const issueId of intent.selectedIssueIds) {
    const entry = saved.get(issueId)
    if (!entry) continue
    entryIntents[issueId] = {
      is_checkpoint: entry.is_checkpoint ?? false,
      checkpoint_target_issue_ids: entry.checkpoint_target_issue_ids ?? [],
      gate: entry.gate ?? 'none',
      skipped: entry.skipped,
    }
  }
  const selected = new Set(intent.selectedIssueIds)
  const entryDecisions: Record<string, boolean> = {}
  for (const row of reviewedEntries) {
    if (row.cblEntryId == null) continue
    entryDecisions[String(row.cblEntryId)] = selected.has(row.comicId)
  }
  return {
    source_list_id: sourceListId,
    content_hash: preview.content_hash,
    revision_sha: preview.revision_sha,
    expected_updated_at: preview.expected_updated_at,
    // TEMPORARY TEETH-CHECK MUTATION: drop saved manual extras from the commit.
    issue_ids: intent.selectedIssueIds.filter((issueId) => !saved.has(issueId)),
    entry_intents: entryIntents,
    confirm_manual_removals: intent.confirmManualRemovals,
    idempotency_key: replacementIdempotencyKey(list.id, sourceListId, preview, intent),
    series_decisions: {},
    entry_decisions: entryDecisions,
  }
}

/**
 * Reader-facing text for a server replacement guard code.
 *
 * @param code - Structured error code from the v2 replacement endpoint.
 * @returns The "nothing was changed" message, or null for an unknown code.
 */
function guardMessage(code: string | null): string | null {
  switch (code) {
    case 'reading_list_replacement_stale':
      return 'This Reading List changed after you reviewed it. Nothing was changed. Reopen the replacement review to see the latest list.'
    case 'cbl_source_revision_stale':
      return 'The CBL source changed after you reviewed it. Nothing was changed. Choose the source again to review its latest revision.'
    case 'manual_entry_removal_requires_confirmation':
      return 'Saved manual comics would be dropped. Nothing was changed. Confirm their removal in the review, or keep them.'
    case 'replacement_idempotency_conflict':
      return 'This replacement was already submitted. Nothing further was changed.'
    default:
      return null
  }
}

/**
 * Explain a rejected replacement preview or commit in reader-facing words.
 *
 * Server guard codes (stale list, stale source, manual-removal consent,
 * duplicate submit) map to a clear "nothing was changed" message; everything
 * else falls back to the server detail or the supplied default.
 *
 * @param error - Failure from the v2 replacement call.
 * @param fallback - Message used when the server gave no usable detail.
 * @returns Reader-facing error text.
 */
export function describeReplacementError(error: unknown, fallback: string): string {
  const detail = decodeCustomCBLError(error)
  const guarded = guardMessage(detail.code)
  if (guarded) return guarded
  return detail.message ?? (error instanceof Error && error.message ? error.message : fallback)
}
