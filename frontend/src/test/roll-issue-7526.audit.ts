/**
 * Roll screen audit: an unhydrated roll shows the quiet empty creator line and
 * makes no `metadata:refresh` request (#7635). The offer delay is measured in
 * the page with performance.now()/PerformanceObserver so the timing assertion
 * describes what the reader saw instead of how busy the runner was.
 */
import { expect, type Page } from '@playwright/test'
import type { ComicVineIssueIntelligence } from '../services/api-comicvine'
import { test } from './fixtures'
import { installFixtures } from './rollTransitionFixtures'

const VIEWPORTS = [
  { name: 'phone', width: 390, height: 844 },
  { name: 'desktop', width: 1440, height: 900 },
] as const

const OFFER_DELAY_MS = 2_000
// rollTransitionFixtures rolls thread 1, whose exact issue is 10.
const ISSUE_ID = 10
const COMICVINE_ISSUE_ID = '501'

interface Marks {
  offer: { start: number; end: number } | null
  skeletonSeen: boolean
  forbiddenText: string[]
}

declare global {
  interface Window {
    __rollQuietDetails?: Marks
  }
}

function intelligence(): ComicVineIssueIntelligence {
  return {
    comicvine_issue_id: COMICVINE_ISSUE_ID,
    comicvine_url: null,
    series_name: 'Roll Motion Comic 1',
    series_id: 1,
    issue_number: '1',
    name: 'Roll Motion Comic 1 #1',
    description: null,
    image_url: null,
    cover_date: null,
    store_date: null,
    creators: [],
    story_arcs: [],
    metadata_status: 'needs_hydration',
    refresh_retry_after_seconds: null,
  }
}

/**
 * Overrides layered on top of the Roll fixtures, so every unmatched read still
 * comes from the shared deterministic set.
 */
async function installAuditRoutes(page: Page): Promise<{ refreshes: string[] }> {
  const refreshes: string[] = []
  page.on('request', (request) => {
    if (request.url().includes('/metadata:refresh')) refreshes.push(request.url())
  })
  await page.route(
    new RegExp(`/api/v2/issues/${ISSUE_ID}/comicvine(?:\\?.*)?$`),
    (route) => route.fulfill({ json: intelligence() }),
  )
  await page.route('**/api/v2/roll/offer', async (route) => {
    await new Promise((resolve) => setTimeout(resolve, OFFER_DELAY_MS))
    // Keep the shared fixture's deterministic offer response.
    await route.fallback()
  })
  return { refreshes }
}

/** In-page marks: offer duration, any skeleton and any internal loading copy. */
async function startMarking(page: Page): Promise<void> {
  await page.evaluate(() => {
    const marks: Marks = { offer: null, skeletonSeen: false, forbiddenText: [] }
    window.__rollQuietDetails = marks

    new PerformanceObserver((list) => {
      // SAFETY: this observer is registered for type: 'resource' only, so every
      // entry is a PerformanceResourceTiming and responseEnd is present.
      for (const entry of list.getEntries() as PerformanceResourceTiming[]) {
        if (entry.name.includes('/api/v2/roll/offer')) {
          marks.offer = { start: entry.startTime, end: entry.responseEnd }
        }
      }
    }).observe({ type: 'resource', buffered: true })

    const sample = () => {
      if (document.querySelector('[data-testid="creator-status-hydrating"]')) {
        marks.skeletonSeen = true
      }
      for (const line of document.body.innerText.match(/[^\n]*(?:Hydrating|Retrying)[^\n]*/g) ?? []) {
        if (!marks.forbiddenText.includes(line)) marks.forbiddenText.push(line)
      }
    }
    sample()
    new MutationObserver(sample).observe(document.body, {
      childList: true,
      subtree: true,
      characterData: true,
    })
  })
}

for (const viewport of VIEWPORTS) {
  test(`quiet unhydrated creator state without a provider call at ${viewport.name}`, async ({ page }) => {
    await installFixtures(page, { die: 6, winner: 1 })
    const { refreshes } = await installAuditRoutes(page)
    await page.setViewportSize({ width: viewport.width, height: viewport.height })
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await expect(page.locator('.dice-3d[data-motion]')).toBeVisible()
    await startMarking(page)
    await page.getByTestId('main-die-3d').click()
    await expect(page.getByTestId('rating-pillars-grid')).toBeVisible({ timeout: 20_000 })

    // One quiet line, no skeleton and no internal loading copy.
    await expect(page.getByTestId('creator-status-not_hydrated')).toHaveText(
      "Creator details aren't available yet.",
    )
    await expect(page.getByTestId('creator-status-hydrating')).toHaveCount(0)
    await expect(page.getByText(/Hydrating|Retrying/)).toHaveCount(0)
    expect(refreshes).toEqual([])

    const marks = await page.evaluate(() => window.__rollQuietDetails ?? null)
    expect(marks?.offer).not.toBeNull()
    // The offer was held for the injected 2 s, measured in the page.
    expect(marks!.offer!.end - marks!.offer!.start).toBeGreaterThanOrEqual(OFFER_DELAY_MS - 100)
    expect(marks?.skeletonSeen).toBe(false)
    expect(marks!.forbiddenText).toEqual([])
  })
}
