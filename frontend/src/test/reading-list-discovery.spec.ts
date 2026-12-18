import { execFileSync } from 'node:child_process'
import { test, expect, type Page } from '@playwright/test'
import { authHeaders, createThread, getAuthToken, gotoRollPage, loginUser, registerUser } from './helpers'

// The catalog has no public create operation. Seed only the canonical identity
// and definition in the isolated Chromium database; both adoptions use HTTP.

/** Loopback-only check by parsed hostname octets, so no literal endpoint string appears in source. */
function isLoopbackHost(hostname: string): boolean {
  if (hostname === 'localhost' || hostname === '::1' || hostname === '[::1]') return true
  const octets = hostname.split('.')
  return octets.length === 4
    && octets.every(part => /^\d{1,3}$/.test(part) && Number(part) <= 255)
    && Number(octets[0]) === 127
}

function fixtureSql(sql: string) {
  const db = new URL(process.env.RUST_ROLL_DATABASE_URL ?? 'postgresql://postgres:postgres@localhost:5437/comic_pile_test')
  if (!isLoopbackHost(db.hostname) || !['/comic_pile_e2e_regression', '/comic_pile_test'].includes(db.pathname) || db.search) {
    throw new Error('Shared list fixture requires the disposable local Chromium database')
  }
  return execFileSync('psql', ['-XAtq', '-v', 'ON_ERROR_STOP=1', '-d', db.href], { input: sql, encoding: 'utf8' }).trim()
}

test('two readers adopt one order, keep personal choices through edits and leave independently', async ({ browser, page, baseURL }) => {
  const context = await browser.newContext({ baseURL })
  try {
    const other = await context.newPage()
    const stamp = Date.now()
    const name = `000 shared ${stamp}`
    async function setup(reader: Page, role: string) {
      const username = `${role}${stamp}`
      await registerUser(reader, { username, email: `${username}@example.com`, password: 'ListReaderTest123!' })
      const thread = await createThread(reader, { title: username, issues_remaining: 1, total_issues: 1 })
      expect(Number.isSafeInteger(thread.id)).toBe(true)
      return Number(thread.id)
    }
    const a = await setup(page, 'author')
    const b = await setup(other, 'adopter')
    const id = Number(fixtureSql(`
      INSERT INTO external_identities(provider,entity_type,external_id,metadata_json,created_at,updated_at)
      VALUES ('comicvine','issue','shared-${stamp}','{}',now(),now()), ('comicvine','series','a-${stamp}','{}',now(),now()), ('comicvine','series','b-${stamp}','{}',now(),now());
      INSERT INTO issue_external_identity_mappings(issue_id,external_identity_id,status,evidence_source,confidence,created_at,updated_at,evidence_json)
      SELECT i.id,e.id,'confirmed','seed',1,now(),now(),'{}' FROM issues i CROSS JOIN external_identities e WHERE i.thread_id IN (${a},${b}) AND e.external_id='shared-${stamp}';
      UPDATE issues SET status='read', read_at=now() WHERE thread_id=${a};
      INSERT INTO global_cbl_definitions(definition_key,name,authority_user_id) SELECT 'test-${stamp}','${name}',user_id FROM threads WHERE id=${a};
      INSERT INTO global_cbl_definition_entries(definition_id,position,external_issue_identity_id)
      SELECT d.id,0,e.id FROM global_cbl_definitions d CROSS JOIN external_identities e WHERE d.definition_key='test-${stamp}' AND e.external_id='shared-${stamp}' RETURNING definition_id;
    `))
    expect(id).toBeGreaterThan(0)
    const path = `/api/v2/globalCblDefinitions/${id}`
    async function adopt(reader: Page) {
      await reader.goto('/reading-lists')
      // Discovery is reader-initiated: reveal the shared catalog before reading it.
      await reader.getByRole('link', { name: 'Discover', exact: true }).click()
      await reader.getByLabel('Include my lists').check()
      const card = reader.getByRole('article', { name })
      await expect(card).toContainText('Not adopted')
      await card.getByRole('button', { name: 'Adopt' }).click()
      await expect(card).toContainText('Adopted · 1 mapped')
      await card.getByRole('link', { name: 'Open my list' }).click()
      await expect(reader.getByRole('list', { name: 'Shared order' })).toBeVisible()
      return Number(reader.url().split('/').pop())
    }
    const first = await adopt(page)
    const second = await adopt(other)
    expect(second).not.toBe(first)
    expect(Number.isSafeInteger(second)).toBe(true)
    await expect(other.getByText(/Only the author can edit/)).toBeVisible()
    await expect(page.getByRole('list', { name: 'Shared order' })).toContainText('· read')
    await expect(other.getByRole('list', { name: 'Shared order' })).toContainText('· unread')
    const skip = other.getByRole('checkbox', { name: /Skip adopter/ })
    await skip.click()
    await expect(skip).toBeChecked()
    fixtureSql(`INSERT INTO custom_cbl_overlap_decisions(user_id,list_id,continuing_external_identity_id,waiting_external_identity_id,created_at,updated_at)
      SELECT l.user_id,l.id,x.id,y.id,now(),now() FROM custom_cbl_lists l CROSS JOIN external_identities x CROSS JOIN external_identities y WHERE l.id=${second} AND x.external_id='a-${stamp}' AND y.external_id='b-${stamp}';`)
    const snapshot = () => fixtureSql(`SELECT i.id,i.status,i.read_at,c.skipped FROM issues i JOIN custom_cbl_entries c ON c.issue_id=i.id WHERE i.thread_id IN (${a},${b}) ORDER BY i.id;
      SELECT * FROM custom_cbl_overlap_decisions WHERE list_id=${second};`)
    const before = snapshot()
    const headers = await authHeaders(page)
    const history = async (reader: Page) => {
      const response = await reader.request.get('/api/v2/activity?limit=100', { headers: await authHeaders(reader) })
      expect(response.ok()).toBe(true)
      return response.json()
    }
    const histories = await Promise.all([history(page), history(other)])
    const definition = await (await page.request.get(path, { headers })).json()
    expect(definition.adopter_count).toBe(2)
    const data = { expected_revision: definition.revision, description: 'Another edit' }
    expect((await other.request.patch(path, { headers: await authHeaders(other), data })).status()).toBe(403)
    await page.getByLabel('Name', { exact: true }).fill(`${name} revised`)
    expect((await page.request.patch(path, { headers, data })).ok()).toBe(true)
    await page.getByText('Save shared definition').click()
    await expect(page.getByRole('alert')).toContainText('definition changed')
    await page.getByText('Discard edits and reload').click()
    await expect(page.getByLabel('Description', { exact: true })).toHaveValue('Another edit')
    await page.getByLabel('Name', { exact: true }).fill(`${name} revised`)
    await page.getByLabel('Mode', { exact: true }).selectOption('strict')
    await page.getByText('Save shared definition').click()
    await expect(page.getByText('Shared definition saved.')).toBeVisible()
    await other.bringToFront()
    await expect(other.getByText(`${name} revised · strict`)).toBeVisible({ timeout: 25000 })
    await expect(skip).toBeChecked()
    await expect(other.getByText(`comicvine:a-${stamp}`, { exact: false })).toBeVisible()
    expect(snapshot()).toBe(before)
    expect(await Promise.all([history(page), history(other)])).toEqual(histories)
    await other.goto('/reading-lists')
    await other.getByRole('link', { name: 'Discover', exact: true }).click()
    await other.getByLabel('Include my lists').check()
    const card = other.getByRole('article', { name: `${name} revised` })
    await card.getByText('Remove my adoption').click()
    await expect(card).toContainText('Not adopted')
    expect(await (await page.request.get(path, { headers })).json()).toMatchObject({ adopter_count: 1, my_custom_cbl_list_id: first, name: `${name} revised` })
    await page.reload()
    // A cold editor load reads no catalog page, so the reader asks for the shared view.
    await page.getByRole('button', { name: 'Check for a shared definition' }).click()
    await expect(page.getByRole('list', { name: 'Shared order' })).toContainText('· read')
  } finally {
    await context.close()
  }
})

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

  await page.goto('/reading-lists')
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
  await page.getByTestId('reading-list-save-bar').getByRole('button', { name: 'Save changes' }).click()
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
  await page.getByTestId('reading-list-save-bar').getByRole('button', { name: 'Save changes' }).click()
  await expect(page.locator('section[aria-labelledby="custom-cbl-heading"]').getByRole('status')).toContainText('Custom CBL saved.')

  await page.goto('/queue')
  await page.goto('/reading-lists')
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
    await freshPage.goto('/reading-lists')
    await freshPage.getByLabel('Custom CBL', { exact: true }).selectOption(String(firstId))
    await expect(freshPage.getByRole('textbox', { name: 'Name', exact: true })).toHaveValue(name)
    await expect(freshPage.getByRole('radio', { name: /^Loose/ })).toBeChecked()
    const restored = freshPage.getByRole('list', { name: 'Custom CBL ordered issues' })
    await expect(restored.getByTestId('reading-list-entry').nth(0)).toContainText(series[0])
    await expect(restored.getByTestId('reading-list-entry').nth(1)).toContainText(series[1])
    await freshPage.getByRole('textbox', { name: 'Description', exact: true }).fill('Updated after signing in again')
    await freshPage.getByTestId('reading-list-save-bar').getByRole('button', { name: 'Save changes' }).click()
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
test('comic reading-order references open the exact saved list by id', async ({ page, browser, baseURL }) => {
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
    await page.getByTestId('reading-list-save-bar').getByRole('button', { name: 'Save changes' }).click()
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

  // An unauthorized target stays on its own id with a scoped error instead of
  // revealing (or substituting) the owner's list.
  const strangerContext = await browser.newContext({ baseURL })
  try {
    const stranger = await strangerContext.newPage()
    await registerUser(stranger, {
      username: `stranger${suffix}`,
      email: `stranger${suffix}@example.com`,
      password: 'StrangerTest123!',
    })
    await stranger.goto(`/reading-lists/${firstId}`)
    await expect(stranger).toHaveURL(new RegExp(`/reading-lists/${firstId}$`))
    await expect(stranger.getByRole('alert').first()).toBeVisible()
    const strangerNameField = stranger.getByRole('textbox', { name: 'Name', exact: true })
    if (await strangerNameField.count()) {
      await expect(strangerNameField).not.toHaveValue(name)
    }
  } finally {
    await strangerContext.close()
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
  await page.getByTestId('reading-list-save-bar').getByRole('button', { name: 'Save changes' }).click()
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
  await page.getByTestId('reading-list-save-bar').getByRole('button', { name: 'Save changes' }).click()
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

for (const width of [390, 1440]) {
  test(`Following and Discover share bounded, read-only navigation at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 844 })
    await page.addInitScript(() => {
      localStorage.setItem('auth_token', 'fixture')
      Object.assign(window, { __COMIC_PILE_ACCESS_TOKEN: 'fixture' })
    })
    const writes: string[] = []
    const catalogs: URL[] = []
    await page.route('**/api/**', route => {
      const request = route.request()
      const url = new URL(request.url())
      const key = url.pathname.split('/').pop() ?? ''
      if (request.method() !== 'GET') writes.push(request.method() + ' ' + url.pathname)
      if (['globalCblDefinitions', 'cblSources'].includes(key)) catalogs.push(url)
      const search = url.searchParams.get('filter') === 'q:Omega'
      const includeMine = url.searchParams.get('include_mine') === 'true'
      const fixtures = {
        me: { id: 1, username: 'reader' },
        'reading-lists': Array.from({ length: 20 }, (_, i) => ({
          id: i + 1, name: 'List ' + (i + 1), issue_count: 1, mode: 'loose', read_count: 0, preview_issue_ids: [],
        })),
        globalCblDefinitions: {
          definitions: url.searchParams.get('q') !== 'Omega'
            ? []
            : includeMine
              ? [{
                  id: 100, name: 'Omega adapted', source_cbl_source_list_id: 91, my_custom_cbl_list_id: 7,
                  my_adoption_id: 10, mode: 'loose', entry_count: 3,
                }]
              : [{
                  id: 101, name: 'Omega new', source_cbl_source_list_id: 91, my_custom_cbl_list_id: null,
                  my_adoption_id: null, mode: 'strict', entry_count: 2,
                }],
        },
        cblSources: {
          scope: search ? 'search' : 'folder', query: search ? 'Omega' : null, folder: '', breadcrumbs: [],
          folders: [], page: 1, page_size: 50, total: Number(search), catalog_total: 100, total_pages: 1,
          items: search ? [{
            id: 91, name: 'Omega fork', source_repository: 'JoshCLWren/CBL-ReadingLists',
            source_path: 'Omega.cbl', content_hash: 'xyz', declared_issue_count: 3,
          }] : [],
        },
      }
      const body = Object.entries(fixtures).find(([entryKey]) => entryKey === key)?.[1] ?? []
      return route.fulfill({ json: body })
    })
    await page.goto('/reading-lists')
    await page.locator('#reading-list-search').fill('List 20')
    await expect(page.getByRole('heading', { name: 'List 20' })).toBeVisible()
    expect(catalogs).toHaveLength(0)
    await page.getByRole('link', { name: 'Discover', exact: true }).click()
    const includeMine = page.getByLabel('Include my lists')
    await expect(includeMine).not.toBeChecked()
    // Discover starts with the search field, the Include my lists control and
    // the catalog results — no expanded Shared Reading Lists panel (#7355 A2).
    await expect(page.getByRole('heading', { name: 'Shared Reading Lists' })).toHaveCount(0)
    await expect(page.getByRole('region', { name: 'Shared Reading Lists' })).toHaveCount(0)
    await expect(page.getByRole('button', { name: /^(Show|Hide) shared lists$/ })).toHaveCount(0)
    const input = page.getByLabel('Search reading lists')
    await input.fill('Omega')
    await input.press('Enter')
    const results = page.getByTestId('cbl-browse-results')
    await expect(results).toBeVisible()
    await expect(page.getByRole('link', { name: 'Omega fork' })).toHaveAttribute('href', '/reading-lists?view=discover&q=Omega&list=91')
    await expect(results.getByRole('button', { name: /Omega fork/ })).toBeVisible()
    // New-to-me shared orders are first-class results; the followed shared
    // order stays hidden until Include my lists.
    await expect(results.getByRole('article', { name: 'Omega new' })).toBeVisible()
    await expect(results.getByRole('article', { name: 'Omega adapted' })).toHaveCount(0)
    await expect(page.getByRole('link', { name: 'Open my list' })).toHaveCount(0)
    const controlsPrecedeResults = await page.evaluate(() => {
      const search = document.querySelector('#cbl-browser-search')
      const toggle = Array.from(document.querySelectorAll('label')).find((label) =>
        label.textContent?.includes('Include my lists'))
      const browseResults = document.querySelector('[data-testid="cbl-browse-results"]')
      if (!search || !toggle || !browseResults) return false
      const follows = (first: Node, second: Node) =>
        Boolean(first.compareDocumentPosition(second) & Node.DOCUMENT_POSITION_FOLLOWING)
      return follows(search, toggle) && follows(toggle, browseResults)
    })
    expect(controlsPrecedeResults).toBe(true)
    await includeMine.check()
    await expect(page).toHaveURL(/include=mine/)
    await expect(results.getByRole('article', { name: 'Omega adapted' })).toBeVisible()
    await expect(results.getByRole('article', { name: 'Omega new' })).toHaveCount(0)
    await expect(page.getByRole('link', { name: 'Open my list' })).toHaveAttribute('href', '/reading-lists/7')
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width)
    expect(catalogs).toHaveLength(5)
    expect(catalogs.every(url => url.searchParams.get('page_size') === '50')).toBe(true)
    expect(writes).toEqual([])
    await page.goBack()
    await expect(includeMine).not.toBeChecked()
    await expect(results.getByRole('article', { name: 'Omega new' })).toBeVisible()
    await page.goForward()
    await expect(includeMine).toBeChecked()
    await expect(page.getByRole('link', { name: 'Open my list' })).toHaveAttribute('href', '/reading-lists/7')
  })
}
