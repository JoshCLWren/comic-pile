/**
 * Issue #6735 browser acceptance for skipped entries in the Reading List
 * reader.
 *
 * Deterministic HTTP fixtures keep this browser-only: the reader omits
 * list-locally skipped entries from the sequence, counts and transit map,
 * shows the skipped-hidden note (or the all-skipped panel), and labels
 * transit ranges with the saved total. No account is seeded and no write
 * endpoint is exercised.
 */
import { expect, test, type Page } from '@playwright/test'
import type { ReadingListReader as ReaderView } from '../services/api-custom-cbl'
import type { IssueCard } from '../services/issueCardsApi'

type Entry = ReaderView['entries'][number]
type Availability = 'read' | 'available'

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
    availability,
    ...overrides,
  }
}

const PANTHER_THREAD = 3186

/** 12 saved positions; Panther #1–#3 at positions 4, 7, 10 are skipped. */
function mixedReader(): ReaderView {
  const entries: Entry[] = [
    entry(101, 1, 'Series Alpha', '1', 401, 'read'),
    entry(102, 2, 'Series Alpha', '2', 401, 'available'),
    entry(103, 3, 'Series Beta', '1', 402, 'available'),
    entry(504, 4, 'Ultimate Black Panther', '1', PANTHER_THREAD, 'read', { skipped: true }),
    entry(105, 5, 'Series Beta', '2', 402, 'available'),
    entry(106, 6, 'Series Gamma', '1', 403, 'available'),
    entry(507, 7, 'Ultimate Black Panther', '2', PANTHER_THREAD, 'available', { skipped: true }),
    entry(108, 8, 'Series Gamma', '2', 403, 'available'),
    entry(109, 9, 'Series Alpha', '3', 401, 'available'),
    entry(510, 10, 'Ultimate Black Panther', '3', PANTHER_THREAD, 'available', { skipped: true }),
    entry(111, 11, 'Series Beta', '3', 402, 'available'),
    entry(112, 12, 'Series Gamma', '3', 403, 'available'),
  ]
  return { list_id: 9, name: 'Ultimate Universe', mode: 'loose', entries }
}

/** Every saved entry is skipped: the reader shows the all-skipped panel. */
function allSkippedReader(): ReaderView {
  const entries: Entry[] = [
    entry(601, 1, 'Ultimate Black Panther', '1', PANTHER_THREAD, 'read', { skipped: true }),
    entry(602, 2, 'Ultimate Black Panther', '2', PANTHER_THREAD, 'available', { skipped: true }),
    entry(603, 3, 'Ultimate Black Panther', '3', PANTHER_THREAD, 'available', { skipped: true }),
  ]
  return { list_id: 10, name: 'Fully Skipped List', mode: 'loose', entries }
}

function cardFor(row: Entry): IssueCard {
  return {
    issue_id: row.issue_id,
    thread_id: row.thread_id,
    thread_title: row.series_name,
    issue_number: row.issue_number,
    status: row.status,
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
    description: 'Skipped-visibility fixture',
    issue_count: reader.entries.length,
    list_version: 1,
    source_revision_sha: null,
    source_content_hash: null,
    selections: null,
    overlap_decisions: null,
  }
}

async function mockApis(page: Page) {
  await page.addInitScript(() => localStorage.setItem('auth_token', 'issue-6735-fixture-token'))
  const readers = { 9: mixedReader(), 10: allSkippedReader() }
  const allEntries = [...readers[9].entries, ...readers[10].entries]
  await page.route('**/api/**', async (route) => {
    const request = route.request()
    const url = new URL(request.url())
    const path = url.pathname
    const json = (body: unknown, status = 200) =>
      route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) })

    if (path.endsWith('/auth/me')) {
      return json({ id: 1, username: 'skipped-qa', email: 'qa@example.invalid', is_admin: false })
    }
    if (path.endsWith('/auth/csrf')) return json({ csrf_token: 'fixture-csrf' })
    if (path.endsWith('/auth/refresh')) {
      return json({ access_token: 'issue-6735-fixture-token', refresh_token: 'fixture-refresh' })
    }
    if (request.method() === 'POST' && path.endsWith('/issues/cards')) {
      // SAFETY: this fixture only posts the /issues/cards batch body built above, which always carries issue_ids.
      const body = request.postDataJSON() as { issue_ids: number[] }
      const byId = new Map(allEntries.map((row) => [row.issue_id, row]))
      return json({
        items: body.issue_ids.flatMap((issueId) => {
          const row = byId.get(issueId)
          return row ? [cardFor(row)] : []
        }),
      })
    }
    const readerMatch = path.match(/\/reading-lists\/(\d+)\/reader$/)
    if (readerMatch) {
      const listId = Number(readerMatch[1])
      // SAFETY: this route only responds for the two synthetic lists registered above; others return 404.
      const reader = readers[listId as 9 | 10] as ReaderView | undefined
      return reader ? json(reader) : json({ detail: 'Unknown list' }, 404)
    }
    const detailMatch = path.match(/\/reading-lists\/(\d+)$/)
    if (detailMatch && request.method() === 'GET') {
      const listId = Number(detailMatch[1])
      // SAFETY: this route only responds for the two synthetic lists registered above; others return 404.
      const reader = readers[listId as 9 | 10] as ReaderView | undefined
      return reader ? json(detail(reader)) : json({ detail: 'Unknown list' }, 404)
    }
    if (path.endsWith('/reading-lists')) {
      return json([
        { id: 9, name: 'Ultimate Universe', description: 'Skipped-visibility fixture', mode: 'loose', issue_count: 12, updated_at: '2026-12-12T00:00:00Z' },
        { id: 10, name: 'Fully Skipped List', description: 'Skipped-visibility fixture', mode: 'loose', issue_count: 3, updated_at: '2026-12-12T00:00:00Z' },
      ])
    }
    // The list editor mounts the New releases section, which reads both.
    if (path.endsWith('/releases/sources/candidates')) return json({ candidates: [] })
    if (path.endsWith('/releases/sources')) return json([])
    if (path.endsWith('/sharedDefinition')) {
      // Exact-ID lookup (#6943): these owned lists have no shared definition.
      return json({ definition: null })
    }
    if (path.endsWith('/globalCblDefinitions')) {
      // Minimal catalog page: the shared-definition lookup resolves by
      // participation ID (#6943), so no definitions are needed here.
      return json({ definitions: [], next_page_token: null })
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

async function openReader(page: Page, listId: 9 | 10) {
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

test('desktop 1440 hides skipped entries with the note and labels transit ranges with the saved total', async ({ browser }) => {
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 } })
  const page = await context.newPage()
  const mutations = trackMutations(page)
  await mockApis(page)
  await openReader(page, 9)

  const rows = page.getByTestId('reading-list-reader-entry')
  await expect(rows).toHaveCount(9)
  const rowText = await rows.evaluateAll((nodes) => nodes.map((node) => node.textContent ?? ''))
  expect(rowText.some((text) => text.includes('Ultimate Black Panther'))).toBe(false)
  await expect(page.getByRole('link', { name: /Ultimate Black Panther/ })).toHaveCount(0)

  const note = page.getByTestId('reading-list-skipped-note')
  await expect(note).toBeVisible()
  await expect(note).toContainText('3 skipped entries are hidden')
  await expect(note.getByRole('link', { name: 'Manage skipped issues' })).toHaveAttribute('href', '/reading-lists/9')

  // Progress counts active entries only: 1 of the 9 visible entries is read.
  await expect(page.getByTestId('reading-list-night-shift-hero')).toContainText('1 / 9 read')

  const map = page.getByTestId('reading-list-transit-map')
  const range = page.getByTestId('reading-list-transit-range')
  await expect(map).toBeVisible()
  await expect(page.getByRole('button', { name: 'Show nearby map' })).not.toBeVisible()
  await expect(map.getByText('Loose order · 9 included issues')).toBeVisible()
  // Saved positions run to 12; the denominator is the saved total, never 9.
  await expect(range).toHaveText('Positions 1–8 of 12')
  await expect(map.getByTestId('reading-list-transit-stop')).toHaveCount(6)

  await page.getByRole('button', { name: 'Show Series Gamma issue 3, position 12, in the bounded transit map' }).click()
  await expect(range).toHaveText('Positions 5–12 of 12')
  await expect(page.getByTestId('reading-list-transit-selected')).toContainText('Position 12 · Series Gamma #3')
  await expect(rows).toHaveCount(9)

  await expectNoHorizontalOverflow(page)
  expect(mutations).toEqual([])
  await context.close()
})

test('narrow 390 and 320 hide skipped entries behind the map toggle with saved-total ranges', async ({ browser }) => {
  const context = await browser.newContext()
  const page = await context.newPage()
  const mutations = trackMutations(page)
  await mockApis(page)

  for (const viewport of [
    { width: 390, height: 844 },
    { width: 320, height: 700 },
  ]) {
    await page.setViewportSize(viewport)
    await openReader(page, 9)

    await expect(page.getByTestId('reading-list-reader-entry')).toHaveCount(9)
    await expect(page.getByTestId('reading-list-skipped-note')).toBeVisible()
    await expect(page.getByTestId('reading-list-skipped-note')).toContainText('3 skipped entries are hidden')
    await expect(page.getByRole('link', { name: /Ultimate Black Panther/ })).toHaveCount(0)

    const map = page.getByTestId('reading-list-transit-map')
    await expect(map).not.toBeVisible()
    await expectNoHorizontalOverflow(page)

    const toggle = page.getByRole('button', { name: 'Show nearby map' })
    await expect(toggle).toBeVisible()
    await toggle.click()
    await expect(map).toBeVisible()
    await expect(page.getByTestId('reading-list-transit-range')).toHaveText('Positions 1–8 of 12')

    await page.getByRole('button', { name: 'Show Series Gamma issue 3, position 12, in the bounded transit map' }).click()
    await expect(page.getByTestId('reading-list-transit-range')).toHaveText('Positions 5–12 of 12')
    await expect(page.getByTestId('reading-list-transit-selected')).toContainText('Position 12 · Series Gamma #3')
    await expect(page.getByTestId('reading-list-reader-entry')).toHaveCount(9)
    await expectNoHorizontalOverflow(page)
  }

  expect(mutations).toEqual([])
  await context.close()
})

test('desktop and narrow show the all-skipped panel with no rows and no transit map', async ({ browser }) => {
  for (const viewport of [
    { width: 1440, height: 900 },
    { width: 390, height: 844 },
  ]) {
    const context = await browser.newContext({ viewport })
    const page = await context.newPage()
    const mutations = trackMutations(page)
    await mockApis(page)
    await openReader(page, 10)

    const panel = page.getByTestId('reading-list-all-skipped')
    await expect(panel).toBeVisible()
    await expect(panel).toContainText('Every entry in this list is skipped.')
    await expect(panel.getByRole('link', { name: 'Manage skipped issues in the list editor' })).toHaveAttribute('href', '/reading-lists/10')
    await expect(page.getByTestId('reading-list-reader-entry')).toHaveCount(0)
    await expect(page.getByTestId('reading-list-transit-map')).toHaveCount(0)
    await expect(page.getByTestId('reading-list-skipped-note')).toHaveCount(0)
    await expect(page.getByTestId('reading-list-night-shift-hero')).toContainText('All 3 saved entries are skipped')
    await expectNoHorizontalOverflow(page)
    expect(mutations).toEqual([])
    await context.close()
  }
})
