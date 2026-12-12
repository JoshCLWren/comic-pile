import { execFileSync } from 'node:child_process'
import { test, expect, type Page } from '@playwright/test'
import { authHeaders, createThread, getAuthToken, loginUser, registerUser } from './helpers'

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
      await reader.getByRole('button', { name: 'Show shared lists' }).click()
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
      const response = await reader.request.get('/api/v2/readingSessions', { headers: await authHeaders(reader) })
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
    await other.getByRole('button', { name: 'Show shared lists' }).click()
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
