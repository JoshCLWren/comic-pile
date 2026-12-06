import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import { beforeEach, describe, expect, it, vi } from 'vitest'

const inboxMocks = vi.hoisted(() => ({
  list: vi.fn(),
  search: vi.fn(),
  confirm: vi.fn(),
  reject: vi.fn(),
  defer: vi.fn(),
  skip: vi.fn(),
  mutation: {
    mutate: vi.fn(),
    mutateAsync: vi.fn(),
    isPending: false,
    isError: false,
    error: null,
    data: undefined,
    reset: vi.fn(),
  },
}))

vi.mock('../hooks/useIdentityInbox', () => ({
  useIdentityInbox: () => inboxMocks.list(),
  useIdentityInboxSearch: (query: string, issueId: number, enabled: boolean) =>
    inboxMocks.search(query, issueId, enabled),
  useConfirmInboxCandidate: () => inboxMocks.mutation,
  useRejectInboxCandidate: () => inboxMocks.mutation,
  useDeferInboxItem: () => inboxMocks.mutation,
  useSkipInboxItem: () => inboxMocks.mutation,
}))

vi.mock('../services/api-comicvine', () => ({
  comicVineApi: { confirmIdentity: vi.fn() },
}))

const duplicateMocks = vi.hoisted(() => ({
  detect: vi.fn(),
  preview: vi.fn(),
  apply: vi.fn(),
  undo: vi.fn(),
}))

vi.mock('../services/api-issue-duplicate-reconciliation', () => ({
  issueDuplicateReconciliationApi: {
    detect: () => duplicateMocks.detect(),
    preview: () => duplicateMocks.preview(),
    apply: () => duplicateMocks.apply(),
    undo: () => duplicateMocks.undo(),
  },
}))

import IdentityInboxPage from '../pages/IdentityInboxPage'
import DuplicateReconciliationPage from '../pages/DuplicateReconciliationPage'
import NotFoundPage from '../pages/NotFoundPage'
import CoverStackHero from '../components/public/CoverStackHero'
import type { IdentityInboxItem } from '../services/api-identity'
import type { DuplicateCandidateGroup, DuplicateIssueEvidence } from '../types'

function inboxItem(confidence: number | null): IdentityInboxItem {
  return {
    mapping_id: 1,
    issue_id: 10,
    thread_id: 100,
    thread_title: 'Mister Miracle',
    issue_number: 'Annual 1',
    status: 'unresolved',
    provider: 'comicvine',
    source_entry_summary: 'Mister Miracle #Annual 1',
    why_stopped: 'No validated local candidate',
    candidates: [
      {
        external_identity_id: 501,
        provider: 'comicvine',
        comicvine_id: '4001',
        external_url: 'https://comicvine.gamespot.com/4001',
        metadata_json: { volume: { name: 'Mister Miracle' } },
        status: 'candidate',
        confidence,
        evidence_source: 'title_match',
        evidence_json: { evidence: ['title match'] },
        rejection_reason: null,
      },
    ],
    created_at: 1724000000,
    updated_at: 1724001000,
  }
}

function renderInbox() {
  render(
    <MemoryRouter initialEntries={['/identity-inbox']}>
      <Routes>
        <Route path="/identity-inbox" element={<IdentityInboxPage />} />
      </Routes>
    </MemoryRouter>,
  )
}

function duplicateEvidence(overrides: Partial<DuplicateIssueEvidence> = {}): DuplicateIssueEvidence {
  return {
    issue_id: 10,
    thread_id: 100,
    thread_title: 'Mister Miracle',
    issue_number: '1',
    status: 'read',
    read_at: '2026-01-02T00:00:00Z',
    created_at: '2026-01-01T00:00:00Z',
    merged_into_issue_id: null,
    comicvine_issue_id: '4001',
    comicvine_volume_id: 900,
    comicvine_issue_number: '1',
    comicvine_story_number: null,
    rating_events: [],
    read_events: [
      { event_id: 6, timestamp: '2026-01-02T00:00:00Z', issue_number: '1', is_synthetic: false },
    ],
    list_memberships: [],
    is_synthetic_placeholder_read: false,
    ...overrides,
  }
}

function duplicateGroup(): DuplicateCandidateGroup {
  return {
    group_key: 'cv-volume-900:4001',
    confidence: 'high',
    reason: 'Verified provider identity',
    evidence: [
      duplicateEvidence(),
      duplicateEvidence({ issue_id: 11, issue_number: 'Annual 1' }),
    ],
    suggested_canonical_issue_id: 10,
    suggested_duplicate_issue_ids: [11],
  }
}

beforeEach(() => {
  vi.clearAllMocks()
  inboxMocks.list.mockReturnValue({
    data: { items: [], total: 0, offset: 0, limit: 20 },
    isPending: false,
    isError: false,
    error: null,
  })
  inboxMocks.search.mockReturnValue({
    data: undefined,
    isPending: false,
    isError: false,
    refetch: vi.fn(),
  })
  duplicateMocks.detect.mockResolvedValue({ groups: [] })
})

describe('Night Shift identity inbox presentation (#6037)', () => {
  it('separates the owned unresolved issue from provider candidates', async () => {
    inboxMocks.list.mockReturnValue({
      data: { items: [inboxItem(0.85)], total: 1, offset: 0, limit: 20 },
      isPending: false,
      isError: false,
      error: null,
    })
    renderInbox()
    await userEvent.click(screen.getByText('Mister Miracle'))

    const owned = screen.getByRole('region', { name: 'Your unresolved issue' })
    const candidates = screen.getByRole('region', { name: 'Suggested ComicVine candidates' })
    expect(owned).toHaveTextContent('Your owned issue · unresolved')
    expect(owned).toHaveTextContent('Open exact issue')
    expect(candidates).toHaveTextContent('Suggested matches')
    expect(candidates).toHaveTextContent('title match')
  })

  it('never invents a confidence when the provider omits it', async () => {
    inboxMocks.list.mockReturnValue({
      data: { items: [inboxItem(null)], total: 1, offset: 0, limit: 20 },
      isPending: false,
      isError: false,
      error: null,
    })
    renderInbox()
    await userEvent.click(screen.getByText('Mister Miracle'))

    expect(screen.getByText('Confidence not supplied')).toBeInTheDocument()
    expect(screen.queryByLabelText('Confidence 85%')).not.toBeInTheDocument()
  })

  it('offers a retry when scoped search fails without changing the item', async () => {
    const refetch = vi.fn()
    inboxMocks.list.mockReturnValue({
      data: { items: [inboxItem(0.85)], total: 1, offset: 0, limit: 20 },
      isPending: false,
      isError: false,
      error: null,
    })
    inboxMocks.search.mockReturnValue({
      data: undefined,
      isPending: false,
      isError: true,
      refetch,
    })
    renderInbox()
    await userEvent.click(screen.getByText('Mister Miracle'))
    await userEvent.click(screen.getByRole('button', { name: 'Find match' }))

    expect(screen.getByText(/Search is unavailable right now/)).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: 'Retry search' }))
    expect(refetch).toHaveBeenCalledTimes(1)
    expect(screen.getByText('Mister Miracle')).toBeInTheDocument()
  })
})

describe('Night Shift quiet identity inbox controls (#6043)', () => {
  it('keeps supporting inbox actions transparent instead of permanently hover-filled', async () => {
    inboxMocks.list.mockReturnValue({
      data: { items: [inboxItem(0.85)], total: 40, offset: 0, limit: 20 },
      isPending: false,
      isError: false,
      error: null,
    })
    renderInbox()
    await userEvent.click(screen.getByText('Mister Miracle'))

    for (const name of ['Find match', 'Defer', 'Skip', 'Next']) {
      const button = screen.getByRole('button', { name })
      expect(button.className).toContain('action-quiet')
      expect(button.className).not.toContain('bg-[var(--theme-bg-hover)]')
    }
    expect(screen.getByRole('button', { name: 'Previous' }).className).toContain('action-quiet')
  })
})

describe('Night Shift duplicate reconciliation presentation (#6037)', () => {
  it('labels canonical and candidate records with real read marker facts', async () => {
    duplicateMocks.detect.mockResolvedValue({ groups: [duplicateGroup()] })
    render(<DuplicateReconciliationPage />)
    await userEvent.click(await screen.findByText('Verified provider identity'))

    expect(screen.getByText('Keep · canonical record')).toBeInTheDocument()
    expect(screen.getByText('Candidate duplicate')).toBeInTheDocument()
    expect(screen.getAllByText('Read marker consequences')).toHaveLength(2)
    expect(screen.getAllByText('2026-01-02T00:00:00Z').length).toBeGreaterThan(0)
    expect(screen.getAllByText(/Genuine read events:/).length).toBeGreaterThan(0)
  })

  it('orders the canonical card before the candidate in the stacked layout', async () => {
    duplicateMocks.detect.mockResolvedValue({ groups: [duplicateGroup()] })
    render(<DuplicateReconciliationPage />)
    await userEvent.click(await screen.findByText('Verified provider identity'))

    const canonical = screen.getByText('Canonical')
      .closest('div.surface-panel')
    const candidate = screen.getByText('Duplicate')
      .closest('div.surface-panel')
    expect(canonical).toHaveClass('order-first')
    expect(candidate).not.toHaveClass('order-first')
    expect(screen.getByRole('button', { name: 'Preview resolution' })).toBeInTheDocument()
  })
})

describe('Night Shift public shell presentation (#6037)', () => {
  it('keeps the decorative cover stack out of the accessibility tree and uses tokens only', () => {
    const { container } = render(<CoverStackHero />)
    const stack = container.firstElementChild
    expect(stack).toHaveAttribute('aria-hidden', 'true')
    const classes = Array.from(container.querySelectorAll('*'))
      .flatMap((element) => element.getAttribute('class')?.split(' ') ?? [])
      .join(' ')
    expect(classes).toContain('var(--theme-bg-panel)')
    expect(classes).not.toMatch(/#[0-9a-f]{6}/i)
  })

  it('keeps the not-found route on one primary heading with a real recovery link', () => {
    render(
      <MemoryRouter>
        <NotFoundPage />
      </MemoryRouter>,
    )
    expect(screen.getAllByRole('heading', { level: 1 })).toHaveLength(1)
    expect(screen.getByRole('heading', { name: 'Page not found' })).toBeInTheDocument()
    expect(screen.getByRole('link', { name: /Back to Roll/ })).toHaveAttribute('href', '/')
  })
})
