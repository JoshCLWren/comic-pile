/**
 * Issue #6640 browser acceptance for the bounded Reading List transit view.
 *
 * Deterministic HTTP fixtures keep this browser-only: one exact owned list, one
 * bounded issue-card batch, and real provider cover strings served from local
 * fixture bytes. No account is seeded and no write endpoint is exercised.
 */
import { join } from 'node:path'
import { expect, test, type Page } from '@playwright/test'
import type { ReadingListReader as ReaderView } from '../services/api-custom-cbl'
import type { IssueCard } from '../services/issueCardsApi'

const COVER_FIXTURES = join(process.cwd(), 'src', 'test', 'fixtures', 'issue-6034')
const COVER_A = 'https://comicvine.gamespot.com/a/uploads/scale_small/1/15776/1454250-wong.jpg'
const COVER_B = 'https://comicvine.gamespot.com/a/uploads/scale_medium/6/66303/4623036-gaz.jpg'
const COVER_FILES = new Map([
  ['/a/uploads/scale_small/1/15776/1454250-wong.jpg', 'wong.jpg'],
  ['/a/uploads/scale_medium/6/66303/4623036-gaz.jpg', 'gaz.jpg'],
])

type Entry = ReaderView['entries'][number]
type Availability = 'read' | 'available' | 'blocked' | 'later'

function entry(
  issueId: number,
  position: number,
  series: string,
  issueNumber: string,
  threadId: number,
  availability: Availability,
  overrides: Partial<Entry> = {},
): Entry {
  return {
    id: issueId,
    position,
    issue_id: issueId,
    thread_id: threadId,
    series_name: series,
    issue_number: issueNumber,
    status: availability === 'read' ? 'read' : 'unread',
    gate: 'none',
    skipped: false,
    is_checkpoint: false,
    availability,
    checkpoint_target_issue_ids: [],
    ...overrides,
  }
}

const STRICT_SERIES = [
  { series: 'Justice League America', issueNumber: '33', threadId: 201 },
  { series: 'Justice League Europe', issueNumber: '9', threadId: 202 },
  { series: 'Justice League Europe', issueNumber: '10', threadId: 202 },
  { series: 'Justice League America', issueNumber: '34', threadId: 201 },
  { series: 'Justice League Europe', issueNumber: '11', threadId: 202 },
  { series: 'Justice League America', issueNumber: '35', threadId: 201 },
]

function strictReader(): ReaderView {
  const entries: Entry[] = []
  for (let position = 1; position <= 12; position += 1) {
    const issueId = 100 + position
    if (position <= 6) {
      entries.push(entry(issueId, position, 'Earlier Saga', String(position), 150, 'read'))
      continue
    }
    const crossing = position - 7
    const current = STRICT_SERIES[crossing]
    if (position === 9) {
      entries.push(entry(issueId, position, current.series, current.issueNumber, current.threadId, 'available'))
      continue
    }
    if (position === 10) {
      entries.push(entry(issueId, position, current.series, current.issueNumber, current.threadId, 'blocked', {
        explanation: {
          is_blocked: true,
          blocking_reasons: [],
          blocking_dependencies: [{
            issue_id: 109,
            thread_id: 202,
            thread_title: 'Justice League Europe',
            issue_number: '10',
            label: 'Strict order in Julix / Breakdowns: waiting on Justice League Europe #10',
          }],
        },
      }))
      continue
    }
    entries.push(entry(issueId, position, current.series, current.issueNumber, current.threadId, position <= 8 ? 'read' : 'blocked', {
      explanation: {
        is_blocked: position > 9,
        blocking_reasons: [],
        blocking_dependencies: [],
      },
    }))
  }
  return { list_id: 7, name: 'Julix / Breakdowns', mode: 'strict', entries }
}

function looseReader(): ReaderView {
  const entries: Entry[] = []
  for (let position = 1; position <= 89; position += 1) {
    entries.push(entry(1000 + position, position, 'Loose Backlog', String(position), 401, 'read'))
  }
  entries.push(entry(1090, 90, 'Ultimate Black Panther', '19', 402, 'available'))
  entries.push(entry(1091, 91, 'Ultimate Spider-Man', '20', 403, 'blocked', {
    gate: 'after_previous',
    explanation: {
      is_blocked: true,
      blocking_reasons: [],
      blocking_dependencies: [{
        issue_id: 1090,
        thread_id: 402,
        thread_title: 'Ultimate Black Panther',
        issue_number: '19',
        label: 'After earlier unread issue in this list: Ultimate Black Panther #19',
      }],
    },
  }))
  return { list_id: 8, name: 'Loose long list', mode: 'loose', entries }
}

function positionReader(): ReaderView {
  const entries = Array.from({ length: 130 }, (_, index) => {
    const position = index + 1
    const issueId = 70000 + position
    if (position === 50) return entry(issueId, position, 'Ultimate Wolverine', '1', 502, 'blocked', {
      explanation: {
        is_blocked: true, blocking_dependencies: [],
        blocking_reasons: ['Waiting for a cross-list milestone'],
      },
    })
    if (position === 58) return entry(issueId, position, 'Black Panther', '13', 503, 'later', { skipped: true })
    const availability = position <= 53 ? 'read' : position === 54 ? 'available' : 'later'
    return entry(issueId, position, 'Other Series', String(position), 501, availability)
  })
  return { list_id: 9, name: 'Ultimate Universe', mode: 'loose', entries }
}

function cardFor(entry: Entry, cover?: string): IssueCard {
  const card: IssueCard = {
    issue_id: entry.issue_id,
    thread_id: entry.thread_id,
    thread_title: entry.series_name,
    issue_number: entry.issue_number,
    status: entry.status,
    rating: null,
    mapping_state: 'confirmed',
    has_confirmed_identity: true,
  }
  if (cover) card.cover_image_url = cover
  return card
}

function cardsFor(entries: Entry[]): IssueCard[] {
  return entries.map((row) => {
    if (row.issue_id === 109) return cardFor(row, COVER_A)
    if (row.issue_id === 112) return cardFor(row, COVER_B)
    if (row.issue_id === 1090) return cardFor(row, COVER_B)
    return cardFor(row)
  })
}

function detail(reader: ReaderView) {
  return {
    ...reader,
    id: reader.list_id,
    user_id: 1,
    created_at: '2026-12-11T00:00:00Z',
    updated_at: '2026-12-11T00:00:00Z',
    description: reader.mode === 'strict' ? 'Strict Justice League sequence' : 'Long loose sequence',
    issue_count: reader.entries.length,
    list_version: 1,
    source_revision_sha: null,
    source_content_hash: null,
    selections: null,
    overlap_decisions: null,
  }
}

async function mockApis(page: Page) {
  await page.addInitScript(() => localStorage.setItem('auth_token', 'issue-6640-fixture-token'))
  await page.route('**/comicvine.gamespot.com/a/uploads/**', async (route) => {
    const pathname = new URL(route.request().url()).pathname
    const fixture = COVER_FILES.get(pathname)
    if (!fixture) return route.abort()
    return route.fulfill({
      path: join(COVER_FIXTURES, fixture),
      contentType: 'image/jpeg',
      headers: { 'Access-Control-Allow-Origin': '*' },
    })
  })
  const readers = { 7: strictReader(), 8: looseReader(), 9: positionReader() }
  await page.route('**/api/**', async (route) => {
    const request = route.request()
    const url = new URL(request.url())
    const path = url.pathname
    const json = (body: unknown, status = 200) =>
      route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) })

    if (path.endsWith('/auth/me')) {
      return json({ id: 1, username: 'transit-qa', email: 'qa@example.invalid', is_admin: false })
    }
    if (path.endsWith('/auth/csrf')) return json({ csrf_token: 'fixture-csrf' })
    if (path.endsWith('/globalCblDefinitions')) return json({ definitions: [], next_page_token: null })
    if (path.endsWith('/auth/refresh')) {
      return json({ access_token: 'issue-6640-fixture-token', refresh_token: 'fixture-refresh' })
    }
    if (request.method() === 'POST' && path.endsWith('/issues/cards')) {
      // SAFETY: this fixture only posts the /issues/cards batch body built above, which always carries issue_ids.
      const body = request.postDataJSON() as { issue_ids: number[] }
      const all = [...readers[7].entries, ...readers[8].entries, ...readers[9].entries]
      const byId = new Map(all.map((row) => [row.issue_id, row]))
      return json({
        items: body.issue_ids.flatMap((issueId) => {
          const row = byId.get(issueId)
          return row ? [cardsFor([row])[0]] : []
        }),
      })
    }
    const readerMatch = path.match(/\/reading-lists\/(\d+)\/reader$/)
    if (readerMatch) {
      const listId = Number(readerMatch[1])
      // SAFETY: this route only responds for the synthetic lists registered above; others return 404.
      const reader = readers[listId as 7 | 8 | 9]
      return reader ? json(reader) : json({ detail: 'Unknown list' }, 404)
    }
    const detailMatch = path.match(/\/reading-lists\/(\d+)$/)
    if (detailMatch && request.method() === 'GET') {
      const listId = Number(detailMatch[1])
      // SAFETY: this route only responds for the synthetic lists registered above; others return 404.
      const reader = readers[listId as 7 | 8 | 9]
      return reader ? json(detail(reader)) : json({ detail: 'Unknown list' }, 404)
    }
    if (path.endsWith('/reading-lists')) {
      return json([
        { id: 7, name: 'Julix / Breakdowns', description: 'Strict Justice League sequence', mode: 'strict', issue_count: 12, updated_at: '2026-12-11T00:00:00Z' },
        { id: 8, name: 'Loose long list', description: 'Long loose sequence', mode: 'loose', issue_count: 91, updated_at: '2026-12-11T00:00:00Z' },
        { id: 9, name: 'Ultimate Universe', mode: 'loose', issue_count: 130, updated_at: '2026-12-11T00:00:00Z' },
      ])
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

async function openReader(page: Page, listId: 7 | 8) {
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

test('desktop 1440 keeps the complete compact list beside one bounded transit neighborhood', async ({ browser }) => {
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 } })
  const page = await context.newPage()
  const mutations = trackMutations(page)
  const rollRequests: string[] = []
  page.on('request', (request) => {
    if (/\/roll\//.test(new URL(request.url()).pathname)) rollRequests.push(request.url())
  })
  await mockApis(page)
  await openReader(page, 7)

  const map = page.getByTestId('reading-list-transit-map')
  const range = page.getByTestId('reading-list-transit-range')
  const listRows = page.getByTestId('reading-list-reader-entry')
  await expect(map).toBeVisible()
  await expect(page.getByRole('button', { name: 'Show nearby map' })).not.toBeVisible()
  await expect(listRows).toHaveCount(12)
  await expect(range).toHaveText('Positions 7–12 of 12')
  expect(await listRows.nth(8).getAttribute('data-selected')).toBe('true')
  await expect(map.getByTestId('reading-list-transit-track')).toHaveCount(2)
  expect(await map.getByTestId('reading-list-transit-track').evaluateAll((tracks) =>
    tracks.map((track) => track.getAttribute('data-thread-id')),
  )).toEqual(['201', '202'])
  await expect(map.getByTestId('reading-list-transit-stop')).toHaveCount(6)
  await expect(map.getByText('Strict order · 12 included issues')).toBeVisible()

  const stop9 = map.getByRole('button', { name: 'Position 9: Justice League Europe #10' })
  const stop10 = map.getByRole('button', { name: 'Position 10: Justice League America #34' })
  await expect(stop9).toHaveAttribute('aria-pressed', 'true')
  await expect(stop9.locator('img')).toHaveAttribute('src', COVER_A)
  await expect.poll(() => stop9.locator('img').evaluate((img: HTMLImageElement) => img.naturalWidth)).toBeGreaterThan(0)
  await expect(stop10.locator('img')).toHaveCount(0)
  await expect(page.getByTestId('reading-list-transit-selected')).toContainText('Position 9 · Justice League Europe #10')

  await page.getByRole('button', { name: 'Show Earlier Saga issue 1, position 1, in the bounded transit map' }).click()
  await expect(range).toHaveText('Positions 1–6 of 12')
  await expect(map.getByRole('button', { name: 'Position 1: Earlier Saga #1' })).toHaveAttribute('aria-pressed', 'true')

  await page.getByRole('button', { name: 'Show Earlier Saga issue 6, position 6, in the bounded transit map' }).click()
  await expect(range).toHaveText('Positions 4–9 of 12')

  await page.getByRole('button', { name: 'Show Justice League America issue 35, position 12, in the bounded transit map' }).click()
  await expect(range).toHaveText('Positions 7–12 of 12')

  const position10 = page.getByRole('button', { name: 'Show Justice League America issue 34, position 10, in the bounded transit map' })
  await position10.focus()
  await page.keyboard.press('Enter')
  await expect(position10).toBeFocused()
  await expect(page.getByTestId('reading-list-transit-selected')).toContainText(
    'Strict order in Julix / Breakdowns: waiting on Justice League Europe #10',
  )
  expect(await listRows.nth(9).getAttribute('data-selected')).toBe('true')
  await expect(listRows).toHaveCount(12)

  const nextRequiredRow = listRows.nth(8)
  await nextRequiredRow.getByRole('button', { name: 'Read now' }).click()
  const directRead = nextRequiredRow.getByTestId('comic-issue-rating-editor')
  await expect(directRead).toBeVisible()
  await expect(directRead).toContainText('Rate Justice League Europe #10')
  await expect(directRead).toContainText('Direct read only — no die or queue change.')
  await expect(nextRequiredRow.getByRole('button', { name: 'Mark read & save' })).toBeVisible()
  await expect(listRows).toHaveCount(12)

  await expectNoHorizontalOverflow(page)
  expect(mutations).toEqual([])
  expect(rollRequests).toEqual([])
  await context.close()
})

test('desktop 1440 names a loose after_previous blocker only when the server supplies it', async ({ browser }) => {
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 } })
  const page = await context.newPage()
  const mutations = trackMutations(page)
  await mockApis(page)
  await openReader(page, 8)

  const map = page.getByTestId('reading-list-transit-map')
  const range = page.getByTestId('reading-list-transit-range')
  const listRows = page.getByTestId('reading-list-reader-entry')
  await expect(listRows).toHaveCount(91)
  await expect(range).toHaveText('Positions 86–91 of 91')
  await expect(map.getByTestId('reading-list-transit-stop')).toHaveCount(6)
  const selected = page.getByTestId('reading-list-transit-selected')
  await expect(selected).toContainText('Position 90 · Ultimate Black Panther #19')
  await expect(selected).toContainText('Status: Available now')
  await expect(selected.getByRole('list', { name: 'Selected issue blockers' })).toHaveCount(0)

  await page.getByRole('button', { name: 'Show Loose Backlog issue 46, position 46, in the bounded transit map' }).click()
  await expect(range).toHaveText('Positions 44–49 of 91')
  await expect(selected).toContainText('Position 46 · Loose Backlog #46')
  await expect(map.getByTestId('reading-list-transit-stop')).toHaveCount(6)

  await page.getByRole('button', { name: 'Show Ultimate Spider-Man issue 20, position 91, in the bounded transit map' }).click()
  await expect(selected).toContainText('Position 91 · Ultimate Spider-Man #20')
  await expect(selected).toContainText('After earlier unread issue in this list: Ultimate Black Panther #19')
  await expect(map.getByTestId('reading-list-transit-stop')).toHaveCount(6)
  await expect(listRows).toHaveCount(91)
  await expectNoHorizontalOverflow(page)
  expect(mutations).toEqual([])
  await context.close()
})

test('narrow 390 and 320 keep the complete compact list first and expose the map on request', async ({ browser }) => {
  const context = await browser.newContext()
  const page = await context.newPage()
  await mockApis(page)

  for (const viewport of [
    { width: 390, height: 844 },
    { width: 320, height: 700 },
  ]) {
    await page.setViewportSize(viewport)
    await openReader(page, 7)
    const map = page.getByTestId('reading-list-transit-map')
    const listRows = page.getByTestId('reading-list-reader-entry')
    await expect(listRows).toHaveCount(12)
    await expect(map).not.toBeVisible()
    await expectNoHorizontalOverflow(page)

    const toggle = page.getByRole('button', { name: 'Show nearby map' })
    await expect(toggle).toBeVisible()
    await expect(toggle).toHaveAttribute('aria-expanded', 'false')
    await toggle.click()
    await expect(page.getByRole('button', { name: 'Hide nearby map' })).toHaveAttribute('aria-expanded', 'true')
    await expect(map).toBeVisible()
    await expect(page.getByTestId('reading-list-transit-range')).toHaveText('Positions 7–12 of 12')
    await expectNoHorizontalOverflow(page)

    await page.getByRole('button', { name: 'Show Earlier Saga issue 1, position 1, in the bounded transit map' }).click()
    await expect(page.getByTestId('reading-list-transit-range')).toHaveText('Positions 1–6 of 12')
    await expect(page.getByTestId('reading-list-transit-selected')).toContainText('Position 1 · Earlier Saga #1')
    await expectNoHorizontalOverflow(page)
    await expect(listRows).toHaveCount(12)
  }

  await context.close()
})


for (const width of [390, 1440]) {
  test(`#6737 at ${width}px uses saved availability and resumes in filtered or full order`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 })
    const mutations = trackMutations(page)
    const readerRequests: string[] = []
    page.on('request', (request) => {
      if (new URL(request.url()).pathname.endsWith('/reading-lists/9/reader')) readerRequests.push(request.url())
    })
    await mockApis(page)
    await page.goto('/reading-lists/9', { waitUntil: 'domcontentloaded' })

    const summary = page.getByTestId('reading-list-position-summary')
    await expect(summary).toContainText('Next unread: #50 · Ultimate Wolverine #1')
    await expect(summary).toContainText('Eligible now: Other Series #54')
    await expect(summary).toContainText('Waiting for a cross-list milestone')
    await expect(page.getByText(/Waits on .*earlier comics/)).toHaveCount(0)

    // F1 (#6737): the summary and its Resume control must already be inside
    // the viewport at load — after the initial auto-reveal scrolled to the
    // progress row — before any test interaction scrolls or clicks. The
    // assertions below use bounding boxes only (no auto-scrolling actions),
    // so a buried summary cannot be masked by Playwright scrolling to it.
    const expectSummaryInViewport = async () => {
      await expect(summary).toBeVisible()
      await expect.poll(async () => {
        const box = await summary.boundingBox()
        const resumeBox = await summary.getByRole('button', { name: 'Resume to current position' }).boundingBox()
        const dbg = await page.evaluate(() => {
          const s = document.querySelector('[data-testid="reading-list-position-summary"]')
          const p = s?.parentElement
          const sr = s instanceof HTMLElement ? s.getBoundingClientRect() : null
          const pr = p?.getBoundingClientRect()
          const cs = s instanceof HTMLElement ? getComputedStyle(s) : null
          const rootRect = document.getElementById('root')?.getBoundingClientRect()
          return { top: document.getElementById('root')?.scrollTop, h: document.getElementById('root')?.scrollHeight, sTop: sr?.top, sBottom: sr?.bottom, pTop: pr?.top, pBottom: pr?.bottom, pH: pr?.height, pos: cs?.position, cssTop: cs?.top, offTop: s instanceof HTMLElement ? s.offsetTop : null, rootTop: rootRect?.top, kids: p ? Array.from(p.children).map((c) => [c.getAttribute('data-testid'), Math.round(c.getBoundingClientRect().top), Math.round(c.getBoundingClientRect().height), (c.textContent ?? '').slice(0, 24)]) : [] }
        })
        console.log('DEBUG_BOX', JSON.stringify({ box, resumeBox, dbg }))
        return Boolean(
          box && resumeBox
          && box.y >= 0 && box.y + box.height <= 900
          && resumeBox.y >= 0 && resumeBox.y + resumeBox.height <= 900,
        )
      }, { timeout: 20_000 }).toBe(true)
    }
    await expect.poll(() => summary.evaluate((element) => getComputedStyle(element).position)).toBe('sticky')
    await expectSummaryInViewport()

    // Still pinned after scrolling the app scroller away from the summary.
    await page.evaluate(() => document.getElementById('root')?.scrollBy(0, 700))
    await expectSummaryInViewport()

    const search = page.getByLabel('Find an issue in this reading list')
    const wolverine = page.getByTestId('reading-list-entry').filter({ hasText: 'Ultimate Wolverine #1' })
    await search.fill('Ultimate Wolverine')
    await page.getByLabel('Jump to reading list position').fill('50')
    await page.getByRole('button', { name: 'Go to position' }).click()
    await expect(wolverine).toBeFocused()
    await expect(search).toHaveValue('Ultimate Wolverine')
    await expectSummaryInViewport()

    // Independent of pagination: page forward in the full list, then prove
    // the summary is still in the viewport before any summary click.
    await search.fill('')
    await page.getByRole('button', { name: 'Next 30' }).first().click()
    await expect(page.getByText('Page 2 of 5')).toBeVisible()
    await expectSummaryInViewport()

    await search.fill('Black Panther')
    await expectSummaryInViewport()
    await summary.getByRole('button', { name: 'Resume to current position' }).click()
    await expect(wolverine).toBeFocused()
    await expect(search).toHaveValue('')
    await expectNoHorizontalOverflow(page)
    expect(readerRequests).toHaveLength(1)
    expect(mutations).toEqual([])
  })
}
