/**
 * Issue #5962 browser acceptance for persistent Roll tag constraints.
 *
 * Deterministic, owner-isolated HTTP fixtures drive the real Roll page at
 * desktop and phone widths. No account is seeded and no live reading state is
 * read or written: the only visible tags are the ones the synthetic owner may
 * see, and the recorded PATCH body proves which constraint the UI saved.
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import { installFixtures, openRollPage } from './rollStageFixtures'

const VIEWPORTS = [
  { name: 'desktop', width: 1440, height: 900 },
  { name: 'phone', width: 390, height: 844 },
] as const

type Tag = {
  id: number
  name: string
  normalized_name: string
  scope: string
  owner_user_id: number | null
  color: string
  created_at: string
  updated_at: string
}

type Filters = {
  include_mode: 'any' | 'all'
  include_tags: Tag[]
  exclude_tags: Tag[]
  active: boolean
}

type Patch = {
  include_mode: string
  include_tag_ids: number[]
  exclude_tag_ids: number[]
}

function tag(id: number, name: string): Tag {
  return {
    id,
    name,
    normalized_name: name.toLowerCase(),
    scope: 'global',
    owner_user_id: 7,
    color: '#9CDBE9',
    created_at: '2026-12-05T00:00:00Z',
    updated_at: '2026-12-05T00:00:00Z',
  }
}

const KEEP = tag(404, 'Keep')
const DROP = tag(909, 'Drop')
const NEUTRAL: Filters = {
  include_mode: 'any',
  include_tags: [],
  exclude_tags: [],
  active: false,
}
const ACTIVE: Filters = {
  include_mode: 'all',
  include_tags: [KEEP],
  exclude_tags: [DROP],
  active: true,
}

/**
 * Owned tag catalog plus a mutable filter response. Every API request not
 * owned by this behavior falls through to the shared Roll stage fixture.
 */
async function installOwnerFixtures(
  page: Page,
  patches: Patch[],
  initial: Filters,
): Promise<void> {
  let current = initial
  await page.route('**/api/**', async (route) => {
    const path = new URL(route.request().url()).pathname
    const method = route.request().method()
    if (path.endsWith('/v2/roll/tagFilters')) {
      if (method === 'GET') return route.fulfill({ json: current })
      if (method === 'PATCH') {
        // SAFETY: the fixture reads only the plain replacement body declared by
        // the /v2/roll/tagFilters contract.
        const body = route.request().postDataJSON() as Patch
        patches.push(body)
        current = {
          include_mode: body.include_mode === 'all' ? 'all' : 'any',
          include_tags: body.include_tag_ids.includes(KEEP.id) ? [KEEP] : [],
          exclude_tags: body.exclude_tag_ids.includes(DROP.id) ? [DROP] : [],
          active: body.include_tag_ids.length > 0 || body.exclude_tag_ids.length > 0,
        }
        return route.fulfill({ json: current })
      }
    }
    if (path.includes('/tags')) {
      return route.fulfill({ json: { tags: [KEEP, DROP], direct_tags: [], effective_tags: [] } })
    }
    return route.fallback()
  })
}

for (const viewport of VIEWPORTS) {
  test(`active include/exclude chips stay visible and clear is explicit (${viewport.name})`, async ({ page }) => {
    const patches: Patch[] = []
    await installOwnerFixtures(page, patches, ACTIVE)
    await openRollPage(page, viewport, { value: 6 }, { rollableCount: 3 })

    const bar = page.getByTestId('roll-tag-filters')
    await expect(bar).toBeVisible()
    await expect(bar.getByTestId('roll-tag-filter-chip-include-404')).toContainText('Keep')
    await expect(bar.getByTestId('roll-tag-filter-chip-exclude-909')).toContainText('Drop')
    await expect(bar.getByText('Include all')).toBeVisible()

    await bar.getByTestId('roll-tag-filters-clear').click()
    await expect.poll(() => patches.length).toBe(1)
    expect(patches[0]).toEqual({
      include_mode: 'any',
      include_tag_ids: [],
      exclude_tag_ids: [],
    })
    await expect(bar.getByRole('button', { name: 'Filter by tag' })).toBeVisible()
  })

  test(`ANY/ALL and exclusion are saved from the owned tag catalog (${viewport.name})`, async ({ page }) => {
    const patches: Patch[] = []
    await installOwnerFixtures(page, patches, NEUTRAL)
    await openRollPage(page, viewport, { value: 6 }, { rollableCount: 3 })

    await page.getByRole('button', { name: 'Filter by tag' }).click()
    const editor = page.getByTestId('roll-tag-filters-editor')
    await expect(editor).toBeVisible()
    await editor.locator('li').filter({ hasText: 'Keep' }).getByRole('button', { name: 'Include' }).click()
    await editor.getByRole('radio', { name: 'All tags' }).check()
    await editor.locator('li').filter({ hasText: 'Drop' }).getByRole('button', { name: 'Exclude' }).click()
    await editor.getByRole('button', { name: 'Apply filters' }).click()

    await expect.poll(() => patches.length).toBe(1)
    expect(patches[0]).toEqual({
      include_mode: 'all',
      include_tag_ids: [KEEP.id],
      exclude_tag_ids: [DROP.id],
    })
  })

  test(`a filter-only empty pool is truthful and remains clearable (${viewport.name})`, async ({ page }) => {
    const patches: Patch[] = []
    await installOwnerFixtures(page, patches, ACTIVE)
    await installFixtures(page, { value: 6 }, {
      rollableCount: 0,
      eligibleCount: 0,
      poolReason: 'all_filtered',
    })
    await page.setViewportSize(viewport)
    await page.goto('/', { waitUntil: 'domcontentloaded' })

    const empty = page.getByTestId('roll-pool-all-filtered')
    await expect(empty).toBeVisible()
    await expect(empty).toContainText('No series match your Roll filters')
    // A filtered pool never silently falls back to the die or a hidden face.
    await expect(page.getByRole('heading', { name: 'Roll', level: 1 })).toBeVisible()
    await expect(page.getByTestId('roll-stage')).toHaveCount(0)

    await empty.getByRole('button', { name: 'Clear filters' }).click()
    await expect.poll(() => patches.length).toBe(1)
    expect(patches[0]).toEqual({
      include_mode: 'any',
      include_tag_ids: [],
      exclude_tag_ids: [],
    })
  })
}
