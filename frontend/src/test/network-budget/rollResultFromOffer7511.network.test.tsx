import { beforeEach, expect, test } from 'vitest'
import { act, fireEvent, screen, waitFor, within } from '@testing-library/react'
import api, { setAccessToken } from '../../services/api'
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
const RESULT_MARKER = 'roll-result-reason'
const COVER = 'https://comicvine.example/covers/saga-5.jpg'

/** The reads the rendered result starts; the test leaves every one hanging. */
const RESULT_READS = [
  'GET /api/v2/comicvine/issues/401/identity x1',
  'GET /api/v2/issues/401/affinity x1',
  'GET /api/v2/issues/401/comicvine x1',
  'GET /api/v2/roll/eligible-issue-ids x1',
  'GET /api/v2/tags/effective/issues/401 x1',
  // #7505: the rating panel needs the account’s liked line. It may load only
  // after the settled result; a hanging preference must not delay the comic.
  'GET /api/v2/users/me/preferences x1',
]

/**
 * Ordering evidence at the offer boundary, recorded when a request starts.
 *
 * Counts alone cannot separate a read that started during the landing from the
 * same read started after the result committed: both land in the same
 * after-click window and both are in the same allowed request set. The rendered
 * result marker can: it exists only after the result commits, so a non-offer
 * read that starts while it is absent crossed the boundary early.
 */
interface ResultBoundary {
  reads: { url: string; resultRendered: boolean }[]
}

/** Reads that started before the rendered result existed. */
function earlyReads(boundary: ResultBoundary): string[] {
  return boundary.reads.filter(read => !read.resultRendered).map(read => read.url)
}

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
    'GET /api/v2/users/me/preferences': () => ({ data: { liked_threshold: 3 } }),
  }
}

/**
 * Wrap every handler so it hangs once `hang.on` is set, except the offer.
 *
 * At the start of each non-offer request after the roll begins, record whether
 * the rendered result marker already exists. The handler runs at request
 * start, before the request can settle, so this proves the request SET is
 * ordered by the rendered boundary rather than by settle timing.
 */
function hangingAfterLoad(
  handlers: HandlerMap,
  hang: { on: boolean },
  boundary: ResultBoundary,
  onRecord?: (read: ResultBoundary['reads'][number]) => void,
): HandlerMap {
  const wrapped: HandlerMap = {}
  for (const [key, handler] of Object.entries(handlers)) {
    const run: LedgerHandler = (request) => {
      if (!hang.on || key === OFFER) return handler(request)
      const read = {
        url: request.url,
        resultRendered: screen.queryByTestId(RESULT_MARKER) !== null,
      }
      boundary.reads.push(read)
      onRecord?.(read)
      return new Promise<never>(() => {})
    }
    wrapped[key] = run
  }
  return wrapped
}

test('the full result screen renders from the offer while every other route hangs (#7511)', { timeout: 15000 }, async () => {
  const hang = { on: false }
  const boundary: ResultBoundary = { reads: [] }
  const app = renderAppAtRoute('/', { auth: 'authenticated', handlers: hangingAfterLoad(loadHandlers(), hang, boundary) })
  await app.settle()

  hang.on = true
  const click = app.ledger.mark()
  app.ledger.beginAction('roll the dice')
  // Drain only the click itself. The landing still runs on the fallback clock
  // in jsdom (no WebGL), so the result cannot have rendered yet and the offer
  // is the only request the click can have produced.
  await act(async () => {
    fireEvent.click(screen.getByRole('button', { name: 'Roll the d20' }))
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
    expect(screen.getByTestId(RESULT_MARKER)).toBeInTheDocument()
    expect(app.rows(app.ledger.since(click).slice(beforeResult))).toEqual(RESULT_READS)
  }, { timeout: 8000 })

  // Ordering proof, alongside the exact read set: every non-offer read started
  // only after the result marker was in the document. The capture above happens
  // while the 1600ms landing is still pending, so this rejects a read that
  // started during the landing even when all eventual rows match the expected set.
  expect(earlyReads(boundary)).toEqual([])
  expect(boundary.reads).toHaveLength(RESULT_READS.length)

  // After it shows: one pool read and the lazy issue reads, all hanging.
  const window = app.ledger.since(click)
  expect(app.rows(window.slice(0, beforeResult))).toEqual([`${OFFER} x1`])
  expect(app.rows(window.slice(beforeResult))).toEqual(RESULT_READS)
  expect(app.ledger.unhandled()).toEqual([])

  // Phone and desktop layouts place the comic pillar in different regions.
  const comic = screen.getByRole('region', { name: 'Your next comic' })
  expect(within(comic).getByTestId('comic-header-title')).toHaveTextContent('Saga')
  expect(within(comic).getByTestId('comic-story-title')).toHaveTextContent('Chapter Five')
  expect(within(comic).getByTestId(RESULT_MARKER)).toHaveTextContent('Saga is next in your queue.')
  const credits = within(comic).getByTestId('roll-result-credits')
  expect(credits).toHaveTextContent('Brian K. Vaughan')
  expect(credits).toHaveTextContent('Fiona Staples')
  expect(credits.querySelector('time')).toHaveAttribute('datetime', '2012-08-01')
  const tags = screen.getByTestId('roll-result-tags')
  for (const tag of ['Alana', 'The Will', 'space opera']) expect(tags).toHaveTextContent(tag)
  expect(document.querySelector(`img[src="${COVER}"]`)).not.toBeNull()
})

test('the ordering guard rejects one expected read moved into the landing', { timeout: 15000 }, async () => {
  const hang = { on: false }
  const boundary: ResultBoundary = { reads: [] }
  let recordAffinity = (): void => {}
  const affinityRecorded = new Promise<void>(resolve => { recordAffinity = () => resolve() })
  const app = renderAppAtRoute('/', {
    auth: 'authenticated',
    handlers: hangingAfterLoad(loadHandlers(), hang, boundary, read => {
      if (read.url === 'GET /api/v2/issues/401/affinity') recordAffinity()
    }),
  })
  await app.settle()

  hang.on = true
  const click = app.ledger.mark()
  await act(async () => {
    fireEvent.click(screen.getByRole('button', { name: 'Roll the d20' }))
  })

  // The landing owns the clock, so the result marker cannot exist yet: this is
  // the interval the old boundary captured mid-burst.
  expect(screen.queryByTestId(RESULT_MARKER)).toBeNull()

  // Move one expected read into that interval. Its URL is one of the reads the
  // result screen starts later, so a count-only guard cannot tell the two
  // orderings apart; only the request-start marker check can. The client's
  // baseURL is `/api`, so the service-relative path is what reaches the
  // wrapped `GET /api/v2/issues/401/affinity` handler; await that handler's
  // own record instead of polling for it.
  void api.get('/v2/issues/401/affinity')
  await affinityRecorded
  expect(earlyReads(boundary)).toContain('GET /api/v2/issues/401/affinity')
  expect(app.ledger.since(click).map(request => request.url)).toContain('GET /api/v2/issues/401/affinity')
  expect(RESULT_READS).toContain('GET /api/v2/issues/401/affinity x1')
})
