import '../pages/CblBrowserPage'
import { render, screen, waitFor } from '../test/renderWithQueryClient'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import { afterEach, describe, expect, it, vi } from 'vitest'
import ReadingListEditorPage from '../pages/ReadingListEditorPage'
import { customCBLApi } from '../services/api-custom-cbl'
import { installReadingListTransport } from './testUtils/readingListTransport'

describe('ReadingListEditorPage for a deleted list', () => {
  afterEach(() => {
    vi.restoreAllMocks()
  })

  it('reads no abandonments for a list that no longer exists', async () => {
    const transport = installReadingListTransport({
      'GET /api/v2/reading-lists': () => ({ data: [{ id: 12, name: 'Gone', description: '', mode: 'loose', issue_count: 0, updated_at: 'v1' }] }),
      'GET /api/v2/reading-lists/12/reader': () => ({ status: 404, data: { detail: 'Reading List not found' } }),
      'GET /api/v2/reading-lists/12/replacement-snapshots/latest': () => ({ status: 404, data: { detail: 'Reading List not found' } }),
      'GET /api/v2/releases/sources': () => ({ data: [] }),
      'GET /api/v2/releases/sources/candidates': () => ({ data: { candidates: [] } }),
      'GET /api/v2/releases/sync/status': () => ({ data: {} }),
    })
    const abandonments = vi.spyOn(customCBLApi, 'listAbandonments')
    const detail = vi.spyOn(customCBLApi, 'get').mockRejectedValue(new Error('Request failed with status code 404'))
    render(
      <MemoryRouter initialEntries={['/reading-lists/12']}>
        <Routes>
          <Route path="/reading-lists/:id" element={<ReadingListEditorPage />} />
        </Routes>
      </MemoryRouter>,
    )

    await waitFor(() => expect(detail).toHaveBeenCalled())
    await screen.findByLabelText('Custom list')
    expect(abandonments).not.toHaveBeenCalled()
    expect(transport.ledger.unhandled()).toEqual([])
    transport.restore()
  })
})
