/**
 * #7808 browser audit: Metron publishing facts and its CC BY-SA 4.0 credit
 * stay visible and contained on the comic's details at 390px and 1440px.
 */
import { expect, test } from './fixtures'
import { openRollPage } from './rollStageFixtures'

const METRON_ISSUE_INTELLIGENCE = {
  comicvine_issue_id: '21508',
  comicvine_url: null,
  series_name: 'Daredevil',
  series_id: 1,
  issue_number: '174',
  name: 'The Glass City',
  description: null,
  image_url: null,
  cover_date: '1981-09-01',
  store_date: null,
  creators: [],
  story_arcs: [],
  metron: {
    metron_issue_id: 9001,
    price: '3.99',
    page_count: 32,
    barcode: '001234567890',
    variants: [9002, 9003],
    reprints: [9100],
  },
}

test('#7808 Metron publishing facts and licence credit are visible on comic details', async ({ authenticatedPage: page }) => {
  const viewport = page.viewportSize()
  if (!viewport) throw new Error('Audit requires a viewport')

  await openRollPage(page, viewport)
  // The Roll stage fixture answers `/comicvine` with null; override the exact
  // offered comic with a stored Metron fact set (no provider call in the audit).
  await page.route('**/api/v2/issues/10/comicvine', route =>
    route.fulfill({ json: METRON_ISSUE_INTELLIGENCE }))

  await page.getByTestId('main-die-3d').click()
  await page.getByRole('button', { name: 'Read it', exact: true }).click()

  const facts = page.getByTestId('metron-publishing-facts')
  await expect(facts).toBeVisible({ timeout: 15_000 })
  await expect(facts).toContainText('$3.99')
  await expect(facts).toContainText('32 pages')
  await expect(facts).toContainText('001234567890')
  await expect(facts).toContainText('#9002')
  await expect(facts).toContainText('#9003')
  await expect(facts).toContainText('#9100')

  const credit = facts.getByTestId('data-source-credit')
  await expect(credit).toContainText('Metron (CC BY-SA 4.0)')
  await expect(credit.getByRole('link', { name: 'Metron (CC BY-SA 4.0)' })).toHaveAttribute(
    'href',
    'https://creativecommons.org/licenses/by-sa/4.0/',
  )

  const box = await facts.boundingBox()
  expect(box).not.toBeNull()
  expect(box!.x).toBeGreaterThanOrEqual(-1)
  expect(box!.x + box!.width).toBeLessThanOrEqual(viewport.width + 1)
  expect(
    await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth),
  ).toBe(true)
})
