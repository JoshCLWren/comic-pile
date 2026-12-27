import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen } from '../test/renderWithQueryClient'
import { MemoryRouter, Route, Routes } from 'react-router-dom'
import { afterEach, beforeEach, expect, it } from 'vitest'
import ThreadDetailView from '../pages/ThreadDetailView'
import { ToastProvider } from '../contexts/ToastProvider'
import {
  BREADCRUMB_STRUCTURED_DATA_SCRIPT_ID,
  removeStructuredDataScript,
} from '../seo/structuredData'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'
import type { Thread } from '../types'

interface ListItemNode {
  '@type': string
  position: number
  name: string
  item?: string
}

interface BreadcrumbList {
  '@context': string
  '@type': string
  itemListElement: ListItemNode[]
}

let transport: ReadingListTransport

const THREAD: Thread = {
  id: 42,
  title: 'Saga',
  issues_remaining: 5,
  queue_position: 1,
  status: 'active',
  total_issues: null,
  notes: null,
  created_at: '2026-01-01T00:00:00Z',
  last_activity_at: null,
  last_rating: null,
  is_blocked: false,
  is_test: false,
  blocking_reasons: [],
  manual_creator_credits: [],
}

const EMPTY_EFFECTIVE = { direct_tags: [], effective_tags: [] }

beforeEach(() => {
  removeStructuredDataScript(BREADCRUMB_STRUCTURED_DATA_SCRIPT_ID)
  const handlers: HandlerMap = {
    'GET /api/v2/threads/42': () => ({ data: THREAD }),
    'GET /api/v2/threads/42/issues': () => ({
      data: { issues: [], next_page_token: null, total_count: 0, page_size: 100 },
    }),
    'GET /api/v2/threads/42/creatorCredits': () => ({
      data: { issues: [], next_page_token: null },
    }),
    'GET /api/v2/threads/42/connections': () => ({
      data: { thread_id: 42, connected_threads: [] },
    }),
    'GET /api/v2/threads/42/eligibility': () => ({
      data: { blocking_reasons: [], is_blocked: false, blocking_dependencies: [] },
    }),
    'POST /api/v2/reading-boundaries': () => ({ data: { evaluator: 'unavailable', threads: {} } }),
    'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
    'GET /api/v2/reading-graph': () => ({
      data: { status: 'ok', cycles: [], cyclic_issue_ids: [], affected_lists: [], affected_threads: [], repairs: [], unresolved_reference_count: 0, frontier_audit: null },
    }),
    'POST /api/v2/threads:explainEligibility': () => ({ data: { threads: {} } }),
    'GET /api/v2/tags': () => ({ data: { tags: [] } }),
    'GET /api/v2/tags/effective/threads/42': () => ({
      data: { ...EMPTY_EFFECTIVE, target_type: 'Thread', target_id: 42 },
    }),
    'GET /api/v2/tags/effective/threads/42/issues': () => ({
      data: { thread_id: 42, issues: [] },
    }),
  }
  for (const issueId of [0, 11, 101]) {
    handlers[`GET /api/v2/tags/effective/issues/${issueId}`] = () => ({
      data: { ...EMPTY_EFFECTIVE, target_type: 'Issue', target_id: issueId },
    })
    handlers[`GET /api/v2/issues/${issueId}/dependencies`] = () => ({
      data: { incoming: [], outgoing: [] },
    })
  }
  handlers['GET /api/v2/tags/effective/plans/0'] = () => ({
    data: { ...EMPTY_EFFECTIVE, target_type: 'ContinuityPlan', target_id: 0 },
  })
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  expect(unhandled).toEqual([])
})

function breadcrumbScript(): HTMLScriptElement | null {
  return document.head.querySelector<HTMLScriptElement>(
    `script#${BREADCRUMB_STRUCTURED_DATA_SCRIPT_ID}`,
  )
}

function renderThreadDetail() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={['/thread/42']}>
        <ToastProvider>
          <Routes>
            <Route path="/thread/:id" element={<ThreadDetailView />} />
          </Routes>
        </ToastProvider>
      </MemoryRouter>
    </QueryClientProvider>,
  )
}

it('thread detail breadcrumbs match the visible trail', async () => {
  renderThreadDetail()

  const nav = await screen.findByRole('navigation', { name: 'Breadcrumb' })
  expect(screen.getByRole('link', { name: 'My Comics' })).toHaveAttribute('href', '/queue')
  expect(nav.querySelector('[aria-current="page"]')?.textContent).toBe('Thread')

  // SAFETY: script.textContent is valid JSON from the scaffolded BreadcrumbList structure
  const schema = JSON.parse(breadcrumbScript()?.textContent ?? '') as BreadcrumbList
  expect(schema['@context']).toBe('https://schema.org')
  expect(schema['@type']).toBe('BreadcrumbList')
  expect(schema.itemListElement).toEqual([
    {
      '@type': 'ListItem',
      position: 1,
      name: 'My Comics',
      item: `${window.location.origin}/queue`,
    },
    { '@type': 'ListItem', position: 2, name: 'Thread' },
  ])

  const visibleLabels = Array.from(nav.querySelectorAll('li')).map(
    li => li.querySelector('a, [aria-current="page"]')?.textContent ?? '',
  )
  expect(visibleLabels).toEqual(['My Comics', 'Thread'])
  expect(schema.itemListElement.map(node => node.name)).toEqual(visibleLabels)
})
