import { describe, expect, it } from 'vitest'

import type { CustomCBLEntry, ReadingListPredecessorChange } from '../services/api-custom-cbl'
import { summarizeWaitConfirmation } from '../utils/readingListConfirmationSummary'
import {
  makeMixedChanges,
  makeSeriesSkipChanges,
  makeUltimateUniverseList,
  UBP_SERIES,
  UBP_THREAD_ID,
  ULTIMATE_UNIVERSE_LIST_NAME,
} from './fixtures/ultimateUniverseConfirmation'

function skipSeries(entries: CustomCBLEntry[]): CustomCBLEntry[] {
  return entries.map((entry) =>
    entry.thread_id === UBP_THREAD_ID ? { ...entry, skipped: true } : entry,
  )
}

describe('summarizeWaitConfirmation', () => {
  it('names the series and list and separates already-read from unread entries', () => {
    const list = makeUltimateUniverseList()
    const summary = summarizeWaitConfirmation({
      changes: makeSeriesSkipChanges(list),
      entries: skipSeries(list.entries),
      previousEntries: list.entries,
      listName: list.name,
    })

    expect(summary.headline).toBe(`Skip ${UBP_SERIES} in ${ULTIMATE_UNIVERSE_LIST_NAME}?`)
    const intent = summary.intentLines.join(' ')
    expect(intent).toContain('23 entries in this list will be skipped (12 already read, 11 unread)')
    expect(intent).toContain('The other entries keep their order.')
    // #24 is outside the list, so this is neither a global exclusion nor a
    // claim that every unread issue in the series was removed.
    expect(intent).not.toContain('24')
    expect(intent).not.toContain('all')
    expect(summary.cautionLines.join(' ')).toContain('My Comics or your collection')
    expect(summary.cautionLines.join(' ')).toContain('Read history and ratings are not changed')
  })

  it('never repeats raw predecessor names or per-issue dependency rows', () => {
    const list = makeUltimateUniverseList()
    const summary = summarizeWaitConfirmation({
      changes: makeMixedChanges(list),
      entries: skipSeries(list.entries),
      previousEntries: list.entries,
      listName: list.name,
    })
    const rendered = JSON.stringify(summary)

    expect(rendered).not.toContain('The Ultimates #7')
    expect(rendered).not.toContain('Ultimate Doom #1')
    expect(rendered).not.toContain('was waiting on')
    expect(rendered).not.toContain('now waits on')
    // Bounded by construction: three intent, three wait, three caution lines.
    expect(summary.intentLines.length).toBeLessThanOrEqual(3)
    expect(summary.waitLines.length).toBeLessThanOrEqual(3)
    expect(summary.cautionLines.length).toBeLessThanOrEqual(3)
  })

  it('surfaces unrelated newly imposed, cleared and changed waits in mixed edits', () => {
    const list = makeUltimateUniverseList()
    const summary = summarizeWaitConfirmation({
      changes: makeMixedChanges(list),
      entries: skipSeries(list.entries),
      previousEntries: list.entries,
      listName: list.name,
    })

    expect(summary.headline).toBe(`Skip ${UBP_SERIES} in ${ULTIMATE_UNIVERSE_LIST_NAME}?`)
    const waits = summary.waitLines.join(' ')
    expect(waits).toContain('other issue will gain new waits')
    expect(waits).toContain('other issue will no longer wait')
    expect(waits).toContain('other issues will have different waits')
  })

  it('stays bounded for a very large diff', () => {
    const list = makeUltimateUniverseList()
    const pool = list.entries.slice(0, 20)
    const changes: ReadingListPredecessorChange[] = Array.from({ length: 500 }, (_, index) => ({
      issue_id: 500000 + index,
      issue_name: `Huge Series #${index + 1}`,
      before_issue_ids: pool.map((entry) => entry.issue_id),
      before_issue_names: pool.map((entry) => `${entry.series_name} #${entry.issue_number}`),
      after_issue_ids: pool.slice(0, 3).map((entry) => entry.issue_id),
      after_issue_names: pool.slice(0, 3).map((entry) => `${entry.series_name} #${entry.issue_number}`),
    }))
    const summary = summarizeWaitConfirmation({
      changes,
      entries: list.entries,
      previousEntries: list.entries,
      listName: list.name,
    })

    expect(summary.waitLines.length).toBeLessThanOrEqual(3)
    expect(summary.waitLines.join(' ')).toContain('500 other issues')
    expect(summary.waitLines.join(' ')).not.toContain('Huge Series')
    expect((summary.headline + summary.intentLines.join('') + summary.waitLines.join('') + summary.cautionLines.join('')).length)
      .toBeLessThan(600)
  })

  it('keeps a partially skipped series explicit instead of implying the whole series is gone', () => {
    const list = makeUltimateUniverseList()
    const partial = list.entries.map((entry, index) =>
      entry.thread_id === UBP_THREAD_ID && index < 5 ? { ...entry, skipped: true } : entry,
    )
    const summary = summarizeWaitConfirmation({
      changes: makeSeriesSkipChanges(list),
      entries: partial,
      previousEntries: list.entries,
      listName: list.name,
    })

    expect(summary.headline).toBe('Skip 5 entries in Ultimate Universe?')
    expect(summary.intentLines.join(' ')).toContain('18 entries in this series stay active')
  })

  it('frames Undo as a restore with the same read/unread honesty', () => {
    const list = makeUltimateUniverseList()
    const summary = summarizeWaitConfirmation({
      changes: makeSeriesSkipChanges(list),
      entries: list.entries,
      previousEntries: skipSeries(list.entries),
      listName: list.name,
      direction: 'undo',
    })

    expect(summary.headline).toBe(`Restore ${UBP_SERIES} in ${ULTIMATE_UNIVERSE_LIST_NAME}?`)
    expect(summary.intentLines.join(' ')).toContain(
      '23 entries will stop being skipped (12 already read, 11 unread)',
    )
  })

  it('surfaces unrelated list edits alongside the skip summary', () => {
    const list = makeUltimateUniverseList()
    const skipped = skipSeries(list.entries)
    const reordered = [...skipped]
    const first = reordered[0]!
    const second = reordered[1]!
    reordered[0] = second
    reordered[1] = first
    const gateChanged = reordered.map((entry, index) =>
      index === 5 ? { ...entry, gate: 'hold' as const } : entry,
    )
    const summary = summarizeWaitConfirmation({
      changes: makeSeriesSkipChanges(list),
      entries: gateChanged,
      previousEntries: list.entries,
      listName: list.name,
      modeChanged: true,
    })

    const intent = summary.intentLines.join(' ')
    expect(intent).toContain('This save also reorders the list, changes the wait mode, and changes wait settings for 1 entry.')
    expect(intent).not.toContain('keep their order')
  })

  it('uses a compact wait headline when no skip intent changed', () => {
    const list = makeUltimateUniverseList()
    const target = list.entries[30]!
    const predecessor = list.entries[0]!
    const summary = summarizeWaitConfirmation({
      changes: [{
        issue_id: target.issue_id,
        issue_name: `${target.series_name} #${target.issue_number}`,
        before_issue_ids: [],
        before_issue_names: [],
        after_issue_ids: [predecessor.issue_id],
        after_issue_names: [`${predecessor.series_name} #${predecessor.issue_number}`],
      }],
      entries: list.entries,
      previousEntries: list.entries,
      listName: list.name,
    })

    expect(summary.headline).toBe('Review new waits in Ultimate Universe?')
  })
})
