import type {
  ReplacementPreviewResponse,
} from '../services/api-custom-cbl'
import type { ReadingListGate } from '../services/api-custom-cbl'
import type { ReplaceEntry } from '../components/CblReplaceReviewPanel'
import type { CblDecisionMap } from './cblAdoptionOwnership'
import { isNumber, isObject, isString } from './runtimeChecks'

/**
 * One canonical evaluator row returned with the replacement preview.
 *
 * The server reuses the CBL adoption engine for identity, selection and
 * collection exclusions. Its per-occurrence rows carry the stable
 * `cbl_entry_id` and Comic Vine identity needed to show exact before/after
 * identities and to send the reviewed choices back with the commit.
 */
export interface AdoptionEntryView {
  cbl_position: number
  cbl_entry_id: number
  series_name: string
  issue_number: string
  series_group_id: string
  volume_year: number | null
  publication_year: number | null
  comicvine_issue_id: string | null
  comicvine_series_id: string | null
  resolved_issue_id: number | null
  adopted: boolean
}

/**
 * Exact before/after review projection for one Reading List replacement.
 *
 * Named so the owner contract stays explicit instead of widening through an
 * anonymous return type.
 */
export interface ReplacementModel {
  /** Exact owned list the server preview targeted, never a display name. */
  targetListId: number
  targetListName: string
  before: ReplaceEntry[]
  after: ReplaceEntry[]
  unresolvedCount: number
  /** Evaluator rows keyed by canonical Issue ID, used to preserve decisions. */
  adoptionByIssue: Map<number, AdoptionEntryView>
  /** Evaluator rows keyed by source position, for saved volume overrides. */
  adoptionByPosition: Map<number, AdoptionEntryView>
}

/**
 * Checklist choices already committed by the source-linked Add/Update flow.
 * Per-occurrence decisions win over position-level volume decisions, which in
 * turn win over series-name decisions (#4027 A7).
 */
export interface SavedReplacementChoices {
  entry_decisions?: CblDecisionMap
  series_overrides?: CblDecisionMap
  series_decisions?: CblDecisionMap
}

function asGate(value: string): ReadingListGate {
  return value === 'hold' || value === 'after_previous' ? value : 'none'
}

function parseAdoptionEntries(value: unknown): AdoptionEntryView[] {
  if (!Array.isArray(value)) return []
  const entries: AdoptionEntryView[] = []
  for (const item of value) {
    if (!isObject(item)) continue
    const { cbl_position, cbl_entry_id, series_name, issue_number, series_group_id } = item
    if (
      !isNumber(cbl_position) || !isNumber(cbl_entry_id)
      || !isString(series_name) || !isString(issue_number) || !isString(series_group_id)
    ) {
      continue
    }
    const comicvineIssueId = item.comicvine_issue_id
    const comicvineSeriesId = item.comicvine_series_id
    const resolvedIssueId = item.resolved_issue_id
    const volumeYear = item.volume_year
    const publicationYear = item.publication_year
    entries.push({
      cbl_position: Number(cbl_position),
      cbl_entry_id: Number(cbl_entry_id),
      series_name,
      issue_number,
      series_group_id,
      volume_year: isNumber(volumeYear) ? Number(volumeYear) : null,
      publication_year: isNumber(publicationYear) ? Number(publicationYear) : null,
      comicvine_issue_id: isString(comicvineIssueId) ? comicvineIssueId : null,
      comicvine_series_id: isString(comicvineSeriesId) ? comicvineSeriesId : null,
      resolved_issue_id: isNumber(resolvedIssueId) ? Number(resolvedIssueId) : null,
      adopted: item.adopted === true,
    })
  }
  return entries
}

/**
 * Project the server's authoritative replacement preview onto the review panel.
 *
 * The preview already resolved identities, applied collection exclusions and
 * carried saved gating/checkpoint intents, so the browser never re-derives
 * membership. Saved entries absent from the source are still shown as checked
 * manual additions; only an explicit reader opt-out may drop them.
 *
 * @param preview - Read-only preview for the exact owned list and source.
 * @param savedChoices - Checklist choices committed by the earlier Add/Update
 * flow; already-made volume exclusions must not silently reappear as included.
 * @returns Exact before/after entries, unresolved count and decision rows.
 */
export function buildReplacementModel(
  preview: ReplacementPreviewResponse,
  savedChoices?: SavedReplacementChoices | null,
): ReplacementModel {
  const adoptionEntries = parseAdoptionEntries(preview.adoption_entries)
  const adoptionByIssue = new Map<number, AdoptionEntryView>()
  const adoptionByPosition = new Map<number, AdoptionEntryView>()
  for (const entry of adoptionEntries) {
    adoptionByPosition.set(entry.cbl_position, entry)
    if (entry.resolved_issue_id !== null) {
      adoptionByIssue.set(entry.resolved_issue_id, entry)
    }
  }
  const savedIds = new Set(preview.before.map((entry) => entry.issue_id))

  const before: ReplaceEntry[] = preview.before.map((entry) => {
    const adoption = adoptionByIssue.get(entry.issue_id)
    return {
      comicId: entry.issue_id,
      title: `${entry.series_name} #${entry.issue_number}`,
      included: true,
      saved: true,
      manual: entry.manual,
      gate: asGate(entry.gate),
      skipped: entry.skipped,
      position: entry.position,
      comicvineIssueId: adoption?.comicvine_issue_id ?? null,
      comicvineSeriesId: adoption?.comicvine_series_id ?? null,
    }
  })

  const after: ReplaceEntry[] = preview.after.map((entry) => {
    // `after` rows mark source-adopted entries as `saved` and kept manual
    // extras as `manual`; both are included by default. The panel's `saved`
    // flag means "already on this owned list", so it comes from `before`.
    const adoption = adoptionByIssue.get(entry.issue_id)
      ?? adoptionByPosition.get(entry.position)
    const fromSource = entry.saved && !entry.manual
    // Restore the exact choice the reader already made in the source-linked
    // Add/Update flow. Entry decisions are most specific, then saved volume
    // (position) overrides, then series-name decisions; otherwise include.
    const savedEntryDecision = adoption
      ? savedChoices?.entry_decisions?.[String(adoption.cbl_entry_id)]
      : undefined
    const savedPositionDecision = adoption
      ? savedChoices?.series_overrides?.[String(adoption.cbl_position)]
      : undefined
    const savedSeriesDecision = adoption
      ? savedChoices?.series_decisions?.[adoption.series_group_id]
        ?? savedChoices?.series_decisions?.[adoption.series_name]
      : undefined
    const savedDecision = savedEntryDecision ?? savedPositionDecision ?? savedSeriesDecision
    return {
      comicId: entry.issue_id,
      title: `${entry.series_name} #${entry.issue_number}`,
      included: savedDecision ?? true,
      series_group_id: fromSource ? (adoption?.series_group_id ?? undefined) : undefined,
      series_name: fromSource ? (adoption?.series_name ?? entry.series_name) : undefined,
      volume_year: adoption?.volume_year ?? adoption?.publication_year ?? null,
      defaultIncluded: fromSource,
      saved: savedIds.has(entry.issue_id),
      manual: entry.manual,
      gate: asGate(entry.gate),
      skipped: entry.skipped,
      position: entry.position,
      comicvineIssueId: adoption?.comicvine_issue_id ?? null,
      comicvineSeriesId: adoption?.comicvine_series_id ?? null,
    }
  })

  return {
    targetListId: preview.target_list_id,
    targetListName: preview.target_list_name,
    before,
    after,
    unresolvedCount: preview.unresolved_count,
    adoptionByIssue,
    adoptionByPosition,
  }
}
