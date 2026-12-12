import { execFileSync } from 'node:child_process'
import { test, expect, type Page } from '@playwright/test'
import { authHeaders, createThread, getAuthToken, gotoRollPage, loginUser, registerUser } from './helpers'

test('standalone saved Reading Lists can be reopened by stable ID across sessions', async ({ page, browser, baseURL }) => {
  const suffix = Date.now()
  const reader = { username: `listreader${suffix}`, email: `listreader${suffix}@example.com`, password: 'ListReaderTest123!' }
  const other = { username: `listother${suffix}`, email: `listother${suffix}@example.com`, password: 'ListReaderTest123!' }
  const name = `Shared list name ${suffix}`
  const series = [`List First ${suffix}`, `List Second ${suffix}`]
  await registerUser(page, reader)
  for (const title of series) {
    await createThread(page, { title, issues_remaining: 1, total_issues: 1 })
  }

  await page.goto('/continuity-plans')
  await page.getByRole('button', { name: 'Reading Lists', exact: true }).click()
  await expect(page).toHaveURL(/\/reading-lists$/)
  await page.getByLabel('New custom CBL name').fill(name)
  await page.getByRole('button', { name: 'Create', exact: true }).click()
  await expect(page).toHaveURL(/\/reading-lists\/\d+$/)
  const firstId = Number(page.url().split('/').pop())
  expect(firstId).toBeGreaterThan(0)
  await expect(page.getByRole('textbox', { name: 'Name', exact: true })).toHaveValue(name)

  for (const title of series) {
    await page.getByLabel('Search issues for custom CBL').fill(title)
    await page.getByRole('button', { name: 'Find issues' }).click()
    await page.getByRole('button', { name: `${title} #1`, exact: false }).click()
  }
  await page.getByRole('button', { name: 'Save custom CBL' }).click()
  await expect(page.locator('section[aria-labelledby="custom-cbl-heading"]').getByRole('status')).toContainText('Custom CBL saved.')
  const ordered = page.getByRole('list', { name: 'Custom CBL ordered issues' })
  await expect(ordered.getByTestId('reading-list-entry')).toHaveCount(2)
  await expect(ordered.getByTestId('reading-list-entry').nth(0)).toContainText(series[0])
  await expect(ordered.getByTestId('reading-list-entry').nth(1)).toContainText(series[1])

  // A second list may have the exact same name but must open a different ID.
  await page.getByLabel('New custom CBL name').fill(name)
  await page.getByRole('button', { name: 'Create', exact: true }).click()
  await expect(page).not.toHaveURL(new RegExp(`/reading-lists/${firstId}$`))
  await expect(page).toHaveURL(/\/reading-lists\/\d+$/)
  const secondId = Number(page.url().split('/').pop())
  expect(secondId).not.toBe(firstId)
  await expect(page.getByRole('textbox', { name: 'Name', exact: true })).toHaveValue(name)
  await page.getByLabel('Search issues for custom CBL').fill(series[1])
  await page.getByRole('button', { name: 'Find issues' }).click()
  await page.getByRole('button', { name: `${series[1]} #1`, exact: false }).click()
  await page.getByRole('radio', { name: /^Strict/ }).check()
  await page.getByRole('button', { name: 'Save custom CBL' }).click()
  await expect(page.locator('section[aria-labelledby="custom-cbl-heading"]').getByRole('status')).toContainText('Custom CBL saved.')

  await page.goto('/queue')
  await page.goto('/continuity-plans')
  await page.getByRole('button', { name: 'Reading Lists', exact: true }).click()
  await page.getByLabel('Custom CBL', { exact: true }).selectOption(String(firstId))
  await expect(page).toHaveURL(new RegExp(`/reading-lists/${firstId}$`))
  await expect(ordered.getByTestId('reading-list-entry').nth(0)).toContainText(series[0])
  await expect(ordered.getByTestId('reading-list-entry').nth(1)).toContainText(series[1])
  await expect(page.getByRole('radio', { name: /^Loose/ })).toBeChecked()
  await page.getByLabel('Custom CBL', { exact: true }).selectOption(String(secondId))
  await expect(page).toHaveURL(new RegExp(`/reading-lists/${secondId}$`))
  await expect(page.getByRole('radio', { name: /^Strict/ })).toBeChecked()
  await page.reload()
  await expect(page.getByRole('radio', { name: /^Strict/ })).toBeChecked()

  const fresh = await browser.newContext({ baseURL })
  try {
    const freshPage = await fresh.newPage()
    await freshPage.goto('/login')
    await loginUser(freshPage, reader)
    await freshPage.goto('/continuity-plans')
    await freshPage.getByRole('button', { name: 'Reading Lists', exact: true }).click()
    await freshPage.getByLabel('Custom CBL', { exact: true }).selectOption(String(firstId))
    await expect(freshPage.getByRole('textbox', { name: 'Name', exact: true })).toHaveValue(name)
    await expect(freshPage.getByRole('radio', { name: /^Loose/ })).toBeChecked()
    const restored = freshPage.getByRole('list', { name: 'Custom CBL ordered issues' })
    await expect(restored.getByTestId('reading-list-entry').nth(0)).toContainText(series[0])
    await expect(restored.getByTestId('reading-list-entry').nth(1)).toContainText(series[1])
    await freshPage.getByRole('textbox', { name: 'Description', exact: true }).fill('Updated after signing in again')
    await freshPage.getByRole('button', { name: 'Save custom CBL' }).click()
    await expect(freshPage.locator('section[aria-labelledby="custom-cbl-heading"]').getByRole('status')).toContainText('Custom CBL saved.')
    await freshPage.reload()
    await expect(freshPage.getByRole('textbox', { name: 'Description', exact: true })).toHaveValue('Updated after signing in again')
  } finally {
    await fresh.close()
  }

  const isolated = await browser.newContext({ baseURL })
  try {
    const otherPage = await isolated.newPage()
    await registerUser(otherPage, other)
    await otherPage.goto('/reading-lists')
    await otherPage.getByLabel('New custom CBL name').fill(name)
    await otherPage.getByRole('button', { name: 'Create', exact: true }).click()
    await expect(otherPage).toHaveURL(/\/reading-lists\/\d+$/)
    const otherId = Number(otherPage.url().split('/').pop())
    expect(otherId).not.toBe(firstId)
    expect(otherId).not.toBe(secondId)
    const selector = otherPage.getByLabel('Custom CBL', { exact: true })
    await expect(selector).toHaveValue(String(otherId))
    await expect(selector.locator(`option[value="${firstId}"]`)).toHaveCount(0)
    await expect(selector.locator(`option[value="${secondId}"]`)).toHaveCount(0)
    const token = await getAuthToken(otherPage)
    expect(token).toBeTruthy()
    const denied = await otherPage.request.get(`/api/v2/reading-lists/${firstId}`, { headers: { Authorization: `Bearer ${token}` } })
    expect([403, 404]).toContain(denied.status())
  } finally {
    await isolated.close()
  }
})

/**
 * #6629: a Reading List reference on a comic is a direct link to that list's
 * stable id. Two lists share a title, so only the id can distinguish them.
 * Navigation is a plain link: it pushes history, preserves the initiating
 * Queue query/hash and mutates neither Roll's pending offer nor reading state.
 */
test('comic reading-order references open the exact saved list by id', async ({ page }) => {
  const suffix = Date.now()
  const reader = { username: `listlinker${suffix}`, email: `listlinker${suffix}@example.com`, password: 'ListLinkerTest123!' }
  const name = `Duplicate title ${suffix}`
  const series = [`Linked First ${suffix}`, `Linked Second ${suffix}`]
  await registerUser(page, reader)
  const threads = []
  for (const title of series) {
    threads.push(await createThread(page, { title, issues_remaining: 1, total_issues: 1 }))
  }

  async function createList(issueTitles: string[], mode?: 'strict'): Promise<number> {
    await page.goto('/reading-lists')
    await page.getByLabel('New custom CBL name').fill(name)
    await page.getByRole('button', { name: 'Create', exact: true }).click()
    await expect(page).toHaveURL(/\/reading-lists\/\d+$/)
    const listId = Number(page.url().split('/').pop())
    for (const title of issueTitles) {
      await page.getByLabel('Search issues for custom CBL').fill(title)
      await page.getByRole('button', { name: 'Find issues' }).click()
      await page.getByRole('button', { name: `${title} #1`, exact: false }).click()
    }
    if (mode === 'strict') await page.getByRole('radio', { name: /^Strict/ }).check()
    await page.getByRole('button', { name: 'Save custom CBL' }).click()
    await expect(page.locator('section[aria-labelledby="custom-cbl-heading"]').getByRole('status')).toContainText('Custom CBL saved.')
    // The saved mode is the one selected above: the second list is strict, so
    // the Strict assertion after following its Queue link can distinguish it
    // from the loose first list with the same title.
    await expect(page.getByRole('radio', { name: mode === 'strict' ? /^Strict/ : /^Loose/ })).toBeChecked()
    return listId
  }

  const firstId = await createList(series)
  const secondId = await createList([series[1]], 'strict')
  expect(secondId).not.toBe(firstId)

  // Only state-changing roll/reading calls caused by following a reference are
  // a violation; list creation and the Queue's own per-load reading-session
  // bootstrap happen outside the navigation under test.
  const mutatingNavigationCalls: string[] = []
  let followingReference = false
  page.on('request', (request) => {
    if (
      followingReference &&
      request.method() !== 'GET' &&
      /\/api\/v2\/(?:roll|reading-sessions|readingSessions)\b/.test(request.url())
    ) {
      mutatingNavigationCalls.push(`${request.method()} ${request.url()}`)
    }
  })

  const queueUrl = '/queue?focus=reading-order#queue'
  for (const width of [1440, 390, 320]) {
    await page.setViewportSize({ width, height: width === 1440 ? 900 : 740 })
    await page.goto(queueUrl)
    const row = page.locator('[data-testid="queue-thread-item"]').filter({ hasText: series[1] })
    await expect(row).toBeVisible()
    const links = row.getByTestId('reading-order-reference-link')
    await expect(links).toHaveCount(2)
    expect(await links.allTextContents()).toEqual([name, name])
    const hrefs = await links.evaluateAll((nodes) => nodes.map((node) => node.getAttribute('href')))
    expect(hrefs.slice().sort()).toEqual(
      [`/reading-lists/${firstId}`, `/reading-lists/${secondId}`].sort(),
    )

    // Keyboard and touch both reach the link; activation follows the exact id.
    const exactLink = page.locator(`[data-testid="reading-order-reference-link"][href="/reading-lists/${secondId}"]`)
    followingReference = true
    await exactLink.focus()
    await page.keyboard.press('Enter')
    await expect(page).toHaveURL(new RegExp(`/reading-lists/${secondId}$`))
    await expect(page.getByRole('textbox', { name: 'Name', exact: true })).toHaveValue(name)
    // The duplicate title resolves to the strict list, never the loose one.
    await expect(page.getByRole('radio', { name: /^Strict/ })).toBeChecked()

    await page.goBack()
    await expect(page).toHaveURL(/\/queue\?focus=reading-order#queue$/)
    await expect(row.getByTestId('reading-order-reference-link')).toHaveCount(2)

    await page.goForward()
    await expect(page).toHaveURL(new RegExp(`/reading-lists/${secondId}$`))
    followingReference = false
  }

  // A direct URL load uses the exact id, not a title or source lookup.
  await page.setViewportSize({ width: 1440, height: 900 })
  await page.goto(`/reading-lists/${firstId}`)
  await expect(page.getByRole('textbox', { name: 'Name', exact: true })).toHaveValue(name)
  await expect(page.getByRole('radio', { name: /^Loose/ })).toBeChecked()

  // A stale target reports a scoped error and never substitutes another list.
  const staleId = firstId + secondId + 1_000_000
  await page.goto(`/reading-lists/${staleId}`)
  await expect(page).toHaveURL(new RegExp(`/reading-lists/${staleId}$`))
  await expect(page.getByRole('alert').first()).toBeVisible()
  const staleNameField = page.getByRole('textbox', { name: 'Name', exact: true })
  if (await staleNameField.count()) {
    await expect(staleNameField).not.toHaveValue(name)
  }

  expect(mutatingNavigationCalls).toEqual([])
})

test('Roll reading boundaries follow the exact Reading List id from a comic', async ({ page }) => {
  const suffix = Date.now()
  const reader = { username: `rolllink${suffix}`, email: `rolllink${suffix}@example.com`, password: 'RollLinkTest123!' }
  const name = `Roll duplicate ${suffix}`
  const title = `Roll Linked ${suffix}`
  await registerUser(page, reader)
  const thread = await createThread(page, { title, issues_remaining: 1, total_issues: 1 })

  await page.goto('/reading-lists')
  await page.getByLabel('New custom CBL name').fill(name)
  await page.getByRole('button', { name: 'Create', exact: true }).click()
  await expect(page).toHaveURL(/\/reading-lists\/\d+$/)
  const firstId = Number(page.url().split('/').pop())
  expect(firstId).toBeGreaterThan(0)
  await page.getByLabel('Search issues for custom CBL').fill(title)
  await page.getByRole('button', { name: 'Find issues' }).click()
  await page.getByRole('button', { name: `${title} #1`, exact: false }).click()
  await page.getByRole('button', { name: 'Save custom CBL' }).click()
  await expect(page.locator('section[aria-labelledby="custom-cbl-heading"]').getByRole('status')).toContainText('Custom CBL saved.')

  await page.getByLabel('New custom CBL name').fill(name)
  await page.getByRole('button', { name: 'Create', exact: true }).click()
  await expect(page).not.toHaveURL(new RegExp(`/reading-lists/${firstId}$`))
  await expect(page).toHaveURL(/\/reading-lists\/\d+$/)
  const secondId = Number(page.url().split('/').pop())
  expect(secondId).not.toBe(firstId)
  await page.getByLabel('Search issues for custom CBL').fill(title)
  await page.getByRole('button', { name: 'Find issues' }).click()
  await page.getByRole('button', { name: `${title} #1`, exact: false }).click()
  await page.getByRole('radio', { name: /^Strict/ }).check()
  await page.getByRole('button', { name: 'Save custom CBL' }).click()
  await expect(page.locator('section[aria-labelledby="custom-cbl-heading"]').getByRole('status')).toContainText('Custom CBL saved.')

  const boundary = {
    thread_id: thread.id,
    state: 'available',
    summary: `${title} #1 is available next.`,
    next: {
      issue: {
        issue_id: 1,
        thread_id: thread.id,
        thread_title: title,
        issue_number: '1',
        label: `${title} #1`,
        reading_lists: [
          { list_id: firstId, name, mode: 'loose' },
          { list_id: secondId, name, mode: 'strict' },
        ],
      },
      editor: { kind: 'issue', label: `${title} #1`, thread_id: thread.id, issue_id: 1 },
    },
    blockers: [],
  }
  await page.route('**/v2/reading-boundaries', (route) =>
    route.fulfill({ json: { evaluator: 'enabled', threads: { [thread.id]: boundary } } }),
  )

  await gotoRollPage(page)
  await page.locator('#main-die-3d').click()
  await expect(page.getByTestId('rating-pillars-grid')).toBeVisible({ timeout: 20_000 })
  await page.getByTestId('reading-boundaries-button').click()
  const links = page.getByTestId('reading-order-reference-link')
  await expect(links).toHaveCount(2)
  expect(await links.allTextContents()).toEqual([name, name])
  expect(await links.evaluateAll((nodes) => nodes.map((node) => node.getAttribute('href')))).toEqual([
    `/reading-lists/${firstId}`,
    `/reading-lists/${secondId}`,
  ])

  await page.locator(`[data-testid="reading-order-reference-link"][href="/reading-lists/${secondId}"]`).click()
  await expect(page).toHaveURL(new RegExp(`/reading-lists/${secondId}$`))
  await expect(page.getByRole('radio', { name: /^Strict/ })).toBeChecked()
  await page.goBack()
  await expect(page.getByTestId('rating-pillars-grid')).toBeVisible()
})
