/**
 * Issue #6733 browser acceptance for the viewport-persistent Reading List save bar.
 *
 * Deterministic HTTP fixtures keep this browser-only: a synthetic 130-entry,
 * five-page Ultimate Universe list with a 23-entry Ultimate Black Panther
 * series. No real collection is mutated.
 */
import { expect, test, type Page } from '@playwright/test'
import type { CustomCBL, CustomCBLWrite } from '../services/api-custom-cbl'
import {
  makeUltimateUniverseList,
  UBP_THREAD_ID,
  ULTIMATE_UNIVERSE_LIST_ID,
  ULTIMATE_UNIVERSE_LIST_NAME,
  ubpEntryIds,
} from '../unit/fixtures/ultimateUniverseConfirmation'

const LIST_PATH = `/api/v2/reading-lists/${ULTIMATE_UNIVERSE_LIST_ID}`

function readerFor(list: CustomCBL) {
  return {
    entries: list.entries.map((entry) => ({
      ...entry,
      availability: entry.status === 'read' ? 'read' : entry.skipped ? 'excluded' : 'available',
      explanation: null,
    })),
  }
}

async function mockApis(page: Page, state: { list: CustomCBL; writes: CustomCBLWrite[] }) {
  await page.addInitScript(() => localStorage.setItem('auth_token', 'issue-6733-fixture-token'))
  await page.route('**/api/**', async (route) => {
    const request = route.request()
    const path = new URL(request.url()).pathname
    const json = (body: unknown, status = 200) =>
      route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) })

    if (path.endsWith('/auth/me')) {
      return json({ id: 1, username: 'save-bar-qa', email: 'qa@example.invalid', is_admin: false })
    }
    if (path.endsWith('/auth/csrf')) return json({ csrf_token: 'fixture-csrf' })
    if (path.endsWith('/auth/refresh')) {
      return json({ access_token: 'issue-6733-fixture-token', refresh_token: 'fixture-refresh' })
    }
    if (path.endsWith('/queue-exclusions/status:check')) {
      return json({ excluded_thread_ids: [], active_thread_ids: [] })
    }
    if (request.method() === 'POST' && path.endsWith('/issues/cards')) {
      return json({ items: [] })
    }
    if (path.endsWith(`${LIST_PATH}/reader`)) return json(readerFor(state.list))
    if (path.endsWith(`${LIST_PATH}/replacement-snapshots/latest`)) {
      return json({ detail: 'No reversible replacement' }, 404)
    }
    if (path === LIST_PATH && request.method() === 'GET') return json(state.list)
    if (path === LIST_PATH && request.method() === 'PUT') {
      // SAFETY: the editor under test sends its CustomCBLWrite draft as the PUT body; the
      // assertions below read only fields of that write.
      const body = request.postDataJSON() as CustomCBLWrite
      state.writes.push(body)
      state.list = {
        ...state.list,
        updated_at: '2026-12-13T00:00:00Z',
        entries: state.list.entries.map((entry) => ({
          ...entry,
          skipped: body.entry_intents?.[entry.issue_id]?.skipped ?? entry.skipped,
        })),
      }
      return json(state.list)
    }
    if (path.endsWith('/reading-lists')) {
      return json([{
        id: state.list.id,
        name: state.list.name,
        description: state.list.description,
        mode: state.list.mode,
        issue_count: state.list.issue_count,
        updated_at: state.list.updated_at,
      }])
    }
    if (path.endsWith('/globalCblDefinitions')) return json({ definitions: [], next_page_token: null })
    if (path.endsWith('/reading-graph')) {
      return json({
        status: 'ok', cycles: [], cyclic_issue_ids: [], repairs: [],
        affected_lists: [], affected_threads: [], unresolved_reference_count: 0,
      })
    }
    if (path.includes('/tags/effective/')) {
      return json({ target_type: 'Issue', target_id: 0, direct_tags: [], effective_tags: [] })
    }
    if (path.includes('/tags')) return json({ tags: [] })
    if (path.includes('/queue')) return json([])
    if (path.endsWith('/reader-context')) return json(null)
    return json({})
  })
}

test('page-2 series skip keeps Save changes in viewport and persists one full-draft write', async ({ page }) => {
  const original = makeUltimateUniverseList()
  const writes: CustomCBLWrite[] = []
  const state = { list: original, writes }
  await page.setViewportSize({ width: 390, height: 844 })
  await mockApis(page, state)
  await page.goto(`/reading-lists/${ULTIMATE_UNIVERSE_LIST_ID}`, { waitUntil: 'domcontentloaded' })
  await expect(page.getByRole('heading', { name: 'Edit Reading List' })).toBeVisible()
  await expect(page.getByTestId('reading-list-save-bar')).toBeVisible()
  await expect(page.getByTestId('reading-list-save-status')).toHaveText('Saved')

  // The reported walkthrough was on page 2 of a five-page 130-entry list.
  const navigation = page.getByLabel('Reading List navigation')
  await navigation.getByRole('button', { name: 'Next 30' }).click()
  await expect(navigation.getByRole('button', { name: 'Previous 30' })).toBeEnabled()

  await page.getByLabel('Skip Ultimate Black Panther series in this list').click()
  const bar = page.getByTestId('reading-list-save-bar')
  const save = bar.getByTestId('reading-list-save-button')
  await expect(bar.getByTestId('reading-list-save-status')).toHaveText('Unsaved changes')
  await expect(save).toBeEnabled()
  await expect(save).toBeInViewport({ ratio: 1 })

  // Phone: the bar sits above the fixed bottom navigation, not behind it.
  const phoneBar = await bar.boundingBox()
  const mobileNav = await page.getByRole('navigation', { name: 'Mobile navigation' }).boundingBox()
  expect(phoneBar).not.toBeNull()
  expect(mobileNav).not.toBeNull()
  expect(phoneBar!.y + phoneBar!.height).toBeLessThanOrEqual(mobileNav!.y + 1)

  // Tablet: the floating bar remains fully in view above the content.
  await page.setViewportSize({ width: 820, height: 1180 })
  await expect(save).toBeInViewport({ ratio: 1 })

  // Desktop: the floating bar stays in view and clear of the sidebar.
  await page.setViewportSize({ width: 1440, height: 900 })
  await expect(save).toBeInViewport({ ratio: 1 })
  const desktopBar = await bar.boundingBox()
  const sidebar = await page.getByRole('navigation', { name: 'Desktop navigation' }).boundingBox()
  expect(desktopBar).not.toBeNull()
  expect(sidebar).not.toBeNull()
  expect(desktopBar!.x).toBeGreaterThanOrEqual(sidebar!.x + sidebar!.width)

  // The clearance at the end of the editor lets the final controls scroll above the bar.
  await page.evaluate(() => {
    const root = document.getElementById('root')
    if (root) root.scrollTop = root.scrollHeight
  })
  const lastAction = await page.getByRole('button', { name: 'Delete', exact: true }).boundingBox()
  const clearanceBar = await bar.boundingBox()
  expect(lastAction).not.toBeNull()
  expect(clearanceBar).not.toBeNull()
  expect(lastAction!.y + lastAction!.height).toBeLessThanOrEqual(clearanceBar!.y + 1)

  await save.click()
  await expect(bar.getByTestId('reading-list-save-status')).toHaveText('Saved')
  // Saving does not reset the selected page.
  await expect(navigation.getByRole('button', { name: 'Previous 30' })).toBeEnabled()
  expect(state.writes).toHaveLength(1)
  const write = state.writes[0]!
  expect(write.issue_ids).toEqual(original.entries.map((entry) => entry.issue_id))
  expect(write.expected_updated_at).toBe(original.updated_at)
  const ubpIds = ubpEntryIds(original)
  expect(ubpIds).toHaveLength(23)
  for (const issueId of ubpIds) expect(write.entry_intents?.[issueId]?.skipped).toBe(true)
  const untouched = original.entries.find((entry) => entry.thread_id !== UBP_THREAD_ID)!
  expect(write.entry_intents?.[untouched.issue_id]?.skipped).toBe(false)

  // Reopen from the server state: the series skip persisted, unrelated series did not.
  await page.reload({ waitUntil: 'domcontentloaded' })
  await expect(page.getByLabel('Skip Ultimate Black Panther series in this list')).toBeChecked()
  await expect(page.getByLabel('Skip The Ultimates series in this list')).not.toBeChecked()
  await expect(page.getByTestId('reading-list-save-status')).toHaveText('Saved')
})
