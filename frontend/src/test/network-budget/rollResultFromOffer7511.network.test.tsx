import { beforeEach, expect, test } from 'vitest'
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react'
import { setAccessToken } from '../../services/api'
import { writeRollSnoozes } from '../../services/api-roll'
import { renderAppAtRoute } from './appNetworkHarness'
import type { HandlerMap, LedgerHandler } from './requestLedger'

/**
 * #7511: the Roll result screen renders from the offer response alone.
 *
 * After the page loads, every route except `POST /api/v2/roll/offer` hangs.
 * The click must still reach a complete result screen (cover, title, story
 * title, credits, tags and reason) with exactly one request in between.
 */

beforeEach(() => {
  setAccessToken(null)
  localStorage.clear()
  writeRollSnoozes([])
  document.cookie = 'csrf_token=harness-csrf; path=/'
})

const OFFER = 'POST /api/v2/roll/offer'
const COVER = 'https://comicvine.example/covers/saga-5.jpg'

/** The reads the rendered result starts; the test leaves every one hanging. */
const RESULT_READS = [
  'GET /api/v2/comicvine/issues/401/identity x1',
  'GET /api/v2/issues/401/affinity x1',
  'GET /api/v2/issues/401/comicvine x1',
  'GET /api/v2/roll/eligible-issue-ids x1',
  'GET /api/v2/tags/effective/issues/401 x1',
]

const card = (issueId: number, threadId: number, title: string, issueNumber: string) => ({
  issue_id: issueId, thread_id: threadId, thread_title: title, issue_number: issueNumber,
  status: 'unread', rating: null, read_at: null, mapping_state: 'unmapped',
  has_confirmed_identity: false, comicvine_issue_id: null, cover_image_url: null,
})

const offerResponse = {
  thread_id: 44, title: 'Saga', issues_remaining: 3, queue_position: 1, total_issues: 5,
  reading_progress: null, issue_id: 401, issue_number: '5', next_issue_id: 401, next_issue_number: '5',
  die_size: 20, result: 1, offset: 0, snoozed_count: 0, snoozed_thread_id: null,
  face_landings: [1], resolving_face: 1, direct_face: 1, last_rolled_result: 1,
  explanation: 'Saga is next in your queue.',
  result_view: {
    series_title: 'Saga', issue_number: '5', story_title: 'Chapter Five',
    cover_url: COVER, cover_date: '2012-08-01',
    credits: [{ name: 'Brian K. Vaughan', role: 'writer' }, { name: 'Fiona Staples', role: 'artist' }],
    tags: { characters: ['Alana'], teams: ['The Will'], other: ['space opera'] },
    reason: 'Saga is next in your queue.',
  },
}

function loadHandlers(): HandlerMap {
  return {
    'GET /api/v2/auth/csrf': () => ({ data: { csrf_token: 'harness-csrf' } }),
    'GET /api/v2/reading-mode': () => ({ data: null }),
    'GET /api/v2/roll/die-state': () => ({
      data: { die: 20, ladder: [2, 4, 6, 8, 10, 12, 20], default_die: 20, last_roll: null },
    }),
    'GET /api/v2/roll/eligible-issue-ids': () => ({
      data: { die: 20, issue_ids: [401, 402], thread_ids: [44, 45], pool_reason: 'ready', graph_status: 'ok', face_plan: null },
    }),
    'POST /api/v2/issues/cards': () => ({
      data: { items: [card(401, 44, 'Saga', '5'), card(402, 45, 'Paper Girls', '1')] },
    }),
    'GET /api/v2/roll/tagFilters': () => ({
      data: { active: false, include_tags: [], exclude_tags: [], include_mode: 'any' },
    }),
    'GET /api/v2/tags': () => ({ data: { tags: [], next_page_token: null } }),
    'POST /api/v2/threads:batchGet': () => ({ data: { threads: [] } }),
    [OFFER]: () => ({ data: offerResponse }),
    // Reads the result screen starts after it shows. They hang with the rest.
    'GET /api/v2/comicvine/issues/401/identity': () => ({ data: null }),
    'GET /api/v2/issues/401/comicvine': () => ({ data: null }),
    'GET /api/v2/issues/401/affinity': () => ({ data: null }),
    'GET /api/v2/tags/effective/issues/401': () => ({ data: null }),
  }
}

/** Wrap every handler so it hangs once `hang.on` is set, except the offer. */
function hangingAfterLoad(handlers: HandlerMap, hang: { on: boolean }): HandlerMap {
  const wrapped: HandlerMap = {}
  for (const [key, handler] of Object.entries(handlers)) {
    const run: LedgerHandler = (request) =>
      hang.on && key !== OFFER ? new Promise(() => {}) : handler(request)
    wrapped[key] = run
  }
  return wrapped
}

test('the full result screen renders from the offer while every other route hangs (#7511)', { timeout: 15000 }, async () => {
  const hang = { on: false }
  const app = renderAppAtRoute('/', { auth: 'authenticated', handlers: hangingAfterLoad(loadHandlers(), hang) })
  await app.settle()

  hang.on = true
  const click = app.ledger.mark()
  app.ledger.beginAction('roll the dice')
  // Drain only the click itself. The landing still runs on the fallback clock
  // in jsdom (no WebGL), so the result cannot have rendered yet and the offer
  // is the only request the click can have produced.
  await act(async () => {
    fireEvent.click(screen.getByRole('button', { name: 'Roll the dice' }))
  })

  // Exactly one request between the click and the rendered result.
  const beforeResult = app.ledger.since(click).length
  expect(app.rows(app.ledger.since(click).slice(0, beforeResult))).toEqual([`${OFFER} x1`])

  // The result commits before the passive effects that start its issue reads,
  // and the pool read rides a rAF, so how many rows exist in the first poll
  // that sees the result is scheduling-dependent (#7511 flake on #7619): CI
  // received the pool read alone. Wait for the rendered result and the exact
  // post-result request set together instead of capturing a count mid-burst;
  // every route but the offer hangs, so nothing after that set can arrive
  // until the assertions below have run.
  await waitFor(() => {
    expect(screen.getByTestId('roll-result-reason')).toBeInTheDocument()
    expect(app.rows(app.ledger.since(click).slice(beforeResult))).toEqual(RESULT_READS)
  }, { timeout: 8000 })

  // After it shows: one pool read and the lazy issue reads, all hanging.
  const window = app.ledger.since(click)
  expect(app.rows(window.slice(0, beforeResult))).toEqual([`${OFFER} x1`])
  expect(app.rows(window.slice(beforeResult))).toEqual(RESULT_READS)
  expect(app.ledger.unhandled()).toEqual([])

  // Phone and desktop layouts place the comic pillar in different regions.
  const comic = screen.getByTestId('comic-header-row').parentElement!.parentElement!
  expect(within(comic).getByTestId('comic-header-title')).toHaveTextContent('Saga')
  expect(within(comic).getByTestId('comic-story-title')).toHaveTextContent('Chapter Five')
  expect(within(comic).getByTestId('roll-result-reason')).toHaveTextContent('Saga is next in your queue.')
  const credits = within(comic).getByTestId('roll-result-credits')
  expect(credits).toHaveTextContent('Brian K. Vaughan')
  expect(credits).toHaveTextContent('Fiona Staples')
  expect(credits).toHaveTextContent('2012-08-01')
  const tags = within(comic).getByTestId('roll-result-tags')
  for (const tag of ['Alana', 'The Will', 'space opera']) expect(tags).toHaveTextContent(tag)
  expect(document.querySelector(`img[src="${COVER}"]`)).not.toBeNull()
})
