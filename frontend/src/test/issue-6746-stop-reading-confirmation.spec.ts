import { test, expect } from '@playwright/test'
import { getAuthToken, registerUser } from './helpers'

/**
 * Issue #6746: the unified Stop reading confirmation must be one compact,
 * meaningful step reachable without scrolling at desktop and phone widths.
 * The abandonment preview/commit/restore calls are served at the browser
 * boundary (#6745's canonical operations are not part of this deployment
 * lane yet); everything else — registration, the Reading List, the editor
 * page and the dialog itself — is the real application over the real API.
 */
for (const viewport of [{ width: 1280, height: 900 }, { width: 390, height: 844 }]) {
  test(`Stop reading confirmation fits the viewport without scrolling at ${viewport.width}px`, async ({ page }, testInfo) => {
    await page.setViewportSize(viewport)
    const suffix = `${Date.now()}${viewport.width}`
    await registerUser(page, { username: `stopread${suffix}`, email: `stopread${suffix}@example.com`, password: 'StopReadTest123!' })
    const token = await getAuthToken(page)
    expect(token).toBeTruthy()
    const csrfResponse = await page.request.get('/api/v2/auth/csrf', { headers: { Authorization: `Bearer ${token}` } })
    expect(csrfResponse.ok()).toBeTruthy()
    // SAFETY: the auth endpoint supplies the CSRF token for these local fixture writes.
    const csrf = await csrfResponse.json() as { csrf_token: string }
    const headers = { Authorization: `Bearer ${token}`, 'X-CSRF-Token': csrf.csrf_token }

    const listResponse = await page.request.post('/api/v2/reading-lists', { headers, data: {
      name: `Stop Reading QA ${suffix}`,
      issue_ids: [],
    } })
    expect(listResponse.ok(), await listResponse.text()).toBeTruthy()
    // SAFETY: successful list creation returns its numeric ID.
    const list = await listResponse.json() as { id: number }

    let commitCount = 0
    await page.route('**/abandonment-previews', async (route) => {
      const listId = Number(route.request().url().match(/reading-lists\/(\d+)\//)?.[1] ?? list.id)
      await route.fulfill({
        contentType: 'application/json',
        body: JSON.stringify({
          list_id: listId,
          list_name: `Stop Reading QA ${suffix}`,
          mode: 'whole_list',
          anchor_issue_id: null,
          scope_hash: 'hash-qa',
          affected_series_count: 18,
          unread_issue_count: 147,
          whole_series_count: 16,
          issue_scoped_count: 2,
          protected_series_count: 2,
          protected_issue_count: 20,
          affected_personal_lists: [
            { id: listId, name: `Stop Reading QA ${suffix}`, is_source: true, shared_issue_count: 0 },
            { id: 77, name: 'Elsewhere', is_source: false, shared_issue_count: 3 },
          ],
        }),
      })
    })
    await page.route('**/abandonments/**', async (route) => {
      await route.fulfill({
        contentType: 'application/json',
        body: JSON.stringify({
          id: 44,
          list_id: list.id,
          mode: 'whole_list',
          anchor_issue_id: null,
          status: route.request().method() === 'DELETE' ? 'restored' : 'committed',
          scope_hash: 'hash-qa',
          queue_exclusion_group_id: 12,
          created_at: '2026-12-13T00:00:00Z',
          restored_at: null,
          idempotent: false,
          excluded_thread_ids: Array.from({ length: 18 }, (_, index) => 2001 + index),
          excluded_issue_ids: Array.from({ length: 147 }, (_, index) => 9001 + index),
          skipped_entry_ids: Array.from({ length: 127 }, (_, index) => 7001 + index),
        }),
      })
    })
    await page.route('**/abandonments', async (route) => {
      commitCount += 1
      await route.fulfill({
        contentType: 'application/json',
        body: JSON.stringify({
          id: 44,
          list_id: list.id,
          mode: 'whole_list',
          anchor_issue_id: null,
          status: 'committed',
          scope_hash: 'hash-qa',
          queue_exclusion_group_id: 12,
          created_at: '2026-12-13T00:00:00Z',
          restored_at: null,
          idempotent: false,
          excluded_thread_ids: Array.from({ length: 18 }, (_, index) => 2001 + index),
          excluded_issue_ids: Array.from({ length: 147 }, (_, index) => 9001 + index),
          skipped_entry_ids: Array.from({ length: 127 }, (_, index) => 7001 + index),
        }),
      })
    })

    await page.goto(`/reading-lists/${list.id}`)
    const trigger = page.getByRole('button', { name: 'Abandon remaining list' })
    await expect(trigger).toBeVisible()
    await trigger.click()

    const dialog = page.getByTestId('stop-reading-dialog')
    await expect(dialog).toBeVisible()
    await expect(dialog.getByText(/18 series · 147 unread issues will stop/)).toBeVisible()
    await expect(dialog.getByText(/Scope: 16 series stop everywhere \(whole-series\) · 2 series stop only in this list \(issue-scoped\)/)).toBeVisible()
    await expect(dialog.getByText(/Those stay protected/)).toBeVisible()
    await expect(dialog.getByText(/20 unread issues in those series stay protected/)).toBeVisible()
    await expect(dialog.getByTestId('confirm-stop-reading')).toHaveText('Stop in this list only')

    // No scrolling: the whole dialog and its confirm action sit inside the
    // viewport as rendered, before any scroll-into-view action is taken.
    // Poll the box so the assertion measures the settled dialog rather than
    // the Modal's slide-up animation frame.
    const confirm = dialog.getByTestId('confirm-stop-reading')
    await expect(confirm).toBeEnabled()
    await expect.poll(async () => {
      const box = await dialog.boundingBox()
      return box ? box.y >= 0 && box.y + box.height <= viewport.height : false
    }, { timeout: 10000 }).toBe(true)
    await expect.poll(async () => {
      const box = await confirm.boundingBox()
      return box ? box.y >= 0 && box.y + box.height <= viewport.height : false
    }, { timeout: 10000 }).toBe(true)
    await page.screenshot({ path: testInfo.outputPath(`stop-reading-confirm-${viewport.width}px.png`), fullPage: false })

    // Cancel writes nothing.
    await dialog.getByRole('button', { name: 'Cancel' }).click()
    await expect(dialog).toBeHidden()
    expect(commitCount).toBe(0)

    // Confirm commits exactly once and offers the grouped restore.
    await trigger.click()
    await expect(dialog).toBeVisible()
    await dialog.getByTestId('confirm-stop-reading').click()
    await expect(page.getByText(/Abandoned the remaining/)).toBeVisible()
    expect(commitCount).toBe(1)
    await page.getByRole('button', { name: 'Restore' }).click()
    await expect(page.getByText(/Restored\. The abandoned list participation is back/)).toBeVisible()
  })
}
