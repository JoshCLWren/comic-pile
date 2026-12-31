import { expect, test } from './fixtures'
import { FIXTURE_COVER_URL, openRollPage } from './rollStageFixtures'

// #8337: after rating, the Just Rated popup offers a prominent Read Next
// action naming the eligible destination; selecting it dismisses the popup
// and opens that exact comic through the normal Read Now flow without
// another roll or a premature rating write. Runs at the audit's 390px and
// 1440px viewports, so the mobile layout is part of the acceptance.
test('Just Rated popup offers Read Next and opens the destination', async ({ page }) => {
  const viewport = page.viewportSize()
  if (!viewport) throw new Error('The Roll audit requires a viewport')

  let ratingWrites = 0
  await page.route('**/api/v2/roll/read-next*', async route => {
    expect(new URL(route.request().url()).searchParams.get('rated_issue_id')).toBe('10')
    return route.fulfill({
      json: {
        destination: {
          thread_id: 1,
          issue_id: 11,
          thread_title: 'Stage Comic 1',
          issue_number: '2',
          kind: 'same_series',
        },
      },
    })
  })
  await page.route('**/api/v2/issues/10', async route => {
    if (route.request().method() !== 'PATCH') return route.fallback()
    ratingWrites += 1
    return route.fulfill({
      json: {
        issue: {
          issue_id: 10, issue_number: '1', thread_title: 'Stage Comic 1',
          status: 'read', rating: 5, read_at: '2026-12-20T00:00:00Z',
        },
        thread: { thread_id: 1, issues_remaining: 1, status: 'active', last_rating: 5 },
        read_event_created: true,
        die_after: 4,
        undo_snapshot_id: 8337,
      },
    })
  })

  await openRollPage(page, viewport, { value: 6 }, { coverUrl: FIXTURE_COVER_URL })
  await page.getByTestId('main-die-3d').click()
  const offer = page.getByRole('region', { name: 'Your next comic' })
  await expect(offer.getByRole('heading')).toContainText('Stage Comic 1 #1')
  await offer.getByRole('button', { name: 'Read it' }).click()
  const card = page.getByTestId('decision-card')
  await card.getByRole('slider').press('End')
  await card.getByTestId('save-and-continue').click()

  const prompt = page.getByTestId('post-rate-copy-prompt')
  await expect(prompt).toContainText('Stage Comic 1')
  const readNext = prompt.getByRole('button', { name: 'Read next: Stage Comic 1 #2' })
  await expect(readNext).toBeVisible()
  // Copy, undo and dismiss are preserved beside Read Next.
  await expect(prompt.getByRole('button', { name: /Copy/ })).toBeVisible()
  await expect(prompt.getByRole('button', { name: 'Undo this rating' })).toBeVisible()
  await expect(
    prompt.getByRole('button', { name: 'Dismiss rating saved notice' }),
  ).toBeVisible()
  // Mobile layout: the prominent action fits the viewport width and keeps
  // a tappable height.
  const box = await readNext.boundingBox()
  if (!box) throw new Error('Read Next button has no bounding box')
  expect(box.x).toBeGreaterThanOrEqual(0)
  expect(box.x + box.width).toBeLessThanOrEqual(viewport.width)
  expect(box.height).toBeGreaterThanOrEqual(44)

  const writesBefore = ratingWrites
  await readNext.click()
  await expect(prompt).toHaveCount(0)
  await expect(page.getByTestId('manual-rating-workspace')).toBeVisible()
  // Opening the destination spends no roll and marks nothing read.
  expect(ratingWrites).toBe(writesBefore)
})
