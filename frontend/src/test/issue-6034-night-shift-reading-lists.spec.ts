/**
 * Issue #6034 browser evidence for the canonical Reading Lists presentation,
 * extended by #6198 so the toolbar destination can reach every saved list,
 * not only the bounded first page of reader projections.
 *
 * Uses deterministic API fixtures at the HTTP boundary and real provider cover
 * URL strings from the issue-card read model. No data is seeded into a shared
 * account and no command is committed.
 */
import { mkdir } from 'node:fs/promises'
import { join } from 'node:path'
import { expect, test, type Page } from '@playwright/test'

const OUTPUT = join(process.cwd(), '..', 'docs', 'evidence', 'issue-6034', 'screenshots')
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
  { name: 'tablet-1024', width: 1024, height: 768 },
  { name: 'mobile-390', width: 390, height: 844 },
  { name: 'narrow-320', width: 320, height: 700 },
] as const

type Scenario = 'populated' | 'empty' | 'overflow'

const CBL_SOURCE = {
  id: 77,
  name: 'Justice League International.cbl',
  source_path: 'dc/justice-league-international.cbl',
  source_repository: 'comicpile/cbl-fixtures',
  declared_issue_count: 3,
  content_hash: '6034-content-hash',
  revision_sha: '6034-revision-sha',
}

const CBL_BROWSE = {
  scope: 'folder',
  folder: '',
  query: null,
  breadcrumbs: [{ name: 'All lists', path: '' }],
  folders: [],
  items: [CBL_SOURCE],
  page: 1,
  page_size: 24,
  total: 1,
  catalog_total: 1,
  total_pages: 1,
  has_next: false,
  has_previous: false,
}

const CBL_DETAIL = {
  ...CBL_SOURCE,
  source_ref: CBL_SOURCE.revision_sha,
  entries_total: 2,
  entries_offset: 0,
  entries_limit: 24,
  entries: [
    {
      position: 1, series_name: 'Justice League International', issue_number: '1',
      volume_year: 1987, publication_year: 1987,
      comicvine_issue_id: '4000-10', comicvine_volume_id: '4050-101',
    },
    {
      position: 2, series_name: 'Justice League Europe', issue_number: '1',
      volume_year: 1989, publication_year: 1989,
      comicvine_issue_id: '4000-20', comicvine_volume_id: '4050-102',
    },
  ],
}

function cblPreview() {
  const entry = (
    position: number,
    issueId: number | null,
    series: string,
  ) => ({
    cbl_position: position,
    cbl_entry_id: position,
    series_name: series,
    issue_number: '1',
    series_group_id: `4050-${position}`,
    volume_year: 1987,
    publication_year: 1987,
    adoption_class: issueId === null ? 'ambiguous_unresolved' : 'existing',
    adoption_decision: issueId === null ? 'unresolved' : 'included_existing',
    adopted: issueId !== null,
    comicvine_issue_id: issueId === null ? null : `4000-${issueId}`,
    comicvine_series_id: `4050-${position}`,
    series_provider: issueId === null ? null : 'comicvine',
    series_external_id: `4050-${position}`,
    resolved_issue_id: issueId,
    canonical_issue_id: issueId,
    read_status: issueId === 10 ? 'read' : 'unread',
    read_at: null,
    resolution_status: issueId === null ? 'unresolved' : 'resolved',
    is_duplicate_identity: false,
  })
  const entries = [
    entry(1, 10, 'Justice League International'),
    entry(2, 20, 'Justice League Europe'),
    entry(3, null, 'Unresolved source row'),
  ]
  return {
    source: {
      source_list_id: CBL_SOURCE.id,
      source_repository: CBL_SOURCE.source_repository,
      source_path: CBL_SOURCE.source_path,
      content_hash: CBL_SOURCE.content_hash,
      revision_sha: CBL_SOURCE.revision_sha,
    },
    total_positions: entries.length,
    entries,
    summary: {
      reused_existing_count: 2,
      missing_would_create_count: 0,
      excluded_count: 0,
      unresolved_count: 1,
      awaiting_opt_in_count: 0,
      final_adopted_count: 2,
      final_adopted_order: [10, 20],
      reused_existing_positions: [1, 2],
      missing_would_create_positions: [],
      excluded_positions: [],
      unresolved_positions: [3],
      awaiting_opt_in_positions: [],
    },
  }
}

const CBL_GRAPH = {
  source_list_id: CBL_SOURCE.id,
  content_hash: CBL_SOURCE.content_hash,
  revision_sha: CBL_SOURCE.revision_sha,
  series: [],
  overlaps: [],
  issues: [],
  rollable_issue_ids: [10, 20],
  waiting_issue_ids: [],
  cycle_errors: [],
}

/**
 * #6198: thirteen owned lists with the in-progress strict and loose lists
 * deliberately beyond the six-reader first page. Ids are canonical and unique
 * so the browser can prove the exact list opened instead of a plan substitute.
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

function overflowMode(listId: number, fallback: 'strict' | 'loose'): 'strict' | 'loose' {
  return OVERFLOW_LISTS.find((list) => list.id === listId)?.mode ?? fallback
}

const CARDS = [
  {
    issue_id: 10, thread_id: 101, thread_title: 'Justice League International', issue_number: '1',
    status: 'read', rating: 4, mapping_state: 'confirmed', has_confirmed_identity: true,
    cover_image_url: 'https://comicvine.gamespot.com/a/uploads/scale_small/1/15776/1454250-wong.jpg',
  },
  {
    issue_id: 20, thread_id: 102, thread_title: 'Justice League Europe', issue_number: '1',
    status: 'unread', rating: null, mapping_state: 'confirmed', has_confirmed_identity: true,
    cover_image_url: 'https://comicvine.gamespot.com/a/uploads/scale_medium/7/72524/5331596-5980831526-RCO00.jpg',
  },
  {
    issue_id: 30, thread_id: 103, thread_title: 'Fantastic Four', issue_number: '1',
    status: 'unread', rating: null, mapping_state: 'confirmed', has_confirmed_identity: true,
    cover_image_url: 'https://comicvine.gamespot.com/a/uploads/scale_medium/6/66303/4623036-gaz.jpg',
  },
  {
    issue_id: 40, thread_id: 104, thread_title: 'Hellboy', issue_number: '1',
    status: 'unread', rating: null, mapping_state: 'confirmed', has_confirmed_identity: true,
    cover_image_url: 'https://comicvine.gamespot.com/a/uploads/scale_medium/1/15696/469519-snappercarr2.jpg',
  },
  {
    issue_id: 50, thread_id: 105, thread_title: 'Starman', issue_number: '55',
    status: 'unread', rating: null, mapping_state: 'confirmed', has_confirmed_identity: true,
    cover_image_url: 'https://comicvine.gamespot.com/a/uploads/scale_small/1/15776/1454250-wong.jpg',
  },
]

function detail(listId: number, mode: 'strict' | 'loose') {
  const view = reader(listId, mode)
  return {
    ...view,
    id: listId,
    user_id: 1,
    created_at: '2026-11-29T00:00:00Z',
    updated_at: '2026-11-29T00:00:00Z',
    description: mode === 'strict' ? 'Strict Justice League sequence' : 'Early Fantastic Four issues',
    issue_count: view.entries.length,
    list_version: 1,
    source_revision_sha: null,
    source_content_hash: null,
    selections: null,
    overlap_decisions: null,
  }
}

function reader(listId: number, mode: 'strict' | 'loose') {
  const overflow = OVERFLOW_LISTS.find((list) => list.id === listId)
  if (overflow) {
    if (listId === 307) {
      return {
        list_id: listId,
        name: overflow.name,
        mode: 'strict',
        entries: [
          {
            id: 1, position: 1, issue_id: 10, thread_id: 101, series_name: 'Gotham Central',
            issue_number: '1', status: 'read', gate: 'none', skipped: false, is_checkpoint: false,
            availability: 'read', checkpoint_target_issue_ids: [],
          },
          {
            id: 2, position: 2, issue_id: 20, thread_id: 102, series_name: "Batman: No Man's Land",
            issue_number: '1', status: 'unread', gate: 'none', skipped: false, is_checkpoint: false,
            availability: 'blocked', checkpoint_target_issue_ids: [],
            explanation: {
              is_blocked: true,
              blocking_reasons: ['Strict order in this list: waiting on Gotham Central #1'],
              blocking_dependencies: [],
            },
          },
        ],
      }
    }
    if (listId === 308) {
      return {
        list_id: listId,
        name: overflow.name,
        mode: 'loose',
        entries: [
          {
            id: 1, position: 1, issue_id: 40, thread_id: 104, series_name: 'Hellboy: Seed of Destruction',
            issue_number: '1', status: 'read', gate: 'none', skipped: false, is_checkpoint: false,
            availability: 'read', checkpoint_target_issue_ids: [],
          },
          {
            id: 2, position: 2, issue_id: 50, thread_id: 105, series_name: 'B.P.R.D.: Hollow Earth',
            issue_number: '1', status: 'unread', gate: 'none', skipped: false, is_checkpoint: false,
            availability: 'available', checkpoint_target_issue_ids: [],
          },
        ],
      }
    }
    if (listId === 309) {
      return {
        list_id: listId,
        name: overflow.name,
        mode: 'loose',
        entries: [
          {
            id: 1, position: 1, issue_id: 30, thread_id: 103, series_name: 'Fantastic Four',
            issue_number: '1', status: 'read', gate: 'none', skipped: false, is_checkpoint: false,
            availability: 'read', checkpoint_target_issue_ids: [],
          },
        ],
      }
    }
    return { list_id: listId, name: overflow.name, mode: overflow.mode, entries: [] }
  }
  const entries = [
    {
      id: 1, position: 1, issue_id: 10, thread_id: 101, series_name: 'Justice League International',
      issue_number: '1', status: 'read', gate: 'none', skipped: false, is_checkpoint: false,
      availability: 'read', checkpoint_target_issue_ids: [],
    },
    {
      id: 2, position: 2, issue_id: 20, thread_id: 102, series_name: 'Justice League Europe',
      issue_number: '1', status: 'unread', gate: 'none', skipped: false, is_checkpoint: false,
      availability: mode === 'strict' ? 'blocked' : 'available', checkpoint_target_issue_ids: [],
      explanation: {
        is_blocked: mode === 'strict',
        blocking_reasons: mode === 'strict' ? ['Strict order in this list: waiting on issue #1'] : [],
        blocking_dependencies: [],
      },
    },
    {
      id: 3, position: 3, issue_id: 30, thread_id: 103, series_name: 'Fantastic Four',
      issue_number: '1', status: 'unread', gate: 'none', skipped: false, is_checkpoint: false,
      availability: 'available', checkpoint_target_issue_ids: [],
    },
  ]
  return { list_id: listId, name: mode === 'strict' ? 'Justice League International / Europe' : 'Fantastic Four · Early Years', mode, entries }
}

async function mockApis(page: Page, scenario: Scenario) {
  await page.addInitScript(() => localStorage.setItem('auth_token', 'issue-6034-fixture-token'))
  // Deterministic, network-free delivery of real Comic Vine cover bytes. The
  // API fixture still carries the exact provider URL from the issue-card read
  // model; only the transport is local so browser QA never calls Comic Vine.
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
    const url = new URL(request.url())
    const path = url.pathname
    const json = (body: unknown, status = 200) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) })

    if (path.endsWith('/auth/me')) {
      return json({ id: 1, username: 'night-shift-qa', email: 'qa@example.invalid', is_admin: false })
    }
    if (path.endsWith('/auth/csrf')) return json({ csrf_token: 'fixture-csrf' })
    if (path.endsWith('/auth/refresh')) {
      return json({ access_token: 'issue-6034-fixture-token', refresh_token: 'fixture-refresh' })
    }
    if (request.method() === 'POST' && path.endsWith('/issues/cards')) return json({ items: CARDS })
    if (path.endsWith('/cbl-sources/browse')) return json(CBL_BROWSE)
    if (path.endsWith('/adoption-preview')) return json(cblPreview())
    if (path.endsWith('/reading-graph-preview')) return json(CBL_GRAPH)
    const cblDetailMatch = path.match(/\/cbl-sources\/(\d+)$/)
    if (cblDetailMatch) return json(CBL_DETAIL)
    const readerMatch = path.match(/\/reading-lists\/(\d+)\/reader$/)
    if (readerMatch) {
      const listId = Number(readerMatch[1])
      return json(reader(listId, overflowMode(listId, listId === 7 ? 'strict' : 'loose')))
    }
    const detailMatch = path.match(/\/reading-lists\/(\d+)$/)
    if (detailMatch && request.method() === 'GET') {
      const listId = Number(detailMatch[1])
      return json(detail(listId, overflowMode(listId, listId === 7 ? 'strict' : 'loose')))
    }
    if (path.endsWith('/reading-lists')) {
      if (scenario === 'empty') return json([])
      if (scenario === 'overflow') {
        return json(OVERFLOW_LISTS.map((list) => ({
          ...list,
          description: null,
          issue_count: list.id === 307 || list.id === 308 ? 2 : list.id === 309 ? 1 : 0,
          updated_at: '2026-12-03T00:00:00Z',
        })))
      }
      return json([
        { id: 7, name: 'Justice League International / Europe', description: 'Strict Justice League sequence', mode: 'strict', issue_count: 3, updated_at: '2026-11-29T00:00:00Z' },
        { id: 8, name: 'Fantastic Four · Early Years', description: null, mode: 'loose', issue_count: 3, updated_at: '2026-11-29T00:00:00Z' },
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
    if (path.includes('/tags/effective/')) return json({ issues: [] })
    if (path.includes('/queue')) return json([])
    return json({})
  })
}

async function shot(page: Page, name: string) {
  await mkdir(OUTPUT, { recursive: true })
  await page.screenshot({ path: join(OUTPUT, `${name}.png`), fullPage: true })
}

test('populated Reading Lists index keeps real cover strips and semantic Night Shift surfaces', async ({ browser }) => {
  const context = await browser.newContext({ viewport: VIEWPORTS[0] })
  const page = await context.newPage()
  await mockApis(page, 'populated')
  for (const viewport of VIEWPORTS) {
    await page.setViewportSize({ width: viewport.width, height: viewport.height })
    await page.goto('/reading-lists', { waitUntil: 'domcontentloaded' })
    const gallery = page.getByTestId('reading-list-index-gallery')
    await expect(gallery).toBeVisible()
    await expect.poll(() =>
      gallery.locator('img').first().evaluate((img: HTMLImageElement) => img.naturalWidth),
    ).toBeGreaterThan(0)
    await expect(page.getByText('Strict order')).toBeVisible()
    await expect(page.getByText('Loose order')).toBeVisible()
    const sampled = await page.evaluate(() => {
      const styles = getComputedStyle(document.documentElement)
      const hero = document.querySelector('[data-testid="reading-list-index-gallery"] .surface-panel')
      return {
        panelToken: styles.getPropertyValue('--theme-bg-panel').trim(),
        panelRendered: hero ? getComputedStyle(hero).backgroundColor : null,
        continuity: styles.getPropertyValue('--theme-continuity-accent').trim(),
      }
    })
    expect(sampled.panelToken).toBe('#222832')
    expect(sampled.panelRendered).toBe('rgb(34, 40, 50)')
    expect(sampled.continuity).toBe('#c1a7f5')
    await shot(page, `index-populated-${viewport.name}`)
  }
  await context.close()
})

test('strict and loose detail states keep canonical eligibility visible at every viewport', async ({ browser }) => {
  const context = await browser.newContext({ viewport: VIEWPORTS[0] })
  const page = await context.newPage()
  await mockApis(page, 'populated')
  for (const viewport of VIEWPORTS) {
    await page.setViewportSize({ width: viewport.width, height: viewport.height })
    await page.goto('/reading-lists/7', { waitUntil: 'domcontentloaded' })
    await page.getByRole('button', { name: 'Read this list' }).click()
    await expect(page.getByTestId('reading-list-night-shift-hero')).toBeVisible()
    await expect.poll(() =>
      page.getByAltText('Next required cover for Fantastic Four #1')
        .evaluate((img: HTMLImageElement) => img.naturalWidth),
    ).toBeGreaterThan(0)
    await expect(page.getByText('Next required issue')).toBeVisible()
    await expect(page.getByRole('link', { name: 'Read Fantastic Four #1' })).toBeVisible()
    await expect(
      page.getByTestId('reading-list-reader-entry').nth(1)
        .locator('span').filter({ hasText: /^Waiting$/ }),
    ).toBeVisible()
    await shot(page, `detail-strict-${viewport.name}`)

    await page.goto('/reading-lists/8', { waitUntil: 'domcontentloaded' })
    await page.getByRole('button', { name: 'Read this list' }).click()
    await expect(page.getByText('Eligible now (2)')).toBeVisible()
    await expect(page.getByTestId('reading-list-next-required')).toHaveCount(0)
    await shot(page, `detail-loose-${viewport.name}`)
  }
  await context.close()
})

test('empty saved-list state is explicit and has no cover placeholders', async ({ browser }) => {
  const context = await browser.newContext({ viewport: VIEWPORTS[0] })
  const page = await context.newPage()
  await mockApis(page, 'empty')
  await page.goto('/reading-lists', { waitUntil: 'domcontentloaded' })
  await expect(page.getByText(/No saved Reading Lists yet/)).toBeVisible()
  await expect(page.getByTestId('reading-list-cover-strip')).toHaveCount(0)
  await shot(page, 'index-empty-desktop-1440')
  await context.close()
})

test('toolbar Reading Lists reaches saved CBLs beyond the first six with truthful search and progress', async ({ browser }) => {
  for (const viewport of [VIEWPORTS[0], VIEWPORTS[2]]) {
    const context = await browser.newContext({ viewport })
    const page = await context.newPage()
    await mockApis(page, 'overflow')

    // Enter through the real toolbar destination, not a deep link.
    await page.goto('/cbl-sources', { waitUntil: 'domcontentloaded' })
    await page.getByRole('link', { name: 'Reading Lists page' }).click()
    await expect(page).toHaveURL(/\/reading-lists$/)

    const gallery = page.getByTestId('reading-list-index-gallery')
    await expect(gallery.getByText('13 saved lists')).toBeVisible()
    await expect(gallery.locator('#reading-list-results > li')).toHaveCount(6)
    await expect(gallery.getByRole('link', { name: /Gotham Noir/ })).toHaveCount(0)

    // Search spans the whole owned collection, not only the rendered page.
    await gallery.getByLabel('Search saved Reading Lists by name').fill('gotham')
    await expect(gallery.getByText('1 of 13 lists match')).toBeVisible()
    await expect(gallery.locator('#reading-list-results > li')).toHaveCount(1)
    await gallery.getByRole('button', { name: 'Clear search' }).click()
    await expect(gallery.getByText('13 saved lists')).toBeVisible()
    await expect(gallery.locator('#reading-list-results > li')).toHaveCount(6)

    await gallery.getByRole('button', { name: 'Next' }).click()
    await expect(gallery.getByText('Showing 7–12 of 13')).toBeVisible()
    const gotham = gallery.getByRole('link', { name: /Gotham Noir/ })
    const hellboy = gallery.getByRole('link', { name: /Hellboy Omnibus/ })
    await expect(gotham.getByText('1 / 2 read')).toBeVisible()
    await expect(gotham.getByRole('progressbar')).toHaveAttribute('aria-valuenow', '1')
    await expect(gotham.getByRole('progressbar')).toHaveAttribute('aria-valuemax', '2')
    await expect(hellboy.getByText('1 / 2 read')).toBeVisible()
    await shot(page, `index-overflow-page-two-${viewport.name}`)

    // Open the exact strict CBL id and read its canonical reader contents.
    await gotham.click()
    await expect(page).toHaveURL(/\/reading-lists\/307$/)
    await page.getByRole('button', { name: 'Read this list' }).click()
    const hero = page.getByTestId('reading-list-night-shift-hero')
    await expect(hero).toBeVisible()
    await expect(hero.getByRole('progressbar')).toHaveAttribute('aria-valuenow', '1')
    await expect(hero.getByRole('progressbar')).toHaveAttribute('aria-valuemax', '2')
    await expect(page.getByRole('link', { name: /Review Batman: No Man's Land #1/ })).toBeVisible()

    // Return through the canonical list index and open the loose CBL by name.
    await page.getByRole('link', { name: 'All Reading Lists' }).click()
    await expect(page).toHaveURL(/\/reading-lists$/)
    await gallery.getByLabel('Search saved Reading Lists by name').fill('hellboy')
    await expect(gallery.getByRole('link', { name: /Hellboy Omnibus/ })).toBeVisible()
    await gallery.getByRole('link', { name: /Hellboy Omnibus/ }).click()
    await expect(page).toHaveURL(/\/reading-lists\/308$/)
    await page.getByRole('button', { name: 'Read this list' }).click()
    await expect(page.getByText('Eligible now (1)')).toBeVisible()
    await expect(page.getByTestId('reading-list-night-shift-hero').getByRole('progressbar')).toHaveAttribute('aria-valuenow', '1')
    await expect(page.getByRole('link', { name: /Read B\.P\.R\.D\.: Hollow Earth #1/ })).toBeVisible()
    await shot(page, `detail-overflow-loose-${viewport.name}`)

    await context.close()
  }
})

test('CBL adoption preview shows only real matched covers at desktop and mobile widths', async ({ browser }) => {
  const context = await browser.newContext({ viewport: VIEWPORTS[0] })
  const page = await context.newPage()
  await mockApis(page, 'populated')
  for (const viewport of [VIEWPORTS[0], VIEWPORTS[2]]) {
    await page.setViewportSize({ width: viewport.width, height: viewport.height })
    await page.goto('/cbl-sources?list=77', { waitUntil: 'domcontentloaded' })
    const strip = page.getByTestId('cbl-adoption-cover-strip')
    await expect(strip).toBeVisible()
    await expect(strip.getByText('Source covers')).toBeVisible()
    await expect.poll(() =>
      strip.locator('img').first().evaluate((img: HTMLImageElement) => img.naturalWidth),
    ).toBeGreaterThan(0)
    await expect(strip.locator('img')).toHaveCount(2)
    await expect(page.getByText('Unresolved source row')).toBeVisible()
    await shot(page, `cbl-preview-${viewport.name}`)
  }
  await context.close()
})
