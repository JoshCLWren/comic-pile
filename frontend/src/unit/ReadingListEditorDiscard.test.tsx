import { render, screen, waitFor } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter, Route, Routes, useLocation } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import ReadingListEditorPage from '../pages/ReadingListEditorPage'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'
import type { CustomCBL } from '../services/api-custom-cbl'

const ownedList12: CustomCBL = {
  id: 12,
  name: 'Fixture list twelve',
  description: '',
  mode: 'loose',
  issue_count: 1,
  updated_at: 'v1',
  created_at: 'v1',
  user_id: 1,
  entries: [
    {
      id: 22,
      position: 0,
      issue_id: 55,
      thread_id: 6,
      series_name: 'Mapped',
      issue_number: '9',
      status: 'unread',
      gate: 'none',
      skipped: false,
      checkpoint_target_issue_ids: [] as number[],
    },
  ],
}

function LocationDisplay() {
  const location = useLocation()
  return <div data-testid="location">{location.pathname}</div>
}

function renderAt(path: string) {
  return render(
    <MemoryRouter initialEntries={[path]}>
      <Routes>
        <Route path="/reading-lists" element={<><LocationDisplay /><ReadingListEditorPage /></>} />
        <Route path="/reading-lists/:id" element={<><LocationDisplay /><ReadingListEditorPage /></>} />
      </Routes>
    </MemoryRouter>,
  )
}

describe('ReadingListEditorPage discard', () => {
  let transport: ReadingListTransport

  beforeEach(() => {
    transport = installReadingListTransport({
      'GET /api/v2/reading-lists': () => ({ data: [{ id: 12, name: ownedList12.name, description: '', mode: 'loose', issue_count: 1, updated_at: 'v1' }] }),
      'GET /api/v2/reading-lists/12': () => ({ data: ownedList12 }),
      'GET /api/v2/reading-lists/12/reader': () => ({
        data: { entries: ownedList12.entries.map((entry) => ({ ...entry, availability: 'read', explanation: null })) },
      }),
      'GET /api/v2/reading-lists/12/abandonments': () => ({ data: { operations: [] } }),
      'GET /api/v2/reading-lists/12/replacement-snapshots/latest': () => ({ status: 404, data: { detail: 'No reversible replacement' } }),
      'GET /api/v2/reading-lists/12/abandonment-previews': () => ({ status: 405, data: { detail: 'use POST' } }),
      'POST /api/v2/reading-lists/12/abandonment-previews': () => ({
        data: {
          list_id: 12,
          list_name: ownedList12.name,
          mode: 'whole_list',
          anchor_issue_id: null,
          scope_hash: 'discard-hash',
          discards_unstarted_adoption: true,
          affected_series_count: 1,
          unread_issue_count: 1,
          whole_series_count: 1,
          issue_scoped_count: 0,
          protected_series_count: 0,
          protected_issue_count: 0,
          reachable_issue_count: 0,
          reachable_issue_ids: [],
          affected_personal_lists: [{ id: 12, name: ownedList12.name, is_source: true, shared_issue_count: 1 }],
          shared_commitments: [],
          series: [],
        },
      }),
      'POST /api/v2/reading-lists/12/abandonments': () => ({ status: 204, data: '' }),
      'POST /api/v2/queue-exclusions/status:check': () => ({ data: { excluded_thread_ids: [], active_thread_ids: [6] } }),
      'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
      'GET /api/v2/releases/sources': () => ({ data: [] }),
      'GET /api/v2/releases/sources/candidates': () => ({ data: { candidates: [] } }),
      'GET /api/v2/releases/sync/status': () => ({ data: {} }),
    })
  })

  afterEach(() => {
    transport.restore()
  })

  it('returns to Following after discarding an unstarted adoption', async () => {
    const user = userEvent.setup()
    renderAt('/reading-lists/12')

    await screen.findByRole('heading', { name: 'Edit Reading List' })
    await user.click(await screen.findByRole('button', { name: 'Abandon remaining list' }))
    expect(await screen.findByRole('dialog', { name: 'Remove unstarted list' })).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Remove' }))

    await waitFor(() => {
      expect(screen.getByTestId('location')).toHaveTextContent('/reading-lists')
    })
  })
})
