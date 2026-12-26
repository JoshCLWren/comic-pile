import { render, screen, waitFor } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, expect, it } from 'vitest'
import RollPage from '../pages/RollPage'
import { writeRollSnoozes } from '../services/api-roll'
import { ToastProvider } from '../contexts/ToastProvider'
import { BugReportRestoreProvider } from '../contexts/BugReportRestoreContext'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'

const LADDER = [2, 4, 6, 8, 10, 12, 20]
const TITLES = ['Saga', 'X-Men', 'Descender', 'Black Science', 'East of West', 'Monstress']

let transport: ReadingListTransport

function renderRollPage() {
  return render(
    <MemoryRouter>
      <ToastProvider>
        <BugReportRestoreProvider>
          <RollPage />
        </BugReportRestoreProvider>
      </ToastProvider>
    </MemoryRouter>,
  )
}

beforeEach(() => {
  // The Roll pool is scoped-resource driven; seed the same two snoozed series
  // the offset indicator describes and the die board resolves from its cards.
  writeRollSnoozes([1, 2])
  const threadIds = [1, 2, 3, 4, 5, 6]
  const issueIds = threadIds.map((id) => id * 10)
  const handlers: HandlerMap = {
    'GET /api/v2/roll/die-state': () => ({
      data: { die: 6, ladder: LADDER, default_die: 6, last_roll: null },
    }),
    'GET /api/v2/roll/eligible-issue-ids': () => ({
      data: {
        die: 6,
        thread_ids: threadIds,
        issue_ids: issueIds,
        pool_reason: 'ready',
        graph_status: 'ok',
        face_plan: {
          die: 6,
          comic_count: threadIds.length,
          requires_roll: true,
          resolving_faces: threadIds.map((_, index) => index + 1),
          faces: threadIds.map((threadId, index) => ({
            number: index + 1,
            kind: 'comic',
            thread_id: threadId,
            issue_id: issueIds[index],
          })),
        },
      },
    }),
    'POST /api/v2/issues/cards': (request) => {
      const body = jsonBody<{ issue_ids: number[] }>(request)
      return {
        data: {
          items: body.issue_ids.map((issueId) => ({
            issue_id: issueId,
            thread_id: issueId / 10,
            thread_title: TITLES[issueId / 10 - 1],
            issue_number: '1',
          })),
        },
      }
    },
    'GET /api/v2/threads': () => ({
      data: {
        threads: [
          { id: 1, title: 'Saga', status: 'active' },
          { id: 2, title: 'X-Men', status: 'active' },
        ],
        next_page_token: null,
        total_count: 2,
        active_count: 2,
        filtered_count: 2,
      },
    }),
    'POST /api/v2/threads:batchGet': (request) => {
      const body = jsonBody<{ thread_ids: number[] }>(request)
      return {
        data: {
          threads: body.thread_ids.map((id) => ({ id, title: TITLES[id - 1], series_cover_image_url: null })),
        },
      }
    },
    'GET /api/v2/roll/tagFilters': () => ({
      data: { active: false, include_tags: [], exclude_tags: [], include_mode: 'any' },
    }),
    'GET /api/v2/reading-graph': () => ({
      data: {
        status: 'ok',
        cycles: [],
        cyclic_issue_ids: [],
        affected_lists: [],
        affected_threads: [],
        repairs: [],
        unresolved_reference_count: 0,
        frontier_audit: null,
      },
    }),
    'GET /api/v2/reading-mode': () => ({
      data: { bandwidth: null, intent: null, source: null, suggested: false },
    }),
    'GET /api/v2/tags': () => ({ data: { tags: [] } }),
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  expect(unhandled).toEqual([])
})

it('renders tooltip for offset indicator when snoozed threads exist', async () => {
  renderRollPage()

  // The offset is one entry in the Roll status line (#6940), with a tooltip
  expect(await screen.findByText('+2 snoozed offset')).toBeInTheDocument()

  // Check that the offset indicator has the cursor-help class (indicating tooltip)
  const offsetIndicator = screen.getByText('+2 snoozed offset')
  expect(offsetIndicator).toHaveClass('cursor-help')
  expect(offsetIndicator).toHaveClass('border-b')
  expect(offsetIndicator).toHaveClass('border-dashed')
  expect(offsetIndicator).toHaveClass('border-[var(--theme-border)]')
})

it('keeps the snoozed offset in the single Roll status line (#6940)', async () => {
  renderRollPage()

  const statusLine = await screen.findByTestId('roll-status-line')
  expect(statusLine).toContainElement(await screen.findByText('+2 snoozed offset'))
  // The header no longer repeats the offset as a separate label.
  expect(screen.getByTestId('roll-header')).not.toHaveTextContent('offset')
  expect(screen.queryByText('offset active')).not.toBeInTheDocument()
})

it('renders die help as the compact size trigger description', async () => {
  renderRollPage()

  // The desktop ladder and its standalone die gloss are retired (#6937); the
  // compact size trigger carries the same die explanation as its accessible
  // description rather than as a visible cursor-help span.
  const trigger = await screen.findByTestId('roll-die-size-trigger')
  expect(trigger).toHaveAccessibleName('Current die d6')
  const describedBy = trigger.getAttribute('aria-describedby')
  expect(describedBy).toBeTruthy()
  const dieHelp = document.getElementById(describedBy!)
  expect(dieHelp).toHaveTextContent('The die picks randomly from the series in play.')
  expect(dieHelp).toHaveTextContent('d2→d4→d6→d8→d10→d12→d20')
  expect(dieHelp).toHaveClass('sr-only')
})

it('does not render snoozed indicators when no snoozed threads', async () => {
  // The shared beforeEach seeds two snoozes for the offset cases above; this
  // case starts from the empty browser snooze list its name describes, and
  // asserts only after the pool has actually settled.
  writeRollSnoozes([])
  renderRollPage()

  await waitFor(() =>
    expect(screen.getByTestId('roll-candidates-trigger')).toHaveTextContent(/Comics in this roll \(6\)/),
  )
  // Should not show the offset indicator or snoozed text
  expect(screen.queryByText(/snoozed offset/)).not.toBeInTheDocument()
  expect(screen.queryByTestId('roll-status-snoozed-offset')).not.toBeInTheDocument()
})
