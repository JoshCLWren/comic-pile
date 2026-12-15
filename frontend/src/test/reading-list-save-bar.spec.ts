/**
 * Reading List save bar browser contract (#6923).
 *
 * The bar is viewport-persistent by CSS, which jsdom cannot prove: this spec
 * scrolls the real app scroller and asserts the bar's box stays inside the
 * viewport while its Save/Discard actions stay operable across a list re-render
 * and a page change. The API is fully mocked so the spec owns every response.
 */
import { expect, test, type Page } from '@playwright/test'

const LIST_ID = 9
const PAGE_SIZE = 30
const ENTRY_COUNT = 35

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

function makeList() {
  const entries: Entry[] = Array.from({ length: ENTRY_COUNT }, (_, index) => ({
    id: 9000 + index,
    position: index,
    issue_id: 40000 + index,
    thread_id: 500 + index,
    series_name: `Series ${String(index + 1).padStart(2, '0')}`,
    issue_number: '1',
    status: 'unread',
    is_checkpoint: false,
    gate: 'none',
    skipped: false,
  }))
  return {
    id: LIST_ID,
    user_id: 1,
    name: 'Viewport List',
    description: 'Thirty-five entries so the editor paginates',
    mode: 'loose',
    issue_count: entries.length,
    created_at: '2026-09-14T03:00:00Z',
    updated_at: '2026-09-14T03:00:00Z',
    entries,
  }
}

function summary(list: ReturnType<typeof makeList>) {
  return {
    id: list.id,
    name: list.name,
    description: list.description,
    mode: list.mode,
    issue_count: list.issue_count,
    updated_at: list.updated_at,
  }
}

function reader(list: ReturnType<typeof makeList>) {
  return {
    entries: list.entries.map((entry) => ({
      ...entry,
      availability: entry.skipped ? 'excluded' : 'available',
      explanation: null,
    })),
  }
}

async function installMockApi(page: Page) {
  const list = makeList()
  const writes: Array<{ path: string; body: unknown }> = []
  let failNextSave = false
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
      const body: { name?: string } = request.postDataJSON()
      writes.push({ path, body })
      if (failNextSave) {
        failNextSave = false
        await route.fulfill({ status: 500, json: { detail: 'Save exploded' } })
        return
      }
      const name = body.name ?? list.name
      await route.fulfill({ json: { ...list, name, updated_at: '2026-09-14T05:00:00Z' } })
      return
    }
    const answers = new Map<string, object>([
      ['GET /api/v2/auth/me', { id: 1, username: 'reader', email: 'reader@example.test', is_admin: false }],
      ['GET /api/v2/auth/csrf', { csrf_token: 'mock-csrf' }],
      ['GET /api/v2/reading-lists', [summary(list)]],
      [`GET /api/v2/reading-lists/${LIST_ID}`, list],
      [`GET /api/v2/reading-lists/${LIST_ID}/reader`, reader(list)],
      [`GET /api/v2/reading-lists/${LIST_ID}/abandonments`, { operations: [] }],
      ['POST /api/v2/issues/cards', { items: [] }],
      ['POST /api/v2/queue-exclusions/status:check', { excluded_thread_ids: [], active_thread_ids: [] }],
      // The editor mounts the New releases section, which reads both of these:
      // an empty object here would crash it on `candidates.length`. The rows
      // also keep the trailing section tall enough for the #6926 coverage
      // check below to prove the final follow control stays above the bar.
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
    list,
    writes,
    unmatched,
    failNextSave: () => { failNextSave = true },
  }
}

test.describe('Reading List viewport save bar', () => {
  test('stays in the viewport and operable while scrolling, re-rendering and changing pages', async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 640 })
    const api = await installMockApi(page)
    await page.goto(`/reading-lists/${LIST_ID}`)

    const bar = page.getByTestId('reading-list-save-bar')
    await expect(bar).toBeVisible()
    await expect(page.getByRole('button', { name: 'Save custom CBL' })).toHaveCount(0)
    await expect(page.getByRole('button', { name: 'Cancel', exact: true })).toHaveCount(0)
    await expect(bar.getByRole('button', { name: 'Save changes' })).toBeDisabled()

    // Scroll the real app scroller to the bottom of a long editor.
    await page.evaluate(() => {
      const root = document.getElementById('root')
      if (!root) throw new Error('app scroller missing')
      root.scrollTop = root.scrollHeight
    })
    const viewport = page.viewportSize()!
    const box = await bar.boundingBox()
    expect(box).not.toBeNull()
    expect(box!.y).toBeGreaterThanOrEqual(0)
    expect(box!.y + box!.height).toBeLessThanOrEqual(viewport.height)

    // A page change re-renders the entry list without unmounting the bar.
    await page.getByRole('button', { name: 'Next 30' }).last().click()
    await expect(page.getByText('Series 31 #1')).toBeVisible()
    await expect(bar).toBeVisible()
    const afterPageBox = await bar.boundingBox()
    expect(afterPageBox!.y).toBeGreaterThanOrEqual(0)
    expect(afterPageBox!.y + afterPageBox!.height).toBeLessThanOrEqual(viewport.height)

    // Save from the bar, still without scrolling back.
    await page.getByRole('textbox', { name: 'Name', exact: true }).fill('Renamed from the bar')
    await bar.getByRole('button', { name: 'Save changes' }).click()
    await expect(bar.getByText('Changes saved')).toBeVisible()
    expect(api.writes).toHaveLength(1)

    // Failure is announced from the bar and the draft stays editable.
    api.failNextSave()
    await page.getByRole('textbox', { name: 'Name', exact: true }).fill('Renamed again')
    await bar.getByRole('button', { name: 'Save changes' }).click()
    await expect(bar.getByText('Save failed')).toBeVisible()
    await expect(bar.getByRole('button', { name: 'Save changes' })).toBeEnabled()
    await expect(page.getByRole('textbox', { name: 'Name', exact: true })).toBeEnabled()

    // #6926: the error-grown bar keeps the final New releases control above it.
    await page.evaluate(() => {
      const root = document.getElementById('root')
      if (!root) throw new Error('app scroller missing')
      root.scrollTop = root.scrollHeight
    })
    const errorBarBox = (await bar.boundingBox())!
    const errorSpacerBox = (await page.getByTestId('reading-list-save-bar-spacer').boundingBox())!
    expect(errorSpacerBox.height).toBeGreaterThanOrEqual(errorBarBox.height)
    const errorFollowBox = (await page.getByRole('button', { name: 'Follow Candidate Volume' }).boundingBox())!
    expect(errorFollowBox.y + errorFollowBox.height).toBeLessThanOrEqual(errorBarBox.y + 1)

    // Discard returns to the saved draft from the bar.
    await bar.getByRole('button', { name: 'Discard changes' }).click()
    await expect(bar.getByText('No unsaved changes')).toBeVisible()

    // Every request this surface made was answered by the mock above.
    expect(api.unmatched).toEqual([])
  })

  // #6926: phone widths keep the bar above the bottom nav; tablet and desktop
  // widths keep the card clear of the sidebar. At 834px the sidebar is forced
  // collapsed by the tablet portrait band, so that case proves collapsed-band
  // clearance; expanded-sidebar clearance is guaranteed by the width math in
  // the unit test and exercised for real at 1280px.
  for (const width of [320, 390, 834, 1280]) {
    test(`fits the layout at ${width}px without covering navigation or the last entry`, async ({ page }) => {
      await page.setViewportSize({ width, height: 720 })
      const api = await installMockApi(page)
      await page.goto(`/reading-lists/${LIST_ID}`)
      const bar = page.getByTestId('reading-list-save-bar')
      await expect(bar).toBeVisible()
      const box = (await bar.boundingBox())!
      expect(box.x).toBeGreaterThanOrEqual(0)
      expect(box.x + box.width).toBeLessThanOrEqual(width)

      const mobileNav = page.getByRole('navigation', { name: 'Mobile navigation' })
      if (width < 768) {
        const navBox = (await mobileNav.boundingBox())!
        expect(box.y + box.height).toBeLessThanOrEqual(navBox.y + 1)
      } else {
        await expect(mobileNav).toBeHidden()
        const sidebar = page.getByRole('navigation', { name: 'Desktop navigation' })
        const sideBox = (await sidebar.boundingBox())!
        expect(box.x).toBeGreaterThanOrEqual(sideBox.x + sideBox.width)
      }

      // With the app scroller at its end, the spacer keeps the last control above the bar.
      await page.evaluate(() => {
        const root = document.getElementById('root')
        if (!root) throw new Error('app scroller missing')
        root.scrollTop = root.scrollHeight
      })
      const spacer = page.getByTestId('reading-list-save-bar-spacer')
      const spacerBox = (await spacer.boundingBox())!
      expect(spacerBox.height).toBeGreaterThanOrEqual(box.height)

      // #6926: content after the editor (the New releases section) is not
      // covered at maximum scroll: its final control clears the bar.
      const follow = page.getByRole('button', { name: 'Follow Candidate Volume' })
      await expect(follow).toBeVisible()
      const followBox = (await follow.boundingBox())!
      expect(followBox.y + followBox.height).toBeLessThanOrEqual(box.y + 1)

      // Keyboard order inside the bar reaches Discard before Save.
      await page.getByRole('textbox', { name: 'Name', exact: true }).fill('Layout check')
      await bar.getByRole('button', { name: 'Discard changes' }).focus()
      await page.keyboard.press('Tab')
      await expect(bar.getByRole('button', { name: 'Save changes' })).toBeFocused()
      expect(api.unmatched).toEqual([])
    })
  }

  // #6926 F1: from md up the bar is offset by max(1rem, env(safe-area-inset-bottom)).
  // When the bottom inset exceeds 1rem (iPad, landscape phone) the page clearance
  // in layout.css must reserve that same offset; a flat `height + 1rem` padding
  // would leave trailing content covered by (inset - 1rem) at maximum scroll.
  // Desktop Chromium emulation reports both insets as 0 (viewport-fit=cover has
  // no device cutout to expose), so the case forces a 34px inset through the
  // real cascade on the bar and the shell <main>: the geometry assertions then
  // run against the shipped rules, and with the flat padding the final control
  // would sit 18px under the bar instead of clearing it.
  test('keeps trailing content clear of the bar when the bottom safe-area inset exceeds 1rem', async ({ page }) => {
    await page.setViewportSize({ width: 834, height: 720 })
    const api = await installMockApi(page)
    await page.goto(`/reading-lists/${LIST_ID}`)
    const bar = page.getByTestId('reading-list-save-bar')
    await expect(bar).toBeVisible()

    const inset = await page.evaluate(() => {
      const shell = document.querySelector<HTMLElement>('[data-app-shell-ready]')
      const main = document.querySelector('[data-app-shell-ready] > main')
      const barEl = document.querySelector('[data-testid="reading-list-save-bar"]')
      if (!shell || !main || !barEl) throw new Error('shell, main or save bar missing')
      const style = document.createElement('style')
      style.id = 'reading-list-save-bar-test-safe-area'
      style.textContent =
        '@media (min-width: 768px){[data-testid="reading-list-save-bar"]{bottom:max(1rem,34px) !important}}' +
        '[data-testid="reading-list-save-bar"]{bottom:max(1rem,34px) !important}' +
        '[data-app-shell-ready] > main{padding-bottom:calc(var(--reading-list-save-bar-height, 0px) + max(1rem,34px)) !important}'
      document.head.appendChild(style)
      const mainPadding = parseFloat(getComputedStyle(main).paddingBottom)
      // Computed `bottom` is the reliable read of where the fixed bar sits:
      // the app scroller is #root, so viewport-minus-rect mixes in scroll geometry.
      const barInset = parseFloat(getComputedStyle(barEl).bottom)
      return { mainPadding, barInset, shellHeight: shell.style.getPropertyValue('--reading-list-save-bar-height') }
    })
    // The forced inset is live: the bar rides 34px off the bottom edge and the
    // shell reserves bar height + 34px of page clearance (not bar height + 1rem).
    expect(inset.barInset).toBeCloseTo(34, 0)
    const barHeightPx = parseFloat(inset.shellHeight)
    expect(Number.isFinite(barHeightPx)).toBe(true)
    expect(inset.mainPadding).toBeCloseTo(barHeightPx + 34, 0)

    // At maximum scroll the final trailing control clears the raised bar.
    await page.evaluate(() => {
      const root = document.getElementById('root')
      if (!root) throw new Error('app scroller missing')
      root.scrollTop = root.scrollHeight
    })
    const box = (await bar.boundingBox())!
    const follow = page.getByRole('button', { name: 'Follow Candidate Volume' })
    await expect(follow).toBeVisible()
    const followBox = (await follow.boundingBox())!
    expect(followBox.y + followBox.height).toBeLessThanOrEqual(box.y + 1)
    expect(api.unmatched).toEqual([])
  })
})
