/**
 * #7628 browser audit: a cancelled pick never returns as the current comic.
 *
 * The real app runs on deterministic fixtures. The first offer is the pick
 * Roll Again cancels; the second is its replacement. Unsnoozing the passed
 * series answers like the server does after a restore: the pending roll is
 * back, but no die produced a face, so `result` is the no-result sentinel 0.
 * That restore must never be labelled "Picked manually", and signing out and
 * back in must discard it: the server's current offer is the only Roll state.
 */
import { expect, test } from './fixtures'
import { installFixtures } from './rollStageFixtures'

const USER = { id: 1, username: 'reader', email: 'reader@example.test' }
const PENDING_KEY = 'comicpile:roll-pending-selection:1'

test('#7628 a cancelled pick never restores after signing in again', async ({ page }) => {
  await installFixtures(page, { value: 6 }, { eligibleCount: 6 })

  let signedIn = false
  await page.route('**/api/v2/auth/**', async (route) => {
    const path = new URL(route.request().url()).pathname
    const respond = (body: unknown, status = 200) => route.fulfill({ status, json: body })
    if (path.endsWith('/auth/me')) {
      return signedIn ? respond(USER) : respond({ detail: 'Not authenticated' }, 401)
    }
    if (path.endsWith('/auth/login')) {
      signedIn = true
      return respond({ access_token: 'test-access-token', token_type: 'bearer' })
    }
    if (path.endsWith('/auth/logout')) {
      signedIn = false
      return respond({})
    }
    if (path.endsWith('/auth/csrf')) return respond({ csrf_token: 'test-csrf' })
    if (path.endsWith('/auth/refresh')) return respond({ detail: 'Missing refresh token' }, 401)
    return route.fallback()
  })

  // First offer: the pick Roll Again cancels. Second offer: its replacement,
  // which snoozes the first series exactly like the server does.
  const offers = [
    { thread_id: 1, title: 'Stage Comic 1', issue_id: 10, result: 1, snoozed_thread_id: null },
    { thread_id: 2, title: 'Stage Comic 2', issue_id: 20, result: 2, snoozed_thread_id: 1 },
  ]
  let offerCount = 0
  await page.route('**/api/v2/roll/offer', async (route) => {
    const offer = offers[Math.min(offerCount, offers.length - 1)]
    offerCount += 1
    return route.fulfill({ json: {
      ...offer,
      issues_remaining: 2,
      queue_position: offer.thread_id,
      die_size: 6,
      offset: 0,
      snoozed_count: offer.snoozed_thread_id == null ? 0 : 1,
      issue_number: '1',
      next_issue_id: null,
      next_issue_number: null,
      total_issues: 2,
      reading_progress: null,
      face_landings: [offer.result],
      resolving_face: offer.result,
      direct_face: offer.result,
      last_rolled_result: offer.result,
      explanation: null,
      result_view: null,
    } })
  })

  // A restored pending roll carries no rolled face; the server mirrors the
  // offer shape with result 0. Match the path alone: the request names the
  // browser snooze list in its query (#7513).
  await page.route((url) => url.pathname === '/api/v2/roll/unsnooze', (route) => route.fulfill({ json: {
    thread_id: 1,
    title: 'Stage Comic 1',
    issues_remaining: 2,
    queue_position: 1,
    die_size: 6,
    result: 0,
    offset: 0,
    issue_id: 10,
    issue_number: '1',
    next_issue_id: null,
    next_issue_number: null,
    total_issues: 2,
    reading_progress: null,
    explanation: null,
    last_rolled_result: null,
    unsnoozed_thread_id: 1,
    restored: true,
  } }))

  // Sign in through the real form.
  await page.goto('/login', { waitUntil: 'domcontentloaded' })
  await page.getByLabel('Username', { exact: true }).fill('reader')
  await page.getByLabel('Password', { exact: true }).fill('password')
  await page.getByRole('button', { name: 'Sign In', exact: true }).click()
  await expect(page.getByTestId('roll-stage')).toBeVisible({ timeout: 15_000 })

  // Roll the pick that Roll Again will cancel, then roll again.
  const die = page.locator('#main-die-3d')
  await expect(die).toBeEnabled({ timeout: 15_000 })
  await die.click()
  await expect(page.getByTestId('comic-header-title').first()).toContainText('Stage Comic 1', { timeout: 15_000 })
  await page.getByTestId('reroll-offer').click()
  await expect(page.getByTestId('comic-header-title').first()).toContainText('Stage Comic 2', { timeout: 15_000 })

  // Leave Rate and unsnooze the cancelled series. The pending session stays
  // suppressed for this mount, but the browser record is written again.
  await page.getByTestId('cancel-roll').click()
  await page.getByRole('button', { name: /Snoozed/ }).click()
  await page.getByRole('button', { name: 'Unsnooze this comic' }).click()
  await expect.poll(() => page.evaluate((key) => localStorage.getItem(key), PENDING_KEY))
    .toContain('"threadId":1')

  // A reload restores that record: the comic is back, without a manual label.
  await page.reload({ waitUntil: 'domcontentloaded' })
  await expect(page.getByTestId('comic-header-title').first()).toContainText('Stage Comic 1', { timeout: 15_000 })
  await expect(page.getByText('Picked manually')).toHaveCount(0)

  // Signing out and in starts from the server's current offer: the record is
  // discarded and the cancelled pick never becomes the session state.
  // The desktop sidebar is hidden at phone width, where the only sign-out
  // path is the bottom "More" tray and its action is labelled "Sign out"
  // (Navigation.tsx); both widths must complete the real logout before re-login.
  const desktopNav = page.getByRole('navigation', { name: 'Desktop navigation' })
  if (await desktopNav.isVisible()) {
    await desktopNav.getByRole('button', { name: 'Log out', exact: true }).click()
  } else {
    await page.getByRole('navigation', { name: 'Mobile navigation' })
      .getByRole('button', { name: 'More pages' }).click()
    await page.getByRole('navigation', { name: 'More pages' })
      .getByRole('button', { name: 'Sign out' }).click()
  }
  await page.getByLabel('Username', { exact: true }).fill('reader')
  await page.getByLabel('Password', { exact: true }).fill('password')
  await page.getByRole('button', { name: 'Sign In', exact: true }).click()
  await expect(page.getByTestId('roll-stage')).toBeVisible({ timeout: 15_000 })
  expect(await page.evaluate((key) => localStorage.getItem(key), PENDING_KEY)).toBeNull()
  await expect(page.getByText('Picked manually')).toHaveCount(0)
  await expect(page.getByTestId('comic-header-title')).toHaveCount(0)
})
