import { registerComicIdentityUnsafeUrlCases } from './ComicIdentity.unsafe-url.cases'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import type { ReactElement, ReactNode } from 'react'
import { AxiosError } from 'axios'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { ToastContextSpy } from './toastTestHarness'
import { createToastSpy } from './toastSpy'
import api from '../services/api'
import type { ComicVineIssueIntelligence } from '../services/api-comicvine'
import {
  installNetworkLedger,
  type LedgerResponse,
  type NetworkLedger,
} from '../test/network-budget/requestLedger'
import { ComicIdentity } from '../pages/RollPage/components/ComicIdentity'

const toast = createToastSpy()

function renderWithToast(ui: ReactElement) {
  const Wrapper = ({ children }: { children: ReactNode }) => (
    <ToastContextSpy value={toast}>{children}</ToastContextSpy>
  )
  return render(ui, { wrapper: Wrapper })
}

const INTELLIGENCE = 'GET /api/v2/issues/1/comicvine'
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
/** Answers for the related-discovery read, used in order; the plain read always gets `stored`. */
let relatedAnswers: Array<() => LedgerResponse>
let stored: ComicVineIssueIntelligence

/** Related-discovery reads the component sent. */
const relatedReads = () =>
  ledger
    .requests()
    .filter(request => `${request.method} ${request.path}` === INTELLIGENCE && request.query.include_related)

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
    metadata_status: 'complete',
  }
}

describe('ComicIdentity related-discovery failure contract (#6194)', () => {
  beforeEach(() => {
    stored = storedIntelligence()
    relatedAnswers = []
    ledger = installNetworkLedger(api, {
      handlers: {
        [INTELLIGENCE]: request => {
          if (!request.query.include_related) return { data: stored }
          const next = relatedAnswers.shift()
          return next ? next() : { status: 500 }
        },
        'GET /api/v2/reading-orders/': () => ({ data: { reading_orders: [] } }),
      },
    })
  })

  afterEach(() => {
    api.defaults.adapter = originalAdapter
  })

  it('explains a failed related discovery instead of degrading to a lone Retry', async () => {
    relatedAnswers = [() => ({ status: 503 })]

    renderWithToast(<ComicIdentity issueId={1} />)
    await waitFor(() => expect(screen.getByText('Cached Writer')).toBeInTheDocument())
    fireEvent.click(screen.getByRole('button', { name: 'Show related comics' }))

    await waitFor(() => expect(screen.getByTestId('related-discovery-error')).toBeInTheDocument())
    expect(screen.getByTestId('related-discovery-error')).toHaveTextContent(
      'Related comics could not be loaded: Request failed with status code 503',
    )
    expect(screen.getByRole('button', { name: 'Retry related comics' })).toBeInTheDocument()
    expect(screen.queryByText('Loading related comics…')).not.toBeInTheDocument()
    expect(relatedReads()).toHaveLength(1)
    // Existing identity content stays mounted while only related discovery fails.
    expect(screen.getByText('Cached Writer')).toBeInTheDocument()
  })

  it('explains a related-discovery timeout and clears the error when Retry succeeds', async () => {
    relatedAnswers = [
      () => {
        // The client's own deadline surfaces as axios' ECONNABORTED timeout error.
        throw new AxiosError('timeout of 60000ms exceeded', AxiosError.ECONNABORTED)
      },
      () => ({
        data: {
          ...stored,
          story_arcs: [{
            comicvine_arc_id: 9,
            total_related_count: null,
            name: 'Recovered Arc',
            comicvine_url: null,
            related_issues: [],
          }],
        },
      }),
    ]

    renderWithToast(<ComicIdentity issueId={1} />)
    await waitFor(() => expect(screen.getByText('Cached Writer')).toBeInTheDocument())
    fireEvent.click(screen.getByRole('button', { name: 'Show related comics' }))

    await waitFor(() => expect(screen.getByTestId('related-discovery-error')).toHaveTextContent(
      'Related comics could not be loaded because the request timed out.',
    ))
    fireEvent.click(screen.getByRole('button', { name: 'Retry related comics' }))
    await waitFor(() => expect(screen.queryByTestId('related-discovery-error')).not.toBeInTheDocument())
    expect(screen.getByText('Recovered Arc')).toBeInTheDocument()
    expect(relatedReads()).toHaveLength(2)
  })
})

registerComicIdentityUnsafeUrlCases()
