import { render, screen, waitFor } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import type { AxiosAdapter } from 'axios'
import type { ReactNode } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import AddToComicPileDialog from '../components/AddToComicPileDialog'
import { ToastProvider } from '../contexts/ToastContext'
import api from '../services/api'
import {
  installNetworkLedger,
  type LedgerResponse,
  type NetworkLedger,
} from '../test/network-budget/requestLedger'

const READING_ORDERS = 'GET /api/v2/reading-orders/'
const IMPORT_ISSUE = 'POST /api/v2/comicvine/issues:import'
const originalAdapter = api.defaults.adapter

let ledger: NetworkLedger
let importReply: LedgerResponse
let importBodies: unknown[] = []

/** Answer the next issue import with a 409 carrying `detail`, as the server does. */
function rejectImport(detail: Record<string, string | number>) {
  importReply = { status: 409, data: { detail } }
}

function Providers({ children }: { children: ReactNode }) {
  return (
    <ToastProvider>
      <MemoryRouter>{children}</MemoryRouter>
    </ToastProvider>
  )
}

describe('AddToComicPileDialog', () => {
  beforeEach(() => {
    importBodies = []
    importReply = {
      data: {
        thread_id: 77,
        issue_id: 88,
        external_identity_id: 99,
        reading_order_id: null,
        position: null,
        total_items: null,
      },
    }
    ledger = installNetworkLedger(api, {
      handlers: {
        [READING_ORDERS]: () => ({ data: { reading_orders: [] } }),
        [IMPORT_ISSUE]: () => importReply,
      },
    })
    // SAFETY: installNetworkLedger always installs an axios adapter function.
    const ledgerAdapter = api.defaults.adapter as AxiosAdapter
    api.defaults.adapter = (config) => {
      if (config.method === 'post' && config.url === '/v2/comicvine/issues:import') {
        importBodies.push(JSON.parse(String(config.data)))
      }
      return ledgerAdapter(config)
    }
  })

  afterEach(() => {
    expect(ledger.unhandled().filter((request) => request !== 'GET /api/v2/auth/csrf')).toEqual([])
    api.defaults.adapter = originalAdapter
  })

  it('prefills Thread Title with series name and volume year only, never issue number', () => {
    render(
      <AddToComicPileDialog
        isOpen
        seriesName="Astonishing X-Men"
        volumeYear={2004}
        issueNumber="1"
        comicvineIssueId="12345"
        comicvineVolumeId="4050-123"
        imageUrl={null}
        onClose={vi.fn()}
        onAdded={vi.fn()}
      />,
      { wrapper: Providers },
    )

    // SAFETY: getByLabelText returns HTMLElement; this test asserts on the rendered input's value.
    const title = screen.getByLabelText('Thread Title') as HTMLInputElement
    expect(title.value).toBe('Astonishing X-Men (2004)')
    expect(title.value).not.toContain('#1')
  })

  it('keeps the prefilled title editable', async () => {
    const user = userEvent.setup()
    render(
      <AddToComicPileDialog
        isOpen
        seriesName="Astonishing X-Men"
        volumeYear={2004}
        issueNumber="1"
        comicvineIssueId="12345"
        imageUrl={null}
        onClose={vi.fn()}
        onAdded={vi.fn()}
      />,
      { wrapper: Providers },
    )

    // SAFETY: getByLabelText returns HTMLElement; this test asserts on the rendered input's value.
    const title = screen.getByLabelText('Thread Title') as HTMLInputElement
    await user.clear(title)
    await user.type(title, 'My Custom Title')
    expect(title.value).toBe('My Custom Title')
  })

  it('sends the normalized ComicVine volume identity when present', async () => {
    const user = userEvent.setup()
    render(
      <AddToComicPileDialog
        isOpen
        seriesName="Astonishing X-Men"
        volumeYear={2004}
        issueNumber="1"
        comicvineIssueId="12345"
        comicvineVolumeId="4050-67890"
        imageUrl={null}
        onClose={vi.fn()}
        onAdded={vi.fn()}
      />,
      { wrapper: Providers },
    )

    await user.click(screen.getByRole('button', { name: 'Add to ComicPile' }))

    await waitFor(() => expect(importBodies).toHaveLength(1))
    expect(importBodies[0]).toEqual(
      expect.objectContaining({
        title: 'Astonishing X-Men (2004)',
        comicvine_issue_id: 12345,
        issue_number: '1',
        comicvine_volume_id: 67890,
      }),
    )
  })

  it('renders a conflict sentence naming the existing thread and issue for an already-owned 409 response', async () => {
    const user = userEvent.setup()
    rejectImport({
      code: 'duplicate_physical_issue',
      comicvine_issue_id: 12345,
      existing_issue_id: 42,
      thread_id: 77,
      thread_title: 'CBL: Astonishing X-Men (2004)',
      message: 'ComicVine issue 12345 already exists as issue 42',
    })

    render(
      <AddToComicPileDialog
        isOpen
        seriesName="Astonishing X-Men"
        volumeYear={2004}
        issueNumber="1"
        comicvineIssueId="12345"
        imageUrl={null}
        onClose={vi.fn()}
        onAdded={vi.fn()}
      />,
      { wrapper: Providers },
    )

    await user.click(screen.getByRole('button', { name: 'Add to ComicPile' }))

    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent(
      'Astonishing X-Men #1 is already in "CBL: Astonishing X-Men (2004)" (Issue 42). Open that thread instead of adding a duplicate.',
    )
    expect(alert).not.toHaveTextContent('Request failed with status code 409')
  })

  it('renders a plain occupied-issue-number conflict and names the series thread', async () => {
    const user = userEvent.setup()
    rejectImport({
      code: 'duplicate_issue_number',
      message: 'Issue number 1 already exists in this thread',
    })

    render(
      <AddToComicPileDialog
        isOpen
        seriesName="Astonishing X-Men"
        issueNumber="1"
        comicvineIssueId="12345"
        imageUrl={null}
        onClose={vi.fn()}
        onAdded={vi.fn()}
      />,
      { wrapper: Providers },
    )

    await user.click(screen.getByRole('button', { name: 'Add to ComicPile' }))

    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent('Issue 1 is already in Astonishing X-Men. Open that series instead of adding a duplicate.')
    expect(alert).not.toHaveTextContent('Request failed with status code 409')
  })

  it('renders an Open link to the existing thread for an occupied issue number 409', async () => {
    const user = userEvent.setup()
    const onClose = vi.fn()
    rejectImport({
      code: 'issue_number_conflict',
      thread_id: 152,
      thread_title: 'CBL: Gambit (1999)',
      issue_number: '5',
      existing_issue_id: 404,
      message: 'Issue number 5 already exists in thread 152',
    })

    render(
      <AddToComicPileDialog
        isOpen
        seriesName="Gambit"
        issueNumber="5"
        comicvineIssueId="66893"
        imageUrl={null}
        onClose={onClose}
        onAdded={vi.fn()}
      />,
      { wrapper: Providers },
    )

    await user.click(screen.getByRole('button', { name: 'Add to ComicPile' }))

    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent(
      'Issue 5 is already in "CBL: Gambit (1999)". Open that series instead of adding a duplicate.',
    )

    const link = screen.getByRole('link', { name: /CBL: Gambit \(1999\)/ })
    expect(link).toHaveAttribute('href', '/thread/152?issue=404#issue-404')
    await user.click(link)
    expect(onClose).toHaveBeenCalled()
  })
})
