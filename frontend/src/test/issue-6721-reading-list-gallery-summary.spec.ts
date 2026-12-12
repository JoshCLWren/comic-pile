/**
 * Issue #6721 browser network contract for the Reading Lists index.
 *
 * Six visible lists report hundreds of authored entries, overlapping ids,
 * strict/loose modes, skipped/empty/missing-cover states and exact progress.
 * The index must render them from the existing list summary alone: zero full
 * reader GETs, one bounded card batch for the visible cover ids, authored cover
 * order, and the normal reader only after the user opens one list.
 *
 * Deterministic API fixtures at the HTTP boundary keep this run network-free.
 */
import { join } from 'node:path'
import { expect, test, type Page } from '@playwright/test'

const COVER_FIXTURES = join(process.cwd(), 'src', 'test', 'fixtures', 'issue-6034')
const REAL_COVER_FIXTURES = {
  '/a/uploads/scale_small/1/15776/1454250-wong.jpg': 'wong.jpg',
  '/a/uploads/scale_medium/7/72524/5331596-5980831526-RCO00.jpg': 'rco.jpg',
  '/a/uploads/scale_medium/6/66303/4623036-gaz.jpg': 'gaz.jpg',
} as const satisfies Record<string, string>

function isCoverPath(pathname: string): pathname is keyof typeof REAL_COVER_FIXTURES {
  return Object.hasOwn(REAL_COVER_FIXTURES, pathname)
}

const COVERS = {
  11: 'https://comicvine.gamespot.com/a/uploads/scale_small/1/15776/1454250-wong.jpg',
  22: 'https://comicvine.gamespot.com/a/uploads/scale_medium/7/72524/5331596-5980831526-RCO00.jpg',
  33: 'https://comicvine.gamespot.com/a/uploads/scale_medium/6/66303/4623036-gaz.jpg',
} as const satisfies Record<number, string>

const LISTS = [
  {
    id: 701, name: 'Alpha Strict Hundreds', mode: 'strict', issue_count: 240,
    active_issue_count: 200, read_issue_count: 50, cover_issue_ids: [11, 22, 33, 44, 55],
  },
  {
    id: 702, name: 'Beta Loose Overlap', mode: 'loose', issue_count: 180,
    active_issue_count: 150, read_issue_count: 30, cover_issue_ids: [22, 33, 11, 66, 77],
  },
  {
    id: 703, name: 'Gamma All Skipped', mode: 'strict', issue_count: 120,
    active_issue_count: 0, read_issue_count: 0, cover_issue_ids: [11, 22],
  },
  {
    id: 704, name: 'Delta Empty', mode: 'loose', issue_count: 0,
    active_issue_count: 0, read_issue_count: 0, cover_issue_ids: [],
  },
  {
    id: 705, name: 'Epsilon Unmapped Covers', mode: 'loose', issue_count: 300,
    active_issue_count: 250, read_issue_count: 249, cover_issue_ids: [44, 55, 11, 22, 33],
  },
  {
    id: 706, name: 'Zeta Complete', mode: 'strict', issue_count: 90,
    active_issue_count: 90, read_issue_count: 90, cover_issue_ids: [88],
  },
] as const

const CARDS = [11, 22, 33].map((issueId) => ({
  issue_id: issueId,
  thread_id: 100 + issueId,
  thread_title: `Series ${issueId}`,
  issue_number: String(issueId),
  status: issueId === 11 ? 'read' : 'unread',
  rating: null,
  mapping_state: 'confirmed',
  has_confirmed_identity: true,
  cover_image_url: COVERS[issueId as keyof typeof COVERS],
}))

function detail(listId: number) {
  const list = LISTS.find((candidate) => candidate.id === listId)
  if (!list) throw new Error(`unexpected Reading List ${listId}`)
  return {
    id: list.id,
    user_id: 1,
    name: list.name,
    description: null,
    mode: list.mode,
    issue_count: list.issue_count,
    created_at: '2026-12-12T00:00:00Z',
    updated_at: '2026-12-12T00:00:00Z',
    entries: [],
    list_version: 1,
    source_revision_sha: null,
    source_content_hash: null,
    selections: null,
    overlap_decisions: null,
  }
}

function reader(listId: number) {
  const list = LISTS.find((candidate) => candidate.id === listId)
  if (!list) throw new Error(`unexpected Reading List ${listId}`)
  return {
    list_id: list.id,
    name: list.name,
    mode: list.mode,
    entries: [
      {
        id: 1, position: 1, issue_id: 11, thread_id: 111, series_name: 'Series 11',
        issue_number: '11', status: 'read', gate: 'none', skipped: false,
        is_checkpoint: false, availability: 'read', checkpoint_target_issue_ids: [],
      },
      {
        id: 2, position: 2, issue_id: 22, thread_id: 122, series_name: 'Series 22',
        issue_number: '22', status: 'unread', gate: 'none', skipped: false,
        is_checkpoint: false, availability: 'later', checkpoint_target_issue_ids: [],
      },
    ],
  }
}

async function mockApis(page: Page) {
  await page.addInitScript(() => localStorage.setItem('auth_token', 'issue-6721-fixture-token'))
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
      return json({ id: 1, username: 'issue-6721-qa', email: 'qa@example.invalid', is_admin: false })
    }
    if (path.endsWith('/auth/csrf')) return json({ csrf_token: 'fixture-csrf' })
    if (path.endsWith('/auth/refresh')) {
      return json({ access_token: 'issue-6721-fixture-token', refresh_token: 'fixture-refresh' })
    }
    if (request.method() === 'POST' && path.endsWith('/issues/cards')) return json({ items: CARDS })
    if (path.endsWith('/globalCblDefinitions')) {
      return json({ definitions: [], next_page_token: null })
    }
    const readerMatch = path.match(/\/reading-lists\/(\d+)\/reader$/)
    if (readerMatch) return json(reader(Number(readerMatch[1])))
    const detailMatch = path.match(/\/reading-lists\/(\d+)$/)
    if (detailMatch && request.method() === 'GET') return json(detail(Number(detailMatch[1])))
    if (path.endsWith('/reading-lists')) {
      return json(LISTS.map((list) => ({
        ...list,
        description: null,
        updated_at: '2026-12-12T00:00:00Z',
      })))
    }
    return json({})
  })
}

test('index renders six large list summaries with one bounded card batch and no reader fan-out', async ({ browser }) => {
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 } })
  const page = await context.newPage()
  await mockApis(page)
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

  await page.goto('/reading-lists', { waitUntil: 'domcontentloaded' })
  const gallery = page.getByTestId('reading-list-index-gallery')
  await expect(gallery.getByText('6 saved lists')).toBeVisible()

  await expect.poll(() => cardRequests.length).toBe(1)
  expect(listRequests).toBe(1)
  expect(readerRequests).toHaveLength(0)
  expect(cardRequests[0]).toEqual([11, 22, 33, 44, 55, 66, 77, 88])
  expect(new Set(cardRequests[0]).size).toBe(cardRequests[0].length)

  const alpha = gallery.getByRole('link', { name: /Alpha Strict Hundreds/ })
  await expect(alpha.getByText('50 / 200 read')).toBeVisible()
  await expect(alpha.getByRole('progressbar')).toHaveAttribute('aria-valuenow', '50')
  await expect(alpha.getByRole('progressbar')).toHaveAttribute('aria-valuemax', '200')

  const beta = gallery.getByRole('link', { name: /Beta Loose Overlap/ })
  await expect(beta.getByText('30 / 150 read')).toBeVisible()
  await expect(beta.getByText('Loose order')).toBeVisible()

  const gamma = gallery.getByRole('link', { name: /Gamma All Skipped/ })
  await expect(gamma.getByText('No active issues')).toBeVisible()
  await expect(gamma.getByRole('progressbar')).toHaveCount(0)

  const empty = gallery.getByRole('link', { name: /Delta Empty/ })
  await expect(empty.getByText('No issues yet')).toBeVisible()

  const epsilon = gallery.getByRole('link', { name: /Epsilon Unmapped Covers/ })
  await expect(epsilon.getByText('249 / 250 read')).toBeVisible()

  const zeta = gallery.getByRole('link', { name: /Zeta Complete/ })
  await expect(zeta.getByText('90 / 90 read')).toBeVisible()

  // Authored order survives while unmapped/missing cover ids are omitted.
  const alphaCovers = alpha.locator('[data-testid="reading-list-cover-strip"] img')
  await expect(alphaCovers).toHaveCount(3)
  await expect(alphaCovers.nth(0)).toHaveAttribute('alt', 'Cover for Series 11 #11')
  await expect(alphaCovers.nth(1)).toHaveAttribute('alt', 'Cover for Series 22 #22')
  await expect(alphaCovers.nth(2)).toHaveAttribute('alt', 'Cover for Series 33 #33')
  const epsilonCovers = epsilon.locator('[data-testid="reading-list-cover-strip"] img')
  await expect(epsilonCovers).toHaveCount(3)
  await expect(epsilonCovers.nth(0)).toHaveAttribute('alt', 'Cover for Series 11 #11')
  await expect(zeta.locator('[data-testid="reading-list-cover-strip"]')).toHaveCount(0)
  expect(readerRequests).toHaveLength(0)

  // The full reader remains the explicit opened-list path.
  await alpha.click()
  await expect(page).toHaveURL(/\/reading-lists\/701$/)
  await page.getByRole('button', { name: 'Read this list' }).click()
  await expect.poll(() => readerRequests.length).toBe(1)
  expect(readerRequests[0]).toMatch(/\/reading-lists\/701\/reader$/)

  await context.close()
})
