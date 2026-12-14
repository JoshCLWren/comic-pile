import { test, expect } from './fixtures'
import type { Page } from '@playwright/test'
import { createThread, getAuthToken } from './helpers'

async function getCsrf(page: Page, token: string | null): Promise<string> {
  const response = await page.request.get('/api/v2/auth/csrf', {
    headers: token ? { Authorization: `Bearer ${token}` } : undefined,
  })
  expect(response.ok()).toBeTruthy()
  // SAFETY: the test reads only csrf_token from the response body
  const data = await response.json() as { csrf_token?: string }
  expect(data.csrf_token).toBeDefined()
  return data.csrf_token!
}

async function authHeaders(page: Page) {
  const token = await getAuthToken(page)
  expect(token).toBeTruthy()
  const csrf = await getCsrf(page, token)
  return {
    'Content-Type': 'application/json',
    'X-CSRF-Token': csrf,
    Authorization: `Bearer ${token}`,
  }
}

async function getFirstIssueId(page: Page, threadId: number): Promise<number> {
  const headers = await authHeaders(page)
  const response = await page.request.get(`/api/v2/threads/${threadId}/issues`, { headers })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only the response fields listed in this type
  const data = await response.json() as { issues: Array<{ id: number }> }
  expect(data.issues.length).toBeGreaterThan(0)
  return data.issues[0].id
}

async function createReadingPlan(page: Page, name: string): Promise<number> {
  await page.goto('/continuity-plans', { waitUntil: 'domcontentloaded' })
  await page.getByRole('button', { name: 'New Reading Plan' }).click()
  await expect(page.getByRole('heading', { name: 'New Reading Plan' })).toBeVisible()
  await page.getByLabel('Plan name').fill(name)
  await page.getByRole('radio', { name: /^Strict/i }).check()
  await page.getByRole('button', { name: 'Save plan' }).click()
  await expect(page).toHaveURL(/\/continuity-plans\/\d+/)
  const planId = Number(page.url().match(/\/continuity-plans\/(\d+)/)?.[1])
  expect(planId).toBeGreaterThan(0)
  return planId
}

/**
 * #3668: the Reading List editor exposes strict/loose mode, hold/after-previous
 * gates, and list-local skips, and requires explicit confirmation of changed
 * waits before a gate edit persists.
 */
test.describe('Reading List gate authoring', () => {
  test('saves mode, gate, and skip intent and preserves them across reload', async ({
    authenticatedPage,
    allowExpectedBrowserFailures,
  }) => {
    const page = authenticatedPage
    // The first gate save deliberately receives a 409 confirmation-required
    // response; the browser logs that handled response as a console error.
    allowExpectedBrowserFailures.allow({ category: 'console', message: '409' })
    const first = await createThread(page, {
      title: 'Gate First Series',
      issues_remaining: 1,
      total_issues: 1,
    })
    const skipped = await createThread(page, {
      title: 'Gate Skipped Series',
      issues_remaining: 1,
      total_issues: 1,
    })
    const last = await createThread(page, {
      title: 'Gate Last Series',
      issues_remaining: 1,
      total_issues: 1,
    })
    await getFirstIssueId(page, first.id)
    await getFirstIssueId(page, last.id)

    const fixtureSuffix = `${skipped.id}-${Date.now()}`
    const listName = `Gate Regression ${fixtureSuffix}`
    await createReadingPlan(page, `Gate Regression Plan ${fixtureSuffix}`)

    const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await builder.getByRole('button', { name: 'Create or edit custom CBL' }).click()
    await page.getByLabel('New custom CBL name').fill(listName)
    await page.getByRole('button', { name: 'Create' }).click()

    const seriesNames = ['Gate First Series', 'Gate Skipped Series', 'Gate Last Series']
    for (const [index, series] of seriesNames.entries()) {
      await page.setViewportSize(index === 0 ? { width: 390, height: 844 } : { width: 820, height: 1180 })
      await page.getByLabel('Search issues for custom CBL').fill(series)
      await page.getByRole('button', { name: 'Find issues' }).click()
      const result = page.getByRole('button', { name: new RegExp(`${series} #1`) })
      await expect(result).toBeVisible()
      if (index < 2) {
        const search = page.getByLabel('Search issues for custom CBL')
        await search.focus()
        await search.press(index === 0 ? 'ArrowDown' : 'ArrowUp')
        await expect(result).toBeFocused()
        await result.press('Escape')
        await expect(search).toBeFocused()
        await search.press('Enter')
        await expect(result).toBeFocused()
        await result.press('Enter')
        await expect(search).toBeFocused()
      } else {
        await result.click()
      }
      await expect(builder.getByRole('list', { name: 'Custom CBL ordered issues' })).toContainText(`${series} #1`)
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true)
    }

    // Collapsed rows are compact foregrounds at this width too (#6736): the
    // ordinary first row fits well under the old always-expanded height.
    const firstCardBox = await builder.getByTestId('reading-list-entry').first().boundingBox()
    expect(firstCardBox).not.toBeNull()
    expect(firstCardBox!.height).toBeLessThanOrEqual(110)

    await builder.getByRole('radio', { name: /^Strict/ }).check()
    const skippedCard = builder.getByTestId('reading-list-entry').filter({ hasText: 'Gate Skipped Series #1' })
    await skippedCard.getByRole('button', { name: 'Show settings for Gate Skipped Series #1' }).click()
    await skippedCard.getByLabel('Skip Gate Skipped Series #1 in this list').check()
    const lastCard = builder.getByTestId('reading-list-entry').filter({ hasText: 'Gate Last Series #1' })
    await lastCard.getByRole('button', { name: 'Show settings for Gate Last Series #1' }).click()
    await lastCard.getByLabel('Wait behavior for Gate Last Series #1').selectOption('hold')

    // Skipping hides the skipped row from the sequence; the series control reports the skip.
    await expect(builder.getByLabel('Skip Gate Skipped Series #1 in this list')).toHaveCount(0)
    await expect(builder.getByLabel('Skip Gate Skipped Series series in this list')).toBeChecked()
    await expect(
      builder.getByText('Waits on Gate First Series #1.').first(),
    ).toBeVisible()

    await page.getByTestId('reading-list-save-bar').getByRole('button', { name: 'Save changes' }).click()

    const confirmation = page.getByRole('dialog', { name: 'Confirm waiting changes' })
    await expect(confirmation).toBeVisible()
    await expect(confirmation).toContainText('Skip Gate Skipped Series in')
    await expect(confirmation).toContainText('1 entry in this list will be skipped (0 already read, 1 unread)')
    await expect(confirmation).toContainText(/\d+ other issues? will gain new waits/)
    // The bounded summary and sticky actions must stay reachable without
    // scrolling at the owner's desktop size and on a narrow phone.
    for (const viewport of [{ width: 1793, height: 832 }, { width: 390, height: 844 }]) {
      await page.setViewportSize(viewport)
      await expect(confirmation.getByRole('button', { name: 'Cancel' })).toBeInViewport()
      await expect(confirmation.getByRole('button', { name: 'Confirm and save' })).toBeInViewport()
      expect(await confirmation.evaluate((dialog) => {
        const scroller = dialog.querySelector<HTMLElement>('.overflow-y-auto')
        return scroller !== null && scroller.scrollHeight > scroller.clientHeight + 1
      })).toBe(false)
    }
    await confirmation.getByRole('button', { name: 'Confirm and save' }).click()

    await expect(builder.getByRole('status')).toContainText('Custom CBL saved.')

    await page.reload({ waitUntil: 'domcontentloaded' })
    const reloadedBuilder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await reloadedBuilder.getByRole('button', { name: 'Create or edit custom CBL' }).click()
    await page.getByLabel('Custom CBL', { exact: true }).selectOption({ index: 1 })

    await expect(reloadedBuilder.getByRole('list', { name: 'Custom CBL ordered issues' })).toContainText('Gate First Series #1')
    await expect(reloadedBuilder.getByRole('list', { name: 'Custom CBL ordered issues' })).toContainText('Gate Last Series #1')
    await expect(reloadedBuilder.getByRole('list', { name: 'Custom CBL ordered issues' })).not.toContainText('Gate Skipped Series #1')
    await expect(reloadedBuilder.getByRole('radio', { name: /^Strict/ })).toBeChecked()
    const reloadedLastCard = reloadedBuilder.getByTestId('reading-list-entry').filter({ hasText: 'Gate Last Series #1' })
    await reloadedLastCard.getByRole('button', { name: 'Show settings for Gate Last Series #1' }).click()
    await expect(
      reloadedLastCard.getByLabel('Wait behavior for Gate Last Series #1'),
    ).toHaveValue('hold')
    await expect(reloadedBuilder.getByLabel('Skip Gate Skipped Series series in this list')).toBeChecked()
    // The skipped entry is restorable from the explicit manage panel.
    await reloadedBuilder.getByRole('button', { name: 'Manage skipped issues (1)' }).click()
    await expect(reloadedBuilder.getByRole('button', { name: 'Restore Gate Skipped Series #1' })).toBeVisible()
  })
  test('wraps a long comic title and keeps advanced options collapsed on a phone', async ({ authenticatedPage }) => {
    const page = authenticatedPage
    await page.setViewportSize({ width: 390, height: 844 })
    const longName = 'Hellboy and the B.P.R.D.: The Very Long and Unforgettable Midnight Investigation'
    const created = await createThread(page, {
      title: longName,
      issues_remaining: 1,
      total_issues: 1,
    })
    const fixtureSuffix = `${created.id}-${Date.now()}`
    await createReadingPlan(page, `Phone Reading List Test ${fixtureSuffix}`)
    const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await builder.getByRole('button', { name: 'Create or edit custom CBL' }).click()
    await page.getByLabel('New custom CBL name').fill(`Phone Long Title ${fixtureSuffix}`)
    await page.getByRole('button', { name: 'Create' }).click()
    await page.getByLabel('Search issues for custom CBL').fill(longName)
    await page.getByRole('button', { name: 'Find issues' }).click()
    await page.getByRole('button', { name: /Hellboy and the B\.P\.R\.D\.: The Very Long/ }).click()

    const titleText = `${longName} #1`
    const card = builder.getByTestId('reading-list-entry').filter({ hasText: titleText })
    const title = card.getByTestId('reading-list-entry-title')
    await expect(title).toBeVisible()
    const [cardBox, titleBox] = await Promise.all([card.boundingBox(), title.boundingBox()])
    expect(cardBox).not.toBeNull()
    expect(titleBox).not.toBeNull()
    // At phone width this title takes multiple lines without overflowing its
    // card, and the collapsed row stays compact (#6736).
    expect(titleBox!.height).toBeGreaterThan(32)
    expect(cardBox!.height).toBeLessThanOrEqual(120)
    expect(titleBox!.x + titleBox!.width).toBeLessThanOrEqual(cardBox!.x + cardBox!.width + 1)
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true)

    const wait = card.getByLabel(`Wait behavior for ${titleText}`)
    await expect(wait).toHaveCount(0)
    const show = card.getByRole('button', { name: `Show settings for ${titleText}` })
    await expect(show).toBeVisible()
    await show.click()
    await expect(wait).toBeVisible()
    await card.getByRole('button', { name: `Hide settings for ${titleText}` }).click()
    await expect(wait).toHaveCount(0)
  })

})
