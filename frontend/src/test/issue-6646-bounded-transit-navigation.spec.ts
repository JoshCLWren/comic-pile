/**
 * Issue #6646 browser acceptance: navigate a long saved order in the bounded
 * transit view without losing your place — previous/next stepping, range jump
 * and the full-route view — at 1440, 390 and 320 px.
 *
 * Deterministic HTTP fixtures keep this browser-only: one exact synthetic list
 * (Justice League International / Breakdowns, 69 issues, 11 publishing threads,
 * 57 thread switches) and one empty list. No account is seeded and no write
 * endpoint is exercised.
 */
import { expect, test, type Page } from '@playwright/test'
import type { ReadingListReader as ReaderView } from '../services/api-custom-cbl'
import type { IssueCard } from '../services/issueCardsApi'
import { transitTrackHue } from '../utils/readingListTransit'
import {
  JLI_BREAKDOWNS_LIST_ID,
  jliBreakdownsEntries,
  jliBreakdownsReader,
} from './fixtures/issue-6646-jli-breakdowns'

const EMPTY_LIST_ID = 647

function cardFor(entry: ReaderView['entries'][number]): IssueCard {
  return {
    issue_id: entry.issue_id,
    thread_id: entry.thread_id,
    thread_title: entry.series_name,
    issue_number: entry.issue_number,
    status: entry.status,
    rating: null,
    mapping_state: 'confirmed',
    has_confirmed_identity: true,
  }
}

function detail(reader: ReaderView) {
  return {
    ...reader,
    id: reader.list_id,
    user_id: 1,
    created_at: '2026-12-12T00:00:00Z',
    updated_at: '2026-12-12T00:00:00Z',
    description: 'Synthetic JLI / Breakdowns fixture',
    issue_count: reader.entries.length,
    list_version: 1,
    source_revision_sha: null,
    source_content_hash: null,
    selections: null,
    overlap_decisions: null,
  }
}

async function mockApis(page: Page) {
  await page.addInitScript(() => localStorage.setItem('auth_token', 'issue-6646-fixture-token'))
  const readers = {
    [JLI_BREAKDOWNS_LIST_ID]: jliBreakdownsReader(),
    [EMPTY_LIST_ID]: { list_id: EMPTY_LIST_ID, name: 'Empty synthetic list', mode: 'loose', entries: [] },
  } satisfies Record<number, ReaderView>
  const allEntries = Object.values(readers).flatMap((reader) => reader.entries)
  const cardsById = new Map(allEntries.map((entry) => [entry.issue_id, cardFor(entry)]))
  await page.route('**/api/**', async (route) => {
    const request = route.request()
    const url = new URL(request.url())
    const path = url.pathname
    const json = (body: unknown, status = 200) =>
      route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) })

    if (path.endsWith('/auth/me')) {
      return json({ id: 1, username: 'transit-nav-qa', email: 'qa@example.invalid', is_admin: false })
    }
    if (path.endsWith('/auth/csrf')) return json({ csrf_token: 'fixture-csrf' })
    if (path.endsWith('/auth/refresh')) {
      return json({ access_token: 'issue-6646-fixture-token', refresh_token: 'fixture-refresh' })
    }
    if (request.method() === 'POST' && path.endsWith('/issues/cards')) {
      // SAFETY: this fixture only posts the /issues/cards batch body built from the synthetic entries above.
      const body = request.postDataJSON() as { issue_ids: number[] }
      return json({
        items: body.issue_ids.flatMap((issueId) => {
          const card = cardsById.get(issueId)
          return card ? [card] : []
        }),
      })
    }
    const readerMatch = path.match(/\/reading-lists\/(\d+)\/reader$/)
    if (readerMatch) {
      const listId = Number(readerMatch[1])
      // SAFETY: this route only responds for the two synthetic lists registered above; others return 404.
      const reader = listId === JLI_BREAKDOWNS_LIST_ID || listId === EMPTY_LIST_ID ? readers[listId] : undefined
      return reader ? json(reader) : json({ detail: 'Unknown list' }, 404)
    }
    const detailMatch = path.match(/\/reading-lists\/(\d+)$/)
    if (detailMatch && request.method() === 'GET') {
      const listId = Number(detailMatch[1])
      // SAFETY: this route only responds for the two synthetic lists registered above; others return 404.
      const reader = listId === JLI_BREAKDOWNS_LIST_ID || listId === EMPTY_LIST_ID ? readers[listId] : undefined
      return reader ? json(detail(reader)) : json({ detail: 'Unknown list' }, 404)
    }
    if (path.endsWith('/reading-lists')) {
      return json(
        Object.values(readers).map((reader) => ({
          id: reader.list_id,
          name: reader.name,
          description: 'Synthetic fixture',
          mode: reader.mode,
          issue_count: reader.entries.length,
          updated_at: '2026-12-12T00:00:00Z',
        })),
      )
    }
    if (path.endsWith('/reading-graph')) {
      return json({
        status: 'ok',
        cycles: [],
        cyclic_issue_ids: [],
        repairs: [],
        affected_lists: [],
        affected_threads: [],
        unresolved_reference_count: 0,
      })
    }
    if (/\/issues\/\d+\/comicvine$/.test(path)) return json(null)
    if (/\/comicvine\/issues\/\d+\/identity$/.test(path)) {
      return json({
        issue_id: 0,
        thread_id: 0,
        thread_title: '',
        has_confirmed_identity: false,
        confirmed_mappings: [],
        candidate_mappings: [],
        has_unresolved: false,
      })
    }
    if (/\/tags\/effective\/threads\/\d+\/issues$/.test(path)) return json({ issues: [] })
    if (path.includes('/tags/effective/')) {
      return json({ target_type: 'Issue', target_id: 0, direct_tags: [], effective_tags: [] })
    }
    if (path.includes('/tags')) return json({ tags: [] })
    if (path.includes('/queue')) return json([])
    if (path.endsWith('/reader-context')) return json(null)
    return json({})
  })
}

async function openReader(page: Page, listId: number) {
  await page.goto(`/reading-lists/${listId}`, { waitUntil: 'domcontentloaded' })
  await page.getByRole('button', { name: 'Read this list' }).click()
  await expect(page.getByTestId('reading-list-night-shift-hero')).toBeVisible()
}

async function expectNoHorizontalOverflow(page: Page) {
  const overflow = await page.evaluate(() => ({
    document: document.documentElement.scrollWidth - window.innerWidth,
    body: document.body.scrollWidth - window.innerWidth,
  }))
  expect(overflow.document).toBeLessThanOrEqual(0)
  expect(overflow.body).toBeLessThanOrEqual(0)
}

function trackMutations(page: Page) {
  const mutating: string[] = []
  page.on('request', (request) => {
    const method = request.method()
    if (!['POST', 'PUT', 'PATCH', 'DELETE'].includes(method)) return
    const path = new URL(request.url()).pathname
    if (path.endsWith('/issues/cards') || path.includes('/auth/')) return
    if (path.endsWith('/status:check') || path.endsWith('/memberships:check')) return
    mutating.push(`${method} ${path}`)
  })
  return mutating
}

function trackRollRequests(page: Page) {
  const rollRequests: string[] = []
  page.on('request', (request) => {
    if (/\/roll\//.test(new URL(request.url()).pathname)) rollRequests.push(request.url())
  })
  return rollRequests
}

async function mapStopLabels(page: Page): Promise<Map<number, string>> {
  const map = page.getByTestId('reading-list-transit-map')
  const labels = await map.getByTestId('reading-list-transit-stop').evaluateAll((stops) =>
    stops.map((stop) => stop.getAttribute('aria-label') ?? ''),
  )
  const byPosition = new Map<number, string>()
  for (const label of labels) {
    const match = /^Position (\d+): (.+) #(.+)$/.exec(label)
    if (match) byPosition.set(Number(match[1]), `${match[2]} #${match[3]}`)
  }
  return byPosition
}

async function listTranscript(page: Page): Promise<string[]> {
  const labels = await page
    .getByRole('button', { name: /in the bounded transit map$/ })
    .evaluateAll((buttons) => buttons.map((button) => button.getAttribute('aria-label') ?? ''))
  return labels.map((label) => {
    const match = /^Show (.+) issue (.+), position (\d+), in the bounded transit map$/.exec(label)
    return `${Number(match?.[3])}|${match?.[1]} #${match?.[2]}`
  })
}

test('desktop 1440: range jump, prev/next, full route and exact map/list transcript stay aligned', async ({ browser }) => {
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 } })
  const page = await context.newPage()
  const mutations = trackMutations(page)
  const rollRequests = trackRollRequests(page)
  await mockApis(page)
  await openReader(page, JLI_BREAKDOWNS_LIST_ID)

  const map = page.getByTestId('reading-list-transit-map')
  const range = page.getByTestId('reading-list-transit-range')
  const listRows = page.getByTestId('reading-list-reader-entry')
  const selected = page.getByTestId('reading-list-transit-selected')
  const prev = page.getByTestId('reading-list-transit-prev')
  const next = page.getByTestId('reading-list-transit-next')
  const rangeSelect = page.getByTestId('reading-list-transit-range-select')
  const fullRoute = page.getByTestId('reading-list-transit-full-route')

  // Complete compact list beside one bounded window; first/last safe.
  await expect(listRows).toHaveCount(69)
  await expect(map).toBeVisible()
  await expect(range).toHaveText('Positions 1–6 of 69')
  await expect(map.getByTestId('reading-list-transit-stop')).toHaveCount(6)
  expect(await map.getByTestId('reading-list-transit-track').evaluateAll((tracks) =>
    tracks.map((track) => track.getAttribute('data-thread-id')),
  )).toEqual(['9101', '9102'])
  await expect(prev).toBeDisabled()
  await expect(next).toBeEnabled()
  await expect(selected).toContainText('Position 1 · Justice League America #13')
  const boundedHues = new Map(
    await map.getByTestId('reading-list-transit-track').evaluateAll((tracks) =>
      tracks.map((track) => [track.getAttribute('data-thread-id') ?? '', track.getAttribute('data-track-hue') ?? '']),
    ),
  )

  // Range jump to a middle window: exact issue identity moves, window follows.
  await expect(rangeSelect.locator('option')).toHaveCount(12)
  await rangeSelect.selectOption({ label: 'Positions 37–42' })
  await expect(range).toHaveText('Positions 35–40 of 69')
  await expect(selected).toContainText('Position 37 · Justice League Europe #28')
  await expect(map.getByRole('button', { name: 'Position 37: Justice League Europe #28' })).toHaveAttribute('aria-pressed', 'true')

  // Range jump to the end window: the window clamps safely at the last positions.
  await rangeSelect.selectOption({ label: 'Positions 67–69' })
  await expect(range).toHaveText('Positions 64–69 of 69')
  await expect(selected).toContainText('Position 67 · JLA (1997) #1')
  await expect(next).toBeEnabled()
  await expect(prev).toBeEnabled()

  // Previous steps back one exact position without leaving the saved order.
  await prev.click()
  await expect(selected).toContainText('Position 66 · Justice League Europe #36')
  await expect(range).toHaveText('Positions 64–69 of 69')

  // Keyboard: Enter on the focused next button steps and keeps focus.
  await next.focus()
  await page.keyboard.press('Enter')
  await expect(selected).toContainText('Position 67 · JLA (1997) #1')
  await expect(next).toBeFocused()

  // Stepping to the very last position disables next at the end of the list.
  await next.click()
  await expect(selected).toContainText('Position 68 · JLA (1997) #23')
  await next.click()
  await expect(selected).toContainText('Position 69 · Martian Manhunter Annual (1998) #1')
  await expect(next).toBeDisabled()
  await expect(range).toHaveText('Positions 64–69 of 69')

  // Scroll anchor: jumping must not reset the page to the top.
  await page.evaluate(() => window.scrollTo(0, 120))
  await rangeSelect.selectOption({ label: 'Positions 13–18' })
  await expect(range).toHaveText('Positions 11–16 of 69')
  await expect(selected).toContainText('Position 13 · Justice League America #36')
  const scrollY = await page.evaluate(() => window.scrollY)
  expect(scrollY).toBeGreaterThan(50)

  // Selected issue leaving the current window moves the window, not the list.
  await page.getByRole('button', { name: 'Show Justice League Europe issue 10, position 9, in the bounded transit map' }).click()
  await expect(range).toHaveText('Positions 7–12 of 69')
  await expect(map.getByRole('button', { name: 'Position 1: Justice League America #13' })).toHaveCount(0)
  await expect(listRows).toHaveCount(69)

  // The actual server blocker shows underneath the selected issue.
  await page.getByRole('button', { name: 'Show Justice League Europe issue 14, position 20, in the bounded transit map' }).click()
  await expect(selected).toContainText('Position 20 · Justice League Europe #14')
  await expect(selected).toContainText(
    'Strict order in Justice League International / Breakdowns: waiting on Justice League Europe #13',
  )

  // Full route: every position reachable, stable thread colors, exact transcript.
  await fullRoute.click()
  await expect(fullRoute).toHaveAttribute('aria-pressed', 'true')
  await expect(fullRoute).toBeFocused()
  await expect(range).toHaveText('All 69 positions shown')
  await expect(map.getByTestId('reading-list-transit-stop')).toHaveCount(69)
  await expect(map.getByTestId('reading-list-transit-track')).toHaveCount(11)
  const fullHues = new Map(
    await map.getByTestId('reading-list-transit-track').evaluateAll((tracks) =>
      tracks.map((track) => [
        track.getAttribute('data-thread-id') ?? '',
        track.getAttribute('data-track-hue') ?? '',
      ]),
    ),
  )
  for (const [threadId, hue] of fullHues) {
    expect(hue).toBe(String(transitTrackHue(Number(threadId))))
    if (boundedHues.has(threadId)) expect(hue).toBe(boundedHues.get(threadId))
  }
  const mapTranscript = await mapStopLabels(page)
  expect([...mapTranscript.keys()].sort((a, b) => a - b)).toEqual(
    Array.from({ length: 69 }, (_, index) => index + 1),
  )
  const entries = jliBreakdownsEntries()
  for (const entry of entries) {
    expect(mapTranscript.get(entry.position)).toBe(`${entry.series_name} #${entry.issue_number}`)
  }
  const list = await listTranscript(page)
  expect(list).toEqual(
    entries.map((entry) => `${entry.position}|${entry.series_name} #${entry.issue_number}`),
  )

  // Back to the bounded window: focus returns to the toggle, list untouched.
  await fullRoute.click()
  await expect(fullRoute).toHaveAttribute('aria-pressed', 'false')
  await expect(fullRoute).toBeFocused()
  await expect(map.getByTestId('reading-list-transit-stop')).toHaveCount(6)
  await expect(listRows).toHaveCount(69)

  await expectNoHorizontalOverflow(page)
  expect(mutations).toEqual([])
  expect(rollRequests).toEqual([])
  await context.close()
})

test('narrow 390 and 320: compact list first, discoverable range control, no horizontal overflow', async ({ browser }) => {
  const context = await browser.newContext()
  const page = await context.newPage()
  const mutations = trackMutations(page)
  await mockApis(page)

  for (const viewport of [
    { width: 390, height: 844 },
    { width: 320, height: 700 },
  ]) {
    await page.setViewportSize(viewport)
    await openReader(page, JLI_BREAKDOWNS_LIST_ID)
    const map = page.getByTestId('reading-list-transit-map')
    const listRows = page.getByTestId('reading-list-reader-entry')
    await expect(listRows).toHaveCount(69)
    await expect(map).not.toBeVisible()
    await expectNoHorizontalOverflow(page)

    const toggle = page.getByRole('button', { name: 'Show nearby map' })
    await expect(toggle).toBeVisible()
    await expect(toggle).toHaveAttribute('aria-expanded', 'false')
    await toggle.click()
    await expect(map).toBeVisible()
    await expect(page.getByTestId('reading-list-transit-range')).toHaveText('Positions 1–6 of 69')

    // The route/range control is discoverable inside the opened map.
    const rangeSelect = page.getByTestId('reading-list-transit-range-select')
    await expect(rangeSelect).toBeVisible()
    await rangeSelect.selectOption({ label: 'Positions 67–69' })
    await expect(page.getByTestId('reading-list-transit-range')).toHaveText('Positions 64–69 of 69')
    await expect(page.getByTestId('reading-list-transit-selected')).toContainText('Position 67 · JLA (1997) #1')

    // Touch: tapping a stop selects the exact issue.
    await map.getByRole('button', { name: 'Position 69: Martian Manhunter Annual (1998) #1' }).click()
    await expect(page.getByTestId('reading-list-transit-selected')).toContainText(
      'Position 69 · Martian Manhunter Annual (1998) #1',
    )
    await expect(page.getByTestId('reading-list-transit-next')).toBeDisabled()

    await page.getByTestId('reading-list-transit-full-route').click()
    await expect(map.getByTestId('reading-list-transit-stop')).toHaveCount(69)
    await expectNoHorizontalOverflow(page)
    await expect(listRows).toHaveCount(69)
  }

  expect(mutations).toEqual([])
  await context.close()
})

test('reduced motion: navigation jumps are instant with no transition', async ({ browser }) => {
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, reducedMotion: 'reduce' })
  const page = await context.newPage()
  await mockApis(page)
  await openReader(page, JLI_BREAKDOWNS_LIST_ID)

  const stop = page.getByTestId('reading-list-transit-stop').first()
  const next = page.getByTestId('reading-list-transit-next')
  const fullRoute = page.getByTestId('reading-list-transit-full-route')
  for (const control of [stop, next, fullRoute]) {
    // motion-reduce disables the transition properties entirely: instant jumps.
    await expect
      .poll(async () => await control.evaluate((element) => getComputedStyle(element).transitionProperty))
      .toBe('none')
  }

  await next.click()
  await expect(page.getByTestId('reading-list-transit-selected')).toContainText('Position 2 · Justice League Europe #6')
  await expect(page.getByTestId('reading-list-transit-range')).toHaveText('Positions 1–6 of 69')
  await fullRoute.click()
  await expect(page.getByTestId('reading-list-transit-map').getByTestId('reading-list-transit-stop')).toHaveCount(69)
  await context.close()
})

test('empty list renders the reader without a map and without controls', async ({ browser }) => {
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 } })
  const page = await context.newPage()
  const mutations = trackMutations(page)
  await mockApis(page)
  await openReader(page, EMPTY_LIST_ID)

  await expect(page.getByTestId('reading-list-transit-map')).toHaveCount(0)
  await expect(page.getByTestId('reading-list-reader-entry')).toHaveCount(0)
  await expect(page.getByRole('button', { name: 'Show nearby map' })).toHaveCount(0)
  await expect(page.getByRole('alert')).toHaveCount(0)
  await expectNoHorizontalOverflow(page)
  expect(mutations).toEqual([])
  await context.close()
})
