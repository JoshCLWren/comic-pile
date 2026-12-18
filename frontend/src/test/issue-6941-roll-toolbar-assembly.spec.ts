/**
 * Issue #6941 — Roll toolbar 5/5: assemble the compact responsive toolbar and
 * reclaim the dice canvas.
 *
 * The delivered die-size selector (#6937), Filters control (#6938), overflow
 * menu (#6939) and status line (#6940) assemble into one idle toolbar with
 * the status immediately below it. These cases measure actual DOM bounds in
 * the neutral idle state: header top to dice-stage top must stay within
 * 110 CSS px at the reported 1760x850 desktop viewport and within 120 px on
 * phones and intermediate tablet widths, with no horizontal overflow and the
 * die still the primary visible action. Opening Filters overlays the stage
 * instead of pushing it down.
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import { installFixtures, openRollPage } from './rollStageFixtures'

const VIEWPORTS = [
  { name: 'desktop-1760x850', width: 1760, height: 850, budget: 110 },
  { name: 'phone-360x800', width: 360, height: 800, budget: 120 },
  { name: 'phone-390x844', width: 390, height: 844, budget: 120 },
  { name: 'tablet-768x1024', width: 768, height: 1024, budget: 120 },
  { name: 'tablet-1024x768', width: 1024, height: 768, budget: 120 },
] as const

async function settledToolbar(page: Page) {
  const die = page.getByTestId('main-die-3d')
  await expect(die).toBeVisible()
  await expect(die).toHaveAttribute('aria-busy', 'false')
  // The Filters control mounts after its async read settles; measure only the
  // settled layout, never the transient one.
  await expect(page.getByTestId('roll-tag-filters')).toHaveCount(1)
  await expect(page.getByTestId('roll-tag-filters')).toBeVisible()
  await expect(page.getByTestId('roll-status-line')).toBeVisible()
  await expect(page.getByTestId('roll-die-size-trigger')).toBeVisible()
  await expect(page.getByTestId('roll-header-overflow')).toBeVisible()
}

async function measureChrome(page: Page) {
  const header = await page.getByTestId('roll-header').boundingBox()
  const status = await page.getByTestId('roll-status-line').boundingBox()
  const stage = await page.getByTestId('roll-stage').boundingBox()
  expect(header, 'roll header must be measurable').not.toBeNull()
  expect(status, 'roll status line must be measurable').not.toBeNull()
  expect(stage, 'roll stage must be measurable').not.toBeNull()
  return { header: header!, status: status!, stage: stage! }
}

for (const viewport of VIEWPORTS) {
  test(`idle toolbar chrome stays within ${viewport.budget}px at ${viewport.name} (#6941)`, async ({ page }, testInfo) => {
    await openRollPage(page, viewport, { value: 6 })
    await settledToolbar(page)

    const { header, status, stage } = await measureChrome(page)
    const chrome = stage.y - header.y
    const statusGap = status.y - (header.y + header.height)
    // Measured bounds are the evidence for this slice; keep them in the log.
    console.log(`[6941] ${viewport.name}: header->stage=${chrome.toFixed(1)}px statusGap=${statusGap.toFixed(1)}px`)
    expect(chrome, `idle controls+status at ${viewport.name}`).toBeLessThanOrEqual(viewport.budget)
    expect(statusGap, 'status sits immediately below the toolbar').toBeGreaterThanOrEqual(0)
    expect(statusGap).toBeLessThanOrEqual(8)

    // One toolbar row in the neutral state: die, Filters and overflow share
    // the header band, left to right.
    const dieTrigger = await page.getByTestId('roll-die-size-trigger').boundingBox()
    const filters = await page.getByTestId('roll-tag-filters').boundingBox()
    const overflow = await page.getByTestId('roll-header-overflow').boundingBox()
    expect(dieTrigger).not.toBeNull()
    expect(filters).not.toBeNull()
    expect(overflow).not.toBeNull()
    expect(filters!.x).toBeGreaterThan(dieTrigger!.x)
    expect(overflow!.x).toBeGreaterThan(filters!.x)
    for (const box of [dieTrigger!, filters!, overflow!]) {
      expect(Math.abs(box.y - header.y)).toBeLessThanOrEqual(header.height)
      expect(box.x + box.width, 'toolbar control stays inside the viewport').toBeLessThanOrEqual(viewport.width)
    }

    // No horizontal scroll at any width.
    const overflowX = await page.evaluate(() => ({
      scrollWidth: document.documentElement.scrollWidth,
      clientWidth: document.documentElement.clientWidth,
    }))
    expect(overflowX.scrollWidth, 'no horizontal overflow').toBeLessThanOrEqual(overflowX.clientWidth)

    // The die remains the primary visible action inside the viewport.
    const dieBox = await page.getByTestId('main-die-3d').boundingBox()
    expect(dieBox, 'die must be measurable').not.toBeNull()
    expect(dieBox!.y).toBeGreaterThanOrEqual(0)
    expect(dieBox!.y + dieBox!.height).toBeLessThanOrEqual(viewport.height)

    await testInfo.attach(`roll-toolbar-6941-${viewport.name}`, {
      body: await page.screenshot(),
      contentType: 'image/png',
    })
  })
}

test('desktop heading sits left of the toolbar controls (#6941)', async ({ page }) => {
  await openRollPage(page, { width: 1760, height: 850 }, { value: 6 })
  await settledToolbar(page)

  const heading = page.getByRole('heading', { name: 'Roll' })
  await expect(heading).toBeVisible()
  const headingBox = await heading.boundingBox()
  const dieTrigger = await page.getByTestId('roll-die-size-trigger').boundingBox()
  expect(headingBox).not.toBeNull()
  expect(dieTrigger).not.toBeNull()
  expect(headingBox!.x + headingBox!.width).toBeLessThan(dieTrigger!.x)
})

test('opening Filters overlays the stage instead of reserving vertical space (#6941)', async ({ page }) => {
  await openRollPage(page, { width: 1760, height: 850 }, { value: 6 })
  await settledToolbar(page)

  const before = await measureChrome(page)
  await page.getByRole('button', { name: 'Filters' }).click()
  await expect(page.getByTestId('roll-filters-panel')).toBeVisible()

  const after = await measureChrome(page)
  expect(after.stage.y, 'stage must not move when the sheet opens').toBeCloseTo(before.stage.y, 0)
  expect(after.header.y).toBeCloseTo(before.header.y, 0)

  await page.keyboard.press('Escape')
  await expect(page.getByTestId('roll-filters-panel')).toBeHidden()
})

test('an active filter chip keeps the desktop toolbar on one compact row (#6941)', async ({ page }) => {
  const selectedDie = { value: 20 }
  await installFixtures(page, selectedDie)
  // A saved physical-format filter: the chip renders beside the trigger while
  // the toolbar must stay inside the desktop budget without overflowing.
  const writes: unknown[] = []
  let saved = {
    active: true,
    include_mode: 'any',
    include_tags: [{ id: 99, name: 'physical', normalized_name: 'physical' }],
    exclude_tags: [],
  }
  await page.context().route('**/api/v2/roll/tagFilters', async (route) => {
    if (route.request().method() === 'PUT') {
      writes.push(route.request().postDataJSON())
      saved = { ...saved, active: false, include_tags: [] }
    }
    await route.fulfill({ json: saved })
  })
  await page.context().route('**/api/v2/tags**', async (route) => {
    await route.fulfill({
      json: {
        tags: [{ id: 99, name: 'physical', normalized_name: 'physical', color: null, scope: 'private', owner_user_id: 1, created_at: '2026-12-01T00:00:00Z' }],
        direct_tags: [],
        effective_tags: [],
      },
    })
  })
  await page.setViewportSize({ width: 1760, height: 850 })
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  await settledToolbar(page)

  const chips = page.getByRole('list', { name: 'Active Roll filters' })
  await expect(chips).toBeVisible()
  const { header, stage } = await measureChrome(page)
  const chrome = stage.y - header.y
  expect(chrome, 'active-filter desktop chrome').toBeLessThanOrEqual(110)
  const overflowX = await page.evaluate(() => ({
    scrollWidth: document.documentElement.scrollWidth,
    clientWidth: document.documentElement.clientWidth,
  }))
  expect(overflowX.scrollWidth).toBeLessThanOrEqual(overflowX.clientWidth)

  // Activate the shortcut using the browser's real keyboard path. Retain
  // focus before its only chip unmounts; do not open the Filters dialog.
  const remove = chips.getByRole('button', { name: /^Remove .* filter$/ })
  await remove.focus()
  await expect(remove).toBeFocused()
  await page.keyboard.press('Enter')
  await expect(chips).toHaveCount(0)
  await expect(page.getByRole('button', { name: 'Filters', exact: true })).toBeFocused()
  await expect(page.getByTestId('roll-filters-panel')).toBeHidden()
  expect(writes).toEqual([{ include_tag_ids: [], exclude_tag_ids: [], include_mode: 'any' }])
  const after = await measureChrome(page)
  expect(after.stage.y - after.header.y).toBeLessThanOrEqual(110)
  await expect(page.getByTestId('main-die-3d')).toBeEnabled()
})

for (const viewport of VIEWPORTS) {
  test(`multiple filters keep the toolbar compact at ${viewport.name} (#6941)`, async ({ page }) => {
    await installFixtures(page, { value: 20 })
    const tags = ['Physical comics', 'Unreleased comics', 'Marvel Cosmic reading list', 'X-Men and New Mutants', 'Long-running publishing series']
      .map((name, index) => ({ id: 99 + index, name, normalized_name: name.toLowerCase() }))
    const initial = { active: true, include_mode: 'any', include_tags: tags.slice(0, 3), exclude_tags: tags.slice(3) }
    let filters = initial
    const writes: unknown[] = []
    await page.context().route('**/api/v2/roll/tagFilters', async (route) => {
      if (route.request().method() === 'PUT') {
        const payload: { include_tag_ids: number[]; exclude_tag_ids: number[]; include_mode: string } = route.request().postDataJSON()
        writes.push(payload)
        filters = {
          ...initial,
          include_mode: payload.include_mode,
          include_tags: tags.filter((tag) => payload.include_tag_ids.includes(tag.id)),
          exclude_tags: tags.filter((tag) => payload.exclude_tag_ids.includes(tag.id)),
        }
      }
      await route.fulfill({ json: filters })
    })
    await page.context().route('**/api/v2/tags**', (route) => route.fulfill({
      json: {
        tags: tags.map((tag) => ({ ...tag, color: null, scope: 'private', owner_user_id: 1, created_at: '2026-12-01T00:00:00Z' })),
        direct_tags: [],
        effective_tags: [],
      },
    }))
    await page.setViewportSize({ width: viewport.width, height: viewport.height })
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await settledToolbar(page)

    const trigger = page.getByRole('button', { name: 'Filters, 5 active' })
    await expect(trigger).toBeVisible()
    await expect(page.getByRole('list', { name: 'Active Roll filters' })).toBeHidden()
    const before = await measureChrome(page)
    console.log(`[6941] ${viewport.name}, five filters: header->stage=${before.stage.y - before.header.y}px`)
    expect(before.stage.y - before.header.y).toBeLessThanOrEqual(viewport.budget)
    const controls = await Promise.all([
      page.getByTestId('roll-die-size-trigger').boundingBox(),
      trigger.boundingBox(),
      page.getByTestId('roll-header-overflow').boundingBox(),
    ])
    const centers = controls.map((box) => box!.y + box!.height / 2)
    expect(Math.max(...centers) - Math.min(...centers)).toBeLessThanOrEqual(2)
    const overflow = await page.evaluate(() => ({
      scrollWidth: document.documentElement.scrollWidth,
      clientWidth: document.documentElement.clientWidth,
    }))
    expect(overflow.scrollWidth).toBeLessThanOrEqual(overflow.clientWidth)
    const die = await page.getByTestId('main-die-3d').boundingBox()
    expect(die!.y + die!.height).toBeLessThanOrEqual(viewport.height)

    await trigger.press('Enter')
    const panel = page.getByTestId('roll-filters-panel')
    await expect(panel).toBeVisible()
    expect((await measureChrome(page)).stage.y).toBeCloseTo(before.stage.y, 0)
    await panel.getByRole('button', { name: 'Remove X-Men and New Mutants filter' }).click()
    await expect(panel.getByRole('button', { name: 'Remove X-Men and New Mutants filter' })).toHaveCount(0)
    expect(writes).toEqual([{ include_tag_ids: [99, 100, 101], exclude_tag_ids: [103], include_mode: 'any' }])
    await page.keyboard.press('Escape')
    const updatedTrigger = page.getByRole('button', { name: 'Filters, 4 active' })
    await expect(updatedTrigger).toBeFocused()
    expect((await measureChrome(page)).stage.y).toBeCloseTo(before.stage.y, 0)
  })
}
