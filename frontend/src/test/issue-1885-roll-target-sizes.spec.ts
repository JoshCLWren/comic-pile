/**
 * Issue #1885 acceptance: Roll-screen pointer targets.
 *
 * The 2026-08-23 dogfood pass measured undersized rendered hit areas in the
 * Roll workflow: die selector buttons at roughly 30x25px, dependency/context
 * chips at roughly 106x12px, and `Show all` toggles at roughly 49x23px.
 *
 * These browser-level checks assert rendered bounding boxes (not class names)
 * so a future styling change cannot quietly shrink the effective target again:
 * - every ordinary interactive control measured here meets the WCAG 2.2 AA
 *   24x24 CSS px minimum;
 * - primary die-selector controls keep their enlarged ~44px platform target;
 * - keyboard operation of the die selector is unchanged and focus stays
 *   visible;
 * - the enlarged desktop header still fits without horizontal overflow, and
 *   the rating view keeps its #1650 no-page-scroll contract at 1920x926.
 *
 * Crossover membership chips need seeded crossover data and are covered by the
 * rendered-typography unit suite plus shared classes with the edge endpoints
 * measured below; `Show all` toggles live inside ComicVine identity panels fed
 * by an external API and follow the same shared compact-toggle classes.
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import { createThread, getAuthToken } from './helpers'
import { offerThreadAsPending } from './pendingOffer'

const WCAG_MIN_TARGET = 24
const PRIMARY_TARGET_MIN_HEIGHT = 42

type TargetBox = {
  label: string
  width: number
  height: number
}

async function measureVisibleBoxes(page: Page, selector: string): Promise<TargetBox[]> {
  return page.locator(selector).evaluateAll((elements) =>
    elements
      .map((element) => {
        const rect = element.getBoundingClientRect()
        return {
          label:
            element.getAttribute('aria-label')
            ?? element.textContent?.trim().slice(0, 40)
            ?? element.tagName.toLowerCase(),
          width: rect.width,
          height: rect.height,
        }
      })
      .filter((box) => box.width > 0 && box.height > 0),
  )
}

function expectMinimumTargets(boxes: TargetBox[], minHeight: number): void {
  expect(boxes.length, 'expected at least one measurable control').toBeGreaterThan(0)
  for (const box of boxes) {
    expect(
      box.width,
      `${box.label} must be at least ${WCAG_MIN_TARGET}px wide`,
    ).toBeGreaterThanOrEqual(WCAG_MIN_TARGET)
    expect(
      box.height,
      `${box.label} must be at least ${minHeight}px tall`,
    ).toBeGreaterThanOrEqual(minHeight)
  }
}

async function getCsrfToken(page: Page, token: string | null): Promise<string> {
  const response = await page.request.get('/api/v2/auth/csrf', {
    headers: token ? { Authorization: `Bearer ${token}` } : {},
  })
  expect(response.ok()).toBeTruthy()
  // SAFETY: the test reads only csrf_token from the response body
  const data = (await response.json()) as { csrf_token?: string }
  expect(data.csrf_token).toBeDefined()
  return data.csrf_token!
}

async function authHeaders(page: Page): Promise<Record<string, string>> {
  const token = await getAuthToken(page)
  const csrf = await getCsrfToken(page, token)
  return {
    Authorization: `Bearer ${token}`,
    'Content-Type': 'application/json',
    'X-CSRF-Token': csrf,
  }
}

async function openRatingView(page: Page, threadId: number): Promise<void> {
  await offerThreadAsPending(page, threadId)
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  await expect(page.locator('#rating-input')).toBeVisible()
}

test.describe('Roll pointer target sizes (#1885)', () => {
  test('die selector renders ~44px primary targets with visible keyboard focus', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await createThread(page, { title: 'Target Die Thread', issues_remaining: 3, total_issues: 3 })

    await page.setViewportSize({ width: 1920, height: 926 })
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await expect(page.locator('#die-selector')).toBeVisible()

    // #6937: exactly one compact current-size trigger replaces the old
    // seven-button ladder, and it keeps the enlarged ~44px target.
    const dieBoxes = await measureVisibleBoxes(page, '#die-selector button')
    expect(dieBoxes).toHaveLength(1)
    expectMinimumTargets(dieBoxes, PRIMARY_TARGET_MIN_HEIGHT)

    // The opened menu's size choices are full 44px targets too.
    await page.getByTestId('roll-die-size-trigger').click()
    await expect(page.getByRole('menuitemradio', { name: 'd20', exact: true })).toBeVisible()
    const menuBoxes = await measureVisibleBoxes(page, '[role="menu"] button')
    expect(menuBoxes).toHaveLength(7)
    expectMinimumTargets(menuBoxes, PRIMARY_TARGET_MIN_HEIGHT)
    await page.keyboard.press('Escape')
    await expect(page.getByRole('menuitemradio', { name: 'd20', exact: true })).toBeHidden()

    // Keyboard operation: tabbing reaches the size trigger, ArrowDown opens
    // the menu on the checked size, End lands on d20, and Enter selects it.
    let reachedTrigger = false
    for (let i = 0; i < 40; i += 1) {
      reachedTrigger = await page.evaluate(
        () => document.activeElement?.getAttribute('data-testid') === 'roll-die-size-trigger',
      )
      if (reachedTrigger) break
      await page.keyboard.press('Tab')
    }
    expect(reachedTrigger).toBe(true)

    const focusIndicator = await page.evaluate(() => {
      // SAFETY: the tab under test holds focus, so activeElement is the element being measured
      const style = window.getComputedStyle(document.activeElement as Element)
      return {
        outlineStyle: style.outlineStyle,
        outlineWidth: style.outlineWidth,
        boxShadow: style.boxShadow,
      }
    })
    const focusIsSuppressed =
      focusIndicator.outlineStyle === 'none'
      && focusIndicator.outlineWidth === '0px'
      && focusIndicator.boxShadow === 'none'
    expect(focusIsSuppressed, 'keyboard focus indicator must stay visible').toBe(false)

    await page.keyboard.press('ArrowDown')
    // The menu mounts in a portal, so focus reaches the checked size a commit
    // later. End must not be pressed before that.
    await expect(page.getByRole('menuitemradio', { name: 'd6', exact: true })).toBeFocused()
    await page.keyboard.press('End')
    await page.keyboard.press('Enter')
    await expect(page.getByTestId('roll-die-size-trigger')).toHaveAttribute(
      'aria-label',
      'Current die d20',
    )

    // The enlarged ladder must not push the desktop header into horizontal
    // overflow (#1650 viewport-fit contract).
    const fit = await page.evaluate(() => ({
      scrollWidth: document.documentElement.scrollWidth,
      innerWidth: window.innerWidth,
    }))
    expect(fit.scrollWidth).toBeLessThanOrEqual(fit.innerWidth)
  })

  test('header compact controls meet the 24px minimum', async ({ authenticatedPage }) => {
    const page = authenticatedPage
    await createThread(page, { title: 'Compact Header Thread A', issues_remaining: 2, total_issues: 2 })
    await createThread(page, { title: 'Compact Header Thread B', issues_remaining: 2, total_issues: 2 })

    await page.setViewportSize({ width: 1280, height: 800 })
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await expect(page.locator('#die-selector')).toBeVisible()

    expectMinimumTargets(await measureVisibleBoxes(page, '#die-selector button'), PRIMARY_TARGET_MIN_HEIGHT)
    // Pick manually, Reset Dice and Shuffle My Comics share this trigger (#6939).
    expectMinimumTargets(
      await measureVisibleBoxes(page, 'header [data-testid="roll-header-overflow"]'),
      WCAG_MIN_TARGET,
    )

    const fit = await page.evaluate(() => ({
      scrollWidth: document.documentElement.scrollWidth,
      innerWidth: window.innerWidth,
    }))
    expect(fit.scrollWidth).toBeLessThanOrEqual(fit.innerWidth)
  })

  test('dependency edge endpoints and rating-view toggles meet the 24px minimum', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const blocked = await createThread(page, { title: 'Blocked Beta', issues_remaining: 2, total_issues: 2 })

    // The canonical dependency evaluator never offers a blocked thread. Roll it
    // while it is the only series, so the browser holds it as the pending Roll
    // (#6493), then seed the dependency so the edge endpoints render.
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await page.locator('#main-die-3d').click()
    await page.getByTestId('read-offer').click()
    await expect(page.locator('#rating-input')).toBeVisible()
    const blocking = await createThread(page, { title: 'Blocking Alpha', issues_remaining: 2, total_issues: 2 })

    // Reader-context edges are built from issue-level dependencies.
    const firstIssueId = async (threadId: number): Promise<number> => {
      const response = await page.request.get(`/api/v2/threads/${threadId}/issues`, {
        headers: { Authorization: `Bearer ${await getAuthToken(page)}` },
      })
      expect(response.ok(), `issue list failed: ${response.status()}`).toBeTruthy()
      // SAFETY: the test reads only the issue ids the assertion depends on
      const data = (await response.json()) as { issues: Array<{ id: number }> }
      expect(data.issues.length).toBeGreaterThan(0)
      return data.issues[0]!.id
    }
    const created = await page.request.post('/api/v2/dependencies/', {
      headers: await authHeaders(page),
      data: {
        source_type: 'issue',
        source_id: await firstIssueId(blocking.id),
        target_type: 'issue',
        target_id: await firstIssueId(blocked.id),
      },
    })
    expect(created.ok(), `dependency create failed: ${await created.text()}`).toBeTruthy()

    await page.setViewportSize({ width: 1920, height: 926 })
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await expect(page.locator('#rating-input')).toBeVisible()

    // Connected-series edge endpoints live behind the Reading Context
    // disclosure; open it before measuring the live targets.
    await page.getByTestId('reading-order-button').click()
    await expect(page.getByTestId('reading-context-content')).toBeVisible()

    // The connected-threads query is gated on the disclosure and resolves
    // asynchronously. The content shell appears before its data, so wait for
    // the real edge endpoints instead of measuring the empty loading state.
    const edgeEndpoints = page.locator('button[aria-label^="Open series for"]')
    await expect(edgeEndpoints.first()).toBeVisible({ timeout: 15_000 })

    // Edge endpoint buttons previously rendered as bare ~12px text strips.
    expectMinimumTargets(
      await measureVisibleBoxes(page, 'button[aria-label^="Open series for"]'),
      WCAG_MIN_TARGET,
    )

    // Compact rating-flow controls keep comfortable targets...
    expectMinimumTargets(
      await measureVisibleBoxes(page, '[data-testid="rating-actions"] button'),
      WCAG_MIN_TARGET,
    )
    const whyToggle = page.getByRole('button', { name: /why this\?/i })
    if (await whyToggle.isVisible()) {
      const box = await whyToggle.boundingBox()
      expect(box).not.toBeNull()
      expect(box!.height).toBeGreaterThanOrEqual(WCAG_MIN_TARGET)
    }

    // ...and the #1650 desktop no-page-scroll contract still holds at the
    // original reproduction viewport.
    const layoutFit = await page.evaluate(() => ({
      scrollHeight: document.documentElement.scrollHeight,
      scrollWidth: document.documentElement.scrollWidth,
      innerHeight: window.innerHeight,
      innerWidth: window.innerWidth,
    }))
    expect(layoutFit.scrollWidth).toBeLessThanOrEqual(layoutFit.innerWidth)
    expect(layoutFit.scrollHeight).toBeLessThanOrEqual(layoutFit.innerHeight + 8)
  })
})
