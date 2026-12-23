import { expect, test } from './fixtures'
import { FIXTURE_COVER_URL, installFixtures } from './rollStageFixtures'

test('turn special faces on and off in Settings, then roll the ordinary die', async ({ page }, info) => {
  let enabled = false
  const patches: boolean[] = []
  await installFixtures(page, { value: 6 }, { eligibleCount: 2, rollableCount: 2, coverUrl: FIXTURE_COVER_URL })
  await page.route('**/api/v2/users/me/preferences', async route => {
    if (route.request().method() === 'PATCH') {
      const nextSetting = !enabled
      expect(route.request().postDataJSON()).toEqual({ special_faces_enabled: nextSetting })
      enabled = nextSetting
      patches.push(enabled)
    }
    await route.fulfill({ json: { user_id: 1, liked_threshold: 4, special_faces_enabled: enabled } })
  })
  await page.route('**/api/v2/roll/eligible-issue-ids*', async route => {
    const comics = [{ number: 1, kind: 'comic', issue_id: 10, thread_id: 1 }, { number: 2, kind: 'comic', issue_id: 20, thread_id: 2 }]
    const bonus = [
      { number: 3, kind: 'deep_cut', thread_id: 1, issue_id: 10, reason: 'Oldest last read' },
      { number: 4, kind: 'finish_him', thread_id: 2, issue_id: 20, reason: 'One issue left' },
    ]
    // The server keeps genuine vacancies as Roll Again even with ranked faces off.
    const again = (number: number) => ({ number, kind: 'roll_again' })
    await route.fulfill({ json: { die: 6, thread_ids: [1, 2], issue_ids: [10, 20], pool_reason: 'ready',
      face_plan: { die: 6, comic_count: 2, requires_roll: true, resolving_faces: enabled ? [1, 2, 3, 4] : [1, 2],
        faces: [...comics, ...(enabled ? bonus : [again(3), again(4)]), again(5), again(6)] } } })
  })
  let releaseOffer!: () => void
  const held = new Promise<void>(resolve => { releaseOffer = resolve })
  await page.route('**/api/v2/roll/offer', async route => {
    if (!enabled) { await held; return route.fallback() }
    return route.fulfill({ json: { thread_id: 2, issue_id: 20, title: 'Stage Comic 2', issue_number: '1',
      result: 2, die_size: 6, queue_position: 2, offset: 0, snoozed_count: 0, issues_remaining: 2,
      face_landings: [4], resolving_face: 4, direct_face: 2, explanation: 'One issue left' } })
  })

  await page.goto('/settings')
  const toggle = page.getByRole('checkbox', { name: 'Special dice faces' })
  await expect(toggle).toBeEnabled()
  await expect(toggle).not.toBeChecked()
  await toggle.click()
  await expect(toggle).toBeChecked()
  await page.goto('/')
  await page.getByText('Pool details', { exact: true }).click()
  await expect(page.getByText(/4 carry a special action/)).toBeVisible()
  await page.getByTestId('main-die-3d').click()
  await expect(page.getByTestId('roll-workspace')).toHaveAttribute('data-roll-settled-face', '4')
  await expect(page.getByRole('region', { name: 'Your next comic' }).getByRole('heading')).toContainText('Stage Comic 2 #1')
  // The current app deliberately persists the offered comic across navigation.
  // Dismiss it through the real UI before changing the preference.
  await page.getByRole('region', { name: 'Your next comic' }).getByRole('button', { name: 'Cancel', exact: true }).click()
  await expect(page.getByTestId('main-die-3d')).toBeEnabled()
  await page.goto('/settings')
  await expect(toggle).toBeChecked()
  await toggle.click()
  await expect(toggle).not.toBeChecked()
  expect(patches).toEqual([true, false])

  await page.goto('/')
  await page.getByText('Pool details', { exact: true }).click()
  await expect(page.getByText(/4 carry a special action/)).toBeVisible()
  await page.clock.install()
  const request = page.waitForRequest(req => req.method() === 'POST' && new URL(req.url()).pathname === '/api/v2/roll/offer')
  await page.getByTestId('main-die-3d').click()
  await request
  const start = await page.evaluate(() => performance.now())
  await page.clock.runFor(2000)
  const elapsed = await page.evaluate(() => performance.now()) - start
  expect(elapsed).toBeGreaterThanOrEqual(2000)
  await expect(page.getByRole('region', { name: 'Your next comic' })).toHaveCount(0)
  releaseOffer()
  await expect(page.getByTestId('roll-workspace')).toHaveAttribute('data-roll-settled-face', '1')
  await expect(page.getByRole('region', { name: 'Your next comic' }).getByRole('heading')).toContainText('Stage Comic 1 #1')
  await info.attach('offer-delay.json', { body: JSON.stringify({ elapsed, viewport: page.viewportSize(), patches }), contentType: 'application/json' })
})
