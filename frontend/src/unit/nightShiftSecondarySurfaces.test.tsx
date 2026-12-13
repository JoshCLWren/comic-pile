import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'

import DuplicateReconciliationPage from '../pages/DuplicateReconciliationPage'
import NotFoundPage from '../pages/NotFoundPage'
import CoverStackHero from '../components/public/CoverStackHero'
import api from '../services/api'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'
import type { DuplicateCandidateGroup, DuplicateIssueEvidence } from '../types'

const DETECT = 'GET /api/v2/issue-duplicate-reconciliation/detect'
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
let groups: DuplicateCandidateGroup[]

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

/** Requests the page sent, as `METHOD path`. */
const sent = () => ledger.requests().map(request => `${request.method} ${request.path}`)

beforeEach(() => {
  groups = []
  ledger = installNetworkLedger(api, {
    handlers: { [DETECT]: () => ({ data: { groups } }) },
  })
})

afterEach(() => {
  api.defaults.adapter = originalAdapter
})

describe('Night Shift duplicate reconciliation presentation (#6037)', () => {
  it('labels canonical and candidate records with real read marker facts', async () => {
    groups = [duplicateGroup()]
    render(<DuplicateReconciliationPage />)
    await userEvent.click(await screen.findByText('Verified provider identity'))

    expect(sent()).toEqual([DETECT])
    expect(ledger.unhandled()).toEqual([])
    expect(screen.getByText('Keep · canonical record')).toBeInTheDocument()
    expect(screen.getByText('Candidate duplicate')).toBeInTheDocument()
    expect(screen.getAllByText('Read marker consequences')).toHaveLength(2)
    expect(screen.getAllByText('2026-01-02T00:00:00Z').length).toBeGreaterThan(0)
    expect(screen.getAllByText(/Genuine read events:/).length).toBeGreaterThan(0)
  })

  it('orders the canonical card before the candidate in the stacked layout', async () => {
    groups = [duplicateGroup()]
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

  it('lands retired identity inbox deep links on the canonical Queue view', async () => {
    render(
      <MemoryRouter initialEntries={['/identity-inbox']}>
        <Routes>
          <Route path="/queue" element={<div>Queue maintenance</div>} />
          <Route path="*" element={<NotFoundPage />} />
        </Routes>
      </MemoryRouter>,
    )
    expect(await screen.findByText('Queue maintenance')).toBeInTheDocument()
    expect(screen.queryByText('Page not found')).not.toBeInTheDocument()
  })
})
