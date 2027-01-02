/**
 * Reading List save-bar walkthrough (#6927, parent #6733).
 *
 * The owner-reported flow: on page 2 of a 130-entry list, toggling the
 * Ultimate Black Panther whole-series skip checkbox must leave "Save
 * changes" inside the viewport with a visible dirty status, send the skip
 * intents in one confirmed save, persist across reopening, and keep
 * failure, confirmation, discard and clean/dirty transitions truthful.
 * The API is fully mocked over the owned synthetic Ultimate Universe
 * fixture (130 entries, five pages of 30, a 23-entry UBP series), so no
 * real collection is touched.
 */
import { expect, test, type Page } from '@playwright/test'
import type {
  CustomCBL,
  CustomCBLWrite,
  ReadingListPredecessorChange,
} from '../services/api-custom-cbl'
import {
  makeSeriesSkipChanges,
  makeUltimateUniverseList,
  UBP_SERIES,
  UBP_THREAD_ID,
  ULTIMATE_UNIVERSE_LIST_ID,
  ubpEntryIds,
} from '../unit/fixtures/ultimateUniverseConfirmation'

const LIST_ID = ULTIMATE_UNIVERSE_LIST_ID
const UBP_SKIP_LABEL = `Skip ${UBP_SERIES} series in this list`

function summary(list: CustomCBL) {
  return {
    id: list.id,
    name: list.name,
    description: list.description,
    mode: list.mode,
    issue_count: list.issue_count,
    updated_at: list.updated_at,
  }
}

function reader(list: CustomCBL) {
  return {
    entries: list.entries.map((entry) => ({
      ...entry,
      availability:
        entry.status === 'read' ? 'read' : entry.skipped ? 'excluded' : 'available',
      explanation: null,
    })),
  }
}

async function installMockApi(page: Page) {
  const lastPredecessorChanges: ReadingListPredecessorChange[] = []
  const state = {
    stored: makeUltimateUniverseList(),
    failNextSave: false,
    requireConfirmation: false,
    lastPredecessorChanges,
  }
  const writes: CustomCBLWrite[] = []
  const unmatched: string[] = []

  await page.addInitScript(() => {
    localStorage.setItem('auth_token', 'mock-access-token')
    // The api client reads this global token slot, which the test sets directly.
    Object.assign(window, { __COMIC_PILE_ACCESS_TOKEN: 'mock-access-token' })
  })

  await page.route('**/api/**', async (route) => {
    const request = route.request()
    const url = new URL(request.url())
    const path = url.pathname
    const method = request.method()
    const key = `${method} ${path}`

    if (method === 'PUT' && path === `/api/v2/reading-lists/${LIST_ID}`) {
      const body: CustomCBLWrite = request.postDataJSON()
      writes.push(body)
      if (state.failNextSave) {
        state.failNextSave = false
        await route.fulfill({ status: 500, json: { detail: 'Save exploded' } })
        return
      }
      if (state.requireConfirmation && !body.confirmed_predecessor_changes) {
        state.lastPredecessorChanges = makeSeriesSkipChanges(state.stored)
        await route.fulfill({
          status: 409,
          json: {
            detail: {
              code: 'reading_list_predecessor_confirmation_required',
              predecessor_changes: state.lastPredecessorChanges,
            },
          },
        })
        return
      }
      // Apply the write's per-entry intents so a reopen serves the saved draft.
      for (const entry of state.stored.entries) {
        const intent = body.entry_intents?.[entry.issue_id]
        if (intent) {
          entry.skipped = intent.skipped
          entry.gate = intent.gate
        }
      }
      state.stored.updated_at = '2026-12-12T01:00:00Z'
      await route.fulfill({ json: state.stored })
      return
    }

    const answers = new Map<string, unknown>([
      ['GET /api/v2/auth/me', { id: 1, username: 'reader', email: 'reader@example.test', is_admin: false }],
      ['GET /api/v2/auth/csrf', { csrf_token: 'mock-csrf' }],
      ['GET /api/v2/reading-lists', [summary(state.stored)]],
      [`GET /api/v2/reading-lists/${LIST_ID}`, state.stored],
      [`GET /api/v2/reading-lists/${LIST_ID}/reader`, reader(state.stored)],
      [`GET /api/v2/reading-lists/${LIST_ID}/abandonments`, { operations: [] }],
      ['POST /api/v2/issues/cards', { items: [] }],
      ['GET /api/v2/ambientCovers', { items: [], next_page_token: null }],
      // Moves with each write, as the server's library version does (#8409).
      ['GET /api/v2/libraryVersion', { version: writes.length, as_of: '2026-12-12' }],
      ['GET /api/v2/users/me/preferences', { default_reading_list_mode: 'strict' }],
      ['POST /api/v2/queue-exclusions/status:check', { excluded_thread_ids: [], active_thread_ids: [] }],
      // The editor mounts the New releases section, which reads both of these:
      // an empty object here would crash it on `candidates.length`.
      ['GET /api/v2/releases/sources', [{
        source_id: 7, list_id: LIST_ID, thread_id: 500, external_identity_id: 'cv-1',
        provider_volume_id: 'v1', provider_title: 'Followed Volume',
        provider_publisher: 'Pub', provider_start_year: 2020, provider_issue_count: 40,
        enabled: true, last_synced_at: null,
      }]],
      ['GET /api/v2/releases/sources/candidates', {
        candidates: [{
          thread_id: 501, thread_title: 'Series 02 thread', external_identity_id: 'cv-2',
          provider_volume_id: 'v2', provider_title: 'Candidate Volume',
          provider_publisher: 'Pub', provider_start_year: 2021, provider_issue_count: 12,
          enableable: true,
        }],
      }],
    ])
    const answer = answers.get(key)
    if (answer !== undefined) {
      await route.fulfill({ json: answer })
      return
    }
    if (path.endsWith('/replacement-snapshots/latest')) {
      await route.fulfill({ status: 404, json: { detail: 'No reversible replacement' } })
      return
    }
    unmatched.push(key)
    await route.fulfill({ json: {} })
  })

  return {
    writes,
    unmatched,
    failNextSave: () => {
      state.failNextSave = true
    },
    requireConfirmation: () => {
      state.requireConfirmation = true
    },
    lastPredecessorChanges: () => state.lastPredecessorChanges,
    storedList: () => state.stored,
  }
}

function expectSavedIntents(api: Awaited<ReturnType<typeof installMockApi>>, write: CustomCBLWrite) {
  const pristine = makeUltimateUniverseList()
  expect(pristine.entries).toHaveLength(130)
  expect(ubpEntryIds(pristine)).toHaveLength(23)
  expect(write.issue_ids).toEqual(pristine.entries.map((entry) => entry.issue_id))

  const expected = Object.fromEntries(pristine.entries.map((entry) => [
    entry.issue_id,
    entry.thread_id === UBP_THREAD_ID
      ? { gate: 'none', skipped: true }
      : { gate: entry.gate, skipped: entry.skipped },
  ]))
  const actual = Object.fromEntries(api.storedList().entries.map((entry) => [
    entry.issue_id, { gate: entry.gate, skipped: entry.skipped },
  ]))
  expect(write.entry_intents).toEqual(expected)
  expect(actual).toEqual(expected)
}

for (const viewport of [
  { width: 390, height: 844 },
  { width: 1280, height: 800 },
]) {
  test(`page-2 series skip saves from the persistent bar at ${viewport.width}px`, async ({ page }) => {
    await page.setViewportSize(viewport)
    const api = await installMockApi(page)
    await page.goto(`/reading-lists/${LIST_ID}`)

    const bar = page.getByTestId('reading-list-save-bar')
    const ubpCheckbox = page.getByLabel(UBP_SKIP_LABEL)
    const ubpGroup = page
      .locator('[data-testid="series-skip-group"]')
      .filter({ has: page.getByLabel(UBP_SKIP_LABEL) })

    // Clean state first: no pending edit is implied before any toggle.
    await expect(bar).toBeVisible()
    await expect(bar.getByText('No unsaved changes')).toBeVisible()
    await expect(bar.getByRole('button', { name: 'Save changes' })).toBeDisabled()
    await expect(ubpCheckbox).not.toBeChecked()
    await expect(ubpGroup).toContainText('0 of 23 skipped in this list')

    // Page 2 of the 130-entry list (five pages of 30): the first filler
    // entry on page 2 is The Ultimates #2, and page 1's UBP #1 is gone.
    await page.getByRole('button', { name: 'Next 30' }).last().click()
    const ordered = page.getByRole('list', { name: 'Custom list ordered issues' })
    await expect(ordered).toContainText('The Ultimates #2')
    await expect(ordered).not.toContainText(`${UBP_SERIES} #1`)

    // Toggle the whole-series skip from page 2. The save bar must already
    // be inside the viewport: this test performs no scroll to reveal it.
    await ubpCheckbox.check()
    await expect(ubpCheckbox).toBeChecked()
    await expect(ubpGroup).toContainText('23 of 23 skipped in this list')
    await expect(bar.getByText('Unsaved changes')).toBeVisible()
    await expect(bar.getByRole('button', { name: 'Save changes' })).toBeEnabled()
    const scrollAfterToggle = await page.evaluate(() => {
      const root = document.getElementById('root')
      if (!root) throw new Error('app scroller missing')
      return root.scrollTop
    })
    const viewportSize = page.viewportSize()!
    const barBox = (await bar.boundingBox())!
    expect(barBox.y).toBeGreaterThanOrEqual(0)
    expect(barBox.y + barBox.height).toBeLessThanOrEqual(viewportSize.height)
    expect(barBox.x).toBeGreaterThanOrEqual(0)
    expect(barBox.x + barBox.width).toBeLessThanOrEqual(viewportSize.width)
    const scrolltopAtSave = await page.evaluate(
      () => document.getElementById('root')?.scrollTop,
    )
    expect(scrolltopAtSave).toBe(scrollAfterToggle)

    // A failed save is announced from the bar and keeps the draft dirty.
    api.failNextSave()
    await bar.getByRole('button', { name: 'Save changes' }).click()
    await expect(bar.getByText('Save failed')).toBeVisible()
    await expect(bar.getByRole('button', { name: 'Save changes' })).toBeEnabled()
    await expect(ubpCheckbox).toBeChecked()

    // The server's waiting-change confirmation can be cancelled: one PUT,
    // no persistence, draft retained.
    api.requireConfirmation()
    const writesBeforeCancel = api.writes.length
    await bar.getByRole('button', { name: 'Save changes' }).click()
    const dialog = page.getByRole('dialog', { name: 'Confirm waiting changes' })
    await expect(dialog).toBeVisible()
    await expect(dialog).toContainText(
      `Skip ${UBP_SERIES} in Ultimate Universe?`,
    )
    await expect(dialog).toContainText(
      '23 entries in this list will be skipped (12 already read, 11 unread)',
    )
    await dialog.getByRole('button', { name: 'Cancel' }).click()
    await expect(dialog).toHaveCount(0)
    expect(api.writes).toHaveLength(writesBeforeCancel + 1)
    await expect(ubpCheckbox).toBeChecked()
    await expect(bar.getByRole('button', { name: 'Save changes' })).toBeEnabled()

    // Confirming sends exactly one confirmed PUT after the 409 retry, with
    // skipped intents for every UBP entry and none for unrelated entries.
    const writesBeforeConfirm = api.writes.length
    await bar.getByRole('button', { name: 'Save changes' }).click()
    await expect(dialog).toBeVisible()
    await dialog.getByRole('button', { name: 'Confirm and save' }).click()
    await expect(bar.getByText('Changes saved')).toBeVisible()
    expect(api.writes).toHaveLength(writesBeforeConfirm + 2)
    const confirmed = api.writes[api.writes.length - 1]!
    expect(confirmed.confirmed_predecessor_changes).toEqual(
      api.lastPredecessorChanges(),
    )
    expectSavedIntents(api, confirmed)

    // Reopening serves the saved draft: UBP skipped, unrelated series not,
    // and the bar back to its clean state.
    await page.reload()
    await expect(page.getByTestId('reading-list-save-bar')).toBeVisible()
    await expect(page.getByLabel(UBP_SKIP_LABEL)).toBeChecked()
    await expect(
      page.locator('[data-testid="series-skip-group"]')
        .filter({ has: page.getByLabel(UBP_SKIP_LABEL) }),
    ).toContainText('23 of 23 skipped in this list')
    await expect(page.getByLabel('Skip The Ultimates series in this list')).not.toBeChecked()
    const reopenedBar = page.getByTestId('reading-list-save-bar')
    await expect(reopenedBar.getByText('No unsaved changes')).toBeVisible()
    await expect(reopenedBar.getByRole('button', { name: 'Save changes' })).toBeDisabled()

    expectSavedIntents(api, confirmed)

    // Clean-to-dirty again, then discard restores the saved draft from the
    // bar without another write.
    const writesBeforeDiscard = api.writes.length
    await page.getByLabel(UBP_SKIP_LABEL).click()
    await expect(reopenedBar.getByText('Unsaved changes')).toBeVisible()
    await reopenedBar.getByRole('button', { name: 'Discard changes' }).click()
    await expect(reopenedBar.getByText('No unsaved changes')).toBeVisible()
    await expect(page.getByLabel(UBP_SKIP_LABEL)).toBeChecked()
    expect(api.writes).toHaveLength(writesBeforeDiscard)

    // Every request this surface made was answered by the mock above.
    expect(api.unmatched).toEqual([])
  })

  test(`ordinary page-2 save uses one write through reopen at ${viewport.width}px`, async ({ page }) => {
    await page.setViewportSize(viewport)
    const api = await installMockApi(page)
    await page.goto(`/reading-lists/${LIST_ID}`)
    const bar = page.getByTestId('reading-list-save-bar')
    await expect(bar.getByText('No unsaved changes')).toBeVisible()
    await page.getByRole('button', { name: 'Next 30' }).last().click()
    await expect(page.getByRole('list', { name: 'Custom list ordered issues' }))
      .toContainText('The Ultimates #2')
    await page.getByLabel(UBP_SKIP_LABEL).check()
    await expect(bar.getByText('Unsaved changes')).toBeVisible()
    await bar.getByRole('button', { name: 'Save changes' }).click()
    await expect(bar.getByText('Changes saved')).toBeVisible()
    await expect(page.getByRole('dialog', { name: 'Confirm waiting changes' })).toHaveCount(0)
    expect(api.writes).toHaveLength(1)
    const written = api.writes[0]!
    expect(written.confirmed_predecessor_changes).toBeUndefined()
    expectSavedIntents(api, written)

    await page.reload()
    await expect(page.getByLabel(UBP_SKIP_LABEL)).toBeChecked()
    await expect(page.getByLabel('Skip The Ultimates series in this list')).not.toBeChecked()
    await expect(bar.getByText('No unsaved changes')).toBeVisible()
    await expect(bar.getByRole('button', { name: 'Save changes' })).toBeDisabled()
    expect(api.writes).toHaveLength(1)
    expectSavedIntents(api, written)
    expect(api.unmatched).toEqual([])
  })
}
