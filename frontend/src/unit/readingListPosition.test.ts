import { describe, expect, it } from 'vitest'
import {
  getCompletedIssueIdSet,
  getFirstUnreadIndex,
  getUnmetRequirementIds,
  isCompletedPositionEntry,
  isUnreadPositionEntry,
  summarizeReadingListPosition,
} from '../utils/readingListPosition'

describe('reading list position derivation', () => {
  const entries = [
    { issue_id: 1, status: 'read', skipped: false },
    { issue_id: 2, status: 'read', skipped: false },
    { issue_id: 3, status: 'unread', skipped: false },
    { issue_id: 4, status: 'unread', skipped: true },
    { issue_id: 5, status: 'unread', skipped: false },
  ]

  it('finds the first unread entry in authored order, skipping skipped and read entries', () => {
    expect(isUnreadPositionEntry(entries[0])).toBe(false)
    expect(isUnreadPositionEntry(entries[3])).toBe(false)
    expect(isUnreadPositionEntry(entries[4])).toBe(true)
    expect(getFirstUnreadIndex(entries)).toBe(2)
  })

  it('detects completed entries by read status', () => {
    expect(isCompletedPositionEntry(entries[0])).toBe(true)
    expect(isCompletedPositionEntry(entries[2])).toBe(false)
    expect([...getCompletedIssueIdSet(entries)]).toEqual([1, 2])
  })

  it('keeps only requirement IDs that are not completed as live waits', () => {
    const requirements = new Map<number, number[]>([
      [3, [1, 2, 5]],
      [5, [3]],
    ])
    const completed = getCompletedIssueIdSet(entries)
    expect(getUnmetRequirementIds(3, requirements, completed)).toEqual([5])
    expect(getUnmetRequirementIds(5, requirements, completed)).toEqual([3])
    expect(getUnmetRequirementIds(99, requirements, completed)).toEqual([])
  })

  it('summarizes the current position, eligible entries, and real blockers', () => {
    // Strict order over this shape: entry 3 waits on every earlier entry,
    // entry 5 waits on every earlier entry; completed ones are not live.
    const requirements = new Map<number, number[]>([
      [3, [1, 2]],
      [5, [1, 2, 3]],
    ])
    const summary = summarizeReadingListPosition(entries, requirements)
    expect(summary.index).toBe(2)
    expect(summary.total).toBe(5)
    expect(summary.entry).toMatchObject({ issue_id: 3 })
    // Entry 3 only has unmet waits on entry 5? No: 5 is later, so its
    // requirements (1, 2) are all completed.
    expect(summary.unmetBlockers).toEqual([])
    // Entry 5 has an unmet wait on entry 3 (unread).
    expect(summary.eligibleIndices).toEqual([0, 1])
  })
})
