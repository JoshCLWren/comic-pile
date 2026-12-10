import { describe, expect, it } from 'vitest'
import {
  formatImportConflictMessage,
  getImportConflictTarget,
} from '../utils/apiError'

describe('formatImportConflictMessage', () => {
  it('names the existing thread and issue for an already-owned 409', () => {
    const error = {
      isAxiosError: true,
      response: {
        status: 409,
        data: {
          detail: {
            code: 'duplicate_physical_issue',
            comicvine_issue_id: 12345,
            existing_issue_id: 42,
            thread_id: 77,
            thread_title: 'CBL: Astonishing X-Men (2004)',
            message: 'ComicVine issue 12345 already exists as issue 42',
          },
        },
      },
      message: 'Request failed with status code 409',
    }

    expect(
      formatImportConflictMessage(error, { seriesName: 'Astonishing X-Men', issueNumber: '1' }),
    ).toBe('Astonishing X-Men #1 is already in "CBL: Astonishing X-Men (2004)" (Issue 42). Open that thread instead of adding a duplicate.')
  })

  it('names the existing series thread for an occupied issue number', () => {
    const error = {
      isAxiosError: true,
      response: {
        status: 409,
        data: {
          detail: {
            code: 'duplicate_issue_number',
            message: 'Issue number 1 already exists in this thread',
          },
        },
      },
      message: 'Request failed with status code 409',
    }

    expect(
      formatImportConflictMessage(error, { seriesName: 'Astonishing X-Men', issueNumber: '1' }),
    ).toBe('Issue 1 is already in Astonishing X-Men. Open that series instead of adding a duplicate.')
  })

  it('names the occupied issue number thread for issue_number_conflict', () => {
    const error = {
      isAxiosError: true,
      response: {
        status: 409,
        data: {
          detail: {
            code: 'issue_number_conflict',
            thread_id: 152,
            thread_title: 'CBL: Gambit (1999)',
            issue_number: '5',
            existing_issue_id: 404,
            message: 'Issue number 5 already exists in thread 152',
          },
        },
      },
      message: 'Request failed with status code 409',
    }

    expect(
      formatImportConflictMessage(error, {
        seriesName: 'Gambit',
        issueNumber: '5',
      }),
    ).toBe('Issue 5 is already in "CBL: Gambit (1999)". Open that series instead of adding a duplicate.')
  })

  it('keeps the structured server detail instead of the bare Axios status message', () => {
    const error = {
      isAxiosError: true,
      response: {
        status: 409,
        data: { detail: 'This series is locked by another import.' },
      },
      message: 'Request failed with status code 409',
    }

    expect(formatImportConflictMessage(error, { seriesName: 'X-Men', issueNumber: '1' })).toBe(
      'This series is locked by another import.',
    )
  })

  it('falls back to a plain message when a 409 has no structured detail', () => {
    const error = {
      isAxiosError: true,
      response: { status: 409, data: {} },
      message: 'Request failed with status code 409',
    }

    expect(formatImportConflictMessage(error, { seriesName: 'X-Men', issueNumber: '1' })).toBe(
      'Could not add this issue to ComicPile.',
    )
  })
})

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