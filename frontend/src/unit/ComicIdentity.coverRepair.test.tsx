/**
 * Exact-issue missing-cover repair on the ComicIdentity detail surface (#6203).
 *
 * A correctly mapped issue with no provider cover uses its existing confirmed
 * ComicVine issue id to refresh metadata. It never removes the mapping or
 * remaps, and it re-reads the exact issue so the persisted cover appears.
 */
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { ReactElement, ReactNode } from 'react'
import { createToastSpy } from './toastSpy'
import { ToastContextSpy } from './toastTestHarness'
import type { ComicVineIssueIntelligence } from '../services/api-comicvine'
import { comicVineApi } from '../services/api-comicvine'
import { ComicIdentity } from '../pages/RollPage/components/ComicIdentity'

const toast = createToastSpy()

function ToastWrapper({ children }: { children: ReactNode }) {
  return <ToastContextSpy value={toast}>{children}</ToastContextSpy>
}

function renderWithToast(ui: ReactElement) {
  return render(ui, { wrapper: ToastWrapper })
}

vi.mock('../services/api-comicvine', async () => {
  const actual = await vi.importActual<typeof import('../services/api-comicvine')>('../services/api-comicvine')
  return {
    ...actual,
    comicVineApi: {
      getIssueIntelligence: vi.fn(),
      importIssue: vi.fn(),
      refreshMetadata: vi.fn(),
    },
  }
})

vi.mock('../services/api-reading-orders', () => ({
  readingOrdersApi: {
    list: vi.fn().mockResolvedValue({ reading_orders: [] }),
  },
}))

const getIntelligence = vi.mocked(comicVineApi.getIssueIntelligence)
const refreshMetadata = vi.mocked(comicVineApi.refreshMetadata)

function intelligenceResponse(overrides: Partial<ComicVineIssueIntelligence> = {}) {
  return {
    comicvine_issue_id: '100',
    comicvine_url: 'https://comicvine.example/100',
    series_name: 'Test Series',
    series_id: 1,
    issue_number: '1',
    name: 'Test Issue',
    description: null,
    image_url: null,
    cover_date: null,
    store_date: null,
    metadata_status: 'complete',
    creators: [{ name: 'Existing Writer', roles: ['writer'] }],
    story_arcs: [],
    ...overrides,
  }
}

describe('ComicIdentity exact-issue cover repair (#6203)', () => {
  beforeEach(() => {
    getIntelligence.mockReset()
    refreshMetadata.mockReset()
  })

  it('repairs a persisted missing cover through the confirmed id without remapping', async () => {
    getIntelligence
      .mockResolvedValueOnce(intelligenceResponse())
      .mockResolvedValue(intelligenceResponse({
        image_url: 'https://images.example/repaired.jpg',
      }))
    refreshMetadata.mockResolvedValue({
      issue_id: 1,
      refreshed: true,
      comicvine_issue_id: '100',
      outcome: 'complete',
      retry_after_seconds: null,
    })

    renderWithToast(<ComicIdentity issueId={1} />)
    await waitFor(() =>
      expect(screen.queryByLabelText('Loading comic details')).not.toBeInTheDocument(),
    )

    fireEvent.click(screen.getByTestId('comic-cover-refresh'))

    await waitFor(() => expect(refreshMetadata).toHaveBeenCalledWith(1))
    await waitFor(() =>
      expect(screen.getByAltText('')).toHaveAttribute('src', 'https://images.example/repaired.jpg'),
    )
    // The repair uses the existing confirmed identity; nothing is removed or remapped.
    expect(refreshMetadata).toHaveBeenCalledTimes(1)
    expect(screen.getByText('Existing Writer')).toBeInTheDocument()
  })
})
