import { expect, test } from '@playwright/test'
import { gateRollOffers } from './gatedRollOffers'
import { installFixtures } from './rollStageFixtures'

for (const width of [390, 1440]) {
  test(`#8121: prize-wheel spinner lands on the pre-decided issue at ${width}px`, async ({
    page,
  }) => {
    await page.clock.install()
    await page.setViewportSize({ width, height: width === 390 ? 844 : 900 })

    const selectedDie = { value: 6 }
    // 7 eligible issues is a non-die pool size, so the chooser selects wheel.
    await installFixtures(page, selectedDie, {
      eligibleCount: 7,
      rollableCount: 7,
      offers: [
        {
          threadId: 3,
          issueId: 30,
          title: 'Stage Comic 3',
          issueNumber: '1',
          result: 3,
          dieSize: 6,
          totalIssues: 2,
          issuesRemaining: 2,
          queuePosition: 3,
        },
      ],
    })

    const [offer] = await gateRollOffers(page, 1)

    await page.goto('/')
    const rollButton = page.getByTestId('main-die-3d')
    await expect(rollButton).toBeVisible()
    await rollButton.click()
    await offer.requested

    // Realistic injected latency (2s) so loading/animation states are observable.
    await page.clock.runFor(2000)
    offer.release()
    // Resume so the reveal timer and post-response UI can run.
    await page.clock.resume()

    const wheel = page.getByTestId('selection-wheel')
    await expect(wheel).toBeVisible({ timeout: 10000 })
    await expect(wheel).toHaveAttribute('data-selection-animation', 'wheel')
    await expect(wheel).toHaveAttribute('data-selected-thread-id', '3')

    // The winner segment is the pre-decided thread (not a random/client pick).
    const selectedSegment = wheel.locator(
      '[data-testid="selection-wheel-segment"][data-selected="true"]',
    )
    await expect(selectedSegment).toHaveCount(1)
    await expect(selectedSegment).toHaveAttribute('data-thread-id', '3')

    // The wheel's visible result names the landed issue.
    await expect(page.getByTestId('selection-wheel-status')).toContainText('Stage Comic 3')
    await expect(page.getByTestId('selection-wheel-status')).toContainText('#1')

    // Pointer is present (lands on the selected segment).
    await expect(page.getByTestId('selection-wheel-pointer')).toBeVisible()

    // No horizontal overflow at this viewport.
    const hasOverflow = await page.evaluate(
      () => document.documentElement.scrollWidth > document.documentElement.clientWidth + 1,
    )
    expect(hasOverflow).toBe(false)
  })
}
