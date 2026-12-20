import { QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { PublishingRunToggle } from '../components/PublishingRunToggle'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'
import api from '../services/api'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'

/**
 * #6795: the finished-publishing mark is the only evidence Roll's Finish Him!
 * face uses, so the toggle must send exactly that field and refresh the
 * eligible pool that carries the face plan.
 */

const PATCH = 'PATCH /api/v2/threads/20'
const originalAdapter = api.defaults.adapter

function savedThread(complete: boolean) {
  return {
    id: 20,
    title: 'Saga',
    issues_remaining: 1,
    total_issues: 3,
    queue_position: 1,
    status: 'active',
    is_blocked: false,
    blocking_reasons: [],
    last_activity_at: null,
    last_rating: null,
    notes: null,
    is_test: false,
    created_at: '2026-12-01T00:00:00Z',
    publishing_run_complete: complete,
  }
}

function renderToggle(complete: boolean) {
  return render(
    <QueryClientProvider client={queryClient}>
      <PublishingRunToggle threadId={20} complete={complete} />
    </QueryClientProvider>,
  )
}

describe('PublishingRunToggle (#6795)', () => {
  let ledger: NetworkLedger
  let patchStatus = 200

  beforeEach(() => {
    patchStatus = 200
    queryClient.clear()
    ledger = installNetworkLedger(api, {
      handlers: {
        [PATCH]: (request) => {
          if (patchStatus !== 200) {
            return { status: patchStatus, data: { detail: 'Thread not found' } }
          }
          return { data: savedThread(request.body?.includes('"publishing_run_complete":true') === true) }
        },
      },
    })
  })

  afterEach(() => {
    expect(ledger.unhandled().filter((request) => request !== 'GET /api/v2/auth/csrf')).toEqual([])
    api.defaults.adapter = originalAdapter
    queryClient.clear()
  })

  it('marks the run finished with only that field and refreshes Roll eligibility', async () => {
    queryClient.setQueryData(queryKeys.roll.eligibleIssueIdsAll(), { issue_ids: [] })
    renderToggle(false)

    const checkbox = screen.getByRole('checkbox', { name: 'This series has finished publishing' })
    expect(checkbox).not.toBeChecked()
    expect(checkbox).toHaveAccessibleDescription(
      'Roll can offer Finish Him! for finished series you have started.',
    )

    fireEvent.click(checkbox)

    await waitFor(() => {
      expect(queryClient.getQueryState(queryKeys.roll.eligibleIssueIdsAll())?.isInvalidated).toBe(true)
    })
    const patches = ledger.requests().filter((request) => `${request.method} ${request.path}` === PATCH)
    expect(patches).toHaveLength(1)
    expect(JSON.parse(patches[0].body ?? '{}')).toEqual({
      publishing_run_complete: true,
      update_mask: ['publishing_run_complete'],
    })
  })

  it('shows the server error when the mark cannot be saved', async () => {
    patchStatus = 404
    renderToggle(true)

    fireEvent.click(screen.getByRole('checkbox', { name: 'This series has finished publishing' }))

    expect(await screen.findByRole('alert')).toHaveTextContent('Thread not found')
  })
})
