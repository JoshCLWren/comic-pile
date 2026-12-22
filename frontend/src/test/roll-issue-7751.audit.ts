import { setTimeout as delayResponse } from 'node:timers/promises'
import { expect } from '@playwright/test'
import { test } from './fixtures'
import { openRollPage } from './rollStageFixtures'

/** One ready affinity payload for the fixture offer's exact issue (10). */
function affinityResponse(estimate: number) {
  return {
    issue_id: 10,
    status: 'ready',
    estimate,
    personal_mean: 4.25,
    model: 'personal_mean',
    single_namespace: null,
    history_rows: 4,
    ignored_rows: 0,
    matching_evidence_issues: 3,
    known_feature_count: 0,
    target_feature_count: 0,
    coverage: 0,
    matched_display_labels: [],
    coefficients: [],
    contributions: [],
    feature_groups: [],
  }
}

/** A promise the test resolves to release a held browser route. */
function deferred() {
  let resolve!: () => void
  const promise = new Promise<void>((done) => { resolve = done })
  return { promise, resolve }
}

const VIEWPORTS = [{ width: 390, height: 844 }, { width: 1440, height: 900 }]

for (const viewport of VIEWPORTS) {
  test(`#7751 starts the rating at the prediction at ${viewport.width}px`, async ({ page }) => {
    await openRollPage(page, viewport)
    await page.route('**/api/v2/roll/offer', async route => {
      if (route.request().method() === 'POST') await delayResponse(2000)
      await route.fallback()
    })
    const requested = deferred()
    const release = deferred()
    await page.route('**/api/v2/issues/10/affinity', async route => {
      requested.resolve()
      await release.promise
      await route.fulfill({ json: affinityResponse(4.36) })
    })

    await page.getByTestId('main-die-3d').click()
    await page.getByRole('button', { name: 'Read it', exact: true }).click()
    const save = page.getByTestId('save-and-continue')
    await expect(save).toBeVisible({ timeout: 20000 })
    await requested.promise

    // A slow prediction never empties the rating: the 3.5 floor stays usable.
    await expect(page.locator('#rating-value')).toHaveText('3.5')
    await expect(save).toBeEnabled()

    release.resolve()
    // 4.36 lands on the half-step rating scale as 4.5.
    await expect(page.locator('#rating-value')).toHaveText('4.5')
    const panel = page.getByTestId('issue-affinity-panel')
    await expect(panel).toBeVisible()
    await expect(panel).toContainText('4.5 / 5')
  })

  test(`#7751 a late prediction never overwrites a reader pick at ${viewport.width}px`, async ({ page }) => {
    await openRollPage(page, viewport)
    await page.route('**/api/v2/roll/offer', async route => {
      if (route.request().method() === 'POST') await delayResponse(2000)
      await route.fallback()
    })
    const requested = deferred()
    const release = deferred()
    await page.route('**/api/v2/issues/10/affinity', async route => {
      requested.resolve()
      await release.promise
      await route.fulfill({ json: affinityResponse(4.36) })
    })
    const writes: unknown[] = []
    page.on('request', req => {
      if (req.method() === 'PATCH' && new URL(req.url()).pathname === '/api/v2/issues/10') {
        writes.push(req.postDataJSON())
      }
    })

    await page.getByTestId('main-die-3d').click()
    await page.getByRole('button', { name: 'Read it', exact: true }).click()
    const save = page.getByTestId('save-and-continue')
    await expect(save).toBeVisible({ timeout: 20000 })
    await requested.promise

    // The reader picks before the slow prediction answers.
    const slider = page.getByRole('slider', { name: /Rating from/ })
    await slider.press('ArrowRight')
    await expect(page.locator('#rating-value')).toHaveText('4.0')

    release.resolve()
    await expect(page.getByTestId('issue-affinity-panel')).toContainText('4.5 / 5')
    // The prediction arrived, but the reader's value wins.
    await expect(page.locator('#rating-value')).toHaveText('4.0')
    expect(writes).toEqual([])
  })

  test(`#7751 a failed prediction keeps the 3.5 floor at ${viewport.width}px`, async ({
    page,
    allowExpectedBrowserFailures,
  }) => {
    allowExpectedBrowserFailures.allow({ category: 'console', message: '422' })
    allowExpectedBrowserFailures.allow({ category: 'console', message: 'affinity' })
    await openRollPage(page, viewport)
    await page.route('**/api/v2/roll/offer', async route => {
      if (route.request().method() === 'POST') await delayResponse(2000)
      await route.fallback()
    })
    // 422 is deterministic, so the query does not retry.
    await page.route('**/api/v2/issues/10/affinity', route => route.fulfill({
      status: 422,
      json: { detail: 'affinity history exceeds supported bounds' },
    }))

    await page.getByTestId('main-die-3d').click()
    await page.getByRole('button', { name: 'Read it', exact: true }).click()
    const save = page.getByTestId('save-and-continue')
    await expect(save).toBeVisible({ timeout: 20000 })
    await expect(page.locator('#rating-value')).toHaveText('3.5')
    await expect(save).toBeEnabled()
    await expect(page.getByTestId('issue-affinity-panel')).toContainText('Unavailable')
  })
}
