/**
 * #6625 Chromium acceptance: a Reading List delete is blocked by a Plan's
 * authority link, the reader reaches an explicit relink control even when the
 * Plan has exactly one linked list, and only an acknowledged relink writes.
 * Synthetic exact IDs and 130-entry authorities mirror the QA report.
 */
import type { Page } from '@playwright/test'
import { expect, test } from './fixtures'
import { installCblRoutes, preview, source, SOURCE_ID } from './cbl-add-update-owned-list.fixtures'
import { MISTER_MIRACLE_OVERLAP, readingGraphPreview } from '../unit/readingGraphFixture'

const PLAN_ID = 10000019
const THROWAWAY_LIST_ID = 1000183
const ORIGINAL_LIST_ID = 11000008
const PLAN_UPDATED_AT = '2026-12-11 12:00:00+00'
const THROWAWAY_UPDATED_AT = '2026-12-11 11:00:00+00'
const ORIGINAL_UPDATED_AT = '2026-12-11 10:00:00+00'
const READER_PATH = `/api/v2/continuity-plans/${PLAN_ID}/reader`
const RECOVERY_PATH = `/api/v2/continuity-plans/${PLAN_ID}/recovery`

const steps = Array.from({ length: 130 }, (_, index) => ({
  issue_id: 1000001 + index,
  label: `Ultimate Universe #${index + 1}`,
}))

const planIssue = {
  occurrence_id: 'o1', issue_id: 1000001, lane_id: 'main', display_position: 0,
  issue_number: '1', thread_id: 4, thread_title: 'Ultimate Spider-Man',
  status: 'unread', availability: 'available', blockers: [],
  source_paths: [`custom-cbl:${THROWAWAY_LIST_ID}`],
}

const reader = {
  reading_list_id: THROWAWAY_LIST_ID,
  plan_id: PLAN_ID,
  name: 'Ultimate Universe',
  ordering_mode: 'informational',
  progress: { total_issues: 1, read_issues: 0 },
  available_now: [planIssue],
  blocked_next: [],
  lanes: [{ id: 'main', name: 'Main', order: 0, issues: [planIssue] }],
  sources: [{
    id: 1, raw_source_path: `custom-cbl:${THROWAWAY_LIST_ID}`, repository: null,
    source_path: null, revision_sha: null, content_hash: null, adopted_at: null,
    recorded_at: '2026-12-11T00:00:00Z',
  }],
  release_sources: [],
  release_candidates: [],
}

const recovery = {
  plan_id: PLAN_ID,
  plan_name: 'Ultimate Universe',
  plan_updated_at: PLAN_UPDATED_AT,
  status: 'linked',
  linked_list_id: THROWAWAY_LIST_ID,
  linked_lists: [{
    list_id: THROWAWAY_LIST_ID,
    name: 'The New Marvel Ultimate Universe 2.0 (CBH)',
    list_updated_at: THROWAWAY_UPDATED_AT,
  }],
  retained_steps: steps,
  candidates: [
    {
      list_id: THROWAWAY_LIST_ID,
      name: 'The New Marvel Ultimate Universe 2.0 (CBH)',
      mode: 'loose',
      list_updated_at: THROWAWAY_UPDATED_AT,
      steps,
      added_steps: [],
      removed_steps: [],
      order_changed: false,
      is_linked: true,
    },
    {
      list_id: ORIGINAL_LIST_ID,
      name: 'Ultimate Universe',
      mode: 'loose',
      list_updated_at: ORIGINAL_UPDATED_AT,
      steps,
      added_steps: [],
      removed_steps: [],
      order_changed: false,
      is_linked: false,
    },
  ],
}

const listPath = `/api/v2/reading-lists/${THROWAWAY_LIST_ID}`
const list = {
  id: THROWAWAY_LIST_ID, name: recovery.candidates[0].name, mode: 'loose', user_id: 1,
  issue_count: steps.length, list_version: 1, updated_at: THROWAWAY_UPDATED_AT,
  entries: steps.map(({ issue_id }, position) => ({
    issue_id, position, series_name: 'Ultimate Spider-Man', issue_number: String(position + 1),
    status: 'unread', thread_id: 4, skipped: false, is_checkpoint: false,
  })),
}

async function installPlanRoutes(page: Page, initialAuthority = THROWAWAY_LIST_ID) {
  let authority = initialAuthority
  let hasNewList = initialAuthority === THROWAWAY_LIST_ID
  const original = { ...list, id: ORIGINAL_LIST_ID, name: recovery.candidates[1].name, updated_at: ORIGINAL_UPDATED_AT }
  const relinkBodies: unknown[] = []
  await page.addInitScript(() => localStorage.setItem('auth_token', 'issue-6625-token'))
  // Playwright matches the most recently registered route first: catch-all
  // first, exact routes after it.
  await page.route(/\/api\/.*/, (route) =>
    route.fulfill({ status: 200, contentType: 'application/json', body: '{}' }),
  )
  await page.route(/\/api\/v2\/auth\/me(?:\?|$)/, (route) => route.fulfill({
    status: 200, contentType: 'application/json',
    body: JSON.stringify({ id: 1, username: 'synthetic', email: 's@example.com', is_admin: false }),
  }))
  await page.route('**/api/v2/auth/csrf', route => route.fulfill({ json: { csrf_token: 'synthetic' } }))
  await page.route('**/api/v2/reading-lists', route => route.fulfill({ json: hasNewList ? [original, list] : [original] }))
  // The editor resolves shared-definition participation from this catalog;
  // an empty page keeps the lookup from matching either synthetic list.
  await page.route(/\/api\/v2\/globalCblDefinitions(?:\?|$)/, route => route.fulfill({
    json: { definitions: [], next_page_token: null },
  }))
  await page.route(`**${listPath}`, route => {
    if (!hasNewList) return route.fulfill({ status: 404 })
    if (route.request().method() !== 'DELETE') return route.fulfill({ json: list })
    if (authority === THROWAWAY_LIST_ID) {
      return route.fulfill({ status: 409, json: {
        detail: `Reading List is authoritative for Reading Plan 'Ultimate Universe' (#${PLAN_ID}). Relink that plan before deleting the list; nothing was changed.`,
      } })
    }
    hasNewList = false
    return route.fulfill({ status: 204 })
  })
  await page.route(new RegExp(`${READER_PATH}(?:\\?|$)`), (route) => route.fulfill({
    json: { ...reader, reading_list_id: authority, sources: [{ ...reader.sources[0], raw_source_path: `custom-cbl:${authority}` }] },
  }))
  await page.route(new RegExp(`${RECOVERY_PATH}(?:\\?|$)`), async (route) => {
    if (route.request().method() === 'POST') {
      relinkBodies.push(route.request().postDataJSON())
      authority = route.request().postDataJSON().list_id
      await route.fulfill({
        status: 200, contentType: 'application/json',
        body: JSON.stringify({ plan_id: PLAN_ID, list_id: ORIGINAL_LIST_ID, status: 'relinked' }),
      })
      return
    }
    await route.fulfill({
      json: { ...recovery, linked_list_id: authority,
        linked_lists: recovery.candidates.filter(candidate => candidate.list_id === authority),
        candidates: recovery.candidates.filter(candidate => hasNewList || candidate.list_id === ORIGINAL_LIST_ID)
          .map(candidate => ({ ...candidate, is_linked: candidate.list_id === authority })),
      },
    })
  })
  await page.route(new RegExp(`/api/v2/tags/effective/plans/${PLAN_ID}(?:\\?|$)`), (route) => route.fulfill({
    status: 200, contentType: 'application/json',
    body: JSON.stringify({ target_type: 'ContinuityPlan', target_id: PLAN_ID, direct_tags: [], effective_tags: [] }),
  }))
  await page.route(/\/api\/v2\/tags\/effective\/threads\/4\/issues(?:\?|$)/, (route) => route.fulfill({
    status: 200, contentType: 'application/json',
    body: JSON.stringify({ thread_id: 4, issues: [] }),
  }))
  await page.route(/\/api\/v2\/queue-exclusions\/status:check(?:\?|$)/, (route) => route.fulfill({
    status: 200, contentType: 'application/json',
    body: JSON.stringify({ excluded_thread_ids: [], active_thread_ids: [4] }),
  }))
  await page.route(/\/api\/v2\/issues\/cards(?:\?|$)/, (route) => route.fulfill({
    status: 200, contentType: 'application/json', body: '[]',
  }))
  return { relinkBodies, addList: () => { hasNewList = true } }
}

/** API writes, excluding the read-only POST queries the Plan page issues. */
function captureWrites(page: Page): string[] {
  const writes: string[] = []
  page.on('request', (request) => {
    const method = request.method()
    if (!['POST', 'PUT', 'PATCH', 'DELETE'].includes(method)) return
    const path = new URL(request.url()).pathname
    if (!path.startsWith('/api/')) return
    if (path.endsWith(':previewReadingGraph') || path.endsWith(':planAdoption')) return
    if (path.endsWith('/queue-exclusions/status:check') || path.endsWith('/issues/cards')) return
    writes.push(`${method} ${path}`)
  })
  return writes
}

async function confirmDelete(page: Page) {
  await page.getByRole('button', { name: 'Delete', exact: true }).click()
  await page.getByRole('dialog', { name: 'Delete custom CBL' })
    .getByRole('button', { name: 'Delete custom CBL' }).click()
}

test.describe('Reading List authority relink (#6625)', () => {
  test('Add-new keeps the existing authority and the new list can be deleted', async ({ page, allowExpectedBrowserFailures }) => {
    // After the delete lands, the editor's refetch of the removed list is a
    // mocked 404; the delete itself is asserted below.
    allowExpectedBrowserFailures.allow({ category: 'console', message: `API Error: /v2/reading-lists/${THROWAWAY_LIST_ID} AxiosError: Request failed with status code 404` })
    allowExpectedBrowserFailures.allow({ category: 'console', message: `Failed to load resource: the server responded with a status of 404 (Not Found) @ http://localhost:9000/api/v2/reading-lists/${THROWAWAY_LIST_ID}` })
    const writes = captureWrites(page)
    const { addList } = await installPlanRoutes(page, ORIGINAL_LIST_ID)
    await installCblRoutes(page, [])
    const positions = steps.map((_, i) => i + 1)
    const entries = steps.map(({ issue_id }, i) => ({
      ...preview.entries[0], cbl_position: i + 1, cbl_entry_id: 101 + i, issue_number: String(i + 1),
      resolved_issue_id: issue_id, canonical_issue_id: issue_id, comicvine_issue_id: `4000-${i + 1}`,
    }))
    const overlaps = Array.from({ length: 28 }, (_, i) => ({
      ...MISTER_MIRACLE_OVERLAP, overlap_id: `ultimate-${i}`, blocked_issue_ids: [steps[i].issue_id],
    }))
    await page.route(/\/cblSources\/42(?:\?|$)/, route => route.fulfill({ json: {
      ...source, name: list.name, declared_issue_count: entries.length, entries_total: entries.length,
      entries: entries.map(entry => ({ ...entry, position: entry.cbl_position })),
    } }))
    await page.route(/\/42\/adoptionPreview/, route => route.fulfill({ json: {
      ...preview, total_positions: entries.length, entries, summary: { ...preview.summary,
        reused_existing_count: entries.length, final_adopted_count: entries.length,
        reused_existing_positions: positions, final_adopted_order: positions },
    } }))
    await page.route('**/42:previewReadingGraph', route => route.fulfill({ json: readingGraphPreview({
      source_list_id: SOURCE_ID, content_hash: source.content_hash, revision_sha: source.revision_sha, overlaps,
    }) }))
    const commitPath = `/api/v2/reading-lists/${SOURCE_ID}/adoption-commits`
    const commits: unknown[] = []
    await page.route(`**${commitPath}`, route => {
      commits.push(route.request().postDataJSON())
      addList()
      return route.fulfill({ status: 201, json: { ...list, id: PLAN_ID, custom_cbl_list_id: list.id } })
    })
    await page.goto(`/cbl-sources?list=${SOURCE_ID}`)
    await page.getByRole('button', { name: 'Add this reading order' }).click()
    for (let i = 0; i < overlaps.length; i++) {
      await expect(page.getByText(`Overlap ${i + 1} of 28`, { exact: true })).toBeVisible()
      await page.getByRole('radio', { name: /Keep the full chosen order/ }).click()
      await page.getByRole('button', { name: i === 27 ? 'Use these choices' : 'Next series' }).click()
    }
    await expect(page.getByRole('dialog')).toContainText('a new Reading List you own')
    expect(writes).toEqual([])
    await page.getByRole('button', { name: 'Add reading order' }).click()
    await expect(page).toHaveURL(new RegExp(`/reading-lists/${list.id}$`))
    expect(commits).toEqual([expect.objectContaining({
      content_hash: source.content_hash, revision_sha: source.revision_sha, entry_decisions: {},
      overlap_decisions: overlaps.map(({ overlap_id }) => ({ overlap_id, choice: 'protect_order' })),
    })])
    expect(commits[0]).not.toHaveProperty('list_version')
    await confirmDelete(page)
    await expect(page.getByText('Custom CBL deleted.')).toBeVisible()
    await page.goto(`/continuity-plans/${PLAN_ID}?relink=1`)
    await expect(page.getByTestId('current-plan-authority')).toContainText(`list #${ORIGINAL_LIST_ID}`)
    expect(writes).toEqual([`POST ${commitPath}`, `DELETE ${listPath}`])
  })

  test('relinks the single existing authority only after acknowledgement', async ({ page, allowExpectedBrowserFailures }) => {
    const writes = captureWrites(page)
    const { relinkBodies } = await installPlanRoutes(page)

    allowExpectedBrowserFailures.allow({ category: 'console', message: listPath })
    allowExpectedBrowserFailures.allow({ category: 'console', message: `API Error: /v2/reading-lists/${list.id} AxiosError: Request failed with status code 409` })
    allowExpectedBrowserFailures.allow({ category: 'console', message: `API Error: /v2/reading-lists/${list.id} AxiosError: Request failed with status code 404` })
    await page.goto(`/reading-lists/${list.id}`)
    await confirmDelete(page)
    await page.getByRole('link', { name: `Open Reading Plan #${PLAN_ID}` }).click()
    expect(writes.splice(0)).toEqual([`DELETE ${listPath}`])
    await expect(
      page.getByRole('heading', { name: "Change this Plan's reading-order source" }),
    ).toBeVisible()

    // Exact old authority ID is named, and it is not offered as a no-op radio.
    const current = page.getByTestId('current-plan-authority')
    await expect(current).toContainText(`list #${THROWAWAY_LIST_ID}`)
    await expect(page.getByRole('radio', { name: new RegExp(`#${THROWAWAY_LIST_ID}`) })).toHaveCount(0)

    // The replacement authority is a 130-entry list with its exact ID.
    const replacement = page.getByRole('radio', { name: new RegExp(`Ultimate Universe.*#${ORIGINAL_LIST_ID}`) })
    await expect(replacement).toBeVisible()
    await replacement.check()
    await expect(page.getByTestId('authority-change-summary')).toContainText(
      `Current authority: #${THROWAWAY_LIST_ID}`,
    )
    await expect(page.getByTestId('authority-change-summary')).toContainText(
      `New authority: #${ORIGINAL_LIST_ID}`,
    )

    // Viewing and selecting are not writes.
    expect(writes).toEqual([])
    const relink = page.getByRole('button', { name: 'Relink to Ultimate Universe' })
    await expect(relink).toBeDisabled()
    await page.getByRole('checkbox').check()
    await expect(relink).toBeEnabled()
    expect(writes).toEqual([])

    await relink.click()
    await expect.poll(() => relinkBodies.length).toBe(1)
    expect(relinkBodies[0]).toEqual({
      list_id: ORIGINAL_LIST_ID,
      expected_plan_updated_at: PLAN_UPDATED_AT,
      expected_list_updated_at: ORIGINAL_UPDATED_AT,
      confirm: true,
    })
    // The reader is sent back to the list they wanted to delete, not left on
    // an authority screen with no next step.
    await expect(page.getByTestId('relink-return-to-delete')).toContainText(
      `Return to Reading List #${THROWAWAY_LIST_ID}`,
    )
    expect(writes).toEqual([`POST ${RECOVERY_PATH}`])
    await page.getByTestId('relink-return-to-delete').getByRole('link').click()
    await expect(page).toHaveURL(new RegExp(`/reading-lists/${list.id}$`))
    expect(writes).toEqual([`POST ${RECOVERY_PATH}`])
    await confirmDelete(page)
    await expect(page.getByText('Custom CBL deleted.')).toBeVisible()
    expect(writes).toEqual([`POST ${RECOVERY_PATH}`, `DELETE ${listPath}`])
  })

  test('canceling the source change writes nothing', async ({ page }) => {
    const writes = captureWrites(page)
    await installPlanRoutes(page)

    await page.goto(`/continuity-plans/${PLAN_ID}?relink=1`)
    await expect(
      page.getByRole('heading', { name: "Change this Plan's reading-order source" }),
    ).toBeVisible()
    await page.getByRole('radio', { name: new RegExp(`Ultimate Universe.*#${ORIGINAL_LIST_ID}`) }).check()
    await page.getByRole('button', { name: 'Hide reading-order source' }).click()
    await expect(
      page.getByRole('heading', { name: "Change this Plan's reading-order source" }),
    ).toHaveCount(0)
    expect(writes).toEqual([])
  })
})
