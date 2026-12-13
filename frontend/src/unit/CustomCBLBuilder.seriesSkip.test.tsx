import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import CustomCBLBuilder from '../components/CustomCBLBuilder'
import { issueCardsApi } from '../services/issueCardsApi'
import { existingList } from './fixtures/customCblFixture'
import { installReadingListTransport, jsonBody, listSummary, type ReadingListTransport } from './testUtils/readingListTransport'

let transport: ReadingListTransport

function renderBuilder() {
  const client = new QueryClient({
    defaultOptions: {
      queries: { staleTime: 30_000, gcTime: 5 * 60_000, refetchOnWindowFocus: false, retry: false },
      mutations: { retry: false },
    },
  })
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter><CustomCBLBuilder planId={18} /></MemoryRouter>
    </QueryClientProvider>,
  )
}

/** Advanced per-entry authoring is intentionally disclosed per row (#6736). */
function expandEntry(label: string) {
  fireEvent.click(screen.getByRole('button', { name: `Show settings for ${label}` }))
}

/** Two Starman issues plus one All-Star issue so mixed series state is observable. */
const threeIssueList = {
  ...existingList,
  issue_count: 3,
  entries: [
    { ...existingList.entries[0]!, id: 91, position: 0, issue_id: 26360, issue_number: '55' },
    { ...existingList.entries[0]!, id: 93, position: 1, issue_id: 26361, issue_number: '56' },
    { ...existingList.entries[1]!, id: 92, position: 2 },
  ],
}

/**
 * Two different volumes titled "Starman" plus one unambiguous series.
 *
 * Reader-owned titles can collide, so the controls must still identify the
 * volume each one skips.
 */
const sameNameVolumesList = {
  ...existingList,
  issue_count: 3,
  entries: [
    { ...existingList.entries[0]!, id: 94, position: 0, issue_id: 26370, thread_id: 180, series_name: 'Starman', issue_number: '1' },
    { ...existingList.entries[0]!, id: 95, position: 1, issue_id: 26371, thread_id: 181, series_name: 'Starman', issue_number: '2' },
    { ...existingList.entries[1]!, id: 96, position: 2 },
  ],
}

describe('saved-list editor series skip controls', () => {
  const fetchCards = vi.spyOn(issueCardsApi, 'fetchCards')
  beforeEach(() => {
    vi.resetAllMocks()
    fetchCards.mockResolvedValue([])
    transport = installReadingListTransport({
      'GET /api/v2/reading-lists': () => ({ data: [listSummary({ ...existingList, issue_count: 3 })] }),
      'GET /api/v2/reading-lists/9': () => ({ data: threeIssueList }),
<<<<<<< HEAD
      'PUT /api/v2/reading-lists/9': () => ({ data: threeIssueList }),
=======
      // The builder reads the saved reader projection for position/eligibility (#6737).
      'GET /api/v2/reading-lists/9/reader': () => ({ data: { entries: threeIssueList.entries.map((entry) => ({ ...entry, availability: entry.status === 'read' ? 'read' : entry.skipped ? 'excluded' : 'available', explanation: null })) } }),
      'PUT /api/v2/reading-lists/9': () => ({ data: threeIssueList }),
      'GET /api/v2/reading-lists/9/replacement-snapshots/latest': () => ({ status: 404, data: { detail: 'No reversible replacement' } }),
>>>>>>> origin/main
    })
  })

  afterEach(() => {
<<<<<<< HEAD
    transport.restore()
=======
    const unhandled = transport.ledger.unhandled()
    transport.restore()
    expect(unhandled).toEqual([])
>>>>>>> origin/main
  })

  it('shows one tri-state control per series and saves whole-series skip intents', async () => {
    renderBuilder()
    fireEvent.click(screen.getByRole('button', { name: 'Create or edit custom CBL' }))
    fireEvent.change(await screen.findByLabelText('Custom CBL'), { target: { value: '9' } })
    await screen.findByText('Starman #56')

    const starmanSeries = screen.getByLabelText('Skip Starman series in this list')
    expect(starmanSeries).not.toBeChecked()
    expect(screen.getByText('0 of 2 skipped in this list')).toBeInTheDocument()
    // Every volume gets a control, including a one-issue series.
    expect(screen.getByLabelText('Skip All-Star Comics series in this list')).not.toBeChecked()
    expect(screen.getByText('0 of 1 skipped in this list')).toBeInTheDocument()

    // Skipping one issue hides its row and leaves the series control mixed.
    expandEntry('Starman #56')
    fireEvent.click(screen.getByLabelText('Skip Starman #56 in this list'))
    expect(screen.queryByLabelText('Skip Starman #56 in this list')).not.toBeInTheDocument()
    expect(starmanSeries).toHaveProperty('indeterminate', true)
    expect(screen.getByText('1 of 2 skipped in this list')).toBeInTheDocument()
    // The All-Star series is untouched and its row stays visible.
    expect(screen.getByLabelText('Skip All-Star Comics series in this list')).not.toBeChecked()
    expect(screen.getByText('All-Star Comics #1')).toBeInTheDocument()

    // Clicking the mixed series control skips the rest of that volume only.
    fireEvent.click(starmanSeries)
    expect(screen.queryByLabelText('Skip Starman #55 in this list')).not.toBeInTheDocument()
    expect(screen.queryByLabelText('Skip Starman #56 in this list')).not.toBeInTheDocument()
    expect(starmanSeries).toBeChecked()
    expect(starmanSeries).toHaveProperty('indeterminate', false)
    expect(screen.getByText('2 of 2 skipped in this list')).toBeInTheDocument()
    expect(screen.getByText(/All 2 issues skipped in this list/)).toBeInTheDocument()
    expect(screen.getByLabelText('Skip All-Star Comics series in this list')).not.toBeChecked()

    // Clearing the series control restores every issue in that volume.
    fireEvent.click(starmanSeries)
    expandEntry('Starman #55')
    expect(screen.getByLabelText('Skip Starman #55 in this list')).not.toBeChecked()
    expandEntry('Starman #56')
    expect(screen.getByLabelText('Skip Starman #56 in this list')).not.toBeChecked()
    expect(screen.getByText('0 of 2 skipped in this list')).toBeInTheDocument()

    // Skip the volume again and save: the existing per-issue intents carry it.
    fireEvent.click(starmanSeries)
    fireEvent.click(screen.getByRole('button', { name: 'Save changes' }))
    await waitFor(() => {
      expect(transport.calls('PUT /api/v2/reading-lists/9').map(request => jsonBody(request))).toEqual([{
        name: 'Starman into JSA',
        description: 'The bridge I actually want',
        mode: 'loose',
        issue_ids: [26360, 26361, 30001],
        entry_intents: {
          26360: { gate: 'none', skipped: true },
          26361: { gate: 'none', skipped: true },
          30001: { gate: 'none', skipped: false },
        },
        checkpoint_issue_ids: [],
        expected_updated_at: existingList.updated_at,
      }])
    })
  })

  it('identifies same-named volumes by run in the label and accessible name', async () => {
    transport.handlers['GET /api/v2/reading-lists/9'] = () => ({ data: sameNameVolumesList })
    renderBuilder()
    fireEvent.click(screen.getByRole('button', { name: 'Create or edit custom CBL' }))
    fireEvent.change(await screen.findByLabelText('Custom CBL'), { target: { value: '9' } })
    await screen.findByText('Starman #1')

    // The ambiguous name alone must not remain as a control.
    expect(screen.queryByLabelText('Skip Starman series in this list')).not.toBeInTheDocument()
    const firstRun = screen.getByLabelText('Skip Starman (run 1) series in this list')
    const secondRun = screen.getByLabelText('Skip Starman (run 2) series in this list')
    expect(screen.getByText('Starman (run 1)')).toBeInTheDocument()
    expect(screen.getByText('Starman (run 2)')).toBeInTheDocument()
    expect(screen.getByLabelText('Skip All-Star Comics series in this list')).toBeInTheDocument()

    // Skipping the second volume never touches the first volume's issue.
    fireEvent.click(secondRun)
    expect(screen.queryByLabelText('Skip Starman #2 in this list')).not.toBeInTheDocument()
    expandEntry('Starman #1')
    expect(screen.getByLabelText('Skip Starman #1 in this list')).not.toBeChecked()
    expect(firstRun).not.toBeChecked()
    expect(secondRun).toBeChecked()

    fireEvent.click(firstRun)
    expect(screen.queryByLabelText('Skip Starman #1 in this list')).not.toBeInTheDocument()
    expect(secondRun).toBeChecked()
  })
})
