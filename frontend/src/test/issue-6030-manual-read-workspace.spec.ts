/**
 * #6030: Roll "Read Now" must enter the same full-page rating workspace as a
 * rolled winner, on desktop and mobile, without a second modal rating form.
 * Assertions compare the rendered structures, not implementation class strings.
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import {
  createThread,
  gotoRollPage,
  rollPoolThreadByTitle,
  waitForRollPageReady,
} from './helpers'

type WorkspaceShape = {
  stageWidth: number
  gridCount: number
  hasDecision: boolean
  hasSlider: boolean
  hasHeaderTitle: boolean
  hasOverflow: boolean
}

async function captureWorkspace(page: Page): Promise<WorkspaceShape> {
  const stage = page.getByTestId('roll-workspace').locator('.roll-rate-stage')
  const box = await stage.boundingBox()
  return {
    stageWidth: box?.width ?? 0,
    gridCount: await page.getByTestId('rating-pillars-grid').count(),
    hasDecision: await page.getByTestId('decision-card').isVisible(),
    hasSlider: await page.locator('#rating-input').isVisible(),
    hasHeaderTitle: await page.getByTestId('comic-header-title').isVisible(),
    hasOverflow: await page.evaluate(() => {
      const root = document.getElementById('root')
      return root ? root.scrollWidth - root.clientWidth > 1 : false
    }),
  }
}

for (const viewport of [
  { name: 'desktop', width: 1760, height: 850 },
  { name: 'mobile', width: 390, height: 844 },
]) {
  test(`${viewport.name}: manual Read Now and a rolled winner share one rating workspace`, async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await page.setViewportSize({ width: viewport.width, height: viewport.height })
    const title = `Workspace ${viewport.name}`
    await createThread(page, {
      title,
      format: 'Comic',
      issues_remaining: 4,
      total_issues: 4,
    })
    await gotoRollPage(page)
    await waitForRollPageReady(page)

    await rollPoolThreadByTitle(page, title).click()
    await page.getByRole('dialog').getByRole('button', { name: 'Read Now' }).click()
    await expect(page.getByTestId('rating-view-top')).toHaveAttribute('data-rating-mode', 'manual-read')
    await expect(page.getByRole('dialog')).toHaveCount(0)
    const manual = await captureWorkspace(page)
    expect(manual.stageWidth).toBeGreaterThan(0)
    expect(manual.gridCount).toBe(1)
    expect(manual.hasDecision && manual.hasSlider && manual.hasHeaderTitle).toBe(true)
    expect(manual.hasOverflow).toBe(false)
    await expect(page.getByRole('button', { name: 'Roll again' })).toHaveCount(0)

    await page.getByTestId('cancel-manual-read').click()
    await expect(page.getByTestId('rating-view-top')).toHaveCount(0)
    expect(await page.getByTestId('manual-read-error').count()).toBe(0)

    await page.locator('#main-die-3d').click()
    await expect(page.locator('#rating-input')).toBeVisible({ timeout: 15000 })
    await expect(page.getByTestId('rating-view-top')).toHaveAttribute('data-rating-mode', 'rolled-offer')
    const rolled = await captureWorkspace(page)
    expect(rolled.stageWidth).toBeGreaterThan(0)
    expect(Math.abs(rolled.stageWidth - manual.stageWidth)).toBeLessThanOrEqual(2)
    expect(rolled.gridCount).toBe(manual.gridCount)
    expect(rolled.hasDecision && rolled.hasSlider && rolled.hasHeaderTitle).toBe(true)
    expect(rolled.hasOverflow).toBe(false)
  })
}

test('manual Read Now saves the exact issue once without a roll offer', async ({
  authenticatedPage,
}) => {
  const page = authenticatedPage
  await page.setViewportSize({ width: 1760, height: 850 })
  const title = 'Manual Save Workspace'
  await createThread(page, {
    title,
    format: 'Comic',
    issues_remaining: 3,
    total_issues: 3,
  })
  await gotoRollPage(page)
  await waitForRollPageReady(page)

  const writes: string[] = []
  page.on('request', (request) => {
    if (request.method() === 'GET') return
    const path = new URL(request.url()).pathname
    if (path.endsWith('/issues/cards')) return
    if (
      path.includes('set-pending') ||
      path.includes('/roll/offers') ||
      (request.method() === 'PATCH' && /\/v2\/issues\/\d+/.test(path))
    ) {
      writes.push(`${request.method()} ${path}`)
    }
  })

  await rollPoolThreadByTitle(page, title).click()
  await page.getByRole('dialog').getByRole('button', { name: 'Read Now' }).click()
  await expect(page.getByTestId('manual-rating-stage')).toBeVisible()
  await expect(page.getByTestId('rating-view-top')).toContainText(title)

  await page.locator('#rating-input').fill('4.5')
  await page.getByRole('button', { name: /mark read/i }).first().click()
  await expect(page.getByTestId('rating-view-top')).toHaveCount(0)
  expect(writes.filter((write) => write.startsWith('PATCH'))).toHaveLength(1)
  expect(writes.filter((write) => !write.startsWith('PATCH'))).toEqual([])
})
