import { expect, test } from './fixtures'
import { openRollPage } from './rollStageFixtures'

test('the offered comic has one Manage menu for administrative actions', async ({ page }, info) => {
  const viewport = page.viewportSize()
  if (!viewport) throw new Error('Audit requires a viewport')
  let release!: () => void
  const held = new Promise<void>(resolve => { release = resolve })
  await openRollPage(page, viewport, { value: 6 }, {
    identityByIssue: { 10: { threadId: 1, title: 'Stage Comic 1', comicVineIssueId: '34567' } },
    offers: [{ threadId: 1, issueId: 10, title: 'Stage Comic 1', issueNumber: '1', result: 1 }],
  })
  await page.route('**/api/v2/roll/offer', async route => { await held; await route.fallback() })
  const excluded: number[][] = []
  const deletes: string[] = []
  page.on('request', req => {
    if (req.method() === 'DELETE') deletes.push(new URL(req.url()).pathname)
  })
  await page.route('**/api/v2/queue-exclusions', route => {
    excluded.push(route.request().postDataJSON().thread_ids)
    return route.fulfill({ json: { excluded_thread_ids: [1] } })
  })
  await page.route('**/api/v2/comicvine/search/series**', route => route.fulfill({ json: {
    query: 'Stage Comic 1', results: [], total_available: 0, offset: 0, limit: 20,
    has_more: false, next_offset: null,
  } }))
  await page.clock.install()
  const request = page.waitForRequest(r => new URL(r.url()).pathname.endsWith('/roll/offer'))
  await page.getByTestId('main-die-3d').click()
  await request
  const start = await page.evaluate(() => performance.now())
  await page.clock.runFor(2000)
  const offer = page.getByRole('region', { name: 'Your next comic' })
  await expect(offer).toHaveCount(0)
  const released = await page.evaluate(() => performance.now())
  release()
  const manage = offer.getByRole('button', { name: 'Manage', exact: true })
  await expect(manage).toBeVisible()
  const shown = await page.evaluate(() => performance.now())
  expect(released - start).toBeGreaterThanOrEqual(2000)
  await info.attach('offer-timing.json', { body: JSON.stringify({ start, released, shown, viewport }), contentType: 'application/json' })
  await expect(page.getByRole('button', { name: 'Manage', exact: true })).toHaveCount(1)
  await expect(page.getByText(/ComicVine #34567/i)).toHaveCount(0)
  await expect(page.getByRole('button', { name: /change comicvine mapping|remove comicvine mapping|edit tags|comic corrections/i })).toHaveCount(0)
  await manage.click()
  const menu = page.getByRole('menu', { name: 'Manage' })
  const providerLink = menu.getByRole('menuitem', { name: 'View on ComicVine' })
  await expect(providerLink).toBeVisible()
  await expect(providerLink).toHaveAttribute('href', /4000-34567/)
  await expect(providerLink).not.toHaveText(/34567/)
  for (const name of ['Change ComicVine match', 'Edit tags', 'Remove from My Comics', 'Stop reading this series', 'Pick manually']) {
    await expect(menu.getByRole('menuitem', { name, exact: true })).toBeEnabled()
  }
  const change = menu.getByRole('menuitem', { name: 'Change ComicVine match' })
  await change.click()
  const mappingDialog = page.getByRole('dialog', { name: /ComicVine/i })
  await expect(mappingDialog).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(mappingDialog).toHaveCount(0)
  await manage.click()
  await menu.getByRole('menuitem', { name: 'Edit tags' }).click()
  const editor = page.getByRole('dialog', { name: /tags/i })
  await expect(editor).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(editor).toHaveCount(0)
  await manage.click()
  await menu.getByRole('menuitem', { name: 'Remove ComicVine match' }).click()
  const unlink = page.getByRole('dialog', { name: 'Remove ComicVine match?' })
  await expect(unlink).toBeVisible()
  await unlink.getByRole('button', { name: 'Cancel' }).click()
  await manage.click()
  await menu.getByRole('menuitem', { name: 'Remove from My Comics' }).click()
  const confirm = page.getByRole('dialog', { name: 'Remove from My Comics', exact: true })
  await expect(confirm).toContainText('Stage Comic 1')
  expect(excluded).toEqual([])
  await confirm.getByRole('button', { name: 'Cancel' }).click()
  await expect(manage).toBeVisible()
  expect(excluded).toEqual([])
  await manage.click()
  await menu.getByRole('menuitem', { name: 'Remove from My Comics' }).click()
  const response = page.waitForResponse(r => r.request().method() === 'POST' && new URL(r.url()).pathname === '/api/v2/queue-exclusions')
  await confirm.getByRole('button', { name: 'Remove from My Comics' }).click()
  expect((await response).ok()).toBe(true)
  await expect(offer).toHaveCount(0)
  await expect(page.getByTestId('main-die-3d')).toBeVisible()
  await expect(page.getByTestId('main-die-3d')).toBeEnabled()
  expect(excluded).toEqual([[1]])
  expect(deletes).toEqual([])
})
