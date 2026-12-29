import { beforeEach, describe, expect, test } from 'vitest'
import { setAccessToken } from '../../services/api'
import { renderAppAtRoute } from './appNetworkHarness'
import {
  AUTHENTICATED_SHELL,
  auxBudget,
  isPeerRollRow,
} from './routeBudgets'

beforeEach(() => {
  setAccessToken(null)
  localStorage.clear()
})

describe('auxiliary route network budgets', () => {
  test('/whats-new reads one bounded release page and the shared shell', async () => {
    const app = renderAppAtRoute('/whats-new', { auth: 'authenticated' })
    await app.settle()

    expect(app.rows()).toEqual([...auxBudget('/whats-new')])
    expect(app.ledger.unhandled()).toEqual([])
    expect(app.currentPath()).toBe('/whats-new')
  })

  test('/glossary is a static page with only shared shell reads', async () => {
    const app = renderAppAtRoute('/glossary', { auth: 'authenticated' })
    await app.settle()

    expect(app.rows()).toEqual([...auxBudget('/glossary')])
    expect(app.ledger.unhandled()).toEqual([])
    expect(app.currentPath()).toBe('/glossary')
  })

  test('/help redirects to /glossary without duplicating shell reads', async () => {
    const app = renderAppAtRoute('/help', { auth: 'authenticated' })
    await app.settle()

    expect(app.currentPath()).toBe('/glossary')
    expect(app.rows()).toEqual([...auxBudget('/help')])
    expect(app.rows().some(row => row.includes('/api/v2/releases'))).toBe(false)
  })

  test.each(['/whats-new', '/glossary'])('%s redirects a guest to /login without page reads', async path => {
    const app = renderAppAtRoute(path, { auth: 'guest' })
    await app.settle()

    // Wait on the observable redirect itself, not on request idleness.
    await app.settleUntil(() => app.currentPath() === '/login', 'guest redirected to /login')
    expect(app.rows()).toEqual([])
    expect(app.rows().some(row => row.includes('/api/v2/releases'))).toBe(false)
  })

  test('StrictMode does not duplicate auxiliary requests', async () => {
    const app = renderAppAtRoute('/whats-new', { auth: 'authenticated', strictMode: true })
    await app.settle()

    expect(app.rows()).toEqual([...auxBudget('/whats-new')])
  })

  test('warm navigation between auxiliary routes reuses the cache', async () => {
    const app = renderAppAtRoute('/glossary', { auth: 'authenticated' })
    await app.settle()
    const first = app.ledger.mark()

    await app.navigate('/whats-new')
    const toWhatsNew = app.rows(app.ledger.since(first))
    expect(toWhatsNew).toEqual(['GET /api/v2/releases?limit=20 x1'])

    const second = app.ledger.mark()
    await app.navigate('/glossary')
    expect(app.rows(app.ledger.since(second))).toEqual([])

    const third = app.ledger.mark()
    await app.navigate('/whats-new')
    expect(app.rows(app.ledger.since(third))).toEqual([])
  })

  test('window focus and visibility changes do not refetch', async () => {
    const app = renderAppAtRoute('/whats-new', { auth: 'authenticated' })
    await app.settle()
    const base = app.ledger.mark()

    window.dispatchEvent(new Event('focus'))
    document.dispatchEvent(new Event('visibilitychange'))
    await app.settle()

    expect(app.rows(app.ledger.since(base))).toEqual([])
  })

  test('an authenticated redirect to / does not repeat the shell reads', async () => {
    // The redirect mounts Roll, whose eligible-pool projection stubbed by the
    // harness default (`{}`) omits the required `graph_status`. A settled
    // response without that status deliberately fails closed to the detailed
    // `/v2/reading-graph` diagnostic, so this test supplies the real healthy
    // contract instead: `graph_status: 'ok'` must cost no detailed read.
    const app = renderAppAtRoute('/rate', {
      auth: 'authenticated',
      handlers: {
        'GET /api/v2/roll/eligible-issue-ids': () => ({
          data: {
            die: 20,
            issue_ids: [],
            thread_ids: [],
            pool_reason: 'no_series',
            graph_status: 'ok',
          },
        }),
      },
    })
    await app.settle()

    expect(app.currentPath()).toBe('/')
    const ownRows = app.rows().filter(row => !isPeerRollRow(row))
    // #6497 retired the bootstrap session-initialization POST, so the
    // redirect no longer pays the CSRF fetch that mutating write triggered.
    // The Roll page then mounts its reading-mode launcher, which issues the
    // one bounded reading-mode read alongside the shared shell read. The tag
    // filter bar also looks up the reader's own `physical` tag once for the
    // All / Physical / Digital control (#6776). Selection-animation
    // preferences also load once on mount (#8125).
    expect(ownRows).toEqual([
      ...AUTHENTICATED_SHELL,
      'GET /api/v2/reading-mode x1',
      'GET /api/v2/tags?search=physical x1',
      'GET /api/v2/users/me/preferences x1',
    ])
  })
})
