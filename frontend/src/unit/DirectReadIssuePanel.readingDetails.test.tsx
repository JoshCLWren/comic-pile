import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '../test/renderWithQueryClient'
import type { ComponentProps, ReactNode } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { DirectReadIssuePanel } from '../components/DirectReadIssuePanel'
import type { ComicVineIssueIntelligence } from '../services/api-comicvine'
import type { IssueCard } from '../services/issueCardsApi'
import type { EffectiveTagsResponse, Tag } from '../services/api-tags'
import type { Issue } from '../types'
import { ToastProvider } from '../contexts/ToastProvider'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'

type IssueResponder = () => LedgerResponse | Promise<LedgerResponse>
type CardsResponder = (issueIds: number[]) => LedgerResponse | Promise<LedgerResponse>
type IntelligenceResponder = () => LedgerResponse | Promise<LedgerResponse>
type TagsResponder = () => LedgerResponse | Promise<LedgerResponse>
type ListResponder = () => LedgerResponse | Promise<LedgerResponse>

let transport: ReadingListTransport
let issueResponder: IssueResponder
let cardsResponder: CardsResponder
let intelligenceResponder: IntelligenceResponder
let tagsResponder: TagsResponder
let listResponder: ListResponder

function intelligenceCalls() { return transport.calls('GET /api/v2/issues/91/comicvine') }
function effectiveTagCalls() { return transport.calls('GET /api/v2/tags/effective/issues/91') }
function cardCalls() { return transport.calls('POST /api/v2/issues/cards') }

const issue: Issue = {
  id: 91,
  thread_id: 7,
  issue_number: '3',
  status: 'unread',
  position: 3,
  created_at: '2026-11-24T00:00:00Z',
  read_at: null,
}

const card: IssueCard = {
  issue_id: 91,
  thread_id: 7,
  thread_title: 'Saga',
  issue_number: '3',
  status: 'unread',
  rating: null,
  mapping_state: 'confirmed',
  has_confirmed_identity: true,
  cover_image_url: null,
}

const metadata: ComicVineIssueIntelligence = {
  comicvine_issue_id: '555',
  comicvine_url: null,
  series_name: 'Saga',
  series_id: 12,
  publisher: 'Image Comics',
  issue_number: '3',
  name: 'Chapter Three',
  description: null,
  image_url: null,
  cover_date: null,
  store_date: null,
  // creator_id is null so the page makes no per-creator summary request; the
  // name and roles are still the credits the post-roll pillar renders.
  creators: [{ creator_id: null, name: 'Fiona Staples', roles: ['artist', 'cover'] }],
  story_arcs: [],
  metadata_status: 'deep_fetched',
}

const tag: Tag = {
  id: 4,
  name: 'Physical',
  normalized_name: 'physical',
  scope: 'private' as const,
  owner_user_id: 1,
  color: '#3B82F6',
  created_at: '',
  updated_at: '',
}

const tags: EffectiveTagsResponse = {
  target_type: 'Issue',
  target_id: 91,
  direct_tags: [tag],
  effective_tags: [{ tag, direct: true, sources: [] }],
}

function setup(overrides: Partial<ComponentProps<typeof DirectReadIssuePanel>> = {}) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  const wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={client}>
      <ToastProvider>{children}</ToastProvider>
    </QueryClientProvider>
  )
  return render(
    <DirectReadIssuePanel
      threadId={7}
      threadTitle="Saga"
      preferredIssueId={91}
      {...overrides}
    />,
    { wrapper },
  )
}

beforeEach(() => {
  issueResponder = () => ({ data: issue })
  cardsResponder = () => ({ data: { items: [card] } })
  intelligenceResponder = () => ({ data: metadata })
  tagsResponder = () => ({ data: tags })
  listResponder = () => ({
    data: { issues: [], total_count: 0, page_size: 50, next_page_token: null },
  })
  const handlers: HandlerMap = {
    'GET /api/v2/issues/91': () => issueResponder(),
    'GET /api/v2/issues/92': () => ({ data: { ...issue, id: 92, issue_number: '4' } }),
    'GET /api/v2/issues/93': () => ({ data: { ...issue, id: 93, issue_number: '5', status: 'read' } }),
    'GET /api/v2/threads/7/issues': () => listResponder(),
    'POST /api/v2/issues/cards': (request) => {
      const body = jsonBody<{ issue_ids: number[] }>(request)
      return cardsResponder(body.issue_ids)
    },
    'GET /api/v2/issues/91/comicvine': () => intelligenceResponder(),
    'GET /api/v2/issues/92/comicvine': () => ({ data: null }),
    'GET /api/v2/issues/93/comicvine': () => ({ data: null }),
    'GET /api/v2/tags/effective/issues/91': () => tagsResponder(),
    'GET /api/v2/tags/effective/issues/92': () => ({
      data: { target_type: 'Issue', target_id: 92, direct_tags: [], effective_tags: [] },
    }),
    'GET /api/v2/tags/effective/issues/93': () => ({
      data: { target_type: 'Issue', target_id: 93, direct_tags: [], effective_tags: [] },
    }),
    'GET /api/v2/tags/effective/threads/7': () => ({
      data: { target_type: 'Thread', target_id: 7, direct_tags: [], effective_tags: [] },
    }),
    'GET /api/v2/tags': () => ({ data: { tags: [] } }),
    'GET /api/v2/comicvine/issues/91/identity': () => ({
      data: {
        issue_id: 91, thread_id: 7, thread_title: 'Saga', has_confirmed_identity: true,
        comicvine_issue_id: '555', confirmed_mappings: [], candidate_mappings: [], has_unresolved: false,
      },
    }),
    'GET /api/v2/issues/91/reader-context': () => ({ data: null }),
    'GET /api/v2/issues/92/reader-context': () => ({ data: null }),
    'GET /api/v2/issues/93/reader-context': () => ({ data: null }),
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  cleanup()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

describe('manual read surface roll parity', () => {
  it('shows the provider creators and the exact issue tags a roll would show', async () => {
    setup()

    expect(await screen.findByText('Fiona Staples')).toBeVisible()
    expect(screen.getByText('artist, cover')).toBeVisible()
    expect(await screen.findByText('Physical')).toBeVisible()

    // The series line carries the canonical series, publisher and exact issue
    // number promised by the detail layout (#6641 / R2).
    expect(screen.getByTestId('direct-read-series-publisher')).toHaveTextContent('Saga · Image Comics · #3')

    // Both detail reads are scoped to the exact selected issue, once each.
    expect(intelligenceCalls()).toHaveLength(1)
    expect(effectiveTagCalls()).toHaveLength(1)

    const actionCard = await screen.findByTestId('comic-issue-card')
    expect(actionCard).toHaveAttribute('aria-label', 'Issue Saga #3')
    // The provider cover is already rendered above, so the card drops its own.
    expect(within(actionCard).queryByTestId('comic-issue-cover')).not.toBeInTheDocument()
  })

  it('keeps the shared provider surface inside the cover-forward layout (#5751)', async () => {
    intelligenceResponder = () => ({
      data: {
        ...metadata,
        description: 'A marriage under fire.',
        story_arcs: [{
          comicvine_arc_id: 42,
          name: 'The March',
          comicvine_url: null,
          related_issues: [],
          total_related_count: 0,
        }],
      },
    })
    setup()

    // Summary and story arcs are the provider evidence the panel must not
    // lose when the layout becomes cover-forward; the shared component still
    // owns them while the panel owns the cover block.
    expect(await screen.findByTestId('comic-summary')).toHaveTextContent('A marriage under fire.')
    expect(await screen.findByText('Story arcs (1)')).toBeVisible()
    expect(screen.getByTestId('direct-read-issue-cover')).toBeInTheDocument()
    expect(screen.getByTestId('direct-read-comic-details')).toBeInTheDocument()
    // The shared ComicIdentity surface renders for the exact issue but never
    // duplicates the panel's cover-forward block (#6641 / R1).
    expect(screen.getByRole('region', { name: 'Chapter Three' })).toBeInTheDocument()
    expect(screen.queryByTestId('comic-cover')).not.toBeInTheDocument()
    expect(intelligenceCalls()).toHaveLength(1)
  })

  it('shows a retryable provider error without hiding the issue tags', async () => {
    let attempts = 0
    intelligenceResponder = () => {
      attempts += 1
      if (attempts === 1) throw new Error('creators offline')
      return { data: metadata }
    }
    setup()

    expect(await screen.findByRole('alert')).toHaveTextContent(
      'Could not load comic details: creators offline',
    )
    // Cover-forward layout keeps the cover in its own fixed-ratio block; the
    // action card never duplicates it. A missing provider image still falls
    // back to the cover placeholder in that block.
    const actionCard = await screen.findByTestId('comic-issue-card')
    expect(within(actionCard).queryByTestId('comic-issue-cover')).not.toBeInTheDocument()
    expect(screen.getByTestId('comic-issue-cover-placeholder')).toBeInTheDocument()
    expect(await screen.findByText('Physical')).toBeVisible()
    fireEvent.click(screen.getByRole('button', { name: 'Retry comic details' }))
    expect(await screen.findByText('Fiona Staples')).toBeVisible()
    expect(intelligenceCalls()).toHaveLength(2)
  })

  it('renders creators and tags while a read issue\'s saved rating is loading', async () => {
    issueResponder = () => ({ data: { ...issue, status: 'read' } })
    let resolveCards!: (response: LedgerResponse) => void
    cardsResponder = () => new Promise<LedgerResponse>((resolve) => {
      resolveCards = resolve
    })
    setup()

    expect(await screen.findByText('Fiona Staples')).toBeVisible()
    expect(await screen.findByText('Physical')).toBeVisible()
    expect(screen.getByText(/Loading the saved rating before editing/)).toBeVisible()
    expect(screen.queryByTestId('comic-issue-card')).not.toBeInTheDocument()

    await act(async () => {
      resolveCards({ data: { items: [{ ...card, status: 'read', rating: 4.5 }] } })
    })
    expect(await screen.findByTestId('comic-issue-card')).toHaveAttribute(
      'aria-label',
      'Issue Saga #3',
    )
  })

  it('keeps creators and tags visible when a read issue\'s saved rating fails', async () => {
    issueResponder = () => ({ data: { ...issue, status: 'read' } })
    cardsResponder = () => ({ status: 500, data: { detail: 'rating details offline' } })
    setup()

    expect(await screen.findByText('Fiona Staples')).toBeVisible()
    expect(await screen.findByText('Physical')).toBeVisible()
    expect(await screen.findByRole('alert')).toHaveTextContent('rating details offline')
    expect(screen.getByText(/Retry details before editing/)).toBeVisible()
    expect(screen.queryByTestId('comic-issue-card')).not.toBeInTheDocument()
    expect(intelligenceCalls()).toHaveLength(1)
    expect(effectiveTagCalls()).toHaveLength(1)
  })

  it('keeps the read and rate actions for an unmapped issue without inventing credits', async () => {
    intelligenceResponder = () => ({ data: null })
    cardsResponder = () => ({
      data: { items: [{ ...card, mapping_state: 'unmapped', has_confirmed_identity: false }] },
    })
    tagsResponder = () => ({ data: { ...tags, direct_tags: [], effective_tags: [] } })
    setup()

    expect(await screen.findByTestId('comic-issue-card')).toHaveAttribute(
      'aria-label',
      'Issue Saga #3',
    )
    // Cover is rendered in the dedicated cover-forward block; the action card
    // does not duplicate it. Missing art still shows the stable placeholder.
    const actionCard = screen.getByTestId('comic-issue-card')
    expect(within(actionCard).queryByTestId('comic-issue-cover')).not.toBeInTheDocument()
    expect(screen.getByTestId('comic-issue-cover-placeholder')).toBeInTheDocument()
    expect(await screen.findByText('No tags yet.')).toBeVisible()
    expect(screen.queryByText('Fiona Staples')).not.toBeInTheDocument()
    expect(intelligenceCalls()).toHaveLength(1)
  })

  it('keeps the cover-forward shell when a renderEditor is supplied (#6641 R1)', async () => {
    setup({
      renderEditor: (editorIssue) => (
        <div data-testid="injected-editor">Editor for {editorIssue.id}</div>
      ),
    })

    // Roll supplies renderEditor; it is injected into the action slot of the
    // same shell instead of replacing the title, provider surface, history
    // and mapping regions.
    expect(await screen.findByTestId('direct-read-comic-details')).toBeInTheDocument()
    expect(await screen.findByText('Fiona Staples')).toBeVisible()
    expect(screen.getByTestId('direct-read-issue-title')).toBeInTheDocument()
    expect(screen.getByTestId('direct-read-issue-history')).toBeInTheDocument()
    expect(screen.getByTestId('direct-read-issue-mapping')).toBeInTheDocument()
    const actions = screen.getByTestId('direct-read-issue-actions')
    expect(within(actions).getByTestId('injected-editor')).toHaveTextContent('Editor for 91')
    expect(screen.queryByTestId('comic-issue-card')).not.toBeInTheDocument()
  })

  it('reports unread history as loading until the authoritative card resolves', async () => {
    // A rating-only update preserves read state, so an unread issue can still
    // have a saved rating. Pending history is unknown for every status.
    let resolveCards!: (response: LedgerResponse) => void
    cardsResponder = () => new Promise<LedgerResponse>((resolve) => {
      resolveCards = resolve
    })
    setup()

    expect(await screen.findByText('Loading personal history…')).toBeVisible()
    expect(screen.queryByText('No personal reading activity yet.')).not.toBeInTheDocument()

    await act(async () => {
      resolveCards({ data: { items: [{ ...card, rating: 4.5 }] } })
    })
    expect(await screen.findByText('4.5')).toBeVisible()
  })

  it('distinguishes an omitted authoritative card from confirmed empty activity', async () => {
    cardsResponder = () => ({ data: { items: [] } })
    setup()

    expect(await screen.findByText('Saved history details are unavailable. Retry details.')).toBeVisible()
    expect(screen.queryByText('No personal reading activity yet.')).not.toBeInTheDocument()
  })

  it('reports confirmed empty activity when the card is present', async () => {
    setup()

    expect(await screen.findByText('No personal reading activity yet.')).toBeVisible()
  })

  it('exposes the shared covered card for each owned issue in the browse picker (#5904)', async () => {
    listResponder = () => ({
      data: {
        issues: [
          { ...issue, id: 92, issue_number: '4' },
          { ...issue, id: 93, issue_number: '5', status: 'read' },
        ],
        next_page_token: null,
        page_size: 50,
        total_count: 2,
      },
    })
    cardsResponder = (ids) => ({
      data: {
        items: ids.map((id) => ({
          ...card,
          issue_id: id,
          issue_number: id === 92 ? '4' : '5',
          status: id === 92 ? 'unread' : 'read',
        })),
      },
    })
    setup()

    fireEvent.click(screen.getByRole('button', { name: 'Choose another owned issue' }))
    expect(await screen.findByTestId('issue-card-trigger-92')).toBeInTheDocument()
    expect(screen.getByTestId('issue-card-trigger-93')).toBeInTheDocument()
    await waitFor(() =>
      expect(cardCalls().some((c) => JSON.stringify(jsonBody<{ issue_ids: number[] }>(c).issue_ids) === '[92,93]')).toBe(true),
    )
    expect(within(screen.getByTestId('direct-read-issue-picker')).queryByTestId('comic-issue-card')).not.toBeInTheDocument()
  })
})
