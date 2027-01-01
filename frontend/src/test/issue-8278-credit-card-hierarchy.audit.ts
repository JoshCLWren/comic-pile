/**
 * #8278 rendered proof: the series issue card leads with cover, identity and
 * concise status, keeps long credits/tags behind Details, and stays contained
 * across 320, 375, 390, 430 and desktop widths in collapsed and Details-open
 * states. All endpoints are bounded in-memory fixtures; no owner data is read.
 */
import { expect, test, type Locator, type Page } from '@playwright/test'
import { FIXTURE_COVER_URL, installFixtures } from './rollStageFixtures'

const VIEWPORTS = [
  { name: '320', width: 320, height: 800 },
  { name: '375', width: 375, height: 812 },
  { name: '390', width: 390, height: 844 },
  { name: '430', width: 430, height: 932 },
  { name: 'desktop', width: 1440, height: 900 },
] as const

const longCredits = [
  { name: 'Mark Waid', roles: ['Writer'] },
  { name: 'Frank Miller', roles: ['Penciller'] },
  { name: 'David Mazzucchelli', roles: ['Penciller'] },
  { name: 'Joe Quesada', roles: ['Penciller'] },
  { name: 'Kim DeMulder', roles: ['Inker'] },
  { name: 'Greg Wright', roles: ['Inker'] },
  { name: 'Richard Starkings', roles: ['Letterer'] },
]

const bornAgain = {
  id: 1,
  name: 'Born again',
  normalized_name: 'born again',
  scope: 'private',
  owner_user_id: 1,
  color: '#DC2626',
  created_at: '',
  updated_at: '',
}

const kingpin = {
  ...bornAgain,
  id: 2,
  name: 'Kingpin',
  normalized_name: 'kingpin',
}

const tagsForIssue = {
  target_type: 'Issue',
  target_id: 162,
  direct_tags: [bornAgain],
  effective_tags: [
    {
      tag: bornAgain,
      direct: true,
      sources: [{ target_type: 'Issue', target_id: 162, display_name: '#162' }],
    },
    {
      tag: kingpin,
      direct: false,
      sources: [{ target_type: 'Thread', target_id: 55, display_name: 'Daredevil' }],
    },
  ],
}

const cards = [
  {
    issue_id: 162,
    thread_id: 55,
    thread_title: 'Daredevil',
    issue_number: '162',
    status: 'unread',
    rating: null,
    read_at: null,
    mapping_state: 'confirmed',
    has_confirmed_identity: true,
    comicvine_issue_id: '8278-162',
    cover_image_url: FIXTURE_COVER_URL,
  },
  {
    issue_id: 163,
    thread_id: 55,
    thread_title: 'Daredevil',
    issue_number: '163',
    status: 'read',
    rating: 4.5,
    read_at: '2026-01-01T00:00:00Z',
    mapping_state: 'confirmed',
    has_confirmed_identity: false,
    comicvine_issue_id: null,
    cover_image_url: FIXTURE_COVER_URL,
  },
]

async function installIssueCardFixture(page: Page): Promise<void> {
  await installFixtures(page, { value: 6 })
  await page.route('**/api/**', async (route) => {
    const request = route.request()
    const path = new URL(request.url()).pathname
    if (path === '/api/v2/threads/55' && request.method() === 'GET') {
      return route.fulfill({ json: {
        id: 55,
        title: 'Daredevil',
        status: 'active',
        issues_remaining: 2,
        queue_position: 1,
        total_issues: 2,
        notes: null,
        next_unread_issue_number: '162',
        last_rating: null,
        manual_creator_credits: [],
      } })
    }
    if (path === '/api/v2/threads/55/issues' && request.method() === 'GET') {
      return route.fulfill({ json: {
        issues: [
          { id: 162, thread_id: 55, issue_number: '162', status: 'unread', read_at: null, created_at: '2026-01-01T00:00:00Z' },
          { id: 163, thread_id: 55, issue_number: '163', status: 'read', read_at: '2026-01-01T00:00:00Z', created_at: '2026-01-01T00:00:00Z' },
        ],
        total_count: 2,
        page_size: 100,
        next_page_token: null,
      } })
    }
    if (path === '/api/v2/threads/55/creatorCredits' && request.method() === 'GET') {
      return route.fulfill({ json: {
        thread_id: 55,
        issues: [{ issue_id: 162, creators: longCredits }],
        total_count: 1,
        page_size: 100,
        next_page_token: null,
      } })
    }
    if (path === '/api/v2/threads/55/connections' && request.method() === 'GET') {
      return route.fulfill({ json: { thread_id: 55, connected_threads: [] } })
    }
    if (path === '/api/v2/tags/effective/threads/55/issues' && request.method() === 'GET') {
      return route.fulfill({ json: {
        thread_id: 55,
        issues: [
          tagsForIssue,
          { target_type: 'Issue', target_id: 163, direct_tags: [], effective_tags: [] },
        ],
      } })
    }
    if (path === '/api/v2/tags/effective/threads/55' && request.method() === 'GET') {
      return route.fulfill({ json: { target_type: 'Thread', target_id: 55, direct_tags: [], effective_tags: [] } })
    }
    if (path === '/api/v2/issues/cards' && request.method() === 'POST') {
      return route.fulfill({ json: { items: cards } })
    }
    if (path === '/api/v2/reading-boundaries' && request.method() === 'POST') {
      return route.fulfill({ json: {
        evaluator: 'enabled',
        threads: { 55: {
          thread_id: 55,
          state: 'available',
          summary: 'Daredevil #162 is available next.',
          blockers: [],
          next: { issue: {
            issue_id: 162,
            thread_id: 55,
            thread_title: 'Daredevil',
            issue_number: '162',
            label: 'Daredevil #162',
            volume_label: null,
          } },
        } },
      } })
    }
    return route.fallback()
  })
}

type Box = { x: number; y: number; width: number; height: number }

async function boxOf(locator: Locator, label: string): Promise<Box> {
  const box = await locator.boundingBox()
  if (!box) throw new Error(`${label} has no rendered box`)
  return box
}

function overlaps(a: Box, b: Box): boolean {
  return a.x < b.x + b.width
    && a.x + a.width > b.x
    && a.y < b.y + b.height
    && a.y + a.height > b.y
}

function expectInside(inner: Box, outer: Box, label: string): void {
  expect(inner.x, `${label} left edge`).toBeGreaterThanOrEqual(outer.x - 1)
  expect(inner.x + inner.width, `${label} right edge`).toBeLessThanOrEqual(outer.x + outer.width + 1)
  expect(inner.y, `${label} top edge`).toBeGreaterThanOrEqual(outer.y - 1)
  expect(inner.y + inner.height, `${label} bottom edge`).toBeLessThanOrEqual(outer.y + outer.height + 1)
}

async function escapedDescendants(row: Locator): Promise<string[]> {
  return row.evaluate((element) => {
    const rowRect = element.getBoundingClientRect()
    const escaped: string[] = []
    for (const child of Array.from(element.querySelectorAll('*'))) {
      const rect = child.getBoundingClientRect()
      if (rect.width <= 0 || rect.height <= 0) continue
      if (rect.left < rowRect.left - 1 || rect.right > rowRect.right + 1) {
        escaped.push(`${child.tagName.toLowerCase()} ${child.getAttribute('aria-label') ?? ''}`)
      }
    }
    return escaped
  })
}

async function expectNoPageOverflow(page: Page, label: string): Promise<void> {
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth)
  expect(overflow, `${label}: page must not scroll sideways`).toBeLessThanOrEqual(1)
}

test('issue cards stay contained across phone and desktop widths in collapsed and open states (#8278)', async ({ page }) => {
  await installIssueCardFixture(page)

  for (const viewport of VIEWPORTS) {
    const label = `${viewport.name}px`
    const minControlHeight = viewport.width < 640 ? 44 : 36
    await page.setViewportSize({ width: viewport.width, height: viewport.height })
    await page.goto('/thread/55', { waitUntil: 'domcontentloaded' })
    await page.getByRole('button', { name: 'Expand', exact: true }).click()

    const row = page.getByRole('group', { name: 'Issue #162 in Daredevil' })
    const trigger = row.getByRole('button', { name: 'Reading and ComicVine match actions for Daredevil #162' })
    const toggle = row.getByRole('button', { name: 'Show details for issue #162' })
    await expect(row).toBeVisible()
    await expect(trigger).toContainText('Unread · Read / Rate / Match')
    await expect(toggle).toHaveAttribute('aria-expanded', 'false')
    await expect(row.getByTestId('issue-details-162')).toHaveCount(0)
    await expect(row.getByText('Daredevil #162')).toHaveCount(1)
    await expect(row.getByText('Unread', { exact: true })).toHaveCount(0)

    const rowBox = await boxOf(row, `${label} row`)
    const triggerBox = await boxOf(trigger, `${label} trigger`)
    const toggleBox = await boxOf(toggle, `${label} details toggle`)
    expect(triggerBox.height, `${label} trigger touch target`).toBeGreaterThanOrEqual(44)
    expect(toggleBox.height, `${label} details toggle touch target`).toBeGreaterThanOrEqual(minControlHeight)
    expect(triggerBox.width, `${label} trigger must not be squeezed to a sliver`).toBeGreaterThanOrEqual(96)
    expect(overlaps(triggerBox, toggleBox), `${label} trigger overlaps details toggle`).toBe(false)
    expectInside(triggerBox, rowBox, `${label} trigger`)
    expectInside(toggleBox, rowBox, `${label} details toggle`)
    expect(rowBox.x).toBeGreaterThanOrEqual(-1)
    expect(rowBox.x + rowBox.width).toBeLessThanOrEqual(viewport.width + 1)
    expect(await escapedDescendants(row), `${label} collapsed row overflow`).toEqual([])
    await expectNoPageOverflow(page, `${label} collapsed`)

    const readRow = page.getByRole('group', { name: 'Issue #163 in Daredevil' })
    const readTrigger = readRow.getByRole('button', { name: 'Reading and ComicVine match actions for Daredevil #163' })
    await expect(readTrigger).toContainText('Read · Rated 4.5 · Read / Rate / Match')
    await expect(readRow.getByText('Read', { exact: true })).toHaveCount(0)
    await expect(readRow.getByText('Daredevil #163')).toHaveCount(1)

    await toggle.focus()
    await page.keyboard.press('Enter')
    const hideToggle = row.getByRole('button', { name: 'Hide details for issue #162' })
    await expect(hideToggle).toHaveAttribute('aria-expanded', 'true')
    await expect(hideToggle).toBeFocused()
    const details = row.getByTestId('issue-details-162')
    await expect(details).toBeVisible()
    const detailsId = await details.getAttribute('id')
    if (!detailsId) throw new Error('open details region must expose an id for aria-controls')
    await expect(hideToggle).toHaveAttribute('aria-controls', detailsId)

    const credits = details.getByText(/Mark Waid/)
    await expect(credits).toBeVisible()
    await expect(credits).toContainText('Richard Starkings')
    const creditsBox = await boxOf(credits, `${label} credits`)
    expectInside(creditsBox, rowBox, `${label} credits`)
    expect(creditsBox.width, `${label} credits must not collapse into a narrow column`)
      .toBeGreaterThanOrEqual(rowBox.width * 0.5)

    await expect(details.getByText('Born again')).toBeVisible()
    await expect(details.getByText('Kingpin')).toBeVisible()
    await expect(details.getByText('Inherited')).toBeVisible()
    const sourceToggle = details.getByRole('button', { name: 'Show sources for inherited tag Kingpin' })
    await sourceToggle.focus()
    await page.keyboard.press('Enter')
    const sourceLink = details.getByRole('link', { name: /Series: Daredevil/ })
    await expect(sourceLink).toBeVisible()
    const sourceBox = await boxOf(sourceLink, `${label} inherited source link`)
    expectInside(sourceBox, rowBox, `${label} inherited source link`)

    const editTags = details.getByRole('button', { name: 'Edit tags for issue #162' })
    const findLists = details.getByTestId('cbl-comic-162-open')
    await expect(findLists).toHaveText('Find shared reading lists')
    const editBox = await boxOf(editTags, `${label} edit tags`)
    const findBox = await boxOf(findLists, `${label} find shared reading lists`)
    expect(editBox.height, `${label} edit tags touch target`).toBeGreaterThanOrEqual(minControlHeight)
    expect(findBox.height, `${label} find lists touch target`).toBeGreaterThanOrEqual(minControlHeight)
    expect(findBox.height, `${label} find lists must not wrap into many lines`)
      .toBeLessThanOrEqual(minControlHeight + 8)
    expect(overlaps(editBox, findBox), `${label} secondary actions overlap`).toBe(false)
    expectInside(editBox, rowBox, `${label} edit tags`)
    expectInside(findBox, rowBox, `${label} find lists`)
    expect(await escapedDescendants(row), `${label} open row overflow`).toEqual([])
    await expectNoPageOverflow(page, `${label} open`)

    await hideToggle.focus()
    await page.keyboard.press('Space')
    await expect(details).toHaveCount(0)
    await expect(row.getByRole('button', { name: 'Show details for issue #162' })).toBeFocused()
    await expectNoPageOverflow(page, `${label} closed again`)
  }
})
