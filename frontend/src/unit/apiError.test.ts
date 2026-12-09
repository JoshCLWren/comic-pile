import { describe, expect, it } from 'vitest'
import {
  formatImportConflictMessage,
  getApiErrorDetail,
  getApiErrorStatus,
  getImportConflictTarget,
  getImportConflictTargets,
  isIndeterminateApiOutcome,
} from '../utils/apiError'

describe('getApiErrorDetail', () => {
  it('extracts detail from Axios error response', () => {
    const error = {
      isAxiosError: true,
      response: {
        status: 400,
        data: { detail: 'Thread not found' },
      },
      message: 'Request failed',
    }
    expect(getApiErrorDetail(error)).toBe('Thread not found')
  })

  it('extracts the message from a structured 409 conflict detail (#5951)', () => {
    const error = {
      isAxiosError: true,
      response: {
        status: 409,
        data: {
          detail: {
            code: 'thread_edit_conflict',
            message: 'Thread changed since it was loaded; reload before retrying',
            current: { title: 'Nova (2007)' },
          },
        },
      },
      message: 'Request failed with status code 409',
    }
    expect(getApiErrorDetail(error)).toBe(
      'Thread changed since it was loaded; reload before retrying',
    )
  })

  it('extracts a structured detail from a plain response object (#5951)', () => {
    const error = {
      response: {
        status: 409,
        data: {
          detail: {
            code: 'thread_edit_conflict',
            message: 'Thread changed since it was loaded; reload before retrying',
          },
        },
      },
    }
    expect(getApiErrorDetail(error)).toBe(
      'Thread changed since it was loaded; reload before retrying',
    )
  })

  it('joins FastAPI validation messages in an array detail (#5951)', () => {
    const error = {
      response: {
        status: 422,
        data: {
          detail: [
            { loc: ['body', 'title'], msg: 'Title is required' },
            { loc: ['body', 'format'], msg: 'Format is required' },
          ],
        },
      },
    }
    expect(getApiErrorDetail(error)).toBe('Title is required; Format is required')
  })

  it('returns message for Axios error without detail', () => {
    const error = {
      isAxiosError: true,
      response: {
        status: 500,
        data: {},
      },
      message: 'Internal server error',
    }
    expect(getApiErrorDetail(error)).toBe('Internal server error')
  })

  it('returns Unknown error for Axios errors without detail or a message', () => {
    const error = {
      isAxiosError: true,
      response: {
        status: 500,
        data: {},
      },
    }
    expect(getApiErrorDetail(error)).toBe('Unknown error')
  })

  it('handles network errors with Axios', () => {
    const error = {
      isAxiosError: true,
      response: undefined,
      message: 'Network Error',
    }
    expect(getApiErrorDetail(error)).toBe('Network error. Please check your connection.')
  })

  it('handles fetch failures with Axios', () => {
    const error = {
      isAxiosError: true,
      response: undefined,
      message: 'Failed to fetch',
    }
    expect(getApiErrorDetail(error)).toBe('Network error. Please check your connection.')
  })

  it('handles network request failures with Axios', () => {
    const error = {
      isAxiosError: true,
      response: undefined,
      message: 'Network request failed',
    }
    expect(getApiErrorDetail(error)).toBe('Network error. Please check your connection.')
  })

  it('handles generic error objects', () => {
    const error = {
      response: {
        status: 404,
        data: { detail: 'Not found' },
      },
    }
    expect(getApiErrorDetail(error)).toBe('Not found')
  })

  it('returns Unknown error for generic response objects without detail', () => {
    const error = {
      response: {
        status: 500,
        data: {},
      },
    }
    expect(getApiErrorDetail(error)).toBe('Unknown error')
  })

  it('returns Unknown error for objects without response', () => {
    const error = { some: 'object' }
    expect(getApiErrorDetail(error)).toBe('Unknown error')
  })

  it('extracts detail from an Error instance carrying a response', () => {
    const error = Object.assign(new Error('Request failed'), {
      response: { status: 409, data: { detail: 'No pending roll to skip. Roll first.' } },
    })
    expect(getApiErrorDetail(error)).toBe('No pending roll to skip. Roll first.')
  })

  it('handles Error instances', () => {
    const error = new Error('Something went wrong')
    expect(getApiErrorDetail(error)).toBe('Something went wrong')
  })

  it('handles Error instances with network error message', () => {
    const error = new Error('Network Error')
    expect(getApiErrorDetail(error)).toBe('Network error. Please check your connection.')
  })

  it('handles null/undefined', () => {
    expect(getApiErrorDetail(null)).toBe('Unknown error')
    expect(getApiErrorDetail(undefined)).toBe('Unknown error')
  })
})

// Focused branch coverage for readableDetail(), added after the structured
// 409 conflict support lowered apiError.ts branch coverage below the global
// 90% gate (#5951). Each case below exercises a distinct fallback path.
describe('getApiErrorDetail structured detail fallbacks (#5951)', () => {
  it('uses msg when message is absent', () => {
    const error = { response: { data: { detail: { msg: 'Validation failed' } } } }
    expect(getApiErrorDetail(error)).toBe('Validation failed')
  })

  it('uses a nested detail value', () => {
    const error = { response: { data: { detail: { detail: 'Nested detail' } } } }
    expect(getApiErrorDetail(error)).toBe('Nested detail')
  })

  it('falls back to code when no message, msg or nested detail is present', () => {
    const error = { response: { data: { detail: { code: 'conflict_code' } } } }
    expect(getApiErrorDetail(error)).toBe('conflict_code')
  })

  it('ignores an empty string detail', () => {
    const error = { response: { data: { detail: '' } } }
    expect(getApiErrorDetail(error)).toBe('Unknown error')
  })

  it('joins string items in an array detail', () => {
    const error = { response: { data: { detail: ['First problem', 'Second problem'] } } }
    expect(getApiErrorDetail(error)).toBe('First problem; Second problem')
  })

  it('reads the detail property of an object array item', () => {
    const error = { response: { data: { detail: [{ detail: 'From detail key' }] } } }
    expect(getApiErrorDetail(error)).toBe('From detail key')
  })

  it('ignores non-string, non-object array items', () => {
    const error = { response: { data: { detail: [42, null, true] } } }
    expect(getApiErrorDetail(error)).toBe('Unknown error')
  })

  it('ignores array items whose message is not a string', () => {
    const error = { response: { data: { detail: [{ msg: 42 }] } } }
    expect(getApiErrorDetail(error)).toBe('Unknown error')
  })

  it('stops recursing when the depth guard is reached', () => {
    const error = {
      response: { data: { detail: { detail: { detail: { detail: 'Too deep' } } } } },
    }
    expect(getApiErrorDetail(error)).toBe('Unknown error')
  })

  it('falls through an empty nested detail to the code fallback', () => {
    const error = { response: { data: { detail: { detail: {}, code: 'fallback_code' } } } }
    expect(getApiErrorDetail(error)).toBe('fallback_code')
  })
})

describe('getApiErrorStatus', () => {
  it('extracts status from Axios error', () => {
    const error = {
      isAxiosError: true,
      response: {
        status: 404,
        data: {},
      },
    }
    expect(getApiErrorStatus(error)).toBe(404)
  })

  it('returns null for Axios error without response', () => {
    const error = {
      isAxiosError: true,
      response: undefined,
    }
    expect(getApiErrorStatus(error)).toBe(null)
  })

  it('extracts status from generic error object', () => {
    const error = {
      response: {
        status: 500,
        data: {},
      },
    }
    expect(getApiErrorStatus(error)).toBe(500)
  })

  it('extracts status from an Error instance carrying a response', () => {
    const error = Object.assign(new Error('Request failed'), {
      response: { status: 409, data: { detail: 'pending' } },
    })
    expect(getApiErrorStatus(error)).toBe(409)
  })

  it('returns null for error without response', () => {
    const error = new Error('Something went wrong')
    expect(getApiErrorStatus(error)).toBe(null)
  })

  it('returns null for null/undefined', () => {
    expect(getApiErrorStatus(null)).toBe(null)
    expect(getApiErrorStatus(undefined)).toBe(null)
  })
})

describe('isIndeterminateApiOutcome', () => {
  it('treats a 4xx refusal as definitive', () => {
    const error = {
      isAxiosError: true,
      response: { status: 422, data: { detail: 'invalid_approved_row' } },
    }
    expect(isIndeterminateApiOutcome(error)).toBe(false)
  })

  it('treats a 5xx response as indeterminate', () => {
    const error = {
      isAxiosError: true,
      response: { status: 502, data: {} },
      message: 'Bad Gateway',
    }
    expect(isIndeterminateApiOutcome(error)).toBe(true)
  })

  it('treats an axios transport failure without a response as indeterminate', () => {
    const error = {
      isAxiosError: true,
      response: undefined,
      message: 'timeout of 10000ms exceeded',
    }
    expect(isIndeterminateApiOutcome(error)).toBe(true)
  })

  it('treats a generic network error message as indeterminate', () => {
    expect(isIndeterminateApiOutcome(new Error('Network Error'))).toBe(true)
    expect(isIndeterminateApiOutcome(new Error('Failed to fetch'))).toBe(true)
  })

  it('treats an unrelated client-side error as definitive', () => {
    expect(isIndeterminateApiOutcome(new Error('Server error'))).toBe(false)
    expect(isIndeterminateApiOutcome(null)).toBe(false)
    expect(isIndeterminateApiOutcome(undefined)).toBe(false)
  })

  it('treats plain transport-message objects as ambiguous but not malformed messages', () => {
    // Direct issue corrections may receive a non-Axios network failure.
    expect(isIndeterminateApiOutcome({ message: 'Network Error' })).toBe(true)
    expect(isIndeterminateApiOutcome({ message: 'Failed to fetch' })).toBe(true)
    expect(isIndeterminateApiOutcome({ message: 500 })).toBe(false)
    expect(isIndeterminateApiOutcome({ message: null })).toBe(false)
  })

  it('treats a null Axios response as an unknown transport outcome', () => {
    const error = { isAxiosError: true, response: null, message: 'timeout' }
    expect(getApiErrorStatus(error)).toBe(null)
    expect(isIndeterminateApiOutcome(error)).toBe(true)
    expect(getApiErrorDetail(error)).toBe('timeout')
  })

  it('handles malformed optional error responses without fabricating server detail', () => {
    expect(getApiErrorStatus({ response: null })).toBe(null)
    expect(getApiErrorStatus({ response: {} })).toBe(null)
    expect(getApiErrorDetail({ response: null })).toBe('Unknown error')
    expect(getApiErrorDetail({ response: { data: {} } })).toBe('Unknown error')
  })

  it('reads status from an Error instance carrying a response', () => {
    const error = Object.assign(new Error('Request failed'), {
      response: { status: 503, data: {} },
    })
    expect(isIndeterminateApiOutcome(error)).toBe(true)
  })
})
describe('formatImportConflictMessage', () => {
  it('names the existing series and issue for an already-owned 409', () => {
    const error = {
      isAxiosError: true,
      response: {
        status: 409,
        data: {
          detail: {
            code: 'duplicate_physical_issue',
            comicvine_issue_id: 12345,
            existing_issue_id: 42,
            message: 'ComicVine issue 12345 already exists as issue 42',
          },
        },
      },
      message: 'Request failed with status code 409',
    }

    expect(
      formatImportConflictMessage(error, { seriesName: 'Astonishing X-Men', issueNumber: '1' }),
    ).toBe('Astonishing X-Men #1 is already in your ComicPile.')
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

  it('names every matching series thread for existing_series_conflict', () => {
    const error = {
      isAxiosError: true,
      response: {
        status: 409,
        data: {
          detail: {
            code: 'existing_series_conflict',
            thread_id: 100,
            thread_title: 'Astonishing X-Men (1999)',
            threads: [
              { thread_id: 100, thread_title: 'Astonishing X-Men (1999)' },
              { thread_id: 101, thread_title: 'CBL: Astonishing X-Men (1999)' },
            ],
            message: 'This series already exists.',
          },
        },
      },
      message: 'Request failed with status code 409',
    }

    expect(
      formatImportConflictMessage(error, { seriesName: 'Astonishing X-Men', issueNumber: '1' }),
    ).toBe(
      'Astonishing X-Men already exists as "Astonishing X-Men (1999)", "CBL: Astonishing X-Men (1999)". Open an existing series instead of adding a duplicate.',
    )
  })
})

interface ConflictDetail {
  code?: string
  thread_id?: number
  thread_title?: string
  existing_issue_id?: number
  threads?: ConflictDetail[]
}

const conflict409 = (detail: ConflictDetail) => ({
  isAxiosError: true,
  response: { status: 409, data: { detail } },
  message: 'Request failed with status code 409',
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
