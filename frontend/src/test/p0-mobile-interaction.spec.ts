/**
 * MOBILE-001: Primary mobile interaction path works for core user journeys.
 *
 * Verifies that core flows work on a mobile viewport (390x844): navigation
 * renders the mobile tab bar, the roll page is functional, rating works,
 * and queue management is accessible.
 *
 * Inventory IDs: MOBILE-001
 */
import { expect } from '@playwright/test'
import { test } from './fixtures'
import {
  createThread,
  gotoQueue,
  waitForQueueReady,
  waitForRollPageReady,
} from './helpers'

const MOBILE_VIEWPORT = { width: 390, height: 844 }

test.describe('MOBILE-001: Primary mobile interaction path', () => {
  test.beforeEach(async ({ page }) => {
    await page.setViewportSize(MOBILE_VIEWPORT)
  })

  test('mobile navigation bar is visible on home page', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await page.setViewportSize(MOBILE_VIEWPORT)
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await page.locator('#root').waitFor({ state: 'visible' })

    const mobileNav = page.getByRole('navigation', { name: 'Mobile navigation' })
    await expect(mobileNav).toBeVisible()
  })

  test('mobile navigation keeps all five tabs aligned at narrow phone widths', async ({ authenticatedPage }, testInfo) => {
    const page = authenticatedPage
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    const mobileNav = page.getByRole('navigation', { name: 'Mobile navigation' })

    for (const width of [320, 375, 390, 430]) {
      await page.setViewportSize({ width, height: 844 })
      await expect(mobileNav).toBeVisible()
      await expect(mobileNav.locator('.nav-item')).toHaveCount(5)
      await expect(mobileNav.getByRole('link', { name: 'Reading Lists page' })).toHaveText('Lists')
      await page.evaluate(async () => { await document.fonts.ready })

      const tabs = await mobileNav.locator('.nav-item').evaluateAll(items => items.map(item => {
        const icon = item.querySelector('svg')
        const label = item.querySelector('.nav-label')
        if (!icon || !label) throw new Error('Navigation tab must have an icon and label')
        const tabRect = item.getBoundingClientRect()
        const iconRect = icon.getBoundingClientRect()
        const labelRect = label.getBoundingClientRect()
        return {
          width: tabRect.width,
          height: tabRect.height,
          left: tabRect.left,
          right: tabRect.right,
          iconTop: iconRect.top,
          labelTop: labelRect.top,
          labelHeight: labelRect.height,
          lineHeight: Number.parseFloat(getComputedStyle(label).lineHeight),
          labelLeft: labelRect.left,
          labelRight: labelRect.right,
        }
      }))

      const first = tabs[0]
      for (const tab of tabs) {
        expect(tab.width).toBeGreaterThanOrEqual(44)
        expect(tab.height).toBeGreaterThanOrEqual(44)
        expect(Math.abs(tab.width - first.width)).toBeLessThanOrEqual(1)
        expect(Math.abs(tab.height - first.height)).toBeLessThanOrEqual(1)
        expect(Math.abs(tab.iconTop - first.iconTop)).toBeLessThanOrEqual(1)
        expect(Math.abs(tab.labelTop - first.labelTop)).toBeLessThanOrEqual(1)
        expect(tab.labelHeight).toBeLessThanOrEqual(tab.lineHeight + 1)
        expect(tab.labelLeft).toBeGreaterThanOrEqual(tab.left - 1)
        expect(tab.labelRight).toBeLessThanOrEqual(tab.right + 1)
        expect(tab.left).toBeGreaterThanOrEqual(0)
        expect(tab.right).toBeLessThanOrEqual(width)
      }
      await testInfo.attach(`mobile-navigation-${width}`, { body: await mobileNav.screenshot(), contentType: 'image/png' })
    }
  })

  test('mobile roll page: die is visible and roll works', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await page.setViewportSize(MOBILE_VIEWPORT)
    await createThread(page, {
      title: 'Mobile Roll Thread',
      issues_remaining: 3,
      total_issues: 3,
    })

    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await waitForRollPageReady(page)

    const die = page.locator('#main-die-3d')
    await expect(die).toBeVisible()
    await die.click()

    await expect(page.getByTestId('comic-header-title')).toContainText('Mobile Roll Thread', {
      timeout: 15000,
    })
    await expect(page.locator('#rating-input')).toBeVisible({ timeout: 15000 })
  })

  test('mobile queue page is navigable and shows threads', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await page.setViewportSize(MOBILE_VIEWPORT)
    await createThread(page, {
      title: 'Mobile Queue Thread',
      issues_remaining: 2,
      total_issues: 2,
    })

    const mobileNav = page.getByRole('navigation', { name: 'Mobile navigation' })
    await expect(mobileNav).toBeVisible()
    await mobileNav.getByRole('link', { name: /queue/i }).click()

    await waitForQueueReady(page)
    await expect(
      page.getByTestId('queue-thread-item').filter({ hasText: 'Mobile Queue Thread' }),
    ).toBeVisible({ timeout: 10000 })
  })

  test('mobile rating flow works end-to-end', async ({ authenticatedPage }) => {
    const page = authenticatedPage
    await page.setViewportSize(MOBILE_VIEWPORT)
    await createThread(page, {
      title: 'Mobile Rate Thread',
      issues_remaining: 3,
      total_issues: 3,
    })

    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await waitForRollPageReady(page)

    await page.locator('#main-die-3d').click()
    await expect(page.locator('#rating-input')).toBeVisible({ timeout: 15000 })

    await page.locator('#rating-input').fill('3')

    const nextThread = await createThread(page, {
      title: 'Mobile Next Roll Thread',
      issues_remaining: 3,
      total_issues: 3,
    })

    const rateResponse = page.waitForResponse(
      (resp) => resp.url().includes('/api/v2/issues/') && resp.request().method() === 'PATCH',
    )
    await page.locator('button[data-testid="save-and-continue"]').click()
    const response = await rateResponse
    expect(response.ok()).toBeTruthy()

    const summary = page.getByTestId('last-read-floating-panel')
    await expect(summary).toBeVisible()
    await expect(summary).toContainText('Mobile Rate Thread')
    const nav = page.getByRole('navigation', { name: 'Mobile navigation' })
    // Check the real click target without navigating away before the next Roll.
    await nav.getByRole('link', { name: 'Queue page' }).click({ trial: true })
    await expect(summary).toBeVisible()

    await expect(page.getByTestId('main-die-3d')).toBeEnabled()
    const [nextOffer] = await Promise.all([
      page.waitForResponse((resp) => new URL(resp.url()).pathname === '/api/v2/roll/offer'
        && resp.request().method() === 'POST'),
      page.getByTestId('main-die-3d').click(),
    ])
    expect(nextOffer.ok()).toBeTruthy()
    expect(await nextOffer.json()).toMatchObject({ thread_id: nextThread.id })
    await expect(page.locator('#rating-input')).toBeVisible({ timeout: 15000 })
  })

  test('mobile queue: create thread via modal', async ({ authenticatedPage }) => {
    const page = authenticatedPage
    await page.setViewportSize(MOBILE_VIEWPORT)

    const mobileNav = page.getByRole('navigation', { name: 'Mobile navigation' })
    await expect(mobileNav).toBeVisible()
    await mobileNav.getByRole('link', { name: /queue/i }).click()
    await waitForQueueReady(page)

    const addBtn = page.getByRole('button', { name: /add series/i }).first()
    await addBtn.click()

    await page.locator('#create-thread-title').fill('Mobile Created Thread')
    await page.locator('#create-thread-issues').fill('1-3')

    // Prove the write and its Queue refresh before asserting the render
    // (#7302). A rejected create keeps this dialog open carrying its own
    // inline error, so the failing request's status and body are reported
    // instead of leaving only a bare "the queue row never appeared" timeout
    // to diagnose. The refresh read is awaited as a response event rather
    // than a guessed delay: the submit awaits it before closing the dialog.
    const createResponsePromise = page.waitForResponse((response) =>
      new URL(response.url()).pathname === '/api/v2/threads'
      && response.request().method() === 'POST')
    const refreshResponsePromise = page.waitForResponse((response) => {
      const url = new URL(response.url())
      // The completed and removed shelves answer on this path too; the active
      // Queue list is told apart by its absent `collection` selector.
      return url.pathname === '/api/v2/threads'
        && url.searchParams.get('collection') === null
        && response.request().method() === 'GET'
    })
    // The create guard below ends this test before the waiter is consumed, so
    // its own timeout must not surface later as an unhandled rejection.
    void refreshResponsePromise.catch(() => undefined)
    await page.getByRole('button', { name: /create series/i }).click()

    const createResponse = await createResponsePromise
    if (!createResponse.ok()) {
      throw new Error(
        `creating the series failed: ${createResponse.status()} ${await createResponse.text()}`,
      )
    }
    // SAFETY: the create contract answers with the created Thread resource.
    const created = await createResponse.json() as { id: number; title: string }
    expect(created.title).toBe('Mobile Created Thread')

    const refreshResponse = await refreshResponsePromise
    if (!refreshResponse.ok()) {
      throw new Error(
        `Queue list refresh after create failed: ${refreshResponse.status()} ${await refreshResponse.text()}`,
      )
    }

    // The dialog closed only after the create handler awaited the same
    // invalidation refresh, so this is now a pure render assertion.
    await expect(page.locator('#create-thread-title')).toHaveCount(0)
    await expect(
      page.getByTestId('queue-thread-item').filter({ hasText: 'Mobile Created Thread' }),
    ).toBeVisible({ timeout: 10000 })
  })

  test('mobile layout has no horizontal overflow', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await page.setViewportSize(MOBILE_VIEWPORT)
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await page.locator('#root').waitFor({ state: 'visible' })

    const fit = await page.evaluate(() => ({
      scrollWidth: document.documentElement.scrollWidth,
      innerWidth: window.innerWidth,
    }))
    expect(fit.scrollWidth).toBeLessThanOrEqual(fit.innerWidth)
  })
})
