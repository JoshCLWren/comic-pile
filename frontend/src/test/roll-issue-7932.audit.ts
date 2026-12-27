// A page that restarts in the middle of a roll shows the landing before the pick opens.
import { expect, test } from './fixtures'
import { FIXTURE_COVER_URL, openRollPage } from './rollStageFixtures'

test('#7932 a reload during the throw still shows the die landing', async ({ page }) => {
  const viewport = page.viewportSize()
  if (!viewport) throw new Error('An audit viewport is required')
  await page.emulateMedia({ reducedMotion: 'no-preference' })
  await openRollPage(page, viewport, { value: 6 }, { coverUrl: FIXTURE_COVER_URL,
    offers: [{ threadId: 1, issueId: 10, title: 'Stage Comic 1', issueNumber: '1', result: 1, dieSize: 6 }] })
  const die = page.locator('#main-die-3d .dice-3d')
  await expect(die).toHaveAttribute('data-motion', 'idle')
  let offers = 0
  page.on('request', request => { if (request.method() === 'POST' && request.url().endsWith('/roll/offer')) offers += 1 })
  await page.getByTestId('main-die-3d').click()
  await expect(die).toHaveAttribute('data-motion', 'spin')

  await page.reload()
  const result = page.getByRole('heading', { name: 'Stage Comic 1 #1' })
  await expect(die).toHaveAttribute('data-motion', 'spin')
  await expect(result).toBeHidden()
  await expect(die).toHaveAttribute('data-settled-issue-id', '10')
  await expect(result).toBeVisible()
  expect(offers, 'the restart draws nothing new').toBe(1)

  // Once seen, a later restart opens the pick at once.
  await page.reload()
  await expect(result).toBeVisible()
  await expect(die).toBeHidden()
})
