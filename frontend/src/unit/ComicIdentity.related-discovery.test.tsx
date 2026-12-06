import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import type { ReactElement, ReactNode } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { ToastContextSpy } from './toastTestHarness'
import { createToastSpy } from './toastSpy'
import { comicVineApi } from '../services/api-comicvine'
import type { ComicVineIssueIntelligence } from '../services/api-comicvine'
import { ComicIdentity } from '../pages/RollPage/components/ComicIdentity'

const toast = createToastSpy()

function renderWithToast(ui: ReactElement) {
  const Wrapper = ({ children }: { children: ReactNode }) => (
    <ToastContextSpy value={toast}>{children}</ToastContextSpy>
  )
  return render(ui, { wrapper: Wrapper })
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

function storedIntelligence(): ComicVineIssueIntelligence {
  return {
    comicvine_issue_id: '100',
    comicvine_url: 'https://comicvine.example/100',
    series_name: 'Test Series',
    series_id: 1,
    issue_number: '1',
    name: 'Test Issue',
    description: null,
    image_url: 'https://images.example/100.jpg',
    cover_date: null,
    store_date: null,
    creators: [{ name: 'Cached Writer', roles: ['writer'] }],
    story_arcs: [],
  }
}

describe('ComicIdentity related-discovery failure contract (#6194)', () => {
  beforeEach(() => {
    getIntelligence.mockReset()
  })

  it('explains a failed related discovery instead of degrading to a lone Retry', async () => {
    const stored = storedIntelligence()
    getIntelligence.mockImplementation((_issueId, includeRelated) => includeRelated
      ? Promise.reject(new Error('Request failed with status code 503'))
      : Promise.resolve(stored))

    renderWithToast(<ComicIdentity issueId={1} />)
    await waitFor(() => expect(screen.getByText('Cached Writer')).toBeInTheDocument())
    fireEvent.click(screen.getByRole('button', { name: 'Show related comics' }))

    await waitFor(() => expect(screen.getByTestId('related-discovery-error')).toBeInTheDocument())
    expect(screen.getByTestId('related-discovery-error')).toHaveTextContent(
      'Related comics could not be loaded: Request failed with status code 503',
    )
    expect(screen.getByRole('button', { name: 'Retry related comics' })).toBeInTheDocument()
    expect(screen.queryByText('Loading related comics…')).not.toBeInTheDocument()
    // Existing identity content stays mounted while only related discovery fails.
    expect(screen.getByText('Cached Writer')).toBeInTheDocument()
  })

  it('explains a related-discovery timeout and clears the error when Retry succeeds', async () => {
    const stored = storedIntelligence()
    let remainingFailures = 1
    getIntelligence.mockImplementation((_issueId, includeRelated) => {
      if (!includeRelated) return Promise.resolve(stored)
      if (remainingFailures > 0) {
        remainingFailures -= 1
        return Promise.reject(new Error('timeout of 60000ms exceeded'))
      }
      return Promise.resolve({
        ...stored,
        story_arcs: [{
          comicvine_arc_id: 9,
          total_related_count: null,
          name: 'Recovered Arc',
          comicvine_url: null,
          related_issues: [],
        }],
      })
    })

    renderWithToast(<ComicIdentity issueId={1} />)
    await waitFor(() => expect(screen.getByText('Cached Writer')).toBeInTheDocument())
    fireEvent.click(screen.getByRole('button', { name: 'Show related comics' }))

    await waitFor(() => expect(screen.getByTestId('related-discovery-error')).toHaveTextContent(
      'Related comics could not be loaded because the request timed out.',
    ))
    fireEvent.click(screen.getByRole('button', { name: 'Retry related comics' }))
    await waitFor(() => expect(screen.queryByTestId('related-discovery-error')).not.toBeInTheDocument())
    expect(screen.getByText('Recovered Arc')).toBeInTheDocument()
  })
})
