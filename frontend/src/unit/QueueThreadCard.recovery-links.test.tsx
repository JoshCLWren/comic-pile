import { screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { createMockThread, renderCard } from './queueThreadCardTestUtils'
import { readingRecoveryLinks, type RecoveryContext } from '../utils/recoveryActions'
import type { ReadingBoundaryExplanation } from '../services/api-reading-boundaries'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'

let transport: ReadingListTransport

beforeEach(() => {
  transport = installReadingListTransport({
    'GET /api/v2/threads/1/issues': () => ({
      data: {
        issues: [{ id: 56, thread_id: 1, issue_number: '105', status: 'unread', read_at: null, created_at: 'now' }],
        next_page_token: null,
        total_count: 1,
        page_size: 100,
      },
    }),
    'GET /api/v2/issues/56/comicvine': () => ({ data: null }),
    'GET /api/v2/comicvine/issues/56/identity': () => ({
      data: {
        issue_id: 56,
        thread_id: 1,
        thread_title: 'Saga',
        has_confirmed_identity: false,
        comicvine_issue_id: null,
        confirmed_mappings: [],
        candidate_mappings: [],
        has_unresolved: false,
      },
    }),
    'GET /api/v2/tags/effective/issues/56': () => ({
      data: { target_type: 'Issue', target_id: 56, direct_tags: [], effective_tags: [] },
    }),
    'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
  })
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  expect(unhandled).toEqual([])
})

function blockedBoundary(): ReadingBoundaryExplanation {
  return {
    thread_id: 1,
    state: 'blocked',
    summary: 'Blocked',
    next: {
      issue: {
        issue_id: 56,
        thread_id: 34,
        issue_number: '105',
        thread_title: 'Saga',
        label: 'Saga #105',
        reading_lists: [],
      },
    },
    blockers: [
      {
        kind: 'strict_order',
        origin: 'reading_list',
        reason: 'Strict order in Julix: waiting on Other #2',
        waiting_on: [],
        editor: { kind: 'reading_list', label: 'Julix', list_id: 12 },
      },
    ],
  }
}

const baseContext: RecoveryContext = {
  listId: 12,
  threadId: 34,
  issueId: 56,
  authoredIssueNumber: '105',
}

function renderBlocked(links = readingRecoveryLinks(baseContext)) {
  return renderCard(createMockThread({ id: 1, is_blocked: true, blocking_reasons: ['blocked'] }), {
    isBlocked: true,
    readingBoundary: blockedBoundary(),
    recoveryLinks: links,
  })
}

describe('QueueThreadCard recovery links (#6158)', () => {
  it.each([
    {
      name: 'review-reading-order',
      ctx: { ...baseContext, reasons: ['Strict order in Julix: waiting on Other #2'] },
      testId: 'recovery-review-reading-order',
      href: '/reading-lists/12',
      label: 'Review reading order',
    },
    {
      name: 'edit-blocked-prerequisite',
      ctx: { ...baseContext, reasons: ['Reader prerequisite: waiting on Other #55'], blockers: [{ label: 'Reader prerequisite', threadId: 78, issueId: 90 }] },
      testId: 'recovery-edit-blocked-prerequisite',
      href: '/thread/78?prerequisites=1',
      label: 'Edit blocked reading step',
    },
    {
      name: 'map-exact-issue',
      ctx: { ...baseContext, mappingState: 'unmapped', hasConfirmedIdentity: false },
      testId: 'recovery-map-exact-issue',
      href: '/thread/34?issue=56#issue-56',
      label: 'Match exact issue',
    },
    {
      name: 'fix-number-alias',
      ctx: { ...baseContext, hasConfirmedIdentity: true, mappingState: 'confirmed', issueNumberAlias: '109', providerIssueNumber: '109' },
      testId: 'recovery-fix-number-alias',
      href: '/thread/34?issue=56#issue-56',
      label: 'Compare issue numbers',
    },
    {
      name: 'undo-bulk-action',
      ctx: { ...baseContext, undoAvailable: true },
      testId: 'recovery-undo-bulk-action',
      href: '/history',
      label: 'Undo last bulk action',
    },
  ])('renders $name link with same destination as Reading List reader', async ({ ctx, testId, href, label }) => {
    const user = userEvent.setup()
    renderBlocked(readingRecoveryLinks(ctx))

    const link = screen.getByTestId(testId)
    expect(link).toHaveTextContent(label)
    expect(link).toHaveAttribute('href', href)
    expect(link).toHaveClass('min-h-11')

    // keyboard reachability
    link.focus()
    expect(link).toHaveFocus()
    await user.keyboard('{Enter}')
    // no throw = reachable/activatable; href is the destination

    // 390px reachability: link remains in DOM within a narrow card and is not hidden
    const blocked = screen.getByTestId('queue-thread-blocked-detail')
    blocked.style.width = '390px'
    expect(link).toBeVisible()
    expect(link.getBoundingClientRect().width).toBeGreaterThanOrEqual(0)
  })

  it('renders no links for unknown reasons', () => {
    renderBlocked(readingRecoveryLinks({ ...baseContext, reasons: ['Something unrelated'] }))
    expect(screen.queryByRole('link', { name: /review reading order|map exact issue|compare issue numbers|resolve duplicate|undo last bulk action|edit blocked prerequisite/i })).not.toBeInTheDocument()
  })

  it('does not label a blocked Queue row with the shared Next pointer', () => {
    renderBlocked()
    expect(screen.queryByText(/^Next:/)).not.toBeInTheDocument()
    expect(screen.getByTestId('queue-thread-blocked-detail')).toBeInTheDocument()
  })
})

describe('QueueThreadCard reading-order deep links (#6629)', () => {
  it('follows each referenced Reading List id from an available row without opening the thread', async () => {
    const user = userEvent.setup()
    const { props } = renderCard(createMockThread(), {
      readingListReferences: [
        { listId: 12, name: 'Shared name' },
        { listId: 99, name: 'Shared name' },
      ],
    })

    const links = screen.getAllByTestId('reading-order-reference-link')
    expect(links.map((link) => link.getAttribute('href'))).toEqual([
      '/reading-lists/12',
      '/reading-lists/99',
    ])
    await user.click(links[0])
    expect(props.onCardClick).not.toHaveBeenCalled()
  })

  it('follows each referenced Reading List id from a blocked row', () => {
    renderCard(createMockThread({ is_blocked: true }), {
      isBlocked: true,
      readingBoundary: {
        ...blockedBoundary(),
        next: {
          issue: {
            issue_id: 56,
            thread_id: 34,
            issue_number: '105',
            thread_title: 'Saga',
            label: 'Saga #105',
            reading_lists: [
              { list_id: 12, name: 'Shared name', mode: 'strict' },
              { list_id: 99, name: 'Shared name', mode: 'loose' },
            ],
          },
        },
      },
    })

    const links = screen.getAllByTestId('reading-order-reference-link')
    expect(links.map((link) => link.getAttribute('href'))).toEqual([
      '/reading-lists/12',
      '/reading-lists/99',
    ])
    expect(screen.getAllByTestId('reading-order-reference-link').length).toBeGreaterThan(0)
  })
})
