/**
 * Exact-issue scope for singular Map/Change (#6203).
 *
 * A confirm or replace from the shared dialog must close on the one selected
 * comic and never request a sibling series preview/commit, and it must not
 * touch read, rating, queue or die state. These cases exercise the reported
 * unread non-frontier X-Men #96 and an already-read remap.
 */
import { fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { AxiosAdapter } from 'axios'
import type { ReactElement, ReactNode } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import api from '../services/api'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'

import ComicVineSearchDialog from '../components/ComicVineSearchDialog'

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

const SEARCH = 'GET /api/v2/comicvine/search/series'
const SERIES_ISSUES = 'GET /api/v2/comicvine/series/42/issues'
const CONFIRM = 'POST /api/v2/comicvine/issues/1668/identity:confirm'
const REPLACE = 'POST /api/v2/comicvine/issues/1668/identity:replace'
const originalAdapter = api.defaults.adapter

const MAPPED_IDENTITY = {
  issue_id: 1668,
  has_confirmed_identity: true,
  comicvine_issue_id: '36956',
  confirmed_mappings: [],
  candidate_mappings: [],
  has_unresolved: false,
}

let ledger: NetworkLedger
/** The identity write the dialog posted, keyed by URL. */
type IdentityWriteBody = { comicvine_issue_id: number; reason?: string }
let identityBodies: Record<string, IdentityWriteBody> = {}

/** Every request the dialog sent other than the reads that find the issue. */
function requestsBeyondLookup(): string[] {
  return ledger
    .requests()
    .map((request) => `${request.method} ${request.path}`)
    .filter((key) => key !== SEARCH && key !== SERIES_ISSUES && key !== 'GET /api/v2/auth/csrf')
}

function renderDialog(element: ReactElement) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return render(element, {
    wrapper: ({ children }: { children: ReactNode }) => (
      <QueryClientProvider client={client}>{children}</QueryClientProvider>
    ),
  })
}

describe('ComicVineSearchDialog exact-issue scope (#6203)', () => {
  beforeEach(() => {
    identityBodies = {}
    ledger = installNetworkLedger(api, {
      handlers: {
        [SEARCH]: () => ({
          data: {
            query: '',
            results: [mockSeries],
            total_available: 1,
            offset: 0,
            limit: 10,
            has_more: false,
            next_offset: null,
          },
        }),
        [SERIES_ISSUES]: () => ({
          data: { comicvine_volume_id: 42, series_name: 'Stormwatch', issues: [mockIssue] },
        }),
        [CONFIRM]: () => ({ data: MAPPED_IDENTITY }),
        [REPLACE]: () => ({ data: MAPPED_IDENTITY }),
      },
    })
    // SAFETY: installNetworkLedger always installs an axios adapter function.
    const ledgerAdapter = api.defaults.adapter as AxiosAdapter
    api.defaults.adapter = (config) => {
      if (config.method === 'post' && config.url?.includes('/identity:')) {
        identityBodies[String(config.url)] = JSON.parse(String(config.data))
      }
      return ledgerAdapter(config)
    }
  })

  afterEach(() => {
    expect(ledger.unhandled().filter((request) => request !== 'GET /api/v2/auth/csrf')).toEqual([])
    api.defaults.adapter = originalAdapter
  })

  async function confirmStormwatchIssue() {
    const input = screen.getByPlaceholderText('Search series title or paste a ComicVine URL')
    fireEvent.change(input, { target: { value: 'Stormwatch' } })
    await waitFor(() => expect(screen.getByText('Stormwatch')).toBeInTheDocument())
    fireEvent.click(screen.getByText('Stormwatch'))
    await waitFor(() => expect(screen.getByText('#1')).toBeInTheDocument())
    if (!screen.queryByRole('button', { name: 'Confirm Identity' })) {
      // A non-matching authored number (e.g. X-Men #96) lands on the issue picker.
      fireEvent.click(screen.getByText('#1'))
    }
    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Confirm Identity' })).toBeInTheDocument(),
    )
    fireEvent.click(screen.getByRole('button', { name: 'Confirm Identity' }))
  }

  it('confirms an unread non-frontier X-Men #96 without sibling or read/rating/queue/die side effects', async () => {
    const onClose = vi.fn()
    const onConfirmed = vi.fn()
    renderDialog(
      <ComicVineSearchDialog
        {...defaultProps({
          issueId: 1668,
          issueNumber: '96',
          threadTitle: 'X-Men',
          onClose,
          onConfirmed,
        })}
      />,
    )
    await confirmStormwatchIssue()
    await waitFor(() => expect(requestsBeyondLookup()).toEqual([CONFIRM]))
    expect(identityBodies['/v2/comicvine/issues/1668/identity:confirm']).toEqual({ comicvine_issue_id: 36956 })
    await waitFor(() => expect(onConfirmed).toHaveBeenCalledTimes(1))
    // The individual mapping is complete and explicit; batch review is opt-in only.
    expect(await screen.findByTestId('comicvine-map-only')).toBeInTheDocument()
    expect(screen.getByTestId('comicvine-review-siblings')).toBeInTheDocument()
    expect(onClose).not.toHaveBeenCalled()
    fireEvent.click(screen.getByTestId('comicvine-map-only'))
    expect(onClose).toHaveBeenCalledTimes(1)
    // The confirm is the only write: no sibling preview or commit, and no
    // read, rating, queue or die change.
    expect(requestsBeyondLookup()).toEqual([CONFIRM])
  })

  it('replaces an already-read issue without sibling or read/rating/queue/die side effects', async () => {
    const onClose = vi.fn()
    renderDialog(
      <ComicVineSearchDialog
        {...defaultProps({
          issueId: 1668,
          issueNumber: '96',
          threadTitle: 'X-Men',
          mode: 'replace',
          onClose,
        })}
      />,
    )
    await confirmStormwatchIssue()
    await waitFor(() => expect(requestsBeyondLookup()).toEqual([REPLACE]))
    expect(identityBodies['/v2/comicvine/issues/1668/identity:replace']).toMatchObject({ comicvine_issue_id: 36956 })
    expect(await screen.findByTestId('comicvine-map-only')).toBeInTheDocument()
    expect(onClose).not.toHaveBeenCalled()
    fireEvent.click(screen.getByTestId('comicvine-map-only'))
    expect(onClose).toHaveBeenCalledTimes(1)
    expect(requestsBeyondLookup()).toEqual([REPLACE])
  })
})
