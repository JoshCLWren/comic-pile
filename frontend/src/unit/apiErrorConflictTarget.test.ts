import { describe, expect, it } from 'vitest'
import { getImportConflictTarget } from '../utils/apiError'

describe('getImportConflictTarget', () => {
  type ImportConflictDetail = {
    code?: string
    thread_id?: number
    thread_title?: string
    issue_number?: string
    existing_issue_id?: number
    comicvine_issue_id?: number
    message?: string
  }

  const conflict409 = (detail: ImportConflictDetail) => ({
    isAxiosError: true,
    response: { status: 409, data: { detail } },
    message: 'Request failed with status code 409',
  })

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
