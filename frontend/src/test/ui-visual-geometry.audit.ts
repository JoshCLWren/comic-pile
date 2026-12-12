import { mkdir, rm, writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import type { Page, Route } from '@playwright/test'
import { expect, test } from './fixtures'
import {
  captureRenderedAudit,
  type AuditPageResult,
  type AuditReport,
  type AuditViewport,
  writeAuditReport,
} from './ui-audit/harness'
import {
  AUDIT_FIXED_NOW,
  AUDIT_FIXED_USERNAME,
  stabilizeAuditApiPayload,
} from './ui-audit/stabilize'

const OUTPUT_DIRECTORY = join(process.cwd(), 'test-results', 'ui-audit')
const SCREENSHOT_DIRECTORY = join(OUTPUT_DIRECTORY, 'screenshots')
const results: AuditPageResult[] = []

const VIEWPORTS: AuditViewport[] = [
  { name: 'phone', width: 390, height: 844 },
  { name: 'tablet', width: 820, height: 1180 },
  { name: 'desktop', width: 1280, height: 900 },
  { name: 'wide-desktop', width: 1920, height: 1080 },
]

type Scenario = {
  name: string
  route: string
  checkBlankRegions: boolean
  prepare?: (page: Page) => Promise<void>
  afterCapture?: (page: Page) => Promise<void>
}

/**
 * Resolve the origin the console failure messages are anchored to from the
 * Playwright project configuration (or the already-navigated page), never from
 * a hard-coded host literal in scanned source.
 */
function resolveAuditOrigin(baseURL: string | undefined, page: Page): string {
  const configuredOrigin = baseURL ?? page.url()
  const { origin } = new URL(configuredOrigin)
  if (!origin.startsWith('http')) {
    throw new Error(`UI audit requires an HTTP origin, received ${configuredOrigin}`)
  }
  return origin
}

async function stabilizeApiRoute(route: Route): Promise<void> {
  const response = await route.fetch()
  const contentType = response.headers()['content-type'] ?? ''
  if (!contentType.includes('application/json')) {
    await route.fulfill({ response })
    return
  }

  const pathname = new URL(route.request().url()).pathname
  const payload = await response.json()
  await route.fulfill({
    response,
    json: stabilizeAuditApiPayload(pathname, payload),
  })
}

async function installStableAuditResponses(page: Page): Promise<void> {
  await page.route('**/api/v2/auth/me', stabilizeApiRoute)
  await page.route(/\/api\/v2\/activity(?:\?.*)?$/, stabilizeApiRoute)
  await page.route(/\/api\/v1\/sessions\/(?:current\/)?(?:\?.*)?$/, stabilizeApiRoute)
}

async function waitForApplicationState(page: Page, viewport: AuditViewport): Promise<void> {
  await page.locator('[data-app-shell-ready]').waitFor({ state: 'visible' })
  await expect(page.getByText('Loading page...', { exact: true })).toBeHidden()
  await expect(page.locator('main')).toBeVisible()
  if (viewport.width >= 768) {
    // The identity renders as the full username span in the expanded sidebar
    // and as the titled avatar in the collapsed rail (issue #2285). Either
    // visible form means the authenticated shell finished rendering.
    await expect(
      page.getByText(AUDIT_FIXED_USERNAME, { exact: true }).or(page.getByTitle(AUDIT_FIXED_USERNAME)),
    ).toBeVisible()
  }
  await page.evaluate(async () => {
    await document.fonts.ready
    await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()))
    await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()))
  })
}

async function openManualPicker(page: Page): Promise<void> {
  await page.getByRole('button', { name: 'Pick manually' }).click()
  await expect(page.getByRole('dialog', { name: 'Pick manually' })).toBeVisible()
}

async function enterDeterministicRatingState(page: Page): Promise<void> {
  // The Roll rating workspace belongs exclusively to an actual random offer.
  // Pick manually now opens the shared direct issue card, not that workspace.
  await page.getByRole('button', { name: 'Roll the dice' }).click()
  await expect(page.getByTestId('rating-pillars-grid')).toBeVisible({ timeout: 30000 })
  await expect(page.getByTestId('rating-actions')).toBeVisible()
  await page.locator('#rating-input').fill('4')
}

const SCENARIOS: Scenario[] = [
  {
    name: 'roll',
    route: '/',
    checkBlankRegions: true,
    prepare: async (page) => {
      await expect(page.getByRole('button', { name: 'Roll the dice' })).toBeVisible()
    },
  },
  {
    name: 'roll-rating',
    route: '/',
    checkBlankRegions: true,
    prepare: enterDeterministicRatingState,
    afterCapture: async (page) => {
      const rateResponse = page.waitForResponse(
        (response) => response.url().includes('/api/v2/issues/') && response.request().method() === 'PATCH',
      )
      await page.getByTestId('save-and-continue').click()
      expect((await rateResponse).ok()).toBe(true)
      await expect(page.getByTestId('rating-pillars-grid')).toBeHidden()
    },
  },
  {
    name: 'queue',
    route: '/queue',
    checkBlankRegions: true,
  },
  {
    name: 'history',
    route: '/history',
    checkBlankRegions: true,
  },
  {
    name: 'crossover-events',
    route: '/continuity-plans/events',
    checkBlankRegions: false,
  },
  {
    name: 'continuity-plans',
    route: '/continuity-plans',
    checkBlankRegions: false,
  },
  {
    name: 'continuity-planner',
    route: '/continuity-plans/new',
    checkBlankRegions: true,
    prepare: async (page) => {
      await expect(page.getByRole('heading', { name: 'New Reading Plan' })).toBeVisible()
    },
  },
  {
    name: 'manual-picker-dialog',
    route: '/',
    checkBlankRegions: false,
    prepare: openManualPicker,
    afterCapture: async (page) => {
      const dialog = page.getByRole('dialog', { name: 'Pick manually' })
      await dialog.getByRole('button', { name: 'Close modal' }).click()
      await expect(dialog).toBeHidden()
    },
  },
]

test.describe('cross-page visual and geometry audit (#2043)', () => {
  test.describe.configure({ mode: 'serial' })

  test.beforeAll(async () => {
    await rm(OUTPUT_DIRECTORY, { recursive: true, force: true })
    await mkdir(SCREENSHOT_DIRECTORY, { recursive: true })
  })

  for (const viewport of VIEWPORTS) {
    test(`${viewport.name} ${viewport.width}x${viewport.height}`, async ({ authenticatedWithThreadsPage, allowExpectedBrowserFailures, baseURL }) => {
      const page = authenticatedWithThreadsPage
      const viewportResults: AuditPageResult[] = []

      // A fresh audit reader has no reading session yet. GET
      // /v2/roll/bootstrap is a read-only projection and answers 404 until the
      // first Roll write initializes the session server-side, while the page
      // still renders Roll from the scoped resources (#4490, #6497). Allow
      // exactly that expected empty-state response pair; every other console
      // error, including a bootstrap failure with another status, still fails.
      const auditOrigin = resolveAuditOrigin(baseURL, page)
      allowExpectedBrowserFailures.allow(
        { category: 'console', message: `404 (Not Found) @ ${auditOrigin}/api/v2/roll/bootstrap` },
        { category: 'console', message: 'API Error: /v2/roll/bootstrap AxiosError: Request failed with status code 404' },
      )

      await installStableAuditResponses(page)
      await page.addInitScript({
        content: `(() => {
          const fixedNow = Date.parse(${JSON.stringify(AUDIT_FIXED_NOW)});
          const RealDate = Date;
          class FixedDate extends RealDate {
            constructor(...args) {
              super(...(args.length ? args : [fixedNow]));
            }
            static now() { return fixedNow; }
          }
          window.Date = FixedDate;
        })();`,
      })
      await page.setViewportSize({ width: viewport.width, height: viewport.height })

      for (const scenario of SCENARIOS) {
        await page.goto(scenario.route, { waitUntil: 'domcontentloaded' })
        await waitForApplicationState(page, viewport)
        await page.addStyleTag({
          content: `
            *, *::before, *::after {
              animation-duration: 0s !important;
              animation-delay: 0s !important;
              transition-duration: 0s !important;
              transition-delay: 0s !important;
              caret-color: transparent !important;
            }
          `,
        })
        await scenario.prepare?.(page)
        await page.evaluate(async () => {
          await document.fonts.ready
          await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()))
          await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()))
        })

        const fileStem = `${scenario.name}-${viewport.name}-${viewport.width}x${viewport.height}`
        const screenshotRelativePath = `screenshots/${fileStem}.png`
        const captured = await captureRenderedAudit(page, {
          scenario: scenario.name,
          route: scenario.route,
          viewport,
          checkBlankRegions: scenario.checkBlankRegions,
        })
        const diceCanvas = page.locator('#main-die-3d canvas')
        const screenshotMask = (await diceCanvas.count()) > 0 ? [diceCanvas] : []
        await page.screenshot({
          path: join(OUTPUT_DIRECTORY, screenshotRelativePath),
          fullPage: true,
          animations: 'disabled',
          caret: 'hide',
          mask: screenshotMask,
          maskColor: '#1c1917',
        })
        const result = { ...captured, screenshot: screenshotRelativePath }
        results.push(result)
        viewportResults.push(result)

        await scenario.afterCapture?.(page)
      }

      expect(viewportResults).toHaveLength(SCENARIOS.length)
      expect(viewportResults.every((result) => result.styleInventory.length > 0)).toBe(true)
    })
  }

  // Issue #5857: the mobile tab bar must stay aligned at narrow phone widths.
  // This lives in the rendered UI audit (not only the p0 suite) so CI produces
  // and uploads the four navigation screenshots as visual evidence.
  test('mobile navigation stays aligned at narrow phone widths', async ({ authenticatedPage, allowExpectedBrowserFailures, baseURL }, testInfo) => {
    const page = authenticatedPage
    // Same expected empty-state pair as the viewport audit: this fresh reader
    // has no session yet, so the read-only bootstrap projection answers 404
    // until the first Roll write initializes it (#4490, #6497).
    const auditOrigin = resolveAuditOrigin(baseURL, page)
    allowExpectedBrowserFailures.allow(
      { category: 'console', message: `404 (Not Found) @ ${auditOrigin}/api/v2/roll/bootstrap` },
      { category: 'console', message: 'API Error: /v2/roll/bootstrap AxiosError: Request failed with status code 404' },
    )
    await page.setViewportSize({ width: 390, height: 844 })
    const mobileNav = page.getByRole('navigation', { name: 'Mobile navigation' })

    for (const width of [320, 375, 390, 430]) {
      await page.setViewportSize({ width, height: 844 })
      await page.goto('/', { waitUntil: 'domcontentloaded' })
      await expect(mobileNav).toBeVisible()
      await expect(mobileNav.locator('.nav-item')).toHaveCount(5)
      await expect(mobileNav.getByRole('link', { name: 'Reading Lists page' })).toHaveText('Lists')
      await page.evaluate(async () => { await document.fonts.ready })

      const tabs = await mobileNav.locator('.nav-item').evaluateAll(items => items.map(item => {
        const icon = item.querySelector('svg')
        const label = item.querySelector('.nav-label')
        if (!icon || !label) throw new Error('Navigation tab must have an icon and label')
        const tabRect = item.getBoundingClientRect()
        const iconRect = icon.getBoundingClientRect()
        const labelRect = label.getBoundingClientRect()
        return {
          width: tabRect.width,
          height: tabRect.height,
          left: tabRect.left,
          right: tabRect.right,
          iconTop: iconRect.top,
          labelTop: labelRect.top,
          labelHeight: labelRect.height,
          lineHeight: Number.parseFloat(getComputedStyle(label).lineHeight),
          labelLeft: labelRect.left,
          labelRight: labelRect.right,
        }
      }))

      const first = tabs[0]
      for (const tab of tabs) {
        expect(tab.width).toBeGreaterThanOrEqual(44)
        expect(tab.height).toBeGreaterThanOrEqual(44)
        expect(Math.abs(tab.width - first.width)).toBeLessThanOrEqual(1)
        expect(Math.abs(tab.height - first.height)).toBeLessThanOrEqual(1)
        expect(Math.abs(tab.iconTop - first.iconTop)).toBeLessThanOrEqual(1)
        expect(Math.abs(tab.labelTop - first.labelTop)).toBeLessThanOrEqual(1)
        expect(tab.labelHeight).toBeLessThanOrEqual(tab.lineHeight + 1)
        expect(tab.labelLeft).toBeGreaterThanOrEqual(tab.left - 1)
        expect(tab.labelRight).toBeLessThanOrEqual(tab.right + 1)
        expect(tab.left).toBeGreaterThanOrEqual(0)
        expect(tab.right).toBeLessThanOrEqual(width)
      }

      const screenshot = await mobileNav.screenshot()
      await mkdir(SCREENSHOT_DIRECTORY, { recursive: true })
      await writeFile(join(SCREENSHOT_DIRECTORY, `mobile-navigation-${width}.png`), screenshot)
      await testInfo.attach(`mobile-navigation-${width}`, { body: screenshot, contentType: 'image/png' })
    }
  })

  test.afterAll(async () => {
    const report: AuditReport = {
      schemaVersion: 1,
      generatedAt: AUDIT_FIXED_NOW,
      fixture: 'fresh authenticatedWithThreadsPage user per viewport; three deterministic ten-issue threads; volatile username/session timestamps normalized',
      results,
    }
    await writeAuditReport(report, OUTPUT_DIRECTORY)
  })
})
