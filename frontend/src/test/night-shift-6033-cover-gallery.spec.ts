/**
 * Issue #6033 browser evidence: the Queue and series detail surfaces are
 * cover-first, responsive, and built from the approved Night Shift semantic
 * tokens only. Captures the viewports named in the issue against the real
 * product fixtures (no mock data in the application) and checks containment,
 * ordering, and the exact manual actions the redesign must preserve.
 */
import { mkdir } from 'node:fs/promises'
import { join } from 'node:path'
import { expect, test } from './fixtures'
import { createThread, queueThreadTitle, waitForQueueReady } from './helpers'
import { BREAKPOINTS } from '../utils/responsive'

const OUTPUT_DIRECTORY = join(process.cwd(), '..', 'docs', 'evidence', 'night-shift-6033', 'screenshots')

const VIEWPORTS = [
  { name: 'desktop-1440', width: 1440, height: 900 },
  { name: 'desktop-1024', width: 1024, height: 768 },
  { name: 'tablet-820', width: 820, height: 1180 },
  { name: 'mobile-390', width: 390, height: 844 },
  { name: 'narrow-320', width: 320, height: 568 },
] as const

async function settle(page: import('@playwright/test').Page): Promise<void> {
  await page.evaluate(async () => {
    await document.fonts.ready
    await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()))
  })
}

async function noHorizontalOverflow(page: import('@playwright/test').Page): Promise<void> {
  const overflow = await page.evaluate(() => ({
    scrollWidth: document.documentElement.scrollWidth,
    clientWidth: document.documentElement.clientWidth,
  }))
  expect(overflow.scrollWidth, 'long titles must not force horizontal scroll').toBeLessThanOrEqual(
    overflow.clientWidth + 1,
  )
}

async function semanticColors(page: import('@playwright/test').Page): Promise<Record<string, string>> {
  return page.evaluate(() => {
    const root = getComputedStyle(document.documentElement)
    const names = ['--theme-bg-page', '--theme-bg-nav', '--theme-bg-panel', '--theme-comic-accent', '--theme-border']
    return Object.fromEntries(names.map((name) => [name, root.getPropertyValue(name).trim().toLowerCase()]))
  })
}

test.beforeAll(async () => {
  await mkdir(OUTPUT_DIRECTORY, { recursive: true })
})

test('Queue renders a cover-first gallery without repeating the first series', async ({
  authenticatedWithThreadsPage,
}) => {
  const page = authenticatedWithThreadsPage
  // Pin explicit Dark (#6639): the palette assertions below are Dark resolved.
  await page.context().addInitScript(() => {
    localStorage.setItem('comic-pile-appearance:v1', JSON.stringify({ version: 1, mode: 'dark' }))
  })

  for (const viewport of VIEWPORTS) {
    await page.setViewportSize({ width: viewport.width, height: viewport.height })
    await page.goto('/queue', { waitUntil: 'domcontentloaded' })
    await expect(page.getByTestId('queue-thread-list')).toBeVisible()
    await expect(page.getByTestId('series-detail-hero')).toHaveCount(0)
    await expect(page.getByTestId('queue-thread-item')).toHaveCount(3)
    // Each fixture series is a single gallery card; position #1 is not also
    // rendered by a separate hero above the gallery.
    await expect(queueThreadTitle(page, 'Test Thread 1')).toHaveCount(1)
    await expect(queueThreadTitle(page, 'Test Thread 2')).toHaveCount(1)
    await expect(queueThreadTitle(page, 'Test Thread 3')).toHaveCount(1)
    // The gallery row is the tablet-and-up presentation; below md the queue is
    // the unchanged single-column list (#6033).
    if (viewport.width >= BREAKPOINTS.md) {
      await expect(page.getByTestId('queue-gallery-row').first()).toBeVisible()
    } else {
      await expect(page.getByTestId('queue-gallery-row')).toHaveCount(0)
      await expect(page.getByTestId('queue-thread-item').first()).toBeVisible()
    }
    await settle(page)

    // Art dominates: each real cover frame keeps a 2/3 aspect ratio and the
    // active rows stay in saved queue order under the display sort toolbar.
    const coverGeometry = await page.getByTestId('queue-thread-series-cover').first().evaluate((element) => {
      const box = element.getBoundingClientRect()
      return { width: box.width, height: box.height }
    })
    expect(coverGeometry.height / coverGeometry.width).toBeCloseTo(1.5, 1)
    expect(await page.getByRole('button', { name: 'Position', exact: true })).toHaveAttribute('aria-pressed', 'true')
    expect(await semanticColors(page)).toEqual({
      '--theme-bg-page': '#14171d',
      '--theme-bg-nav': '#1b1f27',
      '--theme-bg-panel': '#222832',
      '--theme-comic-accent': '#9cdbe9',
      '--theme-border': '#363e4c',
    })
    await noHorizontalOverflow(page)

    await page.screenshot({
      path: join(OUTPUT_DIRECTORY, `queue-${viewport.name}.png`),
      fullPage: true,
      animations: 'disabled',
      caret: 'hide',
    })
  }
})

test('Queue renders a single-series queue exactly once at desktop and mobile sizes', async ({
  authenticatedPage,
}) => {
  const page = authenticatedPage
  await createThread(page, { title: 'Only Series', issues_remaining: 5, total_issues: 5 })

  for (const viewport of [VIEWPORTS[0], VIEWPORTS[3]] as const) {
    await page.setViewportSize({ width: viewport.width, height: viewport.height })
    await page.goto('/queue', { waitUntil: 'domcontentloaded' })
    await waitForQueueReady(page)
    await expect(page.getByTestId('queue-thread-item')).toHaveCount(1)
    await expect(queueThreadTitle(page, 'Only Series')).toHaveCount(1)
    await settle(page)
    await noHorizontalOverflow(page)
    await page.screenshot({
      path: join(OUTPUT_DIRECTORY, `queue-single-series-${viewport.name}.png`),
      fullPage: true,
      animations: 'disabled',
      caret: 'hide',
    })
  }
})

test('Queue keeps compact search, display sort and exact manual actions', async ({
  authenticatedWithThreadsPage,
}) => {
  const page = authenticatedWithThreadsPage
  await page.setViewportSize({ width: 1440, height: 900 })
  await page.goto('/queue', { waitUntil: 'domcontentloaded' })
  await expect(page.getByTestId('queue-thread-item')).toHaveCount(3)

  // The prototype's sample "Select" mode is not a product feature; the real
  // bulk surfaces are the existing map/exclusion flows and reviewable reads.
  await expect(page.getByRole('button', { name: 'Read & Rate' }).first()).toBeVisible()
  await expect(page.getByRole('button', { name: 'Position', exact: true })).toBeVisible()
  await page.screenshot({
    path: join(OUTPUT_DIRECTORY, 'queue-actions-desktop.png'),
    fullPage: true,
    animations: 'disabled',
  })

  const search = page.getByRole('textbox', { name: 'Search series' })
  await search.fill('Test Thread 2')
  await expect(page.getByTestId('queue-thread-item')).toHaveCount(1)
  await search.fill('')
  await expect(page.getByTestId('queue-thread-item')).toHaveCount(3)

  await page.getByRole('button', { name: 'Title', exact: true }).click()
  await expect(page.getByRole('button', { name: 'Title', exact: true })).toHaveAttribute('aria-pressed', 'true')
  await page.getByRole('button', { name: 'Position', exact: true }).click()
  await expect(page.getByRole('button', { name: 'Position', exact: true })).toHaveAttribute('aria-pressed', 'true')
})

test('Series details lead with the real cover and keep the canonical actions', async ({
  authenticatedWithThreadsPage,
}) => {
  const page = authenticatedWithThreadsPage
  for (const viewport of [VIEWPORTS[0], VIEWPORTS[3], VIEWPORTS[4]] as const) {
    await page.setViewportSize({ width: viewport.width, height: viewport.height })
    await page.goto('/queue', { waitUntil: 'domcontentloaded' })
    const first = page.getByTestId('queue-thread-item').first()
    await first.click()
    await expect(page.getByTestId('series-detail-hero')).toBeVisible()
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible()
    await expect(page.getByRole('link', { name: /my comics/i }).first()).toHaveAttribute('href', '/queue')
    await settle(page)
    await noHorizontalOverflow(page)
    await page.screenshot({
      path: join(OUTPUT_DIRECTORY, `series-detail-${viewport.name}.png`),
      fullPage: true,
      animations: 'disabled',
      caret: 'hide',
    })
  }
})
