import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import ComicVineSearchDialog from '../components/ComicVineSearchDialog'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'
import type { SeriesMappingCommitResponse, SeriesMappingPreviewResponse } from '../services/api-series-mapping'

type SearchResponder = (query: string, offset: number, issueId: string | undefined) => LedgerResponse | Promise<LedgerResponse>
type IssuesResponder = (volumeId: number, seriesName: string) => LedgerResponse | Promise<LedgerResponse>
type ResolveResponder = (input: string) => LedgerResponse | Promise<LedgerResponse>
type IdentityResponder = (comicvineIssueId: number) => LedgerResponse | Promise<LedgerResponse>
type SiblingResponder = (body: unknown) => LedgerResponse | Promise<LedgerResponse>

let transport: ReadingListTransport
let searchResponder: SearchResponder
let issuesResponder: IssuesResponder
let resolveResponder: ResolveResponder
let confirmResponder: IdentityResponder
let replaceResponder: IdentityResponder
let siblingPreviewResponder: SiblingResponder
let siblingCommitResponder: SiblingResponder

const CONFIRMED_IDENTITY = {
  issue_id: 43,
  thread_id: 7,
  thread_title: 'Stormwatch Vol. 1',
  has_confirmed_identity: true,
  comicvine_issue_id: '36956',
  confirmed_mappings: [],
  candidate_mappings: [],
  has_unresolved: false,
}

const SIBLING_PREVIEW: SeriesMappingPreviewResponse = {
  preview_token: 'sibling-tok',
  scope: { status: 'available', scope_key: 'k', origin_issue_id: 1, series_label: 'Saga', basis: 'b' },
  provider_series: null,
  counts: { already_confirmed: 0, safe_exact_match: 0, needs_review_ambiguous: 0, needs_review_conflict: 0, unresolved: 0, excluded_special: 0 },
  rows: [
    {
      row_id: 'issue:1',
      issue_id: 1,
      issue_number: '1',
      title: 'Saga #1',
      classification: 'already_confirmed',
      thread_id: 10,
      thread_title: 'Saga',
      current_mapping_status: null,
      proposed_mapping: false,
      default_selected: false,
      metadata_refresh_required: false,
      reason: null,
    },
    {
      row_id: 'issue:2',
      issue_id: 2,
      issue_number: '2',
      title: 'Saga #2',
      classification: 'safe_exact_match',
      thread_id: 10,
      thread_title: 'Saga',
      current_mapping_status: null,
      proposed_mapping: true,
      default_selected: true,
      metadata_refresh_required: false,
      reason: null,
    },
  ],
  issued_at: 1,
  expires_at: null,
}

const SIBLING_COMMIT: SeriesMappingCommitResponse = {
  idempotency_key: 'sibling-commit-key',
  confirmed_issue_ids: [7, 8],
  already_confirmed_issue_ids: [],
  needs_review_issue_ids: [],
  hydration_queued_issue_ids: [],
  series_mapping: { provider: 'comicvine', external_id: '42', status: 'confirmed', evidence_source: 'test' },
}

function searchCalls() { return transport.calls('GET /api/v2/comicvine/search/series') }
function confirmCalls() { return transport.calls('POST /api/v2/comicvine/issues/43/identity:confirm') }
function replaceCalls() { return transport.calls('POST /api/v2/comicvine/issues/43/identity:replace') }
function issuesCalls() {
  return transport.ledger.requests().filter((r) => r.method === 'GET' && /^\/api\/v2\/comicvine\/series\/\d+\/issues$/.test(r.path))
}
function resolveCalls() { return transport.calls('GET /api/v2/comicvine/resolve') }
function previewCalls() { return transport.calls('POST /api/v2/seriesMappings:preview') }
function commitCalls() { return transport.calls('POST /api/v2/series-mapping-commits') }
function searchCalledWith(query: string, limit: string, offset: string, issueId?: string) {
  return searchCalls().some((c) => c.query.q?.[0] === query && c.query.limit?.[0] === limit && c.query.offset?.[0] === offset && c.query.issue_id?.[0] === issueId)
}
function lastSearch() {
  const c = searchCalls().at(-1)
  return { q: c?.query.q?.[0], limit: c?.query.limit?.[0], offset: c?.query.offset?.[0], issue_id: c?.query.issue_id?.[0] }
}
function identityCalledWith(calls: ReturnType<typeof confirmCalls>, comicvineIssueId: number) {
  return calls.some((c) => jsonBody<{ comicvine_issue_id: number }>(c).comicvine_issue_id === comicvineIssueId)
}
function searchQueue(steps: Array<() => LedgerResponse | Promise<LedgerResponse>>) {
  let i = 0
  searchResponder = () => steps[Math.min(i++, steps.length - 1)]!()
}
function issuesQueue(steps: Array<() => LedgerResponse | Promise<LedgerResponse>>) {
  let i = 0
  issuesResponder = () => steps[Math.min(i++, steps.length - 1)]!()
}

beforeEach(() => {
  searchResponder = () => ({
    data: { query: '', results: [mockSeries], total_available: 1, offset: 0, limit: 10, has_more: false, next_offset: null },
  })
  issuesResponder = (volumeId, seriesName) => ({
    data: { comicvine_volume_id: volumeId, series_name: seriesName || 'Stormwatch', issues: [mockIssue] },
  })
  resolveResponder = () => ({
    data: { input: '', kind: 'search', validation_error: null, issue: null, volume: null, issues: [] },
  })
  confirmResponder = () => ({ data: CONFIRMED_IDENTITY })
  replaceResponder = () => ({ data: CONFIRMED_IDENTITY })
  siblingPreviewResponder = () => ({ data: SIBLING_PREVIEW })
  siblingCommitResponder = () => ({ data: SIBLING_COMMIT })
  const handlers: HandlerMap = {
    'GET /api/v2/comicvine/search/series': (request) => searchResponder(
      request.query.q?.[0] ?? '',
      Number(request.query.offset?.[0] ?? 0),
      request.query.issue_id?.[0],
    ),
    'POST /api/v2/comicvine/issues/43/identity:confirm': (request) => confirmResponder(jsonBody<{ comicvine_issue_id: number }>(request).comicvine_issue_id),
    'POST /api/v2/comicvine/issues/43/identity:replace': (request) => replaceResponder(jsonBody<{ comicvine_issue_id: number }>(request).comicvine_issue_id),
    'GET /api/v2/comicvine/resolve': (request) => resolveResponder(request.query.input?.[0] ?? ''),
    'POST /api/v2/seriesMappings:preview': (request) => siblingPreviewResponder(jsonBody(request)),
    'POST /api/v2/series-mapping-commits': (request) => siblingCommitResponder(jsonBody(request)),
    'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
  }
  for (const volumeId of [42, 471, 114402, 148476]) {
    handlers[`GET /api/v2/comicvine/series/${volumeId}/issues`] = (request) =>
      issuesResponder(volumeId, request.query.series_name?.[0] ?? '')
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  cleanup()
  transport.restore()
  vi.restoreAllMocks()
  vi.useRealTimers()
  expect(unhandled).toEqual([])
})

const mockSeries = {
  comicvine_volume_id: 42,
  name: 'Stormwatch',
  publisher: 'WildStorm',
  start_year: 1993,
  issue_count: 12,
  site_detail_url: null,
  image_url: null,
}

const mockIssue = {
  comicvine_issue_id: 36956,
  issue_number: '1',
  name: 'The Dark Side',
  cover_date: '1993-01-01',
  store_date: null,
  image_url: null,
  site_detail_url: null,
}

const defaultProps = (overrides = {}) => ({
  isOpen: true,
  issueId: 43,
  threadTitle: 'Stormwatch Vol. 1',
  issueNumber: '1',
  // SAFETY: the literal is one of the dialog modes under test
  mode: 'confirm' as 'confirm' | 'replace',
  onClose: vi.fn(),
  onConfirmed: vi.fn(),
  ...overrides,
})

/** The dialog debounces keystrokes before it asks the provider; tests must outlast it. */
const SEARCH_DEBOUNCE_MS = 350

describe('ComicVineSearchDialog mode branching', () => {
  beforeEach(() => {
  })
  it('calls confirmIdentity in confirm mode when the user confirms a selection', async () => {
    render(<ComicVineSearchDialog {...defaultProps()} />)

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: 'Stormwatch' } })
    await waitFor(() => expect(screen.getByText('Stormwatch')).toBeInTheDocument())
    fireEvent.click(screen.getByText('Stormwatch'))
    await waitFor(() => expect(screen.getByRole('button', { name: 'Confirm Identity' })).toBeInTheDocument())

    fireEvent.click(screen.getByRole('button', { name: 'Confirm Identity' }))

    await waitFor(() => expect(identityCalledWith(confirmCalls(), 36956)).toBe(true))
    expect(replaceCalls()).toEqual([])
  })
  it('calls replaceIdentity in replace mode when the user confirms a selection', async () => {
    render(<ComicVineSearchDialog {...defaultProps({ mode: 'replace' })} />)

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: 'Stormwatch' } })
    await waitFor(() => expect(screen.getByText('Stormwatch')).toBeInTheDocument())
    fireEvent.click(screen.getByText('Stormwatch'))
    await waitFor(() => expect(screen.getByRole('button', { name: 'Confirm Identity' })).toBeInTheDocument())

    fireEvent.click(screen.getByRole('button', { name: 'Confirm Identity' }))

    await waitFor(() => expect(identityCalledWith(replaceCalls(), 36956)).toBe(true))
    expect(confirmCalls()).toEqual([])
  })
  it('renders same-title series results as distinguishable options', async () => {
    searchResponder = () => ({ data: {
      query: 'Ultimate Spider-Man',
      results: [
        {
          comicvine_volume_id: 471,
          name: 'Ultimate Spider-Man',
          publisher: 'Marvel',
          start_year: 2000,
          issue_count: 160,
          site_detail_url: null,
          image_url: null,
        },
        {
          comicvine_volume_id: 114402,
          name: 'Ultimate Spider-Man',
          publisher: 'Marvel',
          start_year: 2024,
          issue_count: 18,
          site_detail_url: null,
          image_url: null,
        },
      ],
      total_available: 2,
    } })
    render(<ComicVineSearchDialog {...defaultProps({ threadTitle: 'Ultimate Spider-Man' })} />)

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: '' } })
    fireEvent.change(input, { target: { value: 'Ultimate Spider-Man' } })

    const options = await screen.findAllByRole('button', { name: /Ultimate Spider-Man/ })
    expect(options).toHaveLength(2)

    const [firstLabel, secondLabel] = options.map((option) => option.getAttribute('aria-label'))
    expect(firstLabel).not.toEqual(secondLabel)
    expect(firstLabel).toMatch(/2000/)
    expect(secondLabel).toMatch(/2024/)

    expect(options[0].textContent).toMatch(/2000/)
    expect(options[0].textContent).toMatch(/160 issues/)
    expect(options[1].textContent).toMatch(/2024/)
    expect(options[1].textContent).toMatch(/18 issues/)

    expect(screen.queryByText(/471/)).not.toBeInTheDocument()
    expect(screen.queryByText(/114402/)).not.toBeInTheDocument()
  })
  it('keeps the exact provider identity when a same-title result is selected', async () => {
    const ultimate = {
      comicvine_volume_id: 471,
      name: 'Ultimate Spider-Man',
      publisher: 'Marvel',
      start_year: 2000,
      issue_count: 160,
      site_detail_url: null,
      image_url: null,
    }
    const ultimate2024 = { ...ultimate, comicvine_volume_id: 114402, start_year: 2024 }
    searchResponder = () => ({ data: {
      query: 'Ultimate Spider-Man',
      results: [ultimate, ultimate2024],
      total_available: 2,
    } })
    render(<ComicVineSearchDialog {...defaultProps({ threadTitle: 'Ultimate Spider-Man' })} />)

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: '' } })
    fireEvent.change(input, { target: { value: 'Ultimate Spider-Man' } })

    const options = await screen.findAllByRole('button', { name: /Ultimate Spider-Man/ })
    fireEvent.click(options[1])

    await waitFor(() =>
      expect(issuesCalls().some((c) => c.path === '/api/v2/comicvine/series/114402/issues' && c.query.series_name?.[0] === 'Ultimate Spider-Man')).toBe(true),
    )
  })
})

describe('ComicVineSearchDialog issue #1695 fixes', () => {
  beforeEach(() => {
  })
  it('auto-searches when dialog opens with a pre-filled threadTitle', async () => {
    render(<ComicVineSearchDialog {...defaultProps({ threadTitle: 'Stormwatch Vol. 1' })} />)

    await waitFor(() =>
      expect(searchCalledWith('Stormwatch Vol. 1', '10', '0', '43')).toBe(true),
    )
  })
  it('does not show "No series found" before any search is performed', async () => {
    searchResponder = () => ({ data: { query: '', results: [], total_available: 0 } })

    render(<ComicVineSearchDialog {...defaultProps({ threadTitle: '' })} />)

    expect(screen.queryByText('No series found. Try a different search term.')).not.toBeInTheDocument()
    expect(screen.getByText('Type a series name to search ComicVine')).toBeInTheDocument()
  })
  it('shows "No series found" only after a search returns empty', async () => {
    searchResponder = () => ({ data: { query: 'Nonexistent', results: [], total_available: 0 } })

    render(<ComicVineSearchDialog {...defaultProps({ threadTitle: '' })} />)

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: 'Nonexistent' } })

    await waitFor(() =>
      expect(screen.getByText('No series found. Try a different search term.')).toBeInTheDocument(),
    )
  })
  it('shows error message when search fails', async () => {
    searchResponder = () => { throw new Error('Network error') }

    render(<ComicVineSearchDialog {...defaultProps({ threadTitle: '' })} />)

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: 'Stormwatch' } })

    await waitFor(() =>
      expect(screen.getByRole('alert')).toHaveTextContent('Failed to search ComicVine. Please try again.'),
    )
  })
  it('does not show "No series found" when an error is displayed', async () => {
    searchResponder = () => { throw new Error('Network error') }

    render(<ComicVineSearchDialog {...defaultProps({ threadTitle: '' })} />)

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: 'Stormwatch' } })

    await waitFor(() =>
      expect(screen.getByRole('alert')).toBeInTheDocument(),
    )
    expect(screen.queryByText('No series found. Try a different search term.')).not.toBeInTheDocument()
  })
  it('shows neutral hint when query is cleared', async () => {
    render(<ComicVineSearchDialog {...defaultProps({ threadTitle: 'Stormwatch' })} />)

    await waitFor(() => {
      expect(searchCalls().length).toBeGreaterThan(0)
    })

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: '' } })

    await waitFor(() => {
      expect(screen.getByText('Type a series name to search ComicVine')).toBeInTheDocument()
    })
    expect(screen.queryByText('No series found. Try a different search term.')).not.toBeInTheDocument()
  })
  it('opens a large modal on desktop', async () => {
    render(<ComicVineSearchDialog {...defaultProps()} />)

    await waitFor(() => {
      expect(screen.getByRole('dialog').className).toContain('max-w-4xl')
    })
  })
  it('renders series metadata at readable size with high contrast', async () => {
    render(<ComicVineSearchDialog {...defaultProps()} />)

    await waitFor(() => {
      expect(screen.getByText('Stormwatch')).toBeInTheDocument()
    })

    const metadataElements = screen.getAllByText(/WildStorm · 1993 · 12 issues/)
    expect(metadataElements.length).toBeGreaterThan(0)
    metadataElements.forEach((el) => {
      expect(el.className).toMatch(/text-sm/)
      expect(el.className).toContain('text-[var(--theme-text-primary)]')
    })
  })
  it('skips auto-map when issueNumber is null and shows plain issue list', async () => {
    issuesResponder = () => ({ data: {
      comicvine_volume_id: 42,
      series_name: 'Stormwatch',
      issues: [mockIssue],
    } })
    render(<ComicVineSearchDialog {...defaultProps({ issueNumber: null })} />)

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: 'Stormwatch' } })
    await waitFor(() => expect(screen.getByText('Stormwatch')).toBeInTheDocument())
    fireEvent.click(screen.getByText('Stormwatch'))

    await waitFor(() => expect(screen.getByText('#1')).toBeInTheDocument())
    expect(screen.queryByTestId('rematch-issue-context')).not.toBeInTheDocument()
    expect(screen.queryByText('Confirm Identity')).not.toBeInTheDocument()
  })
  it('shows "No issues found" when issueNumber is null and results are empty', async () => {
    issuesResponder = () => ({ data: {
      comicvine_volume_id: 42,
      series_name: 'Stormwatch',
      issues: [],
    } })
    render(<ComicVineSearchDialog {...defaultProps({ issueNumber: null })} />)

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: 'Stormwatch' } })
    await waitFor(() => expect(screen.getByText('Stormwatch')).toBeInTheDocument())
    fireEvent.click(screen.getByText('Stormwatch'))

    await waitFor(() =>
      expect(screen.getByText('No issues found in this series.')).toBeInTheDocument(),
    )
  })
  it('shows no-match message when issueNumber is provided but the series has no issues', async () => {
    issuesResponder = () => ({ data: {
      comicvine_volume_id: 42,
      series_name: 'Stormwatch',
      issues: [],
    } })
    render(<ComicVineSearchDialog {...defaultProps({ issueNumber: '99' })} />)

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: 'Stormwatch' } })
    await waitFor(() => expect(screen.getByText('Stormwatch')).toBeInTheDocument())
    fireEvent.click(screen.getByText('Stormwatch'))

    await waitFor(() =>
      expect(screen.getByText('No match for #99 in this series.')).toBeInTheDocument(),
    )
  })
  it('shows authored, alternate and provider numbers in the search target (#4652)', () => {
    render(
      <ComicVineSearchDialog
        {...defaultProps({ issueNumber: '3', issueNumberAlias: '100', providerIssueNumber: '101' })}
      />,
    )
    expect(
      screen.getByText((_, element) =>
        element?.tagName === 'SPAN'
        && element.textContent === 'Stormwatch Vol. 1 #3 (100) [CV #101]'),
    ).toBeInTheDocument()
  })
  it('shows error when loading series issues fails', async () => {
    issuesResponder = () => { throw new Error('Network error') }
    render(<ComicVineSearchDialog {...defaultProps()} />)

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: 'Stormwatch' } })
    await waitFor(() => expect(screen.getByText('Stormwatch')).toBeInTheDocument())
    fireEvent.click(screen.getByText('Stormwatch'))

    await waitFor(() =>
      expect(screen.getByRole('alert')).toHaveTextContent('Failed to load issues. Please try again.'),
    )
  })
  it('renders series name and metadata without truncating the year', async () => {
    searchResponder = () => ({ data: {
      query: 'Test',
      results: [{
        ...mockSeries,
        name: 'A Very Long Series Name That Could Potentially Be Truncated',
      }],
      total_available: 1,
      offset: 0,
      limit: 10,
      has_more: false,
      next_offset: null,
    } })

    render(<ComicVineSearchDialog {...defaultProps({ threadTitle: 'A Very Long Series Name That Could Potentially Be Truncated' })} />)

    await waitFor(() => {
      expect(screen.getByText(/A Very Long Series Name/)).toBeInTheDocument()
    })

    const metaText = screen.getByText(/WildStorm · 1993 · 12 issues/)
    expect(metaText).toBeInTheDocument()
  })

})

const ISSUE_URL = 'https://comicvine.gamespot.com/superman-34-i-superman/4000-1154070/'

const mockResolvedIssue = {
  comicvine_issue_id: 1154070,
  series_name: 'Superman',
  volume_id: 148476,
  issue_number: '34',
  name: 'I, Superman',
  cover_date: '2023-09-01',
  store_date: null,
  image_url: null,
  site_detail_url: null,
}

const mockVolume = {
  comicvine_volume_id: 148476,
  name: 'Superman',
  publisher: 'DC Comics',
  start_year: 2023,
  issue_count: 22,
  site_detail_url: null,
  image_url: null,
}

describe('ComicVineSearchDialog direct URL resolution (#2803)', () => {
  beforeEach(() => {
    searchResponder = () => ({ data: { query: '', results: [], total_available: 0, offset: 0, limit: 10, has_more: false, next_offset: null } })
  })
  it('resolves an issue URL to the confirm step without searching the volume', async () => {
    resolveResponder = () => ({ data: { input: ISSUE_URL, kind: 'issue', validation_error: null, issue: mockResolvedIssue, volume: null, issues: [] } })

    render(<ComicVineSearchDialog {...defaultProps({ issueNumber: '34' })} />)

    // The dialog auto-searches the pre-filled threadTitle on open; isolate the
    // URL-paste behavior so the assertion below only covers post-paste calls.
    await waitFor(() => expect(searchCalls().length).toBeGreaterThan(0))
    const searchBaseline = searchCalls().length

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: ISSUE_URL } })

    await waitFor(() =>
      expect(resolveCalls().some((c) => c.query.input?.[0] === ISSUE_URL)).toBe(true),
    )
    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Confirm Identity' })).toBeInTheDocument(),
    )
    expect(screen.getByText('Superman')).toBeInTheDocument()
    expect(screen.getByText(/I, Superman/)).toBeInTheDocument()
    expect(screen.getByText('2023-09-01')).toBeInTheDocument()
    expect(searchCalls().slice(searchBaseline)).toEqual([])
    expect(issuesCalls()).toEqual([])

    fireEvent.click(screen.getByRole('button', { name: 'Confirm Identity' }))

    await waitFor(() => expect(identityCalledWith(confirmCalls(), 1154070)).toBe(true))
    expect(replaceCalls()).toEqual([])
  })
  it('resolves an issue URL through the replace endpoint in replace mode', async () => {
    resolveResponder = () => ({ data: { input: ISSUE_URL, kind: 'issue', validation_error: null, issue: mockResolvedIssue, volume: null, issues: [] } })

    render(<ComicVineSearchDialog {...defaultProps({ mode: 'replace', issueNumber: '34' })} />)

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: ISSUE_URL } })

    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Confirm Identity' })).toBeInTheDocument(),
    )

    fireEvent.click(screen.getByRole('button', { name: 'Confirm Identity' }))

    await waitFor(() => expect(identityCalledWith(replaceCalls(), 1154070)).toBe(true))
    expect(confirmCalls()).toEqual([])
  })
  it('resolves a volume URL and auto-selects the exact issue-number match', async () => {
    const mockIssue34 = { ...mockIssue, comicvine_issue_id: 1002, issue_number: '34', name: 'I, Superman' }
    resolveResponder = () => ({ data: {
      input: 'https://comicvine.gamespot.com/superman/4050-148476/',
      kind: 'volume',
      validation_error: null,
      issue: null,
      volume: mockVolume,
      issues: [mockIssue, mockIssue34],
    } })

    render(<ComicVineSearchDialog {...defaultProps({ issueNumber: '34' })} />)

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: 'https://comicvine.gamespot.com/superman/4050-148476/' } })

    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Confirm Identity' })).toBeInTheDocument(),
    )
    expect(screen.getByText(/I, Superman/)).toBeInTheDocument()
    expect(issuesCalls()).toEqual([])

    fireEvent.click(screen.getByRole('button', { name: 'Confirm Identity' }))

    await waitFor(() => expect(identityCalledWith(confirmCalls(), 1002)).toBe(true))
  })
  it('shows the issue list when a volume URL has no exact issue-number match', async () => {
    resolveResponder = () => ({ data: {
      input: 'https://comicvine.gamespot.com/superman/4050-148476/',
      kind: 'volume',
      validation_error: null,
      issue: null,
      volume: mockVolume,
      issues: [mockIssue],
    } })

    render(<ComicVineSearchDialog {...defaultProps({ issueNumber: '99' })} />)

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: 'https://comicvine.gamespot.com/superman/4050-148476/' } })

    await waitFor(() => expect(screen.getByText('#1')).toBeInTheDocument())
    expect(screen.getByTestId('rematch-issue-context')).toHaveTextContent('#99')
    expect(screen.queryByRole('button', { name: 'Confirm Identity' })).not.toBeInTheDocument()
  })
  it('shows a clear inline validation error for an unsupported URL without mutating identity', async () => {
    resolveResponder = () => ({ data: {
      input: 'https://comicvine.example.com/superman/4050-148476/',
      kind: 'search',
      validation_error: "That doesn't look like a ComicVine issue or volume URL.",
      issue: null,
      volume: null,
      issues: [],
    } })

    render(<ComicVineSearchDialog {...defaultProps()} />)

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: 'https://comicvine.example.com/superman/4050-148476/' } })

    await waitFor(() =>
      expect(screen.getByRole('alert')).toHaveTextContent("That doesn't look like a ComicVine issue or volume URL."),
    )
    expect(screen.getByPlaceholderText('Search series title or paste a ComicVine URL')).toBeInTheDocument()
    expect(confirmCalls()).toEqual([])
  })
  it('keeps the dialog usable when URL resolution fails at the provider', async () => {
    resolveResponder = () => { throw new Error('Network error') }

    render(<ComicVineSearchDialog {...defaultProps()} />)

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: ISSUE_URL } })

    await waitFor(() =>
      expect(screen.getByRole('alert')).toHaveTextContent('Failed to search ComicVine. Please try again.'),
    )
    expect(screen.getByPlaceholderText('Search series title or paste a ComicVine URL')).toBeInTheDocument()
    expect(confirmCalls()).toEqual([])
  })
  it('handles volume resolution with empty issues array', async () => {
    resolveResponder = () => ({ data: {
      input: 'https://comicvine.gamespot.com/superman/4050-148476/',
      kind: 'volume',
      validation_error: null,
      issue: null,
      volume: mockVolume,
      issues: [],
    } })

    render(<ComicVineSearchDialog {...defaultProps({ issueNumber: '34' })} />)

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: 'https://comicvine.gamespot.com/superman/4050-148476/' } })

    await waitFor(() => expect(screen.getByText('#34')).toBeInTheDocument())
    expect(screen.getByTestId('rematch-issue-context')).toHaveTextContent('#34')
    expect(screen.queryByRole('button', { name: 'Confirm Identity' })).not.toBeInTheDocument()
  })
  it('handles volume resolution with null issue data', async () => {
    resolveResponder = () => ({ data: {
      input: 'https://comicvine.gamespot.com/superman-34-i-superman/4000-1154070/',
      kind: 'issue',
      validation_error: null,
      issue: null,
      volume: null,
      issues: [],
    } })

    render(<ComicVineSearchDialog {...defaultProps()} />)

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: 'https://comicvine.gamespot.com/superman-34-i-superman/4000-1154070/' } })

    await waitFor(() =>
      expect(screen.getByRole('alert')).toHaveTextContent('Failed to resolve ComicVine issue. Please try again.'),
    )
    expect(screen.getByPlaceholderText('Search series title or paste a ComicVine URL')).toBeInTheDocument()
    expect(confirmCalls()).toEqual([])
  })
  it('handles search kind resolution (plain text)', async () => {
    resolveResponder = () => ({ data: {
      input: 'https://fallback.test/search?q=plain',
      kind: 'search',
      validation_error: null,
      issue: null,
      volume: null,
      issues: [],
    } })

    render(<ComicVineSearchDialog {...defaultProps()} />)

    await waitFor(() => expect(searchCalls().length).toBeGreaterThan(0))

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: 'https://fallback.test/search?q=plain' } })

    await waitFor(() => {
      expect(searchCalledWith('https://fallback.test/search?q=plain', '10', '0', '43')).toBe(true)
    })
    expect(screen.getByPlaceholderText('Search series title or paste a ComicVine URL')).toBeInTheDocument()
    expect(confirmCalls()).toEqual([])
  })
  it('handles volume resolution with null volume data', async () => {
    resolveResponder = () => ({ data: {
      input: 'https://comicvine.gamespot.com/superman/4050-148476/',
      kind: 'volume',
      validation_error: null,
      issue: null,
      volume: null,
      issues: [],
    } })

    render(<ComicVineSearchDialog {...defaultProps()} />)

    await waitFor(() => expect(searchCalls().length).toBeGreaterThan(0))

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: 'https://comicvine.gamespot.com/superman/4050-148476/' } })

    await waitFor(() =>
      expect(screen.getByRole('alert')).toHaveTextContent('Failed to resolve ComicVine volume. Please try again.'),
    )
    expect(screen.getByPlaceholderText('Search series title or paste a ComicVine URL')).toBeInTheDocument()
    expect(confirmCalls()).toEqual([])
  })
})

describe('ComicVineSearchDialog paginated series search (#2803)', () => {
  beforeEach(() => {
  })
  it('shows Load more when more results exist, appends them without duplicates, and resets on query change', async () => {
    const pageOne = {
      query: 'Super',
      results: [
        { ...mockSeries, comicvine_volume_id: 1, name: 'Super Series' },
        { ...mockSeries, comicvine_volume_id: 2, name: 'Super Annual' },
      ],
      total_available: 3,
      offset: 0,
      limit: 10,
      has_more: true,
      next_offset: 2,
    }
    const pageTwo = {
      query: 'Super',
      results: [
        { ...mockSeries, comicvine_volume_id: 2, name: 'Super Annual' },
        { ...mockSeries, comicvine_volume_id: 3, name: 'Super Special' },
      ],
      total_available: 3,
      offset: 2,
      limit: 10,
      has_more: false,
      next_offset: null,
    }
    searchQueue([
      () => ({ data: pageOne }),
      () => ({ data: pageTwo }),
      () => ({
        data: {
          query: 'X-Force',
          results: [{ ...mockSeries, comicvine_volume_id: 9, name: 'X-Force' }],
          total_available: 1,
          offset: 0,
          limit: 10,
          has_more: false,
          next_offset: null,
        },
      }),
    ])

    render(<ComicVineSearchDialog {...defaultProps({ threadTitle: '' })} />)

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: 'Super' } })

    await waitFor(() => expect(screen.getByText('Super Series')).toBeInTheDocument())
    expect(screen.getByTestId('comicvine-load-more')).toBeInTheDocument()

    fireEvent.click(screen.getByTestId('comicvine-load-more'))

    await waitFor(() => expect(screen.getByText('Super Special')).toBeInTheDocument())
    expect(lastSearch()).toEqual({ q: 'Super', limit: '10', offset: '2', issue_id: '43' })

    const superAnnualButtons = screen.getAllByText('Super Annual')
    expect(superAnnualButtons).toHaveLength(1)
    expect(screen.getByText('Super Series')).toBeInTheDocument()
    expect(screen.queryByTestId('comicvine-load-more')).not.toBeInTheDocument()

    fireEvent.change(input, { target: { value: 'X-Force' } })

    await waitFor(() => expect(screen.getByText('X-Force')).toBeInTheDocument())
    expect(lastSearch()).toEqual({ q: 'X-Force', limit: '10', offset: '0', issue_id: '43' })
    expect(screen.queryByText('Super Series')).not.toBeInTheDocument()
    expect(screen.queryByText('Super Special')).not.toBeInTheDocument()
  })
  it('does not request the next page when the search is already running', async () => {
    const pageOne = {
      query: 'Super',
      results: [{ ...mockSeries, comicvine_volume_id: 1, name: 'Super Series' }],
      total_available: 20,
      offset: 0,
      limit: 10,
      has_more: true,
      next_offset: 1,
    }
    searchResponder = () => ({ data: pageOne })

    render(<ComicVineSearchDialog {...defaultProps({ threadTitle: '' })} />)

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: 'Super' } })

    await waitFor(() => expect(screen.getByText('Super Series')).toBeInTheDocument())
    const loadMore = screen.getByTestId('comicvine-load-more')
    fireEvent.click(loadMore)
    fireEvent.click(loadMore)

    await waitFor(() =>
      expect(searchCalls()).toHaveLength(2),
    )
  })
  it('does not show Load more when has_more is false', async () => {
    searchResponder = () => ({ data: {
      query: 'Super',
      results: [{ ...mockSeries, comicvine_volume_id: 1, name: 'Super Series' }],
      total_available: 1,
      offset: 0,
      limit: 10,
      has_more: false,
      next_offset: null,
    } })

    render(<ComicVineSearchDialog {...defaultProps({ threadTitle: '' })} />)

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: 'Super' } })

    await waitFor(() => expect(screen.getByText('Super Series')).toBeInTheDocument())
    expect(screen.queryByTestId('comicvine-load-more')).not.toBeInTheDocument()
  })
  it('does not show Load more when nextOffset is null', async () => {
    searchResponder = () => ({ data: {
      query: 'Super',
      results: [{ ...mockSeries, comicvine_volume_id: 1, name: 'Super Series' }],
      total_available: 2,
      offset: 0,
      limit: 10,
      has_more: true,
      next_offset: null,
    } })

    render(<ComicVineSearchDialog {...defaultProps({ threadTitle: '' })} />)

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: 'Super' } })

    await waitFor(() => expect(screen.getByText('Super Series')).toBeInTheDocument())
    expect(screen.queryByTestId('comicvine-load-more')).not.toBeInTheDocument()
  })
})

describe('ComicVineSearchDialog branch coverage gaps', () => {
  beforeEach(() => {
  })
  it('navigates back from confirm to select-issue when not a direct issue resolution', async () => {
    render(<ComicVineSearchDialog {...defaultProps({ issueNumber: null })} />)

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: 'Stormwatch' } })
    await waitFor(() => expect(screen.getByText('Stormwatch')).toBeInTheDocument())
    fireEvent.click(screen.getByText('Stormwatch'))
    await waitFor(() => expect(screen.getByText('#1')).toBeInTheDocument())
    fireEvent.click(screen.getByText('#1'))
    await waitFor(() => expect(screen.getByRole('button', { name: 'Confirm Identity' })).toBeInTheDocument())

    fireEvent.click(screen.getByRole('button', { name: '← Back to issues' }))
    await waitFor(() => expect(screen.getByText('← Back to search')).toBeInTheDocument())
  })
  it('navigates back from confirm to search when resolved via direct issue URL', async () => {
    resolveResponder = () => ({ data: { input: ISSUE_URL, kind: 'issue', validation_error: null, issue: mockResolvedIssue, volume: null, issues: [] } })

    render(<ComicVineSearchDialog {...defaultProps({ issueNumber: '34' })} />)

    await waitFor(() => expect(searchCalls().length).toBeGreaterThan(0))

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: ISSUE_URL } })

    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Confirm Identity' })).toBeInTheDocument(),
    )

    fireEvent.click(screen.getByRole('button', { name: '← Back to search' }))
    expect(screen.getByPlaceholderText('Search series title or paste a ComicVine URL')).toBeInTheDocument()
  })
  it('skips confirm when issueId is null', async () => {
    resolveResponder = () => ({ data: { input: ISSUE_URL, kind: 'issue', validation_error: null, issue: mockResolvedIssue, volume: null, issues: [] } })

    render(<ComicVineSearchDialog {...defaultProps({ issueId: null, issueNumber: '34' })} />)

    await waitFor(() => expect(searchCalls().length).toBeGreaterThan(0))

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: ISSUE_URL } })

    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Confirm Identity' })).toBeInTheDocument(),
    )

    fireEvent.click(screen.getByRole('button', { name: 'Confirm Identity' }))
    await waitFor(() => {
      expect(confirmCalls()).toEqual([])
      expect(replaceCalls()).toEqual([])
    })
  })
  it('handles Enter key to trigger search', async () => {
    render(<ComicVineSearchDialog {...defaultProps({ threadTitle: '' })} />)

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: 'X-Men' } })
    fireEvent.keyDown(input, { key: 'Enter' })

    await waitFor(() => expect(searchCalledWith('X-Men', '10', '0', '43')).toBe(true))
  })
  it('renders series results with image_url', async () => {
    searchResponder = () => ({ data: {
      query: 'Storm',
      results: [{ ...mockSeries, image_url: 'https://example.com/series.jpg' }],
      total_available: 1,
      offset: 0,
      limit: 10,
      has_more: false,
      next_offset: null,
    } })

    render(<ComicVineSearchDialog {...defaultProps({ threadTitle: '' })} />)

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: 'Storm' } })

    await waitFor(() => expect(screen.getByText('Stormwatch')).toBeInTheDocument())
    const images = screen.getByRole('dialog').querySelectorAll('img')
    expect(images.length).toBeGreaterThanOrEqual(1)
  })
  it('renders issue candidates with image_url', async () => {
    issuesResponder = () => ({ data: {
      comicvine_volume_id: 42,
      series_name: 'Stormwatch',
      issues: [{ ...mockIssue, image_url: 'https://example.com/issue.jpg' }],
    } })

    render(<ComicVineSearchDialog {...defaultProps({ issueNumber: null })} />)

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: 'Stormwatch' } })
    await waitFor(() => expect(screen.getByText('Stormwatch')).toBeInTheDocument())
    fireEvent.click(screen.getByText('Stormwatch'))
    await waitFor(() => expect(screen.getByText('#1')).toBeInTheDocument())
    const images = screen.getByRole('dialog').querySelectorAll('img')
    expect(images.length).toBeGreaterThanOrEqual(1)
  })
  it('renders confirm card with image_url from direct issue', async () => {
    resolveResponder = () => ({ data: {
      input: ISSUE_URL,
      kind: 'issue',
      validation_error: null,
      issue: { ...mockResolvedIssue, image_url: 'https://example.com/confirm.jpg' },
      volume: null,
      issues: [],
    } })

    render(<ComicVineSearchDialog {...defaultProps({ issueNumber: '34' })} />)

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: ISSUE_URL } })

    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Confirm Identity' })).toBeInTheDocument(),
    )
    const images = screen.getByRole('dialog').querySelectorAll('img')
    expect(images.length).toBeGreaterThanOrEqual(1)
  })
  it('shows no issues message when issueNumber is null and issue list is empty', async () => {
    issuesResponder = () => ({ data: {
      comicvine_volume_id: 42,
      series_name: 'Stormwatch',
      issues: [],
    } })

    render(<ComicVineSearchDialog {...defaultProps({ issueNumber: null })} />)

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: 'Stormwatch' } })
    await waitFor(() => expect(screen.getByText('Stormwatch')).toBeInTheDocument())
    fireEvent.click(screen.getByText('Stormwatch'))
    await waitFor(() => expect(screen.getByText('No issues found in this series.')).toBeInTheDocument())
  })
  it('shows issue list when issueNumber has no exact match in the series', async () => {
    issuesResponder = () => ({ data: {
      comicvine_volume_id: 42,
      series_name: 'Stormwatch',
      issues: [mockIssue],
    } })

    render(<ComicVineSearchDialog {...defaultProps({ issueNumber: '99' })} />)

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: 'Stormwatch' } })
    await waitFor(() => expect(screen.getByText('Stormwatch')).toBeInTheDocument())
    fireEvent.click(screen.getByText('Stormwatch'))
    await waitFor(() => expect(screen.getByText('#1')).toBeInTheDocument())
    expect(screen.getByTestId('rematch-issue-context')).toHaveTextContent('#99')
  })
  it('handles getSeriesIssues failure gracefully', async () => {
    issuesResponder = () => { throw new Error('Network error') }

    render(<ComicVineSearchDialog {...defaultProps({ issueNumber: null })} />)

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: 'Stormwatch' } })
    await waitFor(() => expect(screen.getByText('Stormwatch')).toBeInTheDocument())
    fireEvent.click(screen.getByText('Stormwatch'))
    await waitFor(() => expect(screen.getByText('Failed to load issues. Please try again.')).toBeInTheDocument())
  })
  it('handles confirm identity failure gracefully', async () => {
    confirmResponder = () => { throw new Error('Network error') }

    render(<ComicVineSearchDialog {...defaultProps({ issueNumber: null })} />)

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: 'Stormwatch' } })
    await waitFor(() => expect(screen.getByText('Stormwatch')).toBeInTheDocument())
    fireEvent.click(screen.getByText('Stormwatch'))
    await waitFor(() => expect(screen.getByText('#1')).toBeInTheDocument())
    fireEvent.click(screen.getByText('#1'))
    await waitFor(() => expect(screen.getByRole('button', { name: 'Confirm Identity' })).toBeInTheDocument())
    fireEvent.click(screen.getByRole('button', { name: 'Confirm Identity' }))
    await waitFor(() => expect(screen.getByText('Failed to confirm identity. Please try again.')).toBeInTheDocument())
  })
  it('shows issue list without auto-selecting when volume URL has no issueNumber match', async () => {
    resolveResponder = () => ({ data: {
      input: 'https://comicvine.gamespot.com/superman/4050-148476/',
      kind: 'volume',
      validation_error: null,
      issue: null,
      volume: mockVolume,
      issues: [mockIssue],
    } })

    render(<ComicVineSearchDialog {...defaultProps({ issueNumber: '34' })} />)

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: 'https://comicvine.gamespot.com/superman/4050-148476/' } })

    await waitFor(() => expect(screen.getByText('#1')).toBeInTheDocument())
    expect(screen.queryByRole('button', { name: 'Confirm Identity' })).not.toBeInTheDocument()
  })
  it('volume resolution without issueNumber leaves user on select-issue step', async () => {
    resolveResponder = () => ({ data: {
      input: 'https://comicvine.gamespot.com/superman/4050-148476/',
      kind: 'volume',
      validation_error: null,
      issue: null,
      volume: mockVolume,
      issues: [mockIssue],
    } })

    render(<ComicVineSearchDialog {...defaultProps({ issueNumber: null })} />)

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: 'https://comicvine.gamespot.com/superman/4050-148476/' } })

    await waitFor(() => expect(screen.getByText('#1')).toBeInTheDocument())
    expect(screen.queryByRole('button', { name: 'Confirm Identity' })).not.toBeInTheDocument()
  })
  it('handles clear query to reset pagination and search state', async () => {
    render(<ComicVineSearchDialog {...defaultProps({ threadTitle: '' })} />)

    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: 'X-Men' } })
    await waitFor(() => expect(searchCalls().length).toBeGreaterThan(0))
    fireEvent.change(input, { target: { value: '' } })

    await waitFor(() => expect(screen.queryByText('Stormwatch')).not.toBeInTheDocument())
  })
})

describe('ComicVineSearchDialog exact-issue scope (#6203)', () => {
  beforeEach(() => {
  })

  async function confirmStormwatchIssue() {
    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: 'Stormwatch' } })
    await waitFor(() => expect(screen.getByText('Stormwatch')).toBeInTheDocument())
    fireEvent.click(screen.getByText('Stormwatch'))
    await waitFor(() => expect(screen.getByRole('button', { name: 'Confirm Identity' })).toBeInTheDocument())
    fireEvent.click(screen.getByRole('button', { name: 'Confirm Identity' }))
  }
  it('completes the selected issue with an explicit map-this-comic-only action, with no sibling preview', async () => {
    const onClose = vi.fn()
    const onConfirmed = vi.fn()
    render(<ComicVineSearchDialog {...defaultProps({ onClose, onConfirmed })} />)
    await confirmStormwatchIssue()
    await waitFor(() => expect(identityCalledWith(confirmCalls(), 36956)).toBe(true))
    expect(onConfirmed).toHaveBeenCalledTimes(1)
    expect(await screen.findByTestId('comicvine-map-only')).toHaveTextContent('Map this comic only')
    fireEvent.click(await screen.findByTestId('comicvine-map-only'))
    expect(onClose).toHaveBeenCalledTimes(1)
  })
  it('completes after a pasted issue URL without entering series scope automatically', async () => {
    resolveResponder = () => ({ data: {
      input: ISSUE_URL,
      kind: 'issue',
      validation_error: null,
      issue: mockResolvedIssue,
      volume: null,
      issues: [],
    } })
    const onClose = vi.fn()
    render(<ComicVineSearchDialog {...defaultProps({ onClose, issueNumber: '34' })} />)
    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: ISSUE_URL } })
    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Confirm Identity' })).toBeInTheDocument(),
    )
    fireEvent.click(screen.getByRole('button', { name: 'Confirm Identity' }))

    await waitFor(() => expect(identityCalledWith(confirmCalls(), 1154070)).toBe(true))
    fireEvent.click(await screen.findByTestId('comicvine-map-only'))
    expect(onClose).toHaveBeenCalledTimes(1)
  })
  it('completes after replacing a mapping without sibling preview or commit', async () => {
    const onClose = vi.fn()
    render(<ComicVineSearchDialog {...defaultProps({ mode: 'replace', onClose })} />)
    await confirmStormwatchIssue()
    await waitFor(() => expect(identityCalledWith(replaceCalls(), 36956)).toBe(true))
    expect(confirmCalls()).toEqual([])
    fireEvent.click(await screen.findByTestId('comicvine-map-only'))
    expect(onClose).toHaveBeenCalledTimes(1)
  })
  it('keeps the sibling/batch action reachable only after explicit opt-in', async () => {
    const onSiblingsMapped = vi.fn()
    render(
      <ComicVineSearchDialog
        {...defaultProps({ onSiblingsMapped })}
      />,
    )
    await confirmStormwatchIssue()
    expect(await screen.findByTestId('comicvine-map-only')).toBeInTheDocument()
    expect(screen.getByTestId('comicvine-review-siblings')).toBeInTheDocument()
    // No series preview/commit until the reader opts in.
    expect(screen.queryByTestId('sibling-mapping-offer')).not.toBeInTheDocument()
    expect(previewCalls()).toEqual([])
    expect(commitCalls()).toEqual([])
    fireEvent.click(screen.getByTestId('comicvine-review-siblings'))
    await waitFor(() =>
      expect(screen.getByRole('heading', { name: 'Map Sibling Issues' })).toBeInTheDocument(),
    )
    expect(screen.getByTestId('sibling-mapping-offer')).toBeInTheDocument()
    expect(jsonBody(previewCalls().at(-1)!)).toEqual({ origin_issue_id: 43, provider: 'comicvine', provider_series_external_id: '42' })
    fireEvent.click(await screen.findByTestId('sibling-mapping-approve'))
    await waitFor(() => expect(commitCalls()).toHaveLength(1))
    await waitFor(() => expect(onSiblingsMapped).toHaveBeenCalledWith([7, 8]))
  })
  it('shows map-this-comic-only completion even if the parent refresh fails', async () => {
    const onClose = vi.fn()
    const onConfirmed = vi.fn().mockRejectedValue(new Error('refresh failed'))
    render(<ComicVineSearchDialog {...defaultProps({ onClose, onConfirmed })} />)
    await confirmStormwatchIssue()
    await waitFor(() => expect(identityCalledWith(confirmCalls(), 36956)).toBe(true))
    expect(screen.queryByText('Failed to confirm identity. Please try again.')).not.toBeInTheDocument()
    fireEvent.click(await screen.findByTestId('comicvine-map-only'))
    expect(onClose).toHaveBeenCalledTimes(1)
  })
})

describe('ComicVineSearchDialog single-state loading (#3448)', () => {
  beforeEach(() => {
  })

  function deferred<T>() {
    let resolve: (value: T) => void = () => {}
    let reject: (reason?: unknown) => void = () => {}
    const promise = new Promise<T>((res, rej) => {
      resolve = res
      reject = rej
    })
    return { promise, resolve, reject }
  }

  type SeriesResponse = {
    query: string
    results: (typeof mockSeries)[]
    total_available: number
    offset: number
    limit: number
    has_more: boolean
    next_offset: number | null
  }
  it('clears stale series results and the spinner when a search fails', async () => {
    searchQueue([
      () => ({
        data: { query: '', results: [mockSeries], total_available: 1, offset: 0, limit: 10, has_more: false, next_offset: null },
      }),
      () => { throw new Error('provider down') },
    ])
    render(<ComicVineSearchDialog {...defaultProps({ threadTitle: '' })} />)
    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')

    fireEvent.change(input, { target: { value: 'Stormwatch' } })
    await waitFor(() => expect(screen.getByText('Stormwatch')).toBeInTheDocument())

    fireEvent.change(input, { target: { value: 'Stormwatch Fails' } })

    await waitFor(() =>
      expect(screen.getByText('Failed to search ComicVine. Please try again.')).toBeInTheDocument(),
    )
    expect(screen.queryByText('Stormwatch')).not.toBeInTheDocument()
    expect(document.querySelector('.animate-spin')).toBeNull()
    expect(screen.getByTestId('comicvine-retry')).toBeInTheDocument()
  })
  it('retries a failed search and recovers without a stale error', async () => {
    searchQueue([
      () => { throw new Error('provider down') },
      () => ({
        data: {
          query: 'Recover Query',
          results: [{ ...mockSeries, name: 'Recovered Series' }],
          total_available: 1,
          offset: 0,
          limit: 10,
          has_more: false,
          next_offset: null,
        },
      }),
    ])
    render(<ComicVineSearchDialog {...defaultProps({ threadTitle: '' })} />)
    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')

    fireEvent.change(input, { target: { value: 'Recover Query' } })
    await waitFor(() => expect(screen.getByTestId('comicvine-retry')).toBeInTheDocument())

    fireEvent.click(screen.getByTestId('comicvine-retry'))

    await waitFor(() => expect(screen.getByText('Recovered Series')).toBeInTheDocument())
    expect(lastSearch()).toEqual({ q: 'Recover Query', limit: '10', offset: '0', issue_id: '43' })
    expect(screen.queryByRole('alert')).not.toBeInTheDocument()
  })
  it('never shows "No match" while the issue list failed to load, and retry refetches', async () => {
    issuesQueue([
      () => { throw new Error('provider down') },
      () => ({
        data: {
          comicvine_volume_id: 42,
          series_name: 'Stormwatch',
          issues: [{ ...mockIssue, issue_number: '40', name: 'Forty' }],
        },
      }),
    ])
    render(<ComicVineSearchDialog {...defaultProps({ issueNumber: '40' })} />)
    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')

    fireEvent.change(input, { target: { value: 'Stormwatch' } })
    await waitFor(() => expect(screen.getByText('Stormwatch')).toBeInTheDocument())

    fireEvent.click(screen.getByText('Stormwatch'))

    await waitFor(() =>
      expect(screen.getByText('Failed to load issues. Please try again.')).toBeInTheDocument(),
    )
    expect(screen.queryByText(/No match for #40/)).not.toBeInTheDocument()

    fireEvent.click(screen.getByTestId('comicvine-retry'))

    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Confirm Identity' })).toBeInTheDocument(),
    )
    expect(issuesCalls().at(-1)?.path).toBe('/api/v2/comicvine/series/42/issues')
    expect(issuesCalls().at(-1)?.query.series_name?.[0]).toBe('Stormwatch')
  })
  it('ignores an out-of-order series response so the latest query wins', async () => {
    const first = deferred<SeriesResponse>()
    const second = deferred<SeriesResponse>()
    searchResponder = (searchQuery: string) =>
      (searchQuery === 'First Query' ? first.promise : second.promise).then((data) => ({ data }))

    render(<ComicVineSearchDialog {...defaultProps({ threadTitle: '' })} />)
    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')

    fireEvent.change(input, { target: { value: 'First Query' } })
    await waitFor(() => expect(searchCalledWith('First Query', '10', '0', '43')).toBe(true))

    fireEvent.change(input, { target: { value: 'Second Query' } })
    await waitFor(() => expect(searchCalledWith('Second Query', '10', '0', '43')).toBe(true))

    await act(async () => {
      second.resolve({
        query: 'Second Query',
        results: [{ ...mockSeries, comicvine_volume_id: 22, name: 'Second Series' }],
        total_available: 1,
        offset: 0,
        limit: 10,
        has_more: false,
        next_offset: null,
      })
    })
    expect(screen.getByText('Second Series')).toBeInTheDocument()

    await act(async () => {
      first.resolve({
        query: 'First Query',
        results: [{ ...mockSeries, comicvine_volume_id: 11, name: 'First Series' }],
        total_available: 1,
        offset: 0,
        limit: 10,
        has_more: false,
        next_offset: null,
      })
    })
    expect(screen.getByText('Second Series')).toBeInTheDocument()
    expect(screen.queryByText('First Series')).not.toBeInTheDocument()
  })
  it('ignores a stale response that lands while a newer query is still debouncing', async () => {
    const first = deferred<SeriesResponse>()
    const second = deferred<SeriesResponse>()
    searchResponder = (searchQuery: string) =>
      (searchQuery === 'First Query' ? first.promise : second.promise).then((data) => ({ data }))

    render(<ComicVineSearchDialog {...defaultProps({ threadTitle: '' })} />)
    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')

    fireEvent.change(input, { target: { value: 'First Query' } })
    await waitFor(() => expect(searchCalledWith('First Query', '10', '0', '43')).toBe(true))

    fireEvent.change(input, { target: { value: 'Second Query' } })
    await act(async () => {
      first.resolve({
        query: 'First Query',
        results: [{ ...mockSeries, comicvine_volume_id: 11, name: 'First Series' }],
        total_available: 1,
        offset: 0,
        limit: 10,
        has_more: false,
        next_offset: null,
      })
    })

    expect(screen.queryByText('First Series')).not.toBeInTheDocument()
  })
  it('ignores a stale response that lands after the reader clears the query', async () => {
    const first = deferred<SeriesResponse>()
    searchResponder = () => first.promise.then((data) => ({ data }))

    render(<ComicVineSearchDialog {...defaultProps({ threadTitle: '' })} />)
    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')

    fireEvent.change(input, { target: { value: 'Abandoned Query' } })
    await waitFor(() => expect(searchCalledWith('Abandoned Query', '10', '0', '43')).toBe(true))

    fireEvent.change(input, { target: { value: '' } })
    await waitFor(() =>
      expect(screen.getByText('Type a series name to search ComicVine')).toBeInTheDocument(),
    )

    await act(async () => {
      first.resolve({
        query: 'Abandoned Query',
        results: [{ ...mockSeries, comicvine_volume_id: 21, name: 'Abandoned Series' }],
        total_available: 1,
        offset: 0,
        limit: 10,
        has_more: false,
        next_offset: null,
      })
    })

    // Clearing the field abandons the query, so its late response must not repopulate the
    // result list next to the "type a series name" hint.
    expect(screen.queryByText('Abandoned Series')).not.toBeInTheDocument()
    expect(screen.getByText('Type a series name to search ComicVine')).toBeInTheDocument()
  })
  it('ignores a stale response that lands after the dialog context resets', async () => {
    const first = deferred<SeriesResponse>()
    searchResponder = () => first.promise.then((data) => ({ data }))

    const { rerender } = render(
      <ComicVineSearchDialog {...defaultProps({ threadTitle: 'Stormwatch Vol. 1' })} />,
    )
    await waitFor(() => expect(searchCalledWith('Stormwatch Vol. 1', '10', '0', '43')).toBe(true))

    rerender(<ComicVineSearchDialog {...defaultProps({ threadTitle: 'The Authority' })} />)
    expect(
      screen.getByPlaceholderText('Search series title or paste a ComicVine URL'),
    ).toHaveValue('The Authority')

    await act(async () => {
      first.resolve({
        query: 'Stormwatch Vol. 1',
        results: [{ ...mockSeries, comicvine_volume_id: 31, name: 'Stale Series' }],
        total_available: 1,
        offset: 0,
        limit: 10,
        has_more: false,
        next_offset: null,
      })
    })

    expect(screen.queryByText('Stale Series')).not.toBeInTheDocument()
  })
  it('does not carry a failed issue load back onto the search screen', async () => {
    issuesQueue([() => { throw new Error('provider down') }])
    render(<ComicVineSearchDialog {...defaultProps({ issueNumber: '40' })} />)
    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')

    fireEvent.change(input, { target: { value: 'Stormwatch' } })
    await waitFor(() => expect(screen.getByText('Stormwatch')).toBeInTheDocument())

    fireEvent.click(screen.getByText('Stormwatch'))

    await waitFor(() =>
      expect(screen.getByText('Failed to load issues. Please try again.')).toBeInTheDocument(),
    )

    fireEvent.click(screen.getByRole('button', { name: '← Back to search' }))

    // The issue step's failure belongs to the issue step: the search screen must not inherit
    // an error (or a retry that would re-run the wrong request) it cannot act on.
    await waitFor(() =>
      expect(
        screen.queryByText('Failed to load issues. Please try again.'),
      ).not.toBeInTheDocument(),
    )
    expect(screen.queryByTestId('comicvine-retry')).not.toBeInTheDocument()
    expect(screen.getByText('Stormwatch')).toBeInTheDocument()
  })
  it('ignores a late issue success after the reader returns to search', async () => {
    const issues = deferred<{
      comicvine_volume_id: number
      series_name: string
      issues: (typeof mockIssue)[]
    }>()
    issuesResponder = () => issues.promise.then((data) => ({ data }))

    render(<ComicVineSearchDialog {...defaultProps({ issueNumber: '40' })} />)
    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')

    fireEvent.change(input, { target: { value: 'Stormwatch' } })
    await waitFor(() => expect(screen.getByText('Stormwatch')).toBeInTheDocument())
    fireEvent.click(screen.getByText('Stormwatch'))

    // The reader leaves the issue step while its request is still outstanding.
    fireEvent.click(await screen.findByRole('button', { name: '← Back to search' }))

    await act(async () => {
      issues.resolve({
        comicvine_volume_id: 42,
        series_name: 'Stormwatch',
        issues: [{ ...mockIssue, issue_number: '40', name: 'Forty' }],
      })
    })

    // The abandoned request must not pull the reader onto the confirm step.
    expect(
      screen.getByPlaceholderText('Search series title or paste a ComicVine URL'),
    ).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Confirm Identity' })).not.toBeInTheDocument()
  })
  it('ignores a late issue failure after the reader returns to search', async () => {
    const issues = deferred<{
      comicvine_volume_id: number
      series_name: string
      issues: (typeof mockIssue)[]
    }>()
    issuesResponder = () => issues.promise.then((data) => ({ data }))

    render(<ComicVineSearchDialog {...defaultProps({ issueNumber: '40' })} />)
    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')

    fireEvent.change(input, { target: { value: 'Stormwatch' } })
    await waitFor(() => expect(screen.getByText('Stormwatch')).toBeInTheDocument())
    fireEvent.click(screen.getByText('Stormwatch'))

    fireEvent.click(await screen.findByRole('button', { name: '← Back to search' }))

    await act(async () => {
      issues.reject(new Error('provider down'))
    })

    expect(
      screen.queryByText('Failed to load issues. Please try again.'),
    ).not.toBeInTheDocument()
    expect(
      screen.getByPlaceholderText('Search series title or paste a ComicVine URL'),
    ).toBeInTheDocument()
  })
  it('cancels a still-debouncing query when the reader closes the dialog', async () => {
    vi.useFakeTimers()
    const abandoned = deferred<SeriesResponse>()
    searchResponder = () => abandoned.promise.then((data) => ({ data }))

    const { rerender } = render(<ComicVineSearchDialog {...defaultProps({ threadTitle: '' })} />)
    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')

    // Dismissing inside the debounce window must cancel the armed timer instead of leaving
    // it to ask the provider for a term the reader already walked away from (#3872).
    fireEvent.change(input, { target: { value: 'Stormwatch' } })
    rerender(<ComicVineSearchDialog {...defaultProps({ threadTitle: '', isOpen: false })} />)
    expect(vi.getTimerCount()).toBe(0)

    // Advance exactly the debounce interval the abandoned keystroke had armed: a
    // surviving timer would fire the provider call here (#7152).
    act(() => {
      vi.advanceTimersByTime(SEARCH_DEBOUNCE_MS)
    })
    await act(async () => {
      abandoned.resolve({
        query: 'Stormwatch',
        results: [{ ...mockSeries, comicvine_volume_id: 31, name: 'Abandoned Series' }],
        total_available: 1,
        offset: 0,
        limit: 10,
        has_more: false,
        next_offset: null,
      })
    })

    expect(searchCalls()).toEqual([])
    expect(screen.queryByText('Abandoned Series')).not.toBeInTheDocument()
  })
})

