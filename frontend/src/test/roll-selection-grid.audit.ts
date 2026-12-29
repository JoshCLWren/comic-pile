/**
 * Roll selection animation: grid highlight (#8124).
 *
 * Opens the real Roll page, forces a non-die pool so the grid animation is
 * eligible, holds POST /api/v2/roll/offer for 2 s, and confirms the highlight
 * settles on the pre-decided winner at 390px and 1440px. Reduced motion shows
 * the static selected cell with no travel.
 */
import type { Page } from '@playwright/test'
import { expect, test } from './fixtures'
import { openRollPage } from './rollStageFixtures'

const VIEWPORTS = [
  { name: 'phone-390x844', width: 390, height: 844 },
  { name: 'desktop-1440x900', width: 1440, height: 900 },
] as const

const OFFER_DELAY_MS = 2000
const PREF_KEY = 'comic-pile-selection-animation-preference:v1'
const UNLOCK_KEY = 'comic-pile-selection-animation-unlock:v1'

async function forceGridSelection(page: Page): Promise<void> {
  await page.addInitScript(
    ({ prefKey, unlockKey }) => {
      localStorage.setItem(prefKey, 'grid')
      localStorage.setItem(
        unlockKey,
        JSON.stringify({ completedReads: 50, distinctSeriesRead: 7, completedRollCount: 0 }),
      )
    },
    { prefKey: PREF_KEY, unlockKey: UNLOCK_KEY },
  )
}

function installDelayedOffer(page: Page) {
  let arrived!: () => void
  let release!: () => void
  const requested = new Promise<void>((resolve) => { arrived = resolve })
  const released = new Promise<void>((resolve) => { release = resolve })

  return {
    requested,
    release,
    install: async () => {
      await page.route('**/api/v2/roll/offer', async (route) => {
        arrived()
        await released
        return route.fulfill({
          json: {
            thread_id: 5,
            result: 5,
            title: 'Stage Comic 5',
            issues_remaining: 2,
            queue_position: 5,
            die_size: 6,
            offset: 0,
            snoozed_count: 0,
            snoozed_thread_id: null,
            issue_id: 15,
            issue_number: '5',
            next_issue_id: null,
            next_issue_number: null,
            total_issues: 2,
            reading_progress: null,
          },
        })
      })
    },
  }
}

for (const viewport of VIEWPORTS) {
  test(`grid highlight settles on the pre-decided winner at ${viewport.name}`, async ({ page }) => {
    await page.clock.install({ time: new Date('2026-01-01T00:00:00Z') })
    await forceGridSelection(page)
    await openRollPage(page, viewport, { value: 6 }, { eligibleCount: 7, rollableCount: 7 })
    const offer = installDelayedOffer(page)
    await offer.install()

    const die = page.getByTestId('main-die-3d')
    await expect(die).toBeEnabled({ timeout: 15_000 })
    await page.clock.pauseAt(new Date('2026-01-01T00:10:00Z'))

    await die.click()
    await offer.requested

    // Injected roll latency: the offer is held for 2s.
    await page.clock.fastForward(OFFER_DELAY_MS)
    await expect(page.getByTestId('selection-animation-grid')).toHaveCount(0)

    offer.release()

    const grid = page.getByTestId('selection-animation-grid')
    await expect(grid).toBeVisible({ timeout: 10_000 })
    await expect(grid).toHaveAttribute('data-selection-animation', 'grid')

    const winner = grid.locator('[data-thread-id="5"]')
    await expect(winner).toHaveCount(1)

    // Let the grid animation travel and settle (reveal fires at 1500ms).
    await page.clock.runFor(1400)

    await expect.poll(async () => winner.getAttribute('data-selected')).toBe('true')
    await expect.poll(async () => grid.getAttribute('data-settled')).toBe('true')
    await expect(winner).toContainText('Selected')
    await expect(winner).toContainText('Stage Comic 5')

    // No horizontal overflow at this viewport.
    const overflow = await page.evaluate(() => {
      const root = document.documentElement
      return root.scrollWidth - root.clientWidth
    })
    expect(overflow).toBeLessThanOrEqual(1)

    // Cross the reveal boundary and confirm the same pre-decided comic is shown.
    await page.clock.runFor(200)
    await expect(page.getByTestId('comic-header-title').first()).toContainText('Stage Comic 5', { timeout: 10_000 })

    await page.clock.resume()
  })
}

test('grid highlight reduced motion shows static selected winner with no travel', async ({ page }) => {
  await page.clock.install({ time: new Date('2026-01-01T00:00:00Z') })
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await forceGridSelection(page)
  await openRollPage(page, { width: 390, height: 844 }, { value: 6 }, { eligibleCount: 7, rollableCount: 7 })

  let requested = false
  await page.route('**/api/v2/roll/offer', async (route) => {
    requested = true
    return route.fulfill({
      json: {
        thread_id: 5,
        result: 5,
        title: 'Stage Comic 5',
        issues_remaining: 2,
        queue_position: 5,
        die_size: 6,
        offset: 0,
        snoozed_count: 0,
        snoozed_thread_id: null,
        issue_id: 15,
        issue_number: '5',
        next_issue_id: null,
        next_issue_number: null,
        total_issues: 2,
        reading_progress: null,
      },
    })
  })

  const die = page.getByTestId('main-die-3d')
  await expect(die).toBeEnabled({ timeout: 15_000 })
  await page.clock.pauseAt(new Date('2026-01-01T00:10:00Z'))
  await die.click()

  await expect.poll(() => requested).toBe(true)

  // Reduced motion: static grid, no travel. Winner is highlighted immediately.
  const grid = page.getByTestId('selection-animation-grid')
  await expect(grid).toBeVisible({ timeout: 10_000 })
  await expect(grid).toHaveAttribute('data-settled', 'true')
  const winner = grid.locator('[data-thread-id="5"]')
  await expect(winner).toHaveAttribute('data-selected', 'true')
  await expect(winner).toContainText('Selected')

  // No travel before reveal: highlight stays on winner (no intermediate movement).
  await page.clock.runFor(100)
  await expect(winner).toHaveAttribute('data-selected', 'true')
  await expect(grid.locator('[data-thread-id="1"]')).toHaveAttribute('data-selected', 'false')

  // Reveal completes (150ms) and shows the same pre-decided comic.
  await page.clock.runFor(100)
  await expect(page.getByTestId('comic-header-title').first()).toContainText('Stage Comic 5', { timeout: 10_000 })
  await page.clock.resume()
})
