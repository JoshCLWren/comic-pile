import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { useState } from 'react'
import { render, screen, waitFor, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter, Route, Routes, useParams } from 'react-router-dom'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { ToastProvider } from '../contexts/ToastProvider'
import { InheritanceSources } from '../components/Tags/TagChips'
import { TagEditor } from '../components/Tags/TagEditor'
import ThreadDetailView from '../pages/ThreadDetailView'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'

let transport: ReadingListTransport

const THREAD_TITLE = 'The Ultimates'
const SOURCE = { target_type: 'Thread' as const, target_id: 5, display_name: THREAD_TITLE }
const TAG = { id: 1, name: 'Must Read', normalized_name: 'must read', scope: 'private' as const, owner_user_id: 1, color: '#DC2626', created_at: '', updated_at: '' }
const EMPTY_EFFECTIVE = { direct_tags: [], effective_tags: [] }

beforeEach(() => {
  const handlers: HandlerMap = {
    'GET /api/v2/tags': () => ({ data: { tags: [TAG] } }),
    'GET /api/v2/tags/effective/issues/11': () => ({
      data: {
        target_type: 'Issue', target_id: 11, direct_tags: [],
        effective_tags: [{ tag: TAG, direct: false, sources: [SOURCE] }],
      },
    }),
    'GET /api/v2/tags/effective/threads/5': () => ({
      data: { ...EMPTY_EFFECTIVE, target_type: 'Thread', target_id: 5 },
    }),
    'GET /api/v2/tags/effective/plans/9': () => ({
      data: { ...EMPTY_EFFECTIVE, target_type: 'ContinuityPlan', target_id: 9 },
    }),
    'GET /api/v2/threads/5': () => ({
      data: {
        id: 5, title: THREAD_TITLE, issues_remaining: 0, total_issues: null,
        status: 'active', queue_position: 1, notes: null, tags: [],
        created_at: '2024-01-01T00:00:00Z', last_activity_at: null,
        is_blocked: false, blocking_reasons: [],
      },
    }),
    'GET /api/v2/threads/5/issues': () => ({
      data: { issues: [], next_page_token: null, total_count: 0, page_size: 100 },
    }),
    'GET /api/v2/threads/5/creatorCredits': () => ({
      data: { issues: [], next_page_token: null },
    }),
    'GET /api/v2/threads/5/connections': () => ({ data: { connected_threads: [] } }),
    'GET /api/v2/threads/5/eligibility': () => ({
      data: { blocking_reasons: [], is_blocked: false, blocking_dependencies: [] },
    }),
    'POST /api/v2/reading-boundaries': () => ({ data: { evaluator: 'unavailable', threads: {} } }),
    'GET /api/v2/reading-graph': () => ({
      data: { status: 'ok', cycles: [], cyclic_issue_ids: [], affected_lists: [], affected_threads: [], repairs: [], unresolved_reference_count: 0, frontier_audit: null },
    }),
    'POST /api/v2/threads:explainEligibility': () => ({ data: { threads: {} } }),
    'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

function IssueEditor() {
  const [open, setOpen] = useState(true)
  return <TagEditor targetType="Issue" targetId={11} targetLabel="#11" isOpen={open} onClose={() => setOpen(false)} />
}

it('hands an issue editor off to the owning Thread with focus containment', async () => {
  const user = userEvent.setup()
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  render(
    <QueryClientProvider client={client}>
      <ToastProvider>
        <MemoryRouter initialEntries={['/thread/5']}>
          <Routes>
            <Route path="/thread/:id" element={<><ThreadDetailView /><IssueEditor /></>} />
          </Routes>
        </MemoryRouter>
      </ToastProvider>
    </QueryClientProvider>,
  )

  await waitFor(() => expect(screen.getByTitle(`Inherited from ${THREAD_TITLE}`)).toBeInTheDocument(), { timeout: 4000 })
  await user.click(screen.getByTitle(`Inherited from ${THREAD_TITLE}`))
  const issueDialog = screen.getByRole('dialog', { name: 'Tags · #11' })
  await user.click(within(issueDialog).getByRole('link', { name: `Edit tags on Series: ${THREAD_TITLE}` }))
  // #8260: inherited source links route to the canonical Edit Series workflow.
  const destination = await screen.findByRole('dialog', { name: 'Edit Series' })
  expect(screen.queryByRole('dialog', { name: 'Tags · #11' })).not.toBeInTheDocument()
  expect(within(destination).getByRole('heading', { name: 'Tags' })).toBeInTheDocument()
  await waitFor(() => expect(destination.contains(document.activeElement)).toBe(true))
  for (let i = 0; i < 8; i += 1) {
    await user.tab()
    expect(destination.contains(document.activeElement)).toBe(true)
  }
  await user.keyboard('{Escape}')
  await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Edit Series' })).not.toBeInTheDocument())
})

function ReadingListDestination() {
  const { listId } = useParams()
  return <h1>Reading List {listId}</h1>
}

it('opens the exact canonical Reading List from an inherited tag', async () => {
  const user = userEvent.setup()
  render(
    <MemoryRouter initialEntries={['/thread/5']}>
      <Routes>
        <Route path="/thread/5" element={
          <InheritanceSources
            tagName="Must Read"
            sources={[
              { target_type: 'ReadingList', target_id: 900, display_name: 'Ultimate Universe' },
              { target_type: 'ContinuityPlan', target_id: 901, display_name: 'Retired Plan' },
            ]}
          />
        } />
        <Route path="/reading-lists/:listId" element={<ReadingListDestination />} />
      </Routes>
    </MemoryRouter>,
  )
  expect(screen.queryByRole('link', { name: /Retired Plan/ })).toBeNull()
  const source = screen.getByRole('link', { name: 'Open Reading list: Ultimate Universe' })
  expect(source).toHaveAttribute('href', '/reading-lists/900')
  await user.click(source)
  expect(await screen.findByRole('heading', { name: 'Reading List 900' })).toBeInTheDocument()
})
