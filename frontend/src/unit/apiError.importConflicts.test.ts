import { describe, expect, it } from 'vitest'
import {
  formatImportConflictMessage,
  getImportConflictTarget,
  getImportConflictTargets,
} from '../utils/apiError'

interface ConflictDetail {
  code?: string
  thread_id?: number
  thread_title?: string
  existing_issue_id?: number
  message?: string
  threads?: ConflictDetail[]
}

const conflict409 = (detail: ConflictDetail) => ({
  isAxiosError: true,
  response: { status: 409, data: { detail } },
  message: 'Request failed with status code 409',
})

describe('formatImportConflictMessage for an existing series', () => {
  it('names every matching series thread for existing_series_conflict', () => {
    const error = conflict409({
      code: 'existing_series_conflict',
      thread_id: 100,
      thread_title: 'Astonishing X-Men (1999)',
      threads: [
        { thread_id: 100, thread_title: 'Astonishing X-Men (1999)' },
        { thread_id: 101, thread_title: 'CBL: Astonishing X-Men (1999)' },
      ],
      message: 'This series already exists.',
    })

    expect(
      formatImportConflictMessage(error, { seriesName: 'Astonishing X-Men', issueNumber: '1' }),
    ).toBe(
      'Astonishing X-Men already exists as "Astonishing X-Men (1999)", "CBL: Astonishing X-Men (1999)". Open an existing series instead of adding a duplicate.',
    )
  })
})

describe('getImportConflictTarget', () => {
  it('extracts the target from issue_number_conflict', () => {
    const target = getImportConflictTarget(
      conflict409({
        code: 'issue_number_conflict',
        thread_id: 152,
        thread_title: 'CBL: Gambit (1999)',
        existing_issue_id: 404,
      }),
    )
    expect(target).toEqual({ threadId: 152, threadTitle: 'CBL: Gambit (1999)', issueId: 404 })
  })

  it('extracts the target from duplicate_physical_issue', () => {
    const target = getImportConflictTarget(
      conflict409({
        code: 'duplicate_physical_issue',
        thread_id: 152,
        thread_title: 'CBL: Gambit (1999)',
        existing_issue_id: 42,
      }),
    )
    expect(target).toEqual({ threadId: 152, threadTitle: 'CBL: Gambit (1999)', issueId: 42 })
  })

  it('extracts every target from existing_series_conflict', () => {
    const targets = getImportConflictTargets(
      conflict409({
        code: 'existing_series_conflict',
        thread_id: 100,
        thread_title: 'Astonishing X-Men (1999)',
        threads: [
          { thread_id: 100, thread_title: 'Astonishing X-Men (1999)' },
          { thread_id: 101, thread_title: 'CBL: Astonishing X-Men (1999)' },
        ],
      }),
    )
    expect(targets).toEqual([
      { threadId: 100, threadTitle: 'Astonishing X-Men (1999)', issueId: null },
      { threadId: 101, threadTitle: 'CBL: Astonishing X-Men (1999)', issueId: null },
    ])
  })

  it('returns null for an unrecognized conflict code', () => {
    expect(
      getImportConflictTarget(conflict409({ code: 'some_other_code', thread_id: 1 })),
    ).toBeNull()
  })

  it('returns null when the thread id or title is missing', () => {
    expect(
      getImportConflictTarget(
        conflict409({ code: 'issue_number_conflict', thread_title: 'CBL: Gambit (1999)' }),
      ),
    ).toBeNull()
    expect(
      getImportConflictTarget(conflict409({ code: 'issue_number_conflict', thread_id: 152 })),
    ).toBeNull()
  })

  it('returns null for a non-409 or a missing response', () => {
    expect(getImportConflictTarget({ isAxiosError: true, response: undefined })).toBeNull()
    expect(getImportConflictTarget(conflict409({ code: 'issue_number_conflict' }))).toBeNull()
    expect(getImportConflictTarget(new Error('boom'))).toBeNull()
    expect(getImportConflictTarget(null)).toBeNull()
  })
})
