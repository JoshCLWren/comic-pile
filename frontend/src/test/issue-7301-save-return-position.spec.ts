/**
 * Issue #7301 - saving a rating from a non-zero Rate scroll offset must leave
 * the Roll stage settled on its first visible frame (no smooth corrective
 * scroll), and delayed post-save data must not move the die, mosaic or
 * controls afterwards. Desktop and mobile are both covered; reduced motion
 * keeps the instant anchor.
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import { installFixtures, VIEWPORTS } from './rollTransitionFixtures'

interface Rect { top: number; left: number; width: number; height: number }
interface RollFrame {
  scrollers: number[]
  die: Rect | null
  stage: Rect | null
  mosaic: Rect | null
  candidates: Rect | null
}

declare global {
  interface Window {
    __rollFirstFrame7301?: RollFrame | null
  }
}

const VIEWPORTS_7301 = VIEWPORTS.filter(
  (viewport) => viewport.name === 'desktop-1440x900' || viewport.name === 'mobile-390x844',
)

const READ_FRAME = () => {
  const scrollers: number[] = []
  let node: HTMLElement | null = document.querySelector('[data-testid="roll-stage"]')
  while (node && node !== document.body) {
    const overflowY = getComputedStyle(node).overflowY
    if (overflowY === 'auto' || overflowY === 'scroll') scrollers.push(Math.round(node.scrollTop))
    node = node.parentElement
  }
  const rect = (selector: string) => {
    const element = document.querySelector(selector)
    if (!element) return null
    const box = element.getBoundingClientRect()
    return { top: Math.round(box.top), left: Math.round(box.left), width: Math.round(box.width), height: Math.round(box.height) }
  }
  return {
    scrollers,
    die: rect('[data-testid="main-die-3d"]'),
    stage: rect('[data-testid="roll-stage"]'),
    mosaic: rect('[data-testid="creator-showcase-wall"]'),
    candidates: rect('[data-testid="roll-candidates-trigger"]'),
  }
}

async function readFrame(page: Page): Promise<RollFrame> {
  return page.evaluate(READ_FRAME)
}

/** Move every scrollable Rate ancestor away from the top, and report them. */
async function scrollRateWorkspace(page: Page): Promise<number[]> {
  return page.evaluate(() => {
    const touched: number[] = []
    let node: HTMLElement | null = document.querySelector('[data-testid="save-and-continue"]')
    while (node && node !== document.body) {
      const overflowY = getComputedStyle(node).overflowY
      const max = node.scrollHeight - node.clientHeight
      if ((overflowY === 'auto' || overflowY === 'scroll') && max > 1) {
        node.scrollTop = Math.min(320, max)
        touched.push(Math.round(node.scrollTop))
      }
      node = node.parentElement
    }
    return touched
  })
}

function expectSameTops(first: RollFrame, settled: RollFrame, label: string): void {
  for (const key of ['die', 'stage', 'mosaic', 'candidates'] as const) {
    expect(first[key], `${label}: ${key} present on the first frame`).not.toBeNull()
    expect(settled[key], `${label}: ${key} present when settled`).not.toBeNull()
    expect(Math.abs(first[key]!.top - settled[key]!.top), `${label}: ${key} top moved`).toBeLessThanOrEqual(2)
    expect(Math.abs(first[key]!.left - settled[key]!.left), `${label}: ${key} left moved`).toBeLessThanOrEqual(2)
  }
  expect(first.scrollers, `${label}: scroll offsets changed`).toEqual(settled.scrollers)
}

test.describe('issue #7301: save returns the Roll stage to its settled position', () => {
  for (const viewport of VIEWPORTS_7301) {
    test(`first Roll frame is settled after saving from a scrolled Rate view (${viewport.name})`, async ({ page }) => {
      // Delayed post-save read: the Last read data the screenshot showed
      // arriving while Roll was already visible. It is held until after the
      // first Roll frame is inspected, then released to prove it moves nothing.
      let releaseDelayed: () => void = () => undefined
      const delayedGate = new Promise<void>((resolve) => { releaseDelayed = resolve })
      let held = 0
      await page.route('**/api/v2/threads:batchGet', async (route) => {
        held += 1
        await delayedGate
        return route.fallback()
      })

      await installFixtures(page, { die: 20, winner: 3, providerCovers: true })
      await page.setViewportSize({ width: viewport.width, height: viewport.height })
      await page.goto('/', { waitUntil: 'domcontentloaded' })
      await expect(page.getByTestId('roll-stage')).toBeVisible()
      await page.getByTestId('main-die-3d').click()
      await expect(page.getByTestId('save-and-continue')).toBeVisible({ timeout: 15000 })

      // Optional Rate detail makes the workspace taller than 1440x900 so the
      // desktop bounded scroller (and #root on mobile) can hold a real offset.
      await page.getByRole('button', { name: 'Show context' }).click()
      await page.getByRole('button', { name: 'Show boundaries' }).click()

      const scrolled = await scrollRateWorkspace(page)
      expect(scrolled.length, 'a Rate scroller moved').toBeGreaterThan(0)
      expect(scrolled.some((offset) => offset > 0), 'the Rate workspace started off the top').toBe(true)

      await page.evaluate(() => {
        window.__rollFirstFrame7301 = null
        let sawRate = document.querySelector('.roll-rate-stage') != null
        const read = () => {
          const scrollers: number[] = []
          let node: HTMLElement | null = document.querySelector('[data-testid="roll-stage"]')
          while (node && node !== document.body) {
            const overflowY = getComputedStyle(node).overflowY
            if (overflowY === 'auto' || overflowY === 'scroll') scrollers.push(Math.round(node.scrollTop))
            node = node.parentElement
          }
          const rect = (selector: string) => {
            const element = document.querySelector(selector)
            if (!element) return null
            const box = element.getBoundingClientRect()
            return { top: Math.round(box.top), left: Math.round(box.left), width: Math.round(box.width), height: Math.round(box.height) }
          }
          return {
            scrollers,
            die: rect('[data-testid="main-die-3d"]'),
            stage: rect('[data-testid="roll-stage"]'),
            mosaic: rect('[data-testid="creator-showcase-wall"]'),
            candidates: rect('[data-testid="roll-candidates-trigger"]'),
          }
        }
        const tick = () => {
          if (document.querySelector('.roll-rate-stage') != null) { sawRate = true; requestAnimationFrame(tick); return }
          if (!sawRate) { requestAnimationFrame(tick); return }
          window.__rollFirstFrame7301 = read()
        }
        requestAnimationFrame(tick)
      })

      // Dispatch without Playwright's auto-scroll normalization so the Rate
      // offset survives to the save.
      await page.getByTestId('save-and-continue').dispatchEvent('click')
      await page.waitForFunction(() => window.__rollFirstFrame7301 != null, undefined, { timeout: 15000 })
      const first = await page.evaluate(() => window.__rollFirstFrame7301!)

      // The delayed read is pending and the first frame is already settled.
      await expect.poll(() => held).toBeGreaterThan(0)
      expect(first.die).not.toBeNull()
      expect(first.die!.top).toBeGreaterThanOrEqual(0)
      expect(first.die!.top + first.die!.height).toBeLessThanOrEqual(viewport.height)
      expect(first.scrollers.some((offset) => offset !== 0), 'the saved anchor landed off the top').toBe(false)

      // Release the delayed read and wait for it deterministically, then prove
      // the arriving data never moved the stage (no second corrective scroll).
      const delayedResponse = page.waitForResponse((response) => response.url().includes('/threads:batchGet'))
      releaseDelayed()
      await delayedResponse
      await expect.poll(async () => (await readFrame(page)).die?.top).toBe(first.die!.top)
      const settled = await readFrame(page)
      expectSameTops(first, settled, viewport.name)
    })
  }

  test('reduced motion keeps the first Roll frame settled after save', async ({ page }) => {
    await page.emulateMedia({ reducedMotion: 'reduce' })
    await installFixtures(page, { die: 20, winner: 3, providerCovers: true })
    await page.setViewportSize({ width: 390, height: 844 })
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await expect(page.getByTestId('roll-stage')).toBeVisible()
    await page.getByTestId('main-die-3d').click()
    await expect(page.getByTestId('save-and-continue')).toBeVisible({ timeout: 15000 })
    await scrollRateWorkspace(page)
    await page.getByTestId('save-and-continue').click()
    await expect(page.getByTestId('save-and-continue')).toHaveCount(0, { timeout: 15000 })
    const frame = await readFrame(page)
    expect(frame.scrollers.every((offset) => offset === 0)).toBe(true)
    expect(frame.die).not.toBeNull()
  })
})
