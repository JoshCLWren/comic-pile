/**
 * Phone screen check for the series skip controls (#8105).
 *
 * On the reading list editor, the "Skip or restore a whole series" rows used
 * to run past the panel's right edge at phone width: the grid's implicit
 * column took the min-content of the truncated series name plus the
 * non-wrapping skip count. At 375 px and 390 px every row, its count text and
 * the whole panel must stay inside the editor width.
 *
 * The API is fully mocked over a synthetic list, so this screen test touches
 * no real collection.
 */
import { expect, test, type Page } from '@playwright/test'
import type { CustomCBL, CustomCBLEntry, CustomCBLWrite } from '../services/api-custom-cbl'

const LIST_ID = 8105

const SERIES: readonly { name: string; count: number; threadId: number }[] = [
  { name: 'The Amazing Spider-Man (2022) Annual Special', count: 23, threadId: 8101 },
  { name: 'Ultimate Black Panther', count: 3, threadId: 8102 },
  { name: 'X', count: 1, threadId: 8103 },
]

function makeList(): CustomCBL {
  const entries: CustomCBLEntry[] = []
  let id = 1
  let issueId = 7000
  let position = 0
  for (const series of SERIES) {
    for (let issue = 1; issue <= series.count; issue += 1) {
      entries.push({
        id,
        position,
        issue_id: issueId,
        thread_id: series.threadId,
        series_name: series.name,
        issue_number: String(issue),
        status: issue === 1 ? 'read' : 'unread',
        gate: 'none',
        skipped: false,
      })
      id += 1
      issueId += 1
      position += 1
    }
  }
  return {
    id: LIST_ID,
    user_id: 1,
    name: 'Phone skip-series fixture',
    description: 'Synthetic list for the skip-series phone screen check',
    mode: 'loose',
    issue_count: entries.length,
    updated_at: '2026-12-26T00:00:00Z',
    created_at: '2026-12-26T00:00:00Z',
    entries,
  }
}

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

async function installMockApi(page: Page) {
  const stored = makeList()
  await page.addInitScript(() => {
    localStorage.setItem('auth_token', 'mock-access-token')
    // The API client reads this token slot, which the test sets directly.
    Object.assign(window, { __COMIC_PILE_ACCESS_TOKEN: 'mock-access-token' })
  })
  await page.route('**/api/**', async (route) => {
    const request = route.request()
    const path = new URL(request.url()).pathname
    const method = request.method()
    const key = `${method} ${path}`
    if (method === 'PUT' && path === `/api/v2/reading-lists/${LIST_ID}`) {
      const body: CustomCBLWrite = request.postDataJSON()
      for (const entry of stored.entries) {
        const intent = body.entry_intents?.[entry.issue_id]
        if (intent) {
          entry.skipped = intent.skipped
          entry.gate = intent.gate
        }
      }
      await route.fulfill({ json: stored })
      return
    }
    const answers = new Map<string, unknown>([
      ['GET /api/v2/auth/me', { id: 1, username: 'reader', email: 'reader@example.test', is_admin: false }],
      ['GET /api/v2/auth/csrf', { csrf_token: 'mock-csrf' }],
      ['GET /api/v2/reading-lists', [summary(stored)]],
      [`GET /api/v2/reading-lists/${LIST_ID}`, stored],
      [`GET /api/v2/reading-lists/${LIST_ID}/reader`, {
        entries: stored.entries.map((entry) => ({
          ...entry,
          availability: entry.status === 'read' ? 'read' : 'available',
          explanation: null,
        })),
      }],
      [`GET /api/v2/reading-lists/${LIST_ID}/abandonments`, { operations: [] }],
      ['POST /api/v2/issues/cards', { items: [] }],
      ['POST /api/v2/queue-exclusions/status:check', { excluded_thread_ids: [], active_thread_ids: [] }],
      ['GET /api/v2/releases/sources', []],
      ['GET /api/v2/releases/sources/candidates', { candidates: [] }],
      ['GET /api/v2/users/me/preferences', {}],
      ['GET /api/v2/ambientCovers', { covers: [], total: 0 }],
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
    await route.fulfill({ status: 404, json: { detail: `Unmocked request: ${key}` } })
  })
}

/**
 * Audit the skip-series controls against their own content box.
 *
 * The panel clips nothing, so any descendant whose right edge passes the
 * panel's inner right edge, or any element with horizontal scroll overflow,
 * is a row running off the right edge.
 */
function auditSeriesSkipRows() {
  const controls = document.querySelector<HTMLElement>('[data-testid="series-skip-controls"]')
  const overflows: string[] = []
  if (!controls) return { missing: true, groupCount: 0, overflows, panelOverflow: 0, pageOverflow: 0 }
  const rect = controls.getBoundingClientRect()
  const style = getComputedStyle(controls)
  const contentRight = rect.right
    - Number.parseFloat(style.borderRightWidth)
    - Number.parseFloat(style.paddingRight)
  const groups = Array.from(controls.querySelectorAll<HTMLElement>('[data-testid="series-skip-group"]'))
  for (const group of groups) {
    const id = group.getAttribute('data-thread-id') ?? 'unknown'
    const groupRect = group.getBoundingClientRect()
    if (groupRect.right > contentRight + 1) {
      overflows.push(`group ${id} right edge ${Math.round(groupRect.right)} passes ${Math.round(contentRight)}`)
    }
    if (group.scrollWidth > group.clientWidth + 1) {
      overflows.push(`group ${id} has horizontal content overflow`)
    }
    for (const element of Array.from(group.querySelectorAll<HTMLElement>('*'))) {
      const elementRect = element.getBoundingClientRect()
      if (elementRect.width > 0 && elementRect.right > contentRight + 1) {
        overflows.push(`group ${id} ${element.tagName.toLowerCase()} right edge ${Math.round(elementRect.right)} passes ${Math.round(contentRight)}`)
      }
    }
  }
  return {
    missing: false,
    groupCount: groups.length,
    overflows,
    panelOverflow: controls.scrollWidth - controls.clientWidth,
    pageOverflow: document.documentElement.scrollWidth - window.innerWidth,
  }
}

test.describe('Reading List skip-series rows on phones (#8105)', () => {
  test('keeps every skip-series row inside the editor at 375 px and 390 px', async ({ page }) => {
    await installMockApi(page)
    for (const width of [375, 390]) {
      await page.setViewportSize({ width, height: 812 })
      await page.goto(`/reading-lists/${LIST_ID}`, { waitUntil: 'domcontentloaded' })
      const controls = page.getByTestId('series-skip-controls')
      await expect(controls).toBeVisible()
      await expect(page.getByTestId('series-skip-group')).toHaveCount(SERIES.length)
      for (const series of SERIES) {
        await expect(controls.getByText(series.name, { exact: true })).toBeVisible()
        await expect(controls).toContainText(`0 of ${series.count} skipped in this list`)
      }

      const report = await page.evaluate(auditSeriesSkipRows)
      expect(report.missing).toBe(false)
      expect(report.groupCount).toBe(SERIES.length)
      expect(report.overflows).toEqual([])
      expect(report.panelOverflow).toBeLessThanOrEqual(1)
      expect(report.pageOverflow).toBeLessThanOrEqual(1)
    }
  })
})
