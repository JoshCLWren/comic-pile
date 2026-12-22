/**
 * Issue #7526 rendered UI audit: quiet creator-credit loading on the Roll
 * screen.
 *
 * The real Roll page is driven through the shared deterministic Roll fixtures,
 * with a 2 s delay injected on the offer (as the issue asks) and the exact-issue
 * creator refresh held open until the loading surface has been inspected. Every
 * timing is captured in the page with performance.now()/PerformanceObserver, so
 * the assertions describe what the reader saw instead of how busy the runner
 * was.
 */
import { expect, type Page } from '@playwright/test'
import type { ComicVineIssueIntelligence, MetadataRefreshResponse } from '../services/api-comicvine'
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
  refresh: { start: number; end: number } | null
  skeletonShownAt: number | null
  skeletonHiddenAt: number | null
  forbiddenText: string[]
}

declare global {
  interface Window {
    __roll7526?: Marks
  }
}

function deferred() {
  let resolve: () => void = () => undefined
  const promise = new Promise<void>((settle) => {
    resolve = () => settle()
  })
  return { promise, resolve }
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

function refreshResponse(outcome: MetadataRefreshResponse['outcome']): MetadataRefreshResponse {
  return {
    issue_id: ISSUE_ID,
    refreshed: outcome === 'complete' || outcome === 'no_credits',
    comicvine_issue_id: COMICVINE_ISSUE_ID,
    outcome,
    retry_after_seconds: null,
  }
}

interface AuditRequests {
  intelligence: string[]
  refreshes: string[]
}

/**
 * Overrides layered on top of the Roll fixtures, so every unmatched read still
 * comes from the shared deterministic set.
 */
async function installAuditRoutes(page: Page): Promise<{ requests: AuditRequests; releaseRefresh: () => void }> {
  const requests: AuditRequests = { intelligence: [], refreshes: [] }
  const refreshGate = deferred()
  let refreshCalls = 0

  page.on('request', (request) => {
    const url = request.url()
    if (url.includes(`/v2/issues/${ISSUE_ID}/comicvine`)) requests.intelligence.push(url)
    if (url.includes('/metadata:refresh')) requests.refreshes.push(url)
  })

  await page.route(
    new RegExp(`/api/v2/issues/${ISSUE_ID}/comicvine(?:\\?.*)?$`),
    (route) => route.fulfill({ json: intelligence() }),
  )
  await page.route(
    new RegExp(`/api/v2/comicvine/issues/${ISSUE_ID}/metadata:refresh$`),
    async (route) => {
      refreshCalls += 1
      // The first refresh stays in flight while the audit inspects the loading
      // surface; the reader's later Try again resolves immediately.
      if (refreshCalls === 1) {
        await refreshGate.promise
        return route.fulfill({ json: refreshResponse('invalid_response') })
      }
      return route.fulfill({ json: refreshResponse('complete') })
    },
  )
  await page.route('**/api/v2/roll/offer', async (route) => {
    await new Promise((resolve) => setTimeout(resolve, OFFER_DELAY_MS))
    // Keep the shared fixture's deterministic offer response.
    await route.fallback()
  })

  return { requests, releaseRefresh: refreshGate.resolve }
}

/** In-page marks: offer/refresh durations, skeleton visibility and any internal copy. */
async function startMarking(page: Page): Promise<void> {
  await page.evaluate(() => {
    const marks: Marks = {
      offer: null,
      refresh: null,
      skeletonShownAt: null,
      skeletonHiddenAt: null,
      forbiddenText: [],
    }
    window.__roll7526 = marks

    const seen = new Set<string>()
    new PerformanceObserver((list) => {
      // SAFETY: this observer is registered for type: 'resource' only, so every
      // entry is a PerformanceResourceTiming and responseEnd is present.
      for (const entry of list.getEntries() as PerformanceResourceTiming[]) {
        if (seen.has(entry.name)) continue
        if (entry.name.includes('/api/v2/roll/offer')) {
          seen.add(entry.name)
          marks.offer = { start: entry.startTime, end: entry.responseEnd }
        } else if (/metadata(?::|%3A)refresh/.test(entry.name)) {
          seen.add(entry.name)
          marks.refresh = { start: entry.startTime, end: entry.responseEnd }
        }
      }
    }).observe({ type: 'resource', buffered: true })

    const sample = () => {
      const skeleton = document.querySelector('[data-testid="creator-status-hydrating"]')
      if (skeleton && marks.skeletonShownAt == null) marks.skeletonShownAt = performance.now()
      if (!skeleton && marks.skeletonShownAt != null && marks.skeletonHiddenAt == null) {
        marks.skeletonHiddenAt = performance.now()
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
  test(`quiet creator loading, then one failure line at ${viewport.name}`, async ({ page }) => {
    const { offers } = await installFixtures(page, { die: 6, winner: 1 })
    const { requests, releaseRefresh } = await installAuditRoutes(page)
    await page.setViewportSize({ width: viewport.width, height: viewport.height })
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await expect(page.locator('.dice-3d[data-motion]')).toBeVisible()
    await startMarking(page)
    await page.getByTestId('main-die-3d').click()
    await expect(page.getByTestId('rating-pillars-grid')).toBeVisible({ timeout: 20_000 })

    // While the exact-issue refresh is in flight: a real skeleton, no copy and
    // no retry control.
    const skeleton = page.getByTestId('creator-status-hydrating')
    await expect(skeleton).toBeVisible()
    const box = await skeleton.boundingBox()
    expect(box?.width ?? 0).toBeGreaterThan(0)
    expect(box?.height ?? 0).toBeGreaterThan(0)
    const status = await skeleton.evaluate((element) => ({
      busy: element.parentElement?.getAttribute('aria-busy'),
      text: element.parentElement?.textContent ?? '',
    }))
    expect(status.busy).toBe('true')
    expect(status.text).toBe('')
    await expect(page.getByTestId('creator-metadata-retry')).toHaveCount(0)
    await expect(page.getByText(/Hydrating|Retrying/)).toHaveCount(0)

    // The terminal outcome is one quiet line, and the only control is a real,
    // enabled Try again.
    releaseRefresh()
    await expect(page.getByTestId('creator-status-invalid_response')).toHaveText(
      "Creator details aren't available right now.",
    )
    const retry = page.getByTestId('creator-metadata-retry')
    await expect(retry).toBeEnabled()
    await expect(retry).toHaveText('Try again')

    const marks = await page.evaluate(() => window.__roll7526 ?? null)
    expect(marks?.offer).not.toBeNull()
    // The offer was held for the injected 2 s, measured in the page.
    expect(marks!.offer!.end - marks!.offer!.start).toBeGreaterThanOrEqual(OFFER_DELAY_MS - 100)
    expect(marks?.refresh).not.toBeNull()
    expect(marks!.skeletonShownAt).not.toBeNull()
    expect(marks!.skeletonHiddenAt).not.toBeNull()
    // Skeleton only after the Roll settled, while the refresh was still open,
    // and gone only after it answered.
    expect(marks!.skeletonShownAt!).toBeGreaterThan(marks!.offer!.end)
    expect(marks!.skeletonShownAt!).toBeLessThanOrEqual(marks!.refresh!.end)
    expect(marks!.skeletonHiddenAt!).toBeGreaterThan(marks!.refresh!.end)
    expect(marks!.forbiddenText).toEqual([])

    expect(offers).toHaveLength(1)
    expect(requests.intelligence[0]).toContain(`/api/v2/issues/${ISSUE_ID}/comicvine`)
    expect(requests.refreshes[0]).toContain(`/api/v2/comicvine/issues/${ISSUE_ID}/metadata:refresh`)

    // Try again is a working control, not just an enabled-looking one.
    await retry.click()
    await expect(page.getByTestId('creator-status-complete')).toHaveText('Creator details updated.')
    await expect(page.getByTestId('creator-metadata-retry')).toHaveCount(0)
    expect(requests.refreshes).toHaveLength(2)
  })
}
