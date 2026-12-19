import type {
  CustomCBL,
  CustomCBLEntry,
  ReadingListPredecessorChange,
} from '../../services/api-custom-cbl'

/** Durable identity of the series skipped by the reported production walkthrough. */
export const UBP_THREAD_ID = 7101
export const UBP_SERIES = 'Ultimate Black Panther'
export const ULTIMATE_UNIVERSE_LIST_ID = 1000008
export const ULTIMATE_UNIVERSE_LIST_NAME = 'Ultimate Universe'
/** Canonical issue id for Ultimate Black Panther #n in this synthetic fixture. */
export const ubpIssueId = (issueNumber: number): number => 800000 + issueNumber

const FILLER_SERIES = [
  'The Ultimates',
  'Ultimate Spider-Man',
  'Ultimate X-Men',
  'Ultimate Fantastic Four',
  'Ultimate Invasion',
  'Ultimate Universe: One Year In',
  'Ultimate Wolverine',
  // SAFETY: Type assertion is safe for test fixture data
] as const
const FILLER_THREAD_START = 7201

function makeUbpEntries(): CustomCBLEntry[] {
  return Array.from({ length: 23 }, (_, index) => {
    const issueNumber = index + 1
    return {
      id: issueNumber,
      position: index,
      issue_id: ubpIssueId(issueNumber),
      thread_id: UBP_THREAD_ID,
      series_name: UBP_SERIES,
      issue_number: String(issueNumber),
      // 12 read, 11 unread. Ultimate Black Panther #24 exists outside the list.
      status: issueNumber <= 12 ? 'read' : 'unread',
      is_checkpoint: false,
      // SAFETY: Type assertion is safe for test fixture data
      checkpoint_target_issue_ids: [] as number[],
      // SAFETY: Type assertion is safe for test fixture data
      gate: 'none' as const,
      skipped: false,
    }
  })
}

function makeFillerEntries(): CustomCBLEntry[] {
  return Array.from({ length: 107 }, (_, index) => {
    const seriesIndex = index % FILLER_SERIES.length
    const occurrence = Math.floor(index / FILLER_SERIES.length) + 1
    return {
      id: 1000 + index,
      position: 23 + index,
      issue_id: 900000 + index,
      thread_id: FILLER_THREAD_START + seriesIndex,
      series_name: FILLER_SERIES[seriesIndex]!,
      issue_number: String(occurrence),
      status: index % 3 === 0 ? 'read' : 'unread',
      is_checkpoint: false,
      // SAFETY: Type assertion is safe for test fixture data
      checkpoint_target_issue_ids: [] as number[],
      // SAFETY: Type assertion is safe for test fixture data
      gate: occurrence % 7 === 0 ? 'hold' as const : 'none' as const,
      skipped: false,
    }
  })
}

/**
 * A 130-entry loose "Ultimate Universe" list.
 *
 * Ultimate Black Panther contributes 23 entries (12 read, 11 unread); its #24
 * is deliberately absent, so a whole-series skip is list-local, not a global
 * series exclusion.
 */
export function makeUltimateUniverseList(overrides: Partial<CustomCBL> = {}): CustomCBL {
  const entries = [...makeUbpEntries(), ...makeFillerEntries()]
  return {
    id: ULTIMATE_UNIVERSE_LIST_ID,
    user_id: 1,
    name: ULTIMATE_UNIVERSE_LIST_NAME,
    description: 'Loose Ultimate Universe read order',
    mode: 'loose',
    issue_count: entries.length,
    created_at: '2026-12-01T00:00:00Z',
    updated_at: '2026-12-12T00:00:00Z',
    entries,
    ...overrides,
  }
}

function nameOf(entry: CustomCBLEntry): string {
  return `${entry.series_name} #${entry.issue_number}`
}

function repeatedPredecessorPool(list: CustomCBL): CustomCBLEntry[] {
  const ultimates = list.entries.filter((entry) => entry.series_name === 'The Ultimates')
  const ultimatesSeven = ultimates.find((entry) => entry.issue_number === '7')
  const readUbp = list.entries.filter(
    (entry) => entry.thread_id === UBP_THREAD_ID && entry.status === 'read',
  )
  const laterHolds = list.entries.filter((entry) => entry.gate === 'hold')
  return [
    ...(ultimatesSeven ? [ultimatesSeven] : []),
    ...readUbp,
    ...ultimates.filter((entry) => entry.issue_number !== '7'),
    ...laterHolds,
  ]
}

function changeFor(
  target: CustomCBLEntry,
  before: CustomCBLEntry[],
  after: CustomCBLEntry[],
  independent: CustomCBLEntry | null = null,
): ReadingListPredecessorChange {
  const afterEntries = independent ? [...after, independent] : after
  return {
    issue_id: target.issue_id,
    issue_name: nameOf(target),
    before_issue_ids: before.map((entry) => entry.issue_id),
    before_issue_names: before.map(nameOf),
    after_issue_ids: afterEntries.map((entry) => entry.issue_id),
    after_issue_names: afterEntries.map(nameOf),
  }
}

/**
 * Confirmation payload for a whole-series skip.
 *
 * Every change targets a skipped Ultimate Black Panther entry and repeats a
 * long hold-style predecessor set that includes the already-read issues and
 * The Ultimates #7. Some after sets keep an independently authored prerequisite
 * that is not in the list.
 */
export function makeSeriesSkipChanges(list: CustomCBL): ReadingListPredecessorChange[] {
  const pool = repeatedPredecessorPool(list)
  const skipped = list.entries.filter((entry) => entry.thread_id === UBP_THREAD_ID)
  const independent: CustomCBLEntry = {
    id: -1,
    position: -1,
    issue_id: 990001,
    thread_id: 7999,
    series_name: 'Ultimate Doom',
    issue_number: '1',
    status: 'unread',
    is_checkpoint: false,
      // SAFETY: Type assertion is safe for test fixture data
      checkpoint_target_issue_ids: [] as number[],
    gate: 'none',
    skipped: false,
  }
  return skipped.map((target, index) => {
    const before = pool.slice(0, 16 + (index % 7))
    const after = before.slice(0, 1 + (index % 4))
    return changeFor(target, before, after, index % 3 === 0 ? independent : null)
  })
}

/**
 * Mixed-edit payload: the series skip plus waits on entries outside it.
 *
 * Includes newly imposed waits, cleared waits and changed wait sets so the
 * summary cannot hide unrelated consequences behind the skip headline.
 */
export function makeMixedChanges(list: CustomCBL): ReadingListPredecessorChange[] {
  const changes = makeSeriesSkipChanges(list)
  const pool = repeatedPredecessorPool(list)
  const targets = list.entries
    .filter((entry) => entry.thread_id !== UBP_THREAD_ID)
    .slice(40, 45)
  targets.forEach((target, index) => {
    if (index === 0) changes.push(changeFor(target, [], pool.slice(0, 3)))
    else if (index === 1) changes.push(changeFor(target, pool.slice(0, 5), []))
    else changes.push(changeFor(target, pool.slice(0, 4 + index), pool.slice(1, 3 + index)))
  })
  return changes
}

/** Every issue id the whole-series skip sends as skipped. */
export function ubpEntryIds(list: CustomCBL): number[] {
  return list.entries
    .filter((entry) => entry.thread_id === UBP_THREAD_ID)
    .map((entry) => entry.issue_id)
}
