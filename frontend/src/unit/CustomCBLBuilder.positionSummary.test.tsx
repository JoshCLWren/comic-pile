import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { AxiosHeaders, type AxiosAdapter } from 'axios'
import api from '../services/api'
import CustomCBLBuilder from '../components/CustomCBLBuilder'
import { issueCardsApi } from '../services/issueCardsApi'

// Serve the real API client at the axios transport instead of mocking modules.
const originalAdapter = api.defaults.adapter
const served = new Map<string, unknown>()
const requested: string[] = []
const transport: AxiosAdapter = async (config) => {
  const path = `${config.baseURL ?? ''}${config.url ?? ''}`
  const method = (config.method ?? 'get').toUpperCase()
  requested.push(`${method} ${path}`)
  const key = `${method} ${path}`
  const found = served.has(key)
  return {
    data: found ? served.get(key) : { detail: 'Not Found' },
    status: found ? 200 : 404,
    statusText: found ? 'OK' : 'Not Found',
    headers: new AxiosHeaders(),
    config,
  }
}
const readerRequests = () => requested.filter((request) => request === 'GET /api/v2/reading-lists/2/reader').length

const fetchCards = vi.spyOn(issueCardsApi, 'fetchCards')

/**
 * Synthetic 130-entry fixture for #6737:
 * - positions 1-49 are already read,
 * - position 50 is the first unread (Ultimate Wolverine #1),
 * - positions 51-53 are already read successors,
 * - position 58 (Black Panther #13) is skipped,
 * - positions 59-130 are unread.
 */
function positionFixture() {
  return Array.from({ length: 130 }, (_, index) => {
    const skipped = index === 57
    let status: 'read' | 'unread' = 'unread'
    if (index < 49 || (index > 49 && index < 53)) status = 'read'
    return {
      id: index + 1,
      position: index,
      issue_id: 70000 + index,
      thread_id: 30000 + index,
      series_name: index === 49 ? 'Ultimate Wolverine' : index === 57 ? 'Black Panther' : 'Other Series',
      issue_number: index === 49 ? '1' : index === 57 ? '13' : String(index + 1),
      status,
      is_checkpoint: false,
      gate: 'none' as const,
      skipped,
    }
  })
}

function renderEditor(entries: ReturnType<typeof positionFixture>) {
  served.set('GET /api/v2/reading-lists/2', {
    id: 2,
    user_id: 1,
    name: 'Ultimate Universe',
    description: '',
    mode: 'strict',
    issue_count: entries.length,
    entries,
    created_at: '2026-12-01T00:00:00Z',
    updated_at: '2026-12-01T00:00:00Z',
  })
  served.set('GET /api/v2/reading-lists/2/reader', {
    entries: entries.map((entry) => ({
      ...entry,
      availability: entry.status === 'read' ? 'read'
        : entry.issue_id === 70049 ? 'blocked'
        : entry.issue_id === 70054 ? 'available'
        : 'later',
      explanation: entry.issue_id === 70049
        ? { blocking_reasons: ['Waiting for a cross-list milestone'], blocking_dependencies: [] }
        : null,
    })),
  })
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, staleTime: 30000 } } })
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter><CustomCBLBuilder initialListId={2} /></MemoryRouter>
    </QueryClientProvider>,
  )
}

function expandRow(row: HTMLElement) {
  const toggle = within(row).getByRole('button', { name: /^(Show|Hide) settings for / })
  if (toggle.getAttribute('aria-expanded') !== 'true') fireEvent.click(toggle)
}

describe('Reading List position summary (#6737)', () => {
  beforeEach(() => {
    vi.resetAllMocks()
    served.clear()
    requested.length = 0
    api.defaults.adapter = transport
    fetchCards.mockResolvedValue([])
    served.set('GET /api/v2/reading-lists', [{ id: 2, name: 'Ultimate Universe', issue_count: 130, mode: 'strict' }])
  })

  afterEach(() => {
    api.defaults.adapter = originalAdapter
  })

  it('shows authored position separately from server availability and real blockers', async () => {
    renderEditor(positionFixture())
    const summary = await screen.findByTestId('reading-list-position-summary')
    expect(summary).toBeVisible()
    // Sticky and above the editor controls so Resume stays reachable at any scroll position (#6737 review F1).
    expect(summary.className).toContain('sticky')
    expect(summary.className).toContain('top-3')
    expect(summary.compareDocumentPosition(screen.getByLabelText('Name')) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy()
    expect(summary).toHaveTextContent('List Ultimate Universe: 130 entries in order.')
    expect(summary).toHaveTextContent('Next unread: #50 · Ultimate Wolverine #1 (unread).')
    await waitFor(() => expect(summary).toHaveTextContent('Eligible now: Other Series #55'))
    expect(summary).toHaveTextContent('Waiting for a cross-list milestone')
    expect(readerRequests()).toBe(1)

    const rows = screen.getAllByTestId('reading-list-entry')
    const rowFor = (title: string) => rows.find((row) => within(row).queryByTestId('reading-list-entry-title')?.textContent?.includes(title))!

    // Compact rows (#6736) show wait details only once the reader expands a row.
    expandRow(rowFor('Ultimate Wolverine #1'))
    expect(within(rowFor('Ultimate Wolverine #1')).getByText(/Waiting for a cross-list milestone/)).toBeInTheDocument()
    expandRow(rowFor('Other Series #59'))
    expect(within(rowFor('Other Series #59')).getByText('After earlier unread issues in this series.')).toBeInTheDocument()
    expandRow(rowFor('Other Series #55'))
    expect(within(rowFor('Other Series #55')).queryByText(/Waiting:|After earlier/)).toBeNull()

    // Skipped entries are omitted from the editor sequence (#6735): the skipped
    // Black Panther neither waits nor shows authored-order waits.
    expect(rows.some((row) => within(row).queryByTestId('reading-list-entry-title')?.textContent?.includes('Black Panther #13'))).toBe(false)
    expect(screen.queryByText(/Waits on .*earlier comics/)).toBeNull()
  })

  it('recomputes the position summary when the first unread entry is skipped', async () => {
    renderEditor(positionFixture())
    await screen.findByTestId('reading-list-position-summary')
    const rows = screen.getAllByTestId('reading-list-entry')
    const wolverineRow = rows.find((row) => within(row).queryByTestId('reading-list-entry-title')?.textContent?.includes('Ultimate Wolverine #1'))!
    expandRow(wolverineRow)
    fireEvent.click(within(wolverineRow).getByRole('checkbox', { name: 'Skip Ultimate Wolverine #1 in this list' }))
    await waitFor(() => expect(screen.getByTestId('reading-list-position-next-unread')).toHaveTextContent('Next unread: #54 · Other Series #54 (unread).'))
    // The newly skipped row leaves the visible sequence (#6735) while the
    // summary recomputes from the draft order.
    expect(screen.getAllByTestId('reading-list-entry').some((row) => within(row).queryByTestId('reading-list-entry-title')?.textContent?.includes('Ultimate Wolverine #1'))).toBe(false)
    expect(screen.getByTestId('reading-list-position-summary')).toHaveTextContent('2 skipped')
    expect(screen.getByText('Availability reflects the saved list until you save your edits.')).toBeInTheDocument()
  })

  it('jumps to a matching position without clearing the search', async () => {
    renderEditor(positionFixture())
    await screen.findByTestId('reading-list-position-summary')
    const search = screen.getByLabelText('Find an issue in this reading list')
    fireEvent.change(search, { target: { value: 'Ultimate Wolverine' } })
    fireEvent.change(screen.getByLabelText(/jump to reading list position/i), { target: { value: '50' } })
    fireEvent.click(screen.getByRole('button', { name: 'Go to position' }))
    const row = screen.getByTestId('reading-list-entry')
    await waitFor(() => expect(row).toHaveFocus())
    expect(search).toHaveValue('Ultimate Wolverine')
    expect(row).toHaveTextContent('Ultimate Wolverine #1')
  })

  it('Resume to current position clears a search that hides the current position', async () => {
    renderEditor(positionFixture())
    await screen.findByTestId('reading-list-position-summary')

    const searchInput = screen.getByLabelText('Find an issue in this reading list')
    fireEvent.change(searchInput, { target: { value: 'Black Panther' } })
    // Skipped entries never match the in-list search (#6735), so this search
    // hides the current position and Resume must clear it.
    expect(screen.queryByText('Black Panther #13')).toBeNull()
    expect(screen.getByText(/No active issues match this search/)).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Resume to current position' }))
    await waitFor(() => expect(searchInput).toHaveValue(''))
    expect(screen.getByText('Ultimate Wolverine #1')).toBeInTheDocument()
    const wolverineRow = screen.getAllByTestId('reading-list-entry')
      .find((row) => within(row).queryByTestId('reading-list-entry-title')?.textContent?.includes('Ultimate Wolverine #1'))!
    await waitFor(() => expect(wolverineRow).toHaveFocus())
  })
})
