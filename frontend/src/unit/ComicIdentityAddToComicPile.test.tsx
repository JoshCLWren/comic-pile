import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { ReactElement, ReactNode } from 'react'
import { createToastSpy } from './toastSpy'
import { ToastContextSpy } from './toastTestHarness'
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
  return { ...actual, comicVineApi: { getIssueIntelligence: vi.fn(), importIssue: vi.fn(), refreshMetadata: vi.fn() } }
})

vi.mock('../services/api-reading-orders', () => ({
  readingOrdersApi: {
    list: vi.fn().mockResolvedValue({ reading_orders: [] }),
  },
}))

const getIntelligence = vi.mocked(comicVineApi.getIssueIntelligence)
const importIssue = vi.mocked(comicVineApi.importIssue)
const refreshMetadata = vi.mocked(comicVineApi.refreshMetadata)

function waitForLoaded() {
  return waitFor(() => expect(screen.queryByLabelText('Loading comic details')).not.toBeInTheDocument())
}

describe('ComicIdentity add to ComicPile', () => {
  beforeEach(() => {
    getIntelligence.mockReset()
    importIssue.mockReset()
    refreshMetadata.mockReset()
  })

  it('shows the structured conflict message instead of a bare 409', async () => {
    const error = Object.assign(new Error('Request failed with status code 409'), {
      isAxiosError: true,
      response: {
        status: 409,
        data: {
          detail: {
            code: 'duplicate_physical_issue',
            comicvine_issue_id: 500,
            existing_issue_id: 9,
            message: 'ComicVine issue 500 already exists as issue 9',
          },
        },
      },
    })
    importIssue.mockRejectedValue(error)
    getIntelligence.mockResolvedValue({
      comicvine_issue_id: '500',
      comicvine_url: null,
      series_name: 'X-Men',
      series_id: 3,
      issue_number: '100',
      name: 'Mutant',
      description: null,
      image_url: null,
      cover_date: null,
      store_date: null,
      creators: [],
      story_arcs: [{
        comicvine_arc_id: 300,
        name: 'Age of Apocalypse',
        comicvine_url: null,
        total_related_count: 1,
        related_issues: [
          {
            comicvine_issue_id: '501', series_name: 'X-Men', issue_number: '101',
            name: null, cover_date: null, comicvine_url: null, comicpile_matches: [],
          },
        ],
      }],
    })

    renderWithToast(<ComicIdentity issueId={7} />)
    await waitForLoaded()
    const addButton = screen.getByRole('button', { name: /Add X-Men #101 to ComicPile/i })
    fireEvent.click(addButton)
    await waitFor(() => expect(screen.getByTestId('add-to-comicpile-dialog')).toBeInTheDocument())

    const confirmButton = screen.getByRole('button', { name: /Add to ComicPile/i })
    fireEvent.click(confirmButton)
    await waitFor(() =>
      expect(screen.getByRole('alert')).toHaveTextContent(
        'ComicVine issue 500 already exists as issue 9',
      ),
    )
    expect(screen.getByTestId('add-to-comicpile-dialog')).toBeInTheDocument()
  })
})
