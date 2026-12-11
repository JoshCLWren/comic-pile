import { expect, test } from './fixtures'
import { createThread, getAuthToken, loginUser, registerUser } from './helpers'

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

test('two readers adopt one shared definition independently and removal is scoped', async ({ browser, baseURL }) => {
  const definition = {
    id: 77,
    definition_key: 'src:77',
    name: 'Shared Event Order',
    description: 'Canonical shared order',
    mode: 'strict',
    authority_user_id: 999,
    is_authority: false,
    authority_custom_cbl_list_id: null,
    source_cbl_source_list_id: 10,
    source_revision_sha: 'rev-1',
    source_content_hash: 'hash-1',
    revision: '1',
    created_at: '2026-01-01T00:00:00Z',
    updated_at: '2026-01-01T00:00:00Z',
    entry_count: 3,
    adopter_count: 0,
    my_adoption_id: null,
    my_custom_cbl_list_id: null,
    my_resolved_entry_count: 0,
    my_unresolved_reference_count: 0,
  }

  const makeReader = async (name: string, listId: number) => {
    const context = await browser.newContext({ baseURL })
    const page = await context.newPage()
    const state = { adopted: false, adoptionId: listId + 1000 }
    // The spec is stubbed end to end, so it must also answer the auth bootstrap:
    // /cbl-sources sits behind ProtectedRoute, and an unstubbed /auth/me would 401
    // against a reachable API, rotate the refresh session, and redirect to /login
    // before the shared-definition panel ever renders. Seed a per-reader token and
    // stub /auth/me with a synthetic user so every lane (stubbed or API-backed)
    // keeps the reader authenticated.
    const token = `shared-cbl-reader-${listId}`
    await page.addInitScript((seed: string) => {
      localStorage.setItem('auth_token', seed)
      // SAFETY: the api client reads this explicit test token slot on Window.
      const tokenHost = window as Window & { __COMIC_PILE_ACCESS_TOKEN?: string }
      tokenHost.__COMIC_PILE_ACCESS_TOKEN = seed
    }, token)
    // The real client attaches a CSRF token to mutating requests; stub the check so the
    // adopt POST is allowed to reach the stubbed definition endpoints.
    await page.route(/\/api\/v2\/auth\/csrf$/, (route) =>
      route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({ csrf_token: 'test-csrf' }),
      }),
    )
    await page.route(/\/api\/v2\/auth\/me(?:\?|$)/, (route) =>
      route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          id: listId,
          username: `shared-cbl-reader-${listId}`,
          email: `shared-cbl-reader-${listId}@example.com`,
          is_admin: false,
        }),
      }),
    )
    await page.route(/\/api\/v2\/globalCblDefinitions/, (route) => {
      const url = route.request().url()
      if (/\/api\/v2\/globalCblDefinitions\/77\/adoptions$/.test(url) && route.request().method() === 'POST') {
        state.adopted = true
        return route.fulfill({
          status: 201,
          contentType: 'application/json',
          body: JSON.stringify({
            definition_id: 77,
            adoption_id: state.adoptionId,
            custom_cbl_list_id: listId,
            already_adopted: false,
            participation: { id: listId, name: definition.name, mode: definition.mode, updated_at: '2026-01-01T00:00:00Z' },
            my_unresolved_references: [],
          }),
        })
      }
      if (/\/api\/v2\/globalCblDefinitions\/77\/adoptions\/\d+$/.test(url) && route.request().method() === 'DELETE') {
        state.adopted = false
        return route.fulfill({ status: 204, body: '' })
      }
      if (/\/api\/v2\/globalCblDefinitions$/.test(url.split('?')[0]) && route.request().method() === 'GET') {
        return route.fulfill({
          status: 200,
          contentType: 'application/json',
          body: JSON.stringify({
            definitions: [{
              ...definition,
              adopter_count: state.adopted ? 1 : 0,
              my_adoption_id: state.adopted ? state.adoptionId : null,
              my_custom_cbl_list_id: state.adopted ? listId : null,
              my_resolved_entry_count: state.adopted ? 3 : 0,
              my_unresolved_reference_count: 0,
            }],
            next_page_token: null,
          }),
        })
      }
      return route.fallback()
    })
    // Stub catalog endpoints so the page renders without backend.
    await page.route(/\/api\/v2\/cblSources(?:\/|\?|$)/, (route) => {
      const url = route.request().url()
      if (url.includes('/adoption-preview') || url.includes('/reading-graph-preview')) return route.fallback()
      return route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({ scope: 'folder', folder: '', query: null, breadcrumbs: [{ name: 'All CBLs', path: '' }], folders: [], items: [], page: 1, page_size: 50, total: 0, catalog_total: 0, total_pages: 1, has_next: false, has_previous: false }),
      })
    })
    await page.route(/\/api\/v2\/reading-lists(?:\?|$)/, (route) =>
      route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify([]) }),
    )
    return { context, page, state, name }
  }

  const readerA = await makeReader('A', 501)
  const readerB = await makeReader('B', 601)
  try {
    for (const reader of [readerA, readerB]) {
      await reader.page.goto('/cbl-sources')
      await expect(reader.page.getByTestId('shared-cbl-definition-77')).toBeVisible()
      await expect(reader.page.getByTestId('shared-cbl-definition-77-adoption-state')).toContainText('Not adopted')
      await reader.page.getByTestId('shared-cbl-definition-77-adopt').click()
      await expect(reader.page.getByTestId('shared-cbl-definition-77-adoption-state')).toContainText('Adopted')
      await expect(reader.page.getByTestId('shared-cbl-definition-77-remove')).toBeVisible()
    }

    // Independent enrollments: each reader has their own participation list link.
    await expect(readerA.page.getByRole('link', { name: 'Open my list' })).toHaveAttribute('href', '/reading-lists/501')
    await expect(readerB.page.getByRole('link', { name: 'Open my list' })).toHaveAttribute('href', '/reading-lists/601')

    // Remove A's adoption only; definition remains and B is unchanged.
    await readerA.page.getByTestId('shared-cbl-definition-77-remove').click()
    await expect(readerA.page.getByTestId('shared-cbl-definition-77-adoption-state')).toContainText('Not adopted')
    await expect(readerA.page.getByTestId('shared-cbl-definition-77-adopt')).toBeVisible()
    await expect(readerA.page.getByTestId('shared-cbl-definitions-message')).toContainText('other readers are unchanged')

    await readerB.page.reload()
    await expect(readerB.page.getByTestId('shared-cbl-definition-77')).toBeVisible()
    await expect(readerB.page.getByTestId('shared-cbl-definition-77-adoption-state')).toContainText('Adopted')
    await expect(readerB.page.getByRole('link', { name: 'Open my list' })).toHaveAttribute('href', '/reading-lists/601')
  } finally {
    await readerA.context.close()
    await readerB.context.close()
  }
})
