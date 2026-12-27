import { expect, test } from './fixtures'
import { installFixtures } from './rollStageFixtures'

test('creator coverage explains missing info and preserves the count caveat', async ({ page }) => {
  await installFixtures(page, { value: 6 })
  await page.route('**/api/v2/creators/*', route => route.fulfill({ json: {
    summary: {
      canonical_creator_key: 'creator:7', display_name: 'Creator Example',
      normalized_roles: ['writer'], average_rating: 4.5, ratings_count: 2,
      read_unrated_count: 1, upcoming_count: 1,
    },
    coverage: {
      rated_issues_total: 3, rated_issues_with_creator_metadata: 2, ratings_complete: false,
      read_unrated_issues_total: 2, read_unrated_issues_with_creator_metadata: 1, read_unrated_complete: false,
      unread_issues_total: 2, unread_issues_with_creator_metadata: 1, upcoming_complete: false,
    },
    role_stats: [], rated_issues: [], read_unrated_issues: [], upcoming_issues: [],
    next_cursor: null, rating_distribution: null, insights: null,
  } }))
  await page.goto('/creators/creator:7')
  await expect(page.getByRole('heading', { name: 'Creator Example' })).toBeVisible()
  const note = page.getByRole('note').filter({ hasText: 'rated results are incomplete' })
  await expect(note).toBeVisible()
  await expect(note).toContainText('Some rated issues are still missing creator info')
  await expect(note).toContainText('upcoming results are incomplete')
  await expect(note).toContainText('results for comics read but not rated are incomplete')
  await expect(note).toContainText('The real counts may be higher.')
  await expect(note).not.toContainText(/creator metadata|lower bound|exhaustive total/i)
  const overflow = await page.evaluate(() =>
    document.documentElement.scrollWidth - document.documentElement.clientWidth)
  expect(overflow).toBeLessThanOrEqual(1)
})
