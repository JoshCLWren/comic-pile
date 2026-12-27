/**
 * #7620 browser audit: one visit sends one list read per canonical query.
 *
 * The production archive keeps only paths, never query strings, so this audit
 * records every `GET /api/v2/threads`, `/api/v2/creators` and
 * `/api/v2/reading-lists` with its query string and counts identical versus
 * distinct URLs:
 *
 * - Queue (Library): with a 60-series queue the active page is the only
 *   `/threads` read on open, and scrolling appends exactly one more active
 *   page. The finished/removed shelves sit below the list and stay deferred
 *   until the active cursor is exhausted.
 * - Creators: exactly one `/creators` read.
 * - Search: three debounced terms reuse one `/reading-lists` read (the fetch
 *   is term-independent), while `/threads` and `/creators` stay distinct per
 *   term and scope. That is the shape of the production burst: three rounds
 *   of one Search page, not six identical Library requests.
 *
 * Every assertion is on request URLs, not on timings, so it is deterministic
 * on a busy CI runner.
 */
import type { Page, Request } from '@playwright/test'
import { expect, test } from './fixtures'
import {
  queueThreadTitle,
  scrollAppUntil,
  waitForQueueReady,
} from './helpers'
import { waitForQuietState } from './waitForState'

const VIEWPORTS = [
  { name: 'phone-390x844', width: 390, height: 844 },
  { name: 'desktop-1440x900', width: 1440, height: 900 },
] as const

const SEARCH_TERMS = ['Saga', 'Moore', 'Vaughan'] as const

const LIST_PATHS = new Set(['/api/v2/threads', '/api/v2/creators', '/api/v2/reading-lists'])

interface ListCall {
  path: string
  url: string
  search: string
}

/** Record every list request with its query string, in issue order. */
function recordListCalls(page: Page) {
  const calls: ListCall[] = []
  const listener = (request: Request) => {
    if (request.method() !== 'GET') return
    const url = new URL(request.url())
    if (!LIST_PATHS.has(url.pathname)) return
    calls.push({ path: url.pathname, url: url.toString(), search: url.search })
  }
  page.on('request', listener)
  return {
    calls,
    forPath: (path: string) => calls.filter((call) => call.path === path),
    stop: () => page.off('request', listener),
  }
}

for (const viewport of VIEWPORTS) {
  test(`#7620 one list read per canonical query at ${viewport.name}`, async ({
    authenticatedWithLargeQueuePage: page,
  }) => {
    await page.setViewportSize({ width: viewport.width, height: viewport.height })
    const recorder = recordListCalls(page)

    // Library: 60 series is more than one 50-row page, so the finished and
    // removed shelves are offscreen and deferred; only the active list reads.
    await page.goto('/queue', { waitUntil: 'domcontentloaded' })
    await waitForQueueReady(page)
    await expect.poll(() => recorder.forPath('/api/v2/threads').length).toBe(1)
    // A quiet window proves no second round follows the first page; a
    // second read fails the moment it is recorded, not after a sleep.
    await waitForQuietState(
      'one active Queue page read',
      () => recorder.forPath('/api/v2/threads').length,
      500,
    )
    const libraryThreadCalls = recorder.forPath('/api/v2/threads')
    expect(
      libraryThreadCalls.map((call) => call.search),
      'one active Queue page, no parallel finished/removed shelf reads',
    ).toHaveLength(1)

    // Scrolling appends exactly one active page, never a second copy of the
    // page already on screen. Finished/removed shelves are a separate
    // collection and may follow only once the active cursor is exhausted.
    const activeThreadCalls = () =>
      recorder
        .forPath('/api/v2/threads')
        .filter((call) => !new URL(call.url).searchParams.has('collection'))
    const activeBeforeScroll = activeThreadCalls().length
    await scrollAppUntil(
      page,
      async () => queueThreadTitle(page, 'Test Thread 60').isVisible(),
      'final thread of the 60-series Queue fixture',
    )
    await expect.poll(() => activeThreadCalls().length).toBe(activeBeforeScroll + 1)
    const activeUrls = activeThreadCalls().map((call) => call.url)
    expect(new Set(activeUrls).size, activeUrls.join('\n')).toBe(activeUrls.length)

    // Creators: one directory read, no parallel duplicate of the same URL.
    await page.goto('/creators', { waitUntil: 'domcontentloaded' })
    await expect(page.getByRole('heading', { name: 'Creators you rated' })).toBeVisible()
    await expect.poll(() => recorder.forPath('/api/v2/creators').length).toBe(1)
    await waitForQuietState(
      'one Creators directory read',
      () => recorder.forPath('/api/v2/creators').length,
      500,
    )
    expect(recorder.forPath('/api/v2/creators')).toHaveLength(1)

    // Search: opening the page must send no list read until a term is typed.
    // Each term is then a distinct query for threads/creators, but the
    // Reading Lists fetch ignores the term and must keep one canonical key.
    const beforeSearch = recorder.calls.length
    await page.goto('/search', { waitUntil: 'domcontentloaded' })
    const input = page.getByLabel('Search your collection')
    await expect(input).toBeVisible()
    // A quiet window covers an open-time read fired after first paint.
    await waitForQuietState(
      'no Search list read before the first term',
      () => recorder.calls.length,
      500,
    )
    expect(
      recorder.calls.slice(beforeSearch),
      'no list read before the first search term',
    ).toHaveLength(0)
    for (const term of SEARCH_TERMS) {
      const creatorsAnswered = page.waitForResponse((response) => {
        const url = new URL(response.url())
        return url.pathname === '/api/v2/creators' && url.searchParams.get('search') === term
      })
      await input.fill(term)
      await creatorsAnswered
    }

    const searchCalls = recorder.calls.slice(beforeSearch)
    const readingListCalls = searchCalls.filter((call) => call.path === '/api/v2/reading-lists')
    expect(
      readingListCalls,
      `identical /reading-lists requests across terms: ${readingListCalls.map((call) => call.url).join(', ')}`,
    ).toHaveLength(1)
    const threadUrls = searchCalls.filter((call) => call.path === '/api/v2/threads').map((call) => call.url)
    const creatorUrls = searchCalls.filter((call) => call.path === '/api/v2/creators').map((call) => call.url)
    // Every remaining list call is a distinct URL: one per scope and term.
    expect(new Set(threadUrls).size, threadUrls.join('\n')).toBe(threadUrls.length)
    expect(new Set(creatorUrls).size, creatorUrls.join('\n')).toBe(creatorUrls.length)

    recorder.stop()
  })
}
