import { type Page, type Locator, expect } from '@playwright/test';
import { SELECTORS } from './selectors';

/**
 * The queue shows a "Ready to roll?" nudge modal after the first series is
 * created (localStorage-persisted). Its backdrop blocks later interactions,
 * so UI-create flows must dismiss it before touching the queue again.
 */
export async function dismissRollNudgeIfPresent(page: Page): Promise<void> {
  const nudge = page.getByTestId('roll-nudge-modal')
  try {
    await nudge.waitFor({ state: 'visible', timeout: 3000 })
  } catch {
    return
  }
  await nudge.getByRole('button', { name: /maybe later/i }).click()
  await expect(nudge).toBeHidden()
}

/**
 * Roll pool thread locator by title.
 *
 * Scoped to the `Comics in this roll` dialog because the retired inline cover
 * board no longer exposes these buttons (#6045). Callers open the picker with
 * `openRollCandidates` first; scoping keeps duplicate-advisory title
 * collisions out of the locator.
 */
export function rollPoolThreadByTitle(page: Page, title: string): Locator {
  const escaped = title.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
  return page.getByTestId('roll-candidates-dialog').getByRole('button', {
    name: new RegExp(`^Die face \\d+: ${escaped}(,|:|$)`, 'i'),
  })
}

export async function waitForRollPageReady(page: Page): Promise<void> {
  const mainDie = page.locator(SELECTORS.roll.mainDie)
  const rollPool = page.locator('[data-roll-pool]')

  await expect(mainDie.or(rollPool).first()).toBeVisible()
}

export async function gotoRollPage(page: Page): Promise<void> {
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  await waitForRollPageReady(page)
}

export async function submitRatingAndWaitForRateResponse(
  page: Page,
  submitAction: () => Promise<void>,
): Promise<void> {
  const rateResponse = page.waitForResponse(
    (response) => response.url().includes('/api/v2/issues/') && response.request().method() === 'PATCH',
  )

  await submitAction()

  await rateResponse
}
