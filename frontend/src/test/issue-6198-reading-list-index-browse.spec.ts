/**
 * Issue #6198 browser acceptance for the toolbar Reading Lists destination.
 *
 * The canonical index previously rendered only the first six saved lists and
 * had no way to reach the remainder. This spec uses a deterministic API
 * fixture at the HTTP boundary to prove that search, paging and toolbar
 * navigation expose every owned list, including in-progress strict and loose
 * CBLs beyond the bounded first reader page.
 *
 * No data is seeded into a shared account and no command is committed.
 */
import { mkdir } from 'node:fs/promises'
import { join } from 'node:path'
import { expect, test, type Page } from '@playwright/test'

const OUTPUT = join(process.cwd(), '..', 'docs', 'evidence', 'issue-6198', 'screenshots')
const COVER_FIXTURES = join(process.cwd(), 'src', 'test', 'fixtures', 'issue-6034')
const REAL_COVER_FIXTURES = {
  '/a/uploads/scale_small/1/15776/1454250-wong.jpg': 'wong.jpg',
  '/a/uploads/scale_medium/7/72524/5331596-5980831526-RCO00.jpg': 'rco.jpg',
  '/a/uploads/scale_medium/6/66303/4623036-gaz.jpg': 'gaz.jpg',
  '/a/uploads/scale_medium/1/15696/469519-snappercarr2.jpg': 'snappercarr.jpg',
} as const satisfies Record<string, string>

function isCoverPath(pathname: string): pathname is keyof typeof REAL_COVER_FIXTURES {
  return Object.hasOwn(REAL_COVER_FIXTURES, pathname)
}

const VIEWPORTS = [
  { name: 'desktop-1440', width: 1440, height: 900 },
  { name: 'mobile-390', width: 390, height: 844 },
] as const

/**
 * Thirteen owned lists with the in-progress strict and loose CBLs deliberately
 * beyond the six-reader first page. Ids are canonical and unique so opening a
 * card proves the exact list, not a plan or source-catalog substitute.
 */
const OVERFLOW_LISTS = [
  { id: 301, name: 'Absolute Batman', mode: 'loose' },
  { id: 302, name: 'Action Comics Rebirth', mode: 'strict' },
  { id: 303, name: 'Unattached Manual List', mode: 'loose' },
  { id: 304, name: 'Empty List', mode: 'strict' },
  { id: 305, name: 'Adopted CBL Alpha', mode: 'strict' },
  { id: 306, name: 'Adopted CBL Beta', mode: 'loose' },
  { id: 307, name: 'Gotham Noir', mode: 'strict' },
  { id: 308, name: 'Hellboy Omnibus', mode: 'loose' },
  { id: 309, name: 'Completed Saga', mode: 'loose' },
  { id: 310, name: 'Archive List 10', mode: 'loose' },
  { id: 311, name: 'Archive List 11', mode: 'loose' },
  { id: 312, name: 'Archive List 12', mode: 'loose' },
  { id: 313, name: 'Archive List 13', mode: 'loose' },
] as const satisfies readonly { id: number; name: string; mode: 'strict' | 'loose' }[]

const CBL_BROWSE = {
  scope: 'folder',
  folder: '',
  query: null,
  breadcrumbs: [{ name: 'All lists', path: '' }],
  folders: [],
  items: [],
  page: 1,
  page_size: 24,
  total: 0,
  catalog_total: 0,
  total_pages: 1,
  has_next: false,
  has_previous: false,
}

const CARDS = [
  {
    issue_id: 10, thread_id: 101, thread_title: 'Gotham Central', issue_number: '1',
    status: 'read', rating: 4, mapping_state: 'confirmed', has_confirmed_identity: true,
    cover_image_url: 'https://comicvine.gamespot.com/a/uploads/scale_small/1/15776/1454250-wong.jpg',
  },
  {
    issue_id: 20, thread_id: 102, thread_title: "Batman: No Man's Land", issue_number: '1',
    status: 'unread', rating: null, mapping_state: 'confirmed', has_confirmed_identity: true,
    cover_image_url: 'https://comicvine.gamespot.com/a/uploads/scale_medium/7/72524/5331596-5980831526-RCO00.jpg',
  },
  {
    issue_id: 30, thread_id: 103, thread_title: 'Fantastic Four', issue_number: '1',
    status: 'read', rating: null, mapping_state: 'confirmed', has_confirmed_identity: true,
    cover_image_url: 'https://comicvine.gamespot.com/a/uploads/scale_medium/6/66303/4623036-gaz.jpg',
  },
  {
    issue_id: 40, thread_id: 104, thread_title: 'Hellboy: Seed of Destruction', issue_number: '1',
    status: 'read', rating: null, mapping_state: 'confirmed', has_confirmed_identity: true,
    cover_image_url: 'https://comicvine.gamespot.com/a/uploads/scale_medium/1/15696/469519-snappercarr2.jpg',
  },
  {
    issue_id: 50, thread_id: 105, thread_title: 'B.P.R.D.: Hollow Earth', issue_number: '1',
    status: 'unread', rating: null, mapping_state: 'confirmed', has_confirmed_identity: true,
    cover_image_url: 'https://comicvine.gamespot.com/a/uploads/scale_small/1/15776/1454250-wong.jpg',
  },
]

function entry(
  position: number,
  issueId: number,
  threadId: number,
  series: string,
  status: 'read' | 'unread',
  availability: 'read' | 'available' | 'blocked',
) {
  const baseEntry = {
    id: position, position, issue_id: issueId, thread_id: threadId, series_name: series,
    issue_number: '1', status, gate: 'none', skipped: false, is_checkpoint: false,
    availability, checkpoint_target_issue_ids: [],
  }
  if (availability !== 'blocked') return baseEntry
  return {
    ...baseEntry,
    explanation: {
      is_blocked: true,
      blocking_reasons: ['Strict order in this list: waiting on Gotham Central #1'],
      blocking_dependencies: [],
    },
  }
}

function reader(listId: number, mode: 'strict' | 'loose') {
  const list = OVERFLOW_LISTS.find((candidate) => candidate.id === listId)
  if (!list) throw new Error(`unexpected Reading List ${listId}`)
  if (listId === 307) {
    return {
      list_id: listId,
      name: list.name,
      mode: 'strict',
      entries: [
        entry(1, 10, 101, 'Gotham Central', 'read', 'read'),
        entry(2, 20, 102, "Batman: No Man's Land", 'unread', 'blocked'),
      ],
    }
  }
  if (listId === 308) {
    return {
      list_id: listId,
      name: list.name,
      mode: 'loose',
      entries: [
        entry(1, 40, 104, 'Hellboy: Seed of Destruction', 'read', 'read'),
        entry(2, 50, 105, 'B.P.R.D.: Hollow Earth', 'unread', 'available'),
      ],
    }
  }
  if (listId === 309) {
    return {
      list_id: listId,
      name: list.name,
      mode: 'loose',
      entries: [entry(1, 30, 103, 'Fantastic Four', 'read', 'read')],
    }
  }
  return { list_id: listId, name: list.name, mode, entries: [] }
}

function summary(listId: number) {
  const list = OVERFLOW_LISTS.find((candidate) => candidate.id === listId)
  if (!list) throw new Error(`unexpected Reading List ${listId}`)
  const view = reader(listId, list.mode)
  const active = view.entries.filter((entry) => !entry.skipped)
  return {
    issue_count: view.entries.length,
    active_issue_count: active.length,
    read_issue_count: active.filter((entry) => entry.status === 'read').length,
    cover_issue_ids: view.entries.slice(0, 5).map((entry) => entry.issue_id),
  }
}

function detail(listId: number) {
  const list = OVERFLOW_LISTS.find((candidate) => candidate.id === listId)
  if (!list) throw new Error(`unexpected Reading List ${listId}`)
  const view = reader(listId, list.mode)
  return {
    ...view,
    id: listId,
    user_id: 1,
    created_at: '2026-12-03T00:00:00Z',
    updated_at: '2026-12-03T00:00:00Z',
    description: null,
    issue_count: view.entries.length,
    list_version: 1,
    source_revision_sha: null,
    source_content_hash: null,
    selections: null,
    overlap_decisions: null,
  }
}

async function mockReadingLists(page: Page) {
  await page.addInitScript(() => localStorage.setItem('auth_token', 'issue-6198-fixture-token'))
  await page.route('**/comicvine.gamespot.com/a/uploads/**', async (route) => {
    const pathname = new URL(route.request().url()).pathname
    if (!isCoverPath(pathname)) return route.abort()
    return route.fulfill({
      path: join(COVER_FIXTURES, REAL_COVER_FIXTURES[pathname]),
      contentType: 'image/jpeg',
      headers: { 'Access-Control-Allow-Origin': '*' },
    })
  })
  await page.route('**/api/**', async (route) => {
    const request = route.request()
    const path = new URL(request.url()).pathname
    const json = (body: unknown, status = 200) =>
      route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) })

    if (path.endsWith('/auth/me')) {
      return json({ id: 1, username: 'issue-6198-qa', email: 'qa@example.invalid', is_admin: false })
    }
    if (path.endsWith('/auth/csrf')) return json({ csrf_token: 'fixture-csrf' })
    if (path.endsWith('/auth/refresh')) {
      return json({ access_token: 'issue-6198-fixture-token', refresh_token: 'fixture-refresh' })
    }
    if (request.method() === 'POST' && path.endsWith('/issues/cards')) return json({ items: CARDS })
    if (path.endsWith('/cblSources')) return json(CBL_BROWSE)
    const readerMatch = path.match(/\/reading-lists\/(\d+)\/reader$/)
    if (readerMatch) {
      const listId = Number(readerMatch[1])
      const list = OVERFLOW_LISTS.find((candidate) => candidate.id === listId)
      return json(reader(listId, list?.mode ?? 'loose'))
    }
    const detailMatch = path.match(/\/reading-lists\/(\d+)$/)
    if (detailMatch && request.method() === 'GET') {
      return json(detail(Number(detailMatch[1])))
    }
    if (path.endsWith('/reading-lists')) {
      return json(OVERFLOW_LISTS.map((list) => ({
        ...list,
        description: null,
        ...summary(list.id),
        updated_at: '2026-12-03T00:00:00Z',
      })))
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
    if (path.includes('/tags/effective/')) return json({ issues: [] })
    if (path.includes('/queue')) return json([])
    return json({})
  })
}

async function shot(page: Page, name: string) {
  await mkdir(OUTPUT, { recursive: true })
  await page.screenshot({ path: join(OUTPUT, `${name}.png`), fullPage: true })
}

test('toolbar Reading Lists reaches saved CBLs beyond the first six with truthful search and progress', async ({ browser }) => {
  for (const viewport of VIEWPORTS) {
    const context = await browser.newContext({ viewport })
    const page = await context.newPage()
    page.on('pageerror', (error) => console.log('PAGEERROR', error.stack))
    page.on('console', (message) => {
      if (message.type() === 'error') console.log('CONSOLE', message.text())
    })
    await mockReadingLists(page)
    const readerRequests: string[] = []
    const cardRequests: number[][] = []
    let listRequests = 0
    page.on('request', (request) => {
      const path = new URL(request.url()).pathname
      if (/\/reading-lists\/\d+\/reader$/.test(path)) readerRequests.push(path)
      if (path.endsWith('/issues/cards') && request.method() === 'POST') {
        const body = request.postDataJSON() as { issue_ids?: number[] } | null
        cardRequests.push(body?.issue_ids ?? [])
      }
      if (
        path.endsWith('/reading-lists') &&
        request.method() === 'GET' &&
        request.resourceType() !== 'document'
      ) {
        listRequests += 1
      }
    })

    // Enter through the real toolbar destination, not a deep link.
    await page.goto('/cbl-sources', { waitUntil: 'domcontentloaded' })
    await page.getByRole('link', { name: 'Reading Lists page' }).click()
    await expect(page).toHaveURL(/\/reading-lists$/)

    const gallery = page.getByTestId('reading-list-index-gallery')
    const cards = gallery.locator('#reading-list-results > li')
    await expect(gallery.getByText('13 saved lists')).toBeVisible()
    await expect(cards).toHaveCount(6)
    await expect(gallery.getByRole('link', { name: /Gotham Noir/ })).toHaveCount(0)

    // Search spans the whole owned collection, not only the rendered page.
    await gallery.getByLabel('Search saved Reading Lists by name').fill('gotham')
    await expect(gallery.getByText('1 of 13 lists match')).toBeVisible()
    await expect(cards).toHaveCount(1)
    await gallery.getByRole('button', { name: 'Clear search' }).click()
    await expect(gallery.getByText('13 saved lists')).toBeVisible()
    await expect(cards).toHaveCount(6)
    const cardRequestsBeforePaging = cardRequests.length

    await gallery.getByRole('button', { name: 'Next' }).click()
    await expect(gallery.getByText('Showing 7–12 of 13')).toBeVisible()
    const gotham = gallery.getByRole('link', { name: /Gotham Noir/ })
    const hellboy = gallery.getByRole('link', { name: /Hellboy Omnibus/ })
    await expect(gotham.getByText('1 / 2 read')).toBeVisible()
    await expect(gotham.getByRole('progressbar')).toHaveAttribute('aria-valuenow', '1')
    await expect(gotham.getByRole('progressbar')).toHaveAttribute('aria-valuemax', '2')
    await expect(hellboy.getByText('1 / 2 read')).toBeVisible()
    await shot(page, `index-overflow-page-two-${viewport.name}`)

    // The final page is reachable, and Previous returns to the same page-two cards.
    await gallery.getByRole('button', { name: 'Next' }).click()
    await expect(gallery.getByText('Showing 13–13 of 13')).toBeVisible()
    await expect(cards).toHaveCount(1)
    await expect(gallery.getByRole('link', { name: /Archive List 13/ })).toBeVisible()
    await expect(gallery.getByRole('button', { name: 'Next' })).toBeDisabled()
    await gallery.getByRole('button', { name: 'Previous' }).click()
    await expect(gallery.getByText('Showing 7–12 of 13')).toBeVisible()

    // #6721 network contract: the index never opens a full reader, uses the
    // existing one-shot list summary, and sends at most one bounded card batch.
    expect(readerRequests).toHaveLength(0)
    expect(listRequests).toBe(1)
    // Page two added at most one bounded batch beyond the search result's batch.
    expect(cardRequests.length - cardRequestsBeforePaging).toBe(1)
    for (const issueIds of cardRequests) {
      expect(issueIds.length).toBeLessThanOrEqual(30)
      expect(new Set(issueIds).size).toBe(issueIds.length)
    }
    expect(cardRequests.at(-1)).toEqual([10, 20, 30, 40, 50])

    // Open the exact strict CBL id and read its canonical reader contents.
    await gotham.click()
    await expect(page).toHaveURL(/\/reading-lists\/307$/)
    await page.getByRole('button', { name: 'Read this list' }).click()
    await expect.poll(() => readerRequests.length).toBe(1)
    expect(readerRequests[0]).toMatch(/\/reading-lists\/307\/reader$/)
    const hero = page.getByTestId('reading-list-night-shift-hero')
    await expect(hero).toBeVisible()
    await expect(hero.getByRole('progressbar')).toHaveAttribute('aria-valuenow', '1')
    await expect(hero.getByRole('progressbar')).toHaveAttribute('aria-valuemax', '2')
    await expect(page.getByRole('link', { name: /Review Batman: No Man's Land #1/ })).toBeVisible()

    // Return through the canonical list index and open the loose CBL by name.
    await page.getByRole('link', { name: 'All Reading Lists' }).click()
    await expect(page).toHaveURL(/\/reading-lists$/)
    await gallery.getByLabel('Search saved Reading Lists by name').fill('hellboy')
    await gallery.getByRole('link', { name: /Hellboy Omnibus/ }).click()
    await expect(page).toHaveURL(/\/reading-lists\/308$/)
    await page.getByRole('button', { name: 'Read this list' }).click()
    await expect(page.getByText('Eligible now (1)')).toBeVisible()
    await expect(page.getByTestId('reading-list-night-shift-hero').getByRole('progressbar'))
      .toHaveAttribute('aria-valuenow', '1')
    await expect(page.getByRole('link', { name: /Read B\.P\.R\.D\.: Hollow Earth #1/ })).toBeVisible()
    await shot(page, `detail-overflow-loose-${viewport.name}`)

    // Unattached, manual, empty and completed lists stay discoverable by name.
    await page.getByRole('link', { name: 'All Reading Lists' }).click()
    await expect(page).toHaveURL(/\/reading-lists$/)
    await gallery.getByLabel('Search saved Reading Lists by name').fill('adopted')
    await expect(gallery.getByText('2 of 13 lists match')).toBeVisible()
    await expect(cards).toHaveCount(2)
    await expect(gallery.getByRole('link', { name: /Adopted CBL Alpha/ })).toBeVisible()
    await expect(gallery.getByRole('link', { name: /Adopted CBL Beta/ })).toBeVisible()
    await gallery.getByLabel('Search saved Reading Lists by name').fill('empty')
    await expect(gallery.getByText('1 of 13 lists match')).toBeVisible()
    await expect(gallery.getByRole('link', { name: /Empty List/ })).toBeVisible()
    await gallery.getByLabel('Search saved Reading Lists by name').fill('completed')
    await expect(gallery.getByRole('link', { name: /Completed Saga/ })).toBeVisible()
    await gallery.getByRole('button', { name: 'Clear search' }).click()
    await expect(gallery.getByText('13 saved lists')).toBeVisible()
    await expect(cards).toHaveCount(6)

    await context.close()
  }
})
