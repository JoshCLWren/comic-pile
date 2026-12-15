import { useState } from 'react'
import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import { afterEach, beforeEach, expect, it } from 'vitest'
import { ToastProvider } from '../contexts/ToastProvider'
import { TagEditor } from '../components/Tags/TagEditor'
import ThreadDetailView from '../pages/ThreadDetailView'
import { queryClient } from '../query/queryClient'
import type { Tag } from '../services/api-tags'
import type { HandlerMap } from '../test/network-budget/requestLedger'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'

// Issue #3032 / #6509: inherited-tag source navigation to a Thread (and the
// canonical Reading List the TagEditor hands off to) runs against the real
// hooks and service clients with only the HTTP transport doubled
// (anti-slop policy: module mocking is prohibited). `useAdminFlag` still
// needs a seam because it reads an auth flag with no network surface.

vi.mock('../components/Tags/useAdminFlag', () => ({ useAdminFlag: () => false }))

let transport: ReadingListTransport
let servedTags: Tag[]
let threadEffectiveTags: unknown[]
let issueEffectiveTags: unknown[]

beforeEach(() => {
  queryClient.clear()
  servedTags = []
  threadEffectiveTags = []
  issueEffectiveTags = []
  const handlers: HandlerMap = {
    'GET /api/v2/tags': () => ({ data: { tags: servedTags } }),
    'GET /api/v2/tags/1/usage': () => ({ data: { tag_id: 1, assignments: [] } }),
    'GET /api/v2/tags/effective/issues/11': () => ({
      data: { target_type: 'Issue', target_id: 11, direct_tags: [], effective_tags: issueEffectiveTags },
    }),
    'GET /api/v2/tags/effective/threads/5': () => ({
      data: { target_type: 'Thread', target_id: 5, direct_tags: [], effective_tags: threadEffectiveTags },
    }),
    'GET /api/v2/threads/5': () => ({
      data: { id: 5, title: 'The Ultimates', issues_remaining: 0, total_issues: null, status: 'active', queue_position: 1 },
    }),
    'POST /api/v2/reading-boundaries': (request) => {
      // SAFETY: axios serialized this request body from the typed
      // reading-boundary service call under test; the caller names that type.
      const body = jsonBody<{ thread_ids: number[] }>(request)
      return {
        data: {
          evaluator: 'enabled',
          threads: Object.fromEntries(body.thread_ids.map((id) => [
            id,
            { thread_id: id, state: 'available', summary: 'Available now', blockers: [] },
          ])),
        },
      }
    },
    'POST /api/v2/threads:explainEligibility': () => ({
      data: { threads: { 5: { is_blocked: false, blocking_reasons: [], blocking_dependencies: [] } } },
    }),
    'GET /api/v2/threads/5/dependencies': () => ({ data: { blocking: [], blocked_by: [] } }),
    'GET /api/v2/threads/5/issueDependencies': () => ({ data: { issues: [] } }),
    'GET /api/v2/tags/effective/threads/5/issues': () => ({ data: { thread_id: 5, issues: [] } }),
    'GET /api/v2/threads/5/connections': () => ({ data: { connected_threads: [] } }),
    'GET /api/v2/threads/5/creatorCredits': () => ({ data: { issues: [], next_page_token: null } }),
    'GET /api/v2/issues/cards': () => ({ data: { items: [] } }),
    'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
    'GET /api/v2/reading-graph': () => ({ data: { status: 'ok', cycles: [] } }),
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  expect(unhandled).toEqual([])
})

function IssueEditor() {
  const [open, setOpen] = useState(true)
  return <TagEditor targetType="Issue" targetId={11} targetLabel="#11" isOpen={open} onClose={() => setOpen(false)} />
}

it('hands an issue editor off to the owning Thread with focus containment', async () => {
  const source = { target_type: 'Thread' as const, target_id: 5, display_name: 'The Ultimates' }
  const title = 'The Ultimates'
  const user = userEvent.setup()
  const tag: Tag = { id: 1, name: 'Must Read', normalized_name: 'must read', scope: 'private', owner_user_id: 1, color: '#DC2626', created_at: '', updated_at: '' }
  servedTags = [tag]
  issueEffectiveTags = [{ tag, direct: false, sources: [source] }]
  render(<ToastProvider><MemoryRouter initialEntries={['/thread/5']}><Routes>
    <Route path="/thread/:id" element={<><ThreadDetailView /><IssueEditor /></>} />
  </Routes></MemoryRouter></ToastProvider>)

  await user.click(await screen.findByTitle(`Inherited from ${title}`))
  const issueDialog = screen.getByRole('dialog', { name: 'Tags · #11' })
  await user.click(within(issueDialog).getByRole('link', { name: `Edit tags on Thread: ${title}` }))
  const destination = await screen.findByRole('dialog', { name: `Tags · ${title}` })
  expect(screen.queryByRole('dialog', { name: 'Tags · #11' })).not.toBeInTheDocument()
  await waitFor(() => expect(destination.contains(document.activeElement)).toBe(true))
  for (let i = 0; i < 8; i += 1) {
    await user.tab()
    expect(destination.contains(document.activeElement)).toBe(true)
  }
  await user.keyboard('{Escape}')
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument())
})
