/**
 * #6733 browser acceptance: the canonical Reading List editor keeps its save
 * surface in the viewport while the reader edits a long, paginated list.
 *
 * The fixture is entirely synthetic (an owned 130-entry list across five
 * series, including a 23-entry Ultimate Black Panther volume) and every
 * Reading List request is answered locally. No real collection is read or
 * written.
 */
import { expect, test } from './fixtures'
import type { Page } from '@playwright/test'

interface Entry {
  id: number
  position: number
  issue_id: number
  thread_id: number
  series_name: string
  issue_number: string
  status: string
  is_checkpoint: boolean
  gate: string
  skipped: boolean
}

interface ReadingListFixture {
  id: number
  user_id: number
  name: string
  description: string | null
  mode: 'loose' | 'strict'
  issue_count: number
  created_at: string
  updated_at: string
  entries: Entry[]
}

interface SavePayload {
  issue_ids: number[]
  entry_intents: Record<number, { gate: string; skipped: boolean }>
  expected_updated_at?: string
}

const LIST_ID = 1000008
const SERIES = [
  { name: 'Ultimate Black Panther', threadId: 701, count: 23 },
  { name: 'Ultimate Spider-Man', threadId: 702, count: 30 },
  { name: 'Ultimates', threadId: 703, count: 27 },
  { name: 'X-Men', threadId: 704, count: 25 },
  { name: 'Fantastic Four', threadId: 705, count: 25 },
]

function buildList(): ReadingListFixture {
  const entries: Entry[] = []
  for (const series of SERIES) {
    for (let issue = 1; issue <= series.count; issue += 1) {
      const position = entries.length
      entries.push({
        id: 1000 + position,
        position,
        issue_id: 500000 + position,
        thread_id: series.threadId,
        series_name: series.name,
        issue_number: String(issue),
        status: 'unread',
        is_checkpoint: false,
        gate: 'none',
        skipped: false,
      })
    }
  }
  return {
    id: LIST_ID,
    user_id: 1,
    name: 'Synthetic 130-issue walkthrough list',
    description: null,
    mode: 'loose',
    issue_count: entries.length,
    created_at: '2026-12-12T00:00:00Z',
    updated_at: '2026-12-12T00:00:00Z',
    entries,
  }
}

function applySave(list: ReadingListFixture, payload: SavePayload): ReadingListFixture {
  return {
    ...list,
    updated_at: '2026-12-12T01:00:00Z',
    entries: list.entries.map((entry) => ({
      ...entry,
      gate: payload.entry_intents[entry.issue_id]?.gate ?? 'none',
      skipped: payload.entry_intents[entry.issue_id]?.skipped ?? false,
    })),
  }
}

async function installReadingListRoutes(
  page: Page,
  state: { list: ReadingListFixture; saves: SavePayload[] },
): Promise<void> {
  // The builder reads the saved reader projection for position/eligibility (#6737).
  await page.route(new RegExp(`/api/v2/reading-lists/${LIST_ID}/reader(?:\\?|$)`), (route) =>
    route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({
        entries: state.list.entries.map((entry) => ({
          ...entry,
          availability: entry.status === 'read' ? 'read' : entry.skipped ? 'excluded' : 'available',
          explanation: null,
        })),
      }),
    }),
  )
  await page.route(
    new RegExp(`/api/v2/reading-lists/${LIST_ID}/replacement-snapshots/latest(?:\\?|$)`),
    (route) =>
      route.fulfill({
        status: 404,
        contentType: 'application/json',
        body: JSON.stringify({ detail: 'No reversible replacement snapshot' }),
      }),
  )
  await page.route(new RegExp(`/api/v2/reading-lists/${LIST_ID}(?:\\?|$)`), (route) => {
    if (route.request().method() === 'PUT') {
      // SAFETY: this route is the app's own Reading List save request.
      const payload = route.request().postDataJSON() as SavePayload
      state.saves.push(payload)
      state.list = applySave(state.list, payload)
    }
    return route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify(state.list),
    })
  })
  await page.route(/\/api\/v2\/reading-lists(?:\?|$)/, (route) =>
    route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify([
        {
          id: state.list.id,
          name: state.list.name,
          description: state.list.description,
          mode: state.list.mode,
          issue_count: state.list.issue_count,
          updated_at: state.list.updated_at,
        },
      ]),
    }),
  )
  await page.route(/\/api\/v2\/issues\/cards(?:\?|$)/, (route) =>
    route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({ items: [] }),
    }),
  )
}

for (const viewport of [
  { name: 'desktop', width: 1280, height: 800 },
  { name: 'tablet', width: 820, height: 1180 },
  { name: 'mobile', width: 390, height: 844 },
]) {
  test(`keeps Save changes in the viewport while editing page 2 of a long list (${viewport.name})`, async ({
    authenticatedPage: page,
    allowExpectedBrowserFailures,
  }) => {
    allowExpectedBrowserFailures.allow({
      category: 'console',
      message: `/v2/reading-lists/${LIST_ID}/replacement-snapshots/latest`,
    })
    await page.setViewportSize({ width: viewport.width, height: viewport.height })
    const saves: SavePayload[] = []
    const state = { list: buildList(), saves }
    await installReadingListRoutes(page, state)

    await page.goto(`/reading-lists/${LIST_ID}`)
    await expect(page.getByRole('heading', { name: 'Edit Reading List' })).toBeVisible()
    const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await expect(
      builder.getByText('Ultimate Black Panther #1', { exact: true }).first(),
    ).toBeVisible()

    // Page 2 of five, then the series control that motivated the report.
    await builder.getByRole('button', { name: 'Next 30' }).first().click()
    await expect(builder.getByText(/Page 2 of 5/)).toBeVisible()
    const blackPanther = builder.getByLabel('Skip Ultimate Black Panther series in this list')
    await blackPanther.scrollIntoViewIfNeeded()
    await blackPanther.check()
    await expect(builder.getByText('23 of 23 skipped in this list')).toBeVisible()
    await expect(builder.getByTestId('reading-list-save-status')).toHaveText('Unsaved changes')

    // The save surface is reachable without scrolling back to the editor's end.
    const save = builder.getByRole('button', { name: 'Save changes' })
    await expect(save).toBeInViewport()
    await expect(save).toBeEnabled()
    const barBox = await builder.getByTestId('reading-list-save-bar').boundingBox()
    expect(barBox).not.toBeNull()
    expect(barBox!.x).toBeGreaterThanOrEqual(0)
    expect(barBox!.x + barBox!.width).toBeLessThanOrEqual(viewport.width + 1)
    if (viewport.name === 'mobile') {
      const navBox = await page.getByRole('navigation', { name: 'Mobile navigation' }).boundingBox()
      expect(navBox).not.toBeNull()
      expect(barBox!.y + barBox!.height).toBeLessThanOrEqual(navBox!.y + 1)
    }
    await save.click()
    await expect(builder.getByTestId('reading-list-save-status')).toHaveText('Saved')
    // Saving never resets the reader's selected page. The saved skips now hide
    // their 23 entries (#6775), so the same page 2 is of 4 pages, not 5.
    await expect(builder.getByText(/Page 2 of 4/)).toBeVisible()

    // One save, carrying the whole 130-entry draft with only the series intent changed.
    expect(state.saves).toHaveLength(1)
    const payload = state.saves[0]!
    expect(payload.issue_ids).toHaveLength(130)
    expect(payload.expected_updated_at).toBe('2026-12-12T00:00:00Z')
    const blackPantherIds = state.list.entries
      .filter((entry) => entry.series_name === 'Ultimate Black Panther')
      .map((entry) => entry.issue_id)
    for (const issueId of blackPantherIds) {
      expect(payload.entry_intents[issueId]).toEqual({ gate: 'none', skipped: true })
    }
    expect(payload.entry_intents[state.list.entries[23]!.issue_id]).toEqual({
      gate: 'none',
      skipped: false,
    })

    // The last page keeps the same persistent surface.
    for (let pageIndex = 2; pageIndex < 4; pageIndex += 1) {
      await builder.getByRole('button', { name: 'Next 30' }).first().click()
    }
    await expect(builder.getByText(/Page 4 of 4/)).toBeVisible()
    await expect(builder.getByRole('button', { name: 'Save changes' })).toBeInViewport()

    // Reopening reads the persisted skip intents back from the server fixture.
    // The skipped Black Panther rows themselves are hidden (#6775), so anchor
    // on the series control, which stays rendered with its persisted state.
    await page.reload()
    await expect(
      builder.getByLabel('Skip Ultimate Black Panther series in this list'),
    ).toBeVisible()
    await expect(builder.getByLabel('Skip Ultimate Black Panther series in this list')).toBeChecked()
    await expect(builder.getByLabel('Skip Ultimate Spider-Man series in this list')).not.toBeChecked()
    await expect(builder.getByTestId('reading-list-save-status')).toHaveText('No unsaved changes')
  })
}
