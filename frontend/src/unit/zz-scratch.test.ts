import { describe, expect, it } from 'vitest'
import { computeEntryRequirements } from '../utils/readingListAuthoring'
import { getCompletedIssueIdSet, getUnmetRequirementIds } from '../utils/readingListPosition'

describe('scratch', () => {
  it('debug', () => {
    const entries = Array.from({ length: 130 }, (_, index) => {
      const skipped = index === 57
      let status: 'read' | 'unread' = 'unread'
      if (index < 49 || (index > 49 && index < 53)) status = 'read'
      return {
        id: index + 1,
        position: index,
        issue_id: 70000 + index,
        thread_id: 30000 + index,
        series_name: 'Other Series',
        issue_number: String(index + 1),
        status,
        is_checkpoint: false,
        gate: 'none' as const,
        skipped,
      }
    })
    const requirements = computeEntryRequirements('strict', entries)
    const completed = getCompletedIssueIdSet(entries)
    const index = 58
    const unmet = getUnmetRequirementIds(entries[index].issue_id, requirements, completed)
    console.log('UNMET', unmet.map((id) => entries.find((e) => e.issue_id === id)?.issue_number))
    console.log('REQCOUNT', (requirements.get(entries[index].issue_id) ?? []).length)
    expect(true).toBe(true)
  })
})
