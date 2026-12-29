/**
 * #8123 browser audit: the shuffled-deck selection animation reveals the
 * pre-decided winner as a drawn face-up card.
 *
 * The roll result is decided by the server before playback. The deck shuffle is
 * decorative; the drawn card must be the expected issue. Reduced motion shows
 * the result immediately with no shuffle/travel.
 */
import { expect } from '@playwright/test'
import { test } from './fixtures'
import { gateRollOffers } from './gatedRollOffers'
import { openRollPage } from './rollStageFixtures'

const VIEWPORTS = [
  { name: 'phone', width: 390, height: 844 },
  { name: 'desktop', width: 1440, height: 900 },
] as const

const OFFER_DELAY_MS = 2000
const PREF_KEY = 'comic-pile-selection-animation-preference:v1'
const UNLOCK_KEY = 'comic-pile-selection-animation-unlock:v1'

for (const viewport of VIEWPORTS) {
  test(`#8123 shuffled deck reveals the pre-decided winner at ${viewport.width}px`, async ({ page }) => {
    await page.emulateMedia({ reducedMotion: 'no-preference' })
    await page.clock.install()
    await page.addInitScript(
      ({ prefKey, unlockKey }) => {
        localStorage.setItem(prefKey, 'deck')
        localStorage.setItem(
          unlockKey,
          JSON.stringify({ completedReads: 25, distinctSeriesRead: 3, completedRollCount: 0 }),
        )
      },
      { prefKey: PREF_KEY, unlockKey: UNLOCK_KEY },
    )

    await openRollPage(
      page,
      viewport,
      { value: 6 },
      {
        // Non-die pool size (5) so the non-die deck animation is eligible.
        eligibleCount: 5,
        rollableCount: 5,
        offers: [
          {
            threadId: 2,
            issueId: 20,
            title: 'Stage Comic 2',
            issueNumber: '2',
            result: 2,
            dieSize: 6,
            totalIssues: 3,
            issuesRemaining: 3,
            queuePosition: 2,
          },
        ],
      },
    )

    const offers = await gateRollOffers(page)
    const die = page.getByTestId('main-die-3d')
    await expect(die).toBeEnabled({ timeout: 15_000 })

    try {
      await die.click()
      await offers[0].requested
      await page.clock.fastForward(OFFER_DELAY_MS)
    } finally {
      offers[0].release()
    }

    // Wait for the deck animation to mount (response processed, timers scheduled).
    const animation = page.getByTestId('selection-deck-animation')
    await expect(animation).toBeVisible()

    // The component draws the pre-decided winner after a short decorative shuffle.
    await page.clock.fastForward(700)
    await expect(animation).toHaveAttribute('data-winner-thread-id', '2')
    await expect(animation).toHaveAttribute('data-winner-issue-id', '20')

    const drawn = page.getByTestId('selection-deck-drawn-card')
    await expect(drawn).toBeVisible()
    await expect(page.getByTestId('selection-deck-drawn-title')).toHaveText('Stage Comic 2')
    await expect(page.getByTestId('selection-deck-drawn-issue')).toHaveText('#2')

    // The drawn result is the expected issue (no swap/mismatch).
    await expect(animation).toContainText('Selected: Stage Comic 2 #2')
  })

  test(`#8123 shuffled deck reduced motion reveals winner immediately at ${viewport.width}px`, async ({ page }) => {
    await page.emulateMedia({ reducedMotion: 'reduce' })
    await page.clock.install()
    await page.addInitScript(
      ({ prefKey, unlockKey }) => {
        localStorage.setItem(prefKey, 'deck')
        localStorage.setItem(
          unlockKey,
          JSON.stringify({ completedReads: 25, distinctSeriesRead: 3, completedRollCount: 0 }),
        )
      },
      { prefKey: PREF_KEY, unlockKey: UNLOCK_KEY },
    )

    await openRollPage(
      page,
      viewport,
      { value: 6 },
      {
        eligibleCount: 5,
        rollableCount: 5,
        offers: [
          {
            threadId: 2,
            issueId: 20,
            title: 'Stage Comic 2',
            issueNumber: '2',
            result: 2,
            dieSize: 6,
            totalIssues: 3,
            issuesRemaining: 3,
            queuePosition: 2,
          },
        ],
      },
    )

    const offers = await gateRollOffers(page)
    const die = page.getByTestId('main-die-3d')
    await expect(die).toBeEnabled({ timeout: 15_000 })

    try {
      await die.click()
      await offers[0].requested
      await page.clock.fastForward(OFFER_DELAY_MS)
    } finally {
      offers[0].release()
    }

    // Reduced motion: static drawn card, no shuffle/travel. The 150ms settle
    // timer is pending, so the drawn result is visible now.
    const animation = page.getByTestId('selection-deck-animation')
    await expect(animation).toBeVisible()
    await expect(animation).toHaveAttribute('data-drawn', 'true')
    await expect(animation).toHaveAttribute('data-winner-thread-id', '2')
    await expect(animation).toHaveAttribute('data-winner-issue-id', '20')
    await expect(page.getByTestId('selection-deck-drawn-title')).toHaveText('Stage Comic 2')
    await expect(animation).toContainText('Selected: Stage Comic 2 #2')

    // The settle completes and the real rating view shows the same winner.
    await page.clock.fastForward(150)
    await expect(page.getByTestId('rating-view')).toBeVisible({ timeout: 15_000 })
    await expect(page.getByTestId('rating-view')).toContainText('Stage Comic 2')
  })
}
