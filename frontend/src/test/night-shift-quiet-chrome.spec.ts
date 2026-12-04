/**
 * Night Shift A2 (#6043) rendered chrome acceptance.
 *
 * Captures actual browser evidence for the shared shell, representative
 * authenticated routes, sidebar variants and the shuffle confirmation across
 * the required viewport bands. The assertions read computed styles: the
 * secondary actions must be unfilled and non-danger, and the Roll workspace
 * must no longer carry a large decorative halo.
 */
import { mkdir, writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import { expect, test } from './fixtures'

const OUTPUT_DIRECTORY = join(process.cwd(), 'test-results', 'night-shift-a2')
const SCREENSHOT_DIRECTORY = join(OUTPUT_DIRECTORY, 'screenshots')

// The evidence label lets the same rendered assertions capture both the A1
// foundation (base checkout) and this A2 branch. Screenshots and computed
// readings are written inside the tracked evidence tree so the before/after
// artifacts are attached to the pull request instead of a gitignored
// test-results directory.
const EVIDENCE_LABEL = process.env.EVIDENCE_LABEL === 'before' ? 'before' : 'after'
// `before` is a baseline capture against the A1 foundation: the A2 style
// assertions would intentionally fail there, so only computed readings and
// screenshots are retained. `after` is the regression assertion for this PR.
const BASELINE = EVIDENCE_LABEL === 'before'
const EVIDENCE_DIRECTORY = join(
  process.cwd(),
  '..',
  'docs',
  'evidence',
  'night-shift-a2',
  EVIDENCE_LABEL,
)
const EVIDENCE_SCREENSHOT_DIRECTORY = join(EVIDENCE_DIRECTORY, 'screenshots')
const FOLLOWUP_MEASUREMENTS_PATH = join(EVIDENCE_DIRECTORY, 'computed-followup.json')

type Measurement = {
  body?: string
  nav?: string | null
  halo?: boolean
  titleShadow?: string
  background?: string
  fill?: string
  color?: string
  border?: string
  shadow?: string
  contrastOnPage?: number
  dialogBackground?: string
  contrastOnDialog?: number
}

const measurements: Record<string, Measurement> = {}

function luminance(rgb: string): number {
  const channels = rgb.match(/[\d.]+/g)?.slice(0, 3).map(Number) ?? []
  if (channels.length !== 3) throw new Error(`Expected an rgb color, got ${rgb}`)
  const linear = channels.map((channel) => {
    const value = channel / 255
    return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4
  })
  return 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2]
}

function contrast(foreground: string, background: string): number {
  const light = Math.max(luminance(foreground), luminance(background))
  const dark = Math.min(luminance(foreground), luminance(background))
  return (light + 0.05) / (dark + 0.05)
}

const followupMeasurements: Record<string, Measurement> = {}

/**
 * Read a quiet secondary control, assert its contrast, and retain both a
 * cropped control image and the full rendered state in the tracked evidence
 * tree. Transparent fills are measured against the rendered surface behind
 * them so the reported ratio is the one a reader actually sees.
 */
async function captureFollowupSurface(
  page: import('@playwright/test').Page,
  label: string,
  locator: import('@playwright/test').Locator,
  backdrop: string,
): Promise<void> {
  const style = await computed(page, locator)
  const effectiveBackground =
    style.background === 'rgba(0, 0, 0, 0)' ? backdrop : style.background
  const ratio = contrast(style.color, effectiveBackground)
  expect(ratio, `${label} text contrast (${EVIDENCE_LABEL})`).toBeGreaterThanOrEqual(4.5)
  followupMeasurements[`${label}-${EVIDENCE_LABEL}`] = {
    ...style,
    // `fill` is the raw computed background (transparent for a quiet control);
    // `background` is the rendered backdrop used for the contrast ratio.
    fill: style.background,
    background: effectiveBackground,
    contrastOnPage: ratio,
  }
  await locator.screenshot({
    path: join(EVIDENCE_SCREENSHOT_DIRECTORY, `${label}-control-${EVIDENCE_LABEL}.png`),
    animations: 'disabled',
  })
  await page.screenshot({
    path: join(EVIDENCE_SCREENSHOT_DIRECTORY, `${label}-full-${EVIDENCE_LABEL}.png`),
    fullPage: true,
    animations: 'disabled',
    caret: 'hide',
  })
}

const VIEWPORTS = [
  { name: 'desktop-1440x900', width: 1440, height: 900 },
  { name: 'narrow-desktop-1024x768', width: 1024, height: 768 },
  { name: 'tablet-820x1180', width: 820, height: 1180 },
  { name: 'phone-390x844', width: 390, height: 844 },
  { name: 'narrow-phone-320x568', width: 320, height: 568 },
] as const

const ROUTES = [
  ['roll', '/'],
  ['queue', '/queue'],
  ['history', '/history'],
  ['reading-lists', '/reading-lists'],
] as const

async function settle(page: import('@playwright/test').Page): Promise<void> {
  await page.evaluate(async () => {
    await document.fonts.ready
    await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()))
  })
}

async function computed(
  page: import('@playwright/test').Page,
  locator: import('@playwright/test').Locator,
): Promise<{ background: string; color: string; border: string; shadow: string }> {
  return locator.evaluate((element) => {
    const style = getComputedStyle(element)
    return {
      background: style.backgroundColor,
      color: style.color,
      border: style.borderTopColor,
      shadow: style.textShadow,
    }
  })
}

test.describe('Night Shift A2 quiet chrome (#6043)', () => {
  test.beforeAll(async () => {
    await mkdir(SCREENSHOT_DIRECTORY, { recursive: true })
  })

  test.afterAll(async () => {
    await writeFile(
      join(OUTPUT_DIRECTORY, 'computed-styles.json'),
      `${JSON.stringify(measurements, null, 2)}\n`,
    )
  })

  test('shared surfaces stay quiet across the supported viewport bands', async ({
    authenticatedWithThreadsPage,
  }) => {
    const page = authenticatedWithThreadsPage
    for (const viewport of VIEWPORTS) {
      await page.setViewportSize({ width: viewport.width, height: viewport.height })
      for (const [label, route] of ROUTES) {
        await page.goto(route, { waitUntil: 'domcontentloaded' })
        await page.locator('main').waitFor({ state: 'visible' })
        await page.locator('h1').first().waitFor({ state: 'attached' })
        await settle(page)

        const foundation = await page.evaluate(() => ({
          body: getComputedStyle(document.body).backgroundColor,
          nav: document.querySelector('nav[aria-label="Desktop navigation"]')
            // SAFETY: the same selector was checked for non-null immediately above.
            ? getComputedStyle(document.querySelector('nav[aria-label="Desktop navigation"]')!).backgroundColor
            : null,
          halo: Array.from(document.querySelectorAll('[data-testid="roll-workspace"] *')).some(
            (element) => {
              const filter = getComputedStyle(element).filter
              const match = filter.match(/blur\((\d+)px\)/)
              return match !== null && Number(match[1]) >= 60
            },
          ),
          titleShadow: document.querySelector('h1')
            // SAFETY: the same selector was checked for non-null immediately above.
            ? getComputedStyle(document.querySelector('h1')!).textShadow
            : 'none',
        }))
        expect(foundation.body, `${label} ${viewport.name} page foundation`).toBe('rgb(20, 23, 29)')
        expect(foundation.halo, `${label} ${viewport.name} decorative Roll halo`).toBe(false)
        expect(foundation.titleShadow, `${label} ${viewport.name} title glow`).toBe('none')

        measurements[`${label}-${viewport.name}`] = foundation

        if (label === 'queue') {
          const shuffle = page.getByRole('button', { name: 'Shuffle', exact: true })
          const style = await computed(page, shuffle)
          expect(style.background, 'secondary shuffle must be unfilled').toBe('rgba(0, 0, 0, 0)')
          expect(style.color, 'secondary shuffle text uses the muted role').toBe('rgb(178, 189, 203)')
          expect(style.border, 'secondary shuffle border uses the semantic border role').toBe(
            'rgb(54, 62, 76)',
          )
          const ratio = contrast(style.color, foundation.body)
          expect(ratio, 'secondary shuffle text contrast on the page').toBeGreaterThanOrEqual(4.5)
          measurements[`${label}-${viewport.name}-shuffle`] = { ...style, contrastOnPage: ratio }
        }

        await page.screenshot({
          path: join(SCREENSHOT_DIRECTORY, `${label}-${viewport.name}.png`),
          fullPage: true,
          animations: 'disabled',
          caret: 'hide',
        })
      }
    }
  })

  test('sidebar variants keep the navigation surface and focus reachable', async ({
    authenticatedWithThreadsPage,
  }) => {
    const page = authenticatedWithThreadsPage
    await page.setViewportSize({ width: 1440, height: 900 })
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    const sidebar = page.getByRole('navigation', { name: 'Desktop navigation' })
    await expect(sidebar).toBeVisible()
    await settle(page)

    for (const state of ['expanded', 'collapsed'] as const) {
      if (state === 'collapsed') {
        await page.getByRole('button', { name: 'Collapse navigation' }).click()
        await expect(sidebar).toHaveAttribute('data-nav-collapsed', 'true')
        await settle(page)
      }
      expect(
        await sidebar.evaluate((element) => getComputedStyle(element).backgroundColor),
      ).toBe('rgb(27, 31, 39)')
      await sidebar.screenshot({
        path: join(SCREENSHOT_DIRECTORY, `sidebar-${state}-1440x900.png`),
        animations: 'disabled',
      })
    }

    const logout = sidebar.getByRole('button', { name: 'Log out' })
    expect((await computed(page, logout)).background).toBe('rgba(0, 0, 0, 0)')
    measurements['sidebar-expanded-1440x900'] = { background: 'rgb(27, 31, 39)' }
    measurements['sidebar-collapsed-1440x900'] = { background: 'rgb(27, 31, 39)' }
  })

  test('discovery, support, public and loading/error surfaces share the foundation', async ({
    authenticatedWithThreadsPage,
    page,
    allowExpectedBrowserFailures,
  }) => {
    // Local Vite HMR sockets cancel when the secondary pages close; the built
    // bundle used in CI has no dev client.
    allowExpectedBrowserFailures.allow({
      category: 'console',
      message: 'Network Error: canceled @',
    })
    const routes = [
      ['creators', '/creators'],
      ['identity-inbox', '/identity-inbox'],
      ['support', '/glossary'],
    ] as const
    for (const viewport of [VIEWPORTS[0], VIEWPORTS[3]]) {
      await authenticatedWithThreadsPage.setViewportSize({ width: viewport.width, height: viewport.height })
      for (const [label, route] of routes) {
        await authenticatedWithThreadsPage.goto(route, { waitUntil: 'domcontentloaded' })
        await authenticatedWithThreadsPage.locator('main').waitFor({ state: 'visible' })
        await settle(authenticatedWithThreadsPage)
        const background = await authenticatedWithThreadsPage.evaluate(
          () => getComputedStyle(document.body).backgroundColor,
        )
        expect(background, `${label} ${viewport.name}`).toBe('rgb(20, 23, 29)')
        await authenticatedWithThreadsPage.screenshot({
          path: join(SCREENSHOT_DIRECTORY, `${label}-${viewport.name}.png`),
          fullPage: true,
          animations: 'disabled',
          caret: 'hide',
        })
      }
    }

    await page.setViewportSize({ width: 1440, height: 900 })
    await page.goto('/login', { waitUntil: 'domcontentloaded' })
    await page.locator('main').waitFor({ state: 'visible' })
    await settle(page)
    expect(await page.evaluate(() => getComputedStyle(document.body).backgroundColor)).toBe(
      'rgb(20, 23, 29)',
    )
    await page.screenshot({
      path: join(SCREENSHOT_DIRECTORY, 'public-login-1440x900.png'),
      fullPage: true,
      animations: 'disabled',
      caret: 'hide',
    })

    const errorPage = await page.context().newPage()
    await errorPage.setViewportSize({ width: 1440, height: 900 })
    await errorPage.route('**/api/v2/threads*', (route) =>
      route.fulfill({ status: 503, json: { detail: 'Temporarily unavailable' } }),
    )
    await errorPage.goto('/queue', { waitUntil: 'domcontentloaded' })
    await expect(errorPage.getByText('Series count unavailable.')).toBeVisible()
    await settle(errorPage)
    await errorPage.screenshot({
      path: join(SCREENSHOT_DIRECTORY, 'queue-error-1440x900.png'),
      fullPage: true,
      animations: 'disabled',
      caret: 'hide',
    })
    await errorPage.close()
  })

  test('the shuffle confirmation stays a quiet secondary action', async ({
    authenticatedWithThreadsPage,
  }) => {
    const page = authenticatedWithThreadsPage
    await page.setViewportSize({ width: 1440, height: 900 })
    await page.goto('/queue', { waitUntil: 'domcontentloaded' })
    await page.getByRole('button', { name: 'Shuffle', exact: true }).click()
    const dialog = page.getByRole('dialog', { name: 'Shuffle Queue' })
    await expect(dialog).toBeVisible()
    await settle(page)

    const confirm = page.getByTestId('confirm-shuffle-queue')
    const style = await computed(page, confirm)
    expect(style.background, 'confirm must not be danger-filled').toBe('rgba(0, 0, 0, 0)')
    expect(style.color, 'confirm carries comic emphasis').toBe('rgb(156, 219, 233)')
    const dialogBackground = await dialog.evaluate((element) => getComputedStyle(element).backgroundColor)
    const ratio = contrast(style.color, dialogBackground)
    expect(ratio, 'confirm text contrast on the dialog surface').toBeGreaterThanOrEqual(4.5)
    measurements['shuffle-dialog-1440x900'] = { ...style, dialogBackground, contrastOnDialog: ratio }

    await dialog.screenshot({
      path: join(SCREENSHOT_DIRECTORY, 'shuffle-dialog-1440x900.png'),
      animations: 'disabled',
    })
    await dialog.getByRole('button', { name: 'Cancel' }).click()
    await expect(dialog).toBeHidden()
  })

  test('follow-up quiet surfaces keep computed contrast across every viewport band', async ({
    authenticatedWithThreadsPage,
    browser,
    allowExpectedBrowserFailures,
  }) => {
    // Local Vite HMR sockets cancel when secondary pages close; the built
    // bundle used in CI has no dev client.
    allowExpectedBrowserFailures.allow({
      category: 'console',
      message: 'Network Error: canceled @',
    })
    // This case walks every required viewport band across all follow-up
    // surfaces, so it is intentionally longer than the default 60s budget.
    test.setTimeout(6 * 60 * 1000)
    await mkdir(EVIDENCE_SCREENSHOT_DIRECTORY, { recursive: true })

    // Public landing: a fresh anonymous context is required because the
    // authenticated fixtures install the token on the shared `page` fixture
    // and an authenticated visit to `/` redirects to the Roll workspace.
    for (const viewport of VIEWPORTS) {
      const publicContext = await browser.newContext({
        viewport: { width: viewport.width, height: viewport.height },
      })
      const publicPage = await publicContext.newPage()
      await publicPage.goto('/', { waitUntil: 'domcontentloaded' })
      await publicPage.locator('main').waitFor({ state: 'visible' })
      await settle(publicPage)
      const body = await publicPage.evaluate(() => getComputedStyle(document.body).backgroundColor)
      const demo = publicPage.getByRole('link', { name: 'Try demo' })
      if (!BASELINE) {
        expect((await computed(publicPage, demo)).background, 'landing demo link is quiet').toBe(
          'rgba(0, 0, 0, 0)',
        )
      }
      const primary = publicPage.getByRole('link', { name: 'Create your queue' }).first()
      expect((await computed(publicPage, primary)).background, 'landing primary stays filled').toBe(
        'rgb(156, 219, 233)',
      )
      await captureFollowupSurface(publicPage, `landing-${viewport.name}`, demo, body)
      await publicContext.close()
    }

    // Authenticated shared utility surfaces changed by the follow-up pass.
    const surfaces = [
      { label: 'settings-sign-out', route: '/settings', name: 'Sign out', role: 'button' },
      {
        label: 'identity-inbox-utility',
        route: '/identity-inbox',
        name: 'Resolve duplicates',
        role: 'link',
      },
      { label: 'history-recovery', route: '/history', name: 'Clear filters', role: 'button' },
      { label: 'creators-view-mode', route: '/creators', name: 'Browse', role: 'button' },
    ] as const

    for (const viewport of VIEWPORTS) {
      for (const surface of surfaces) {
        const surfacePage = authenticatedWithThreadsPage
        await surfacePage.setViewportSize({ width: viewport.width, height: viewport.height })
        await surfacePage.goto(surface.route, { waitUntil: 'domcontentloaded' })
        await surfacePage.locator('main').waitFor({ state: 'visible' })
        await settle(surfacePage)
        const body = await surfacePage.evaluate(
          () => getComputedStyle(document.body).backgroundColor,
        )
        const control = surfacePage.getByRole(surface.role, {
          name: surface.name,
          exact: true,
        })
        await expect(control).toBeVisible()
        const label = `${surface.label}-${viewport.name}`
        await captureFollowupSurface(surfacePage, label, control, body)

        if (surface.label === 'creators-view-mode' && !BASELINE) {
          expect((await computed(surfacePage, control)).background, 'selected view mode fill').toBe(
            'rgb(43, 51, 64)',
          )
          const discover = surfacePage.getByRole('button', { name: 'Discover', exact: true })
          expect((await computed(surfacePage, discover)).background).toBe('rgba(0, 0, 0, 0)')
        }
      }
    }

    // Quiet dialog confirmation at every viewport, including mobile bottom sheets.
    for (const viewport of VIEWPORTS) {
      await authenticatedWithThreadsPage.setViewportSize({
        width: viewport.width,
        height: viewport.height,
      })
      await authenticatedWithThreadsPage.goto('/queue', { waitUntil: 'domcontentloaded' })
      await authenticatedWithThreadsPage.getByRole('button', { name: 'Shuffle', exact: true }).click()
      const dialog = authenticatedWithThreadsPage.getByRole('dialog', { name: 'Shuffle Queue' })
      await expect(dialog).toBeVisible()
      await settle(authenticatedWithThreadsPage)
      const confirm = authenticatedWithThreadsPage.getByTestId('confirm-shuffle-queue')
      const style = await computed(authenticatedWithThreadsPage, confirm)
      const dialogBackground = await dialog.evaluate(
        (element) => getComputedStyle(element).backgroundColor,
      )
      if (!BASELINE) {
        expect(style.background, 'dialog confirm stays unfilled').toBe('rgba(0, 0, 0, 0)')
      }
      const ratio = contrast(style.color, dialogBackground)
      expect(ratio, 'dialog confirm contrast').toBeGreaterThanOrEqual(4.5)
      followupMeasurements[`shuffle-confirm-${viewport.name}-${EVIDENCE_LABEL}`] = {
        ...style,
        fill: style.background,
        dialogBackground,
        contrastOnDialog: ratio,
      }
      await dialog.screenshot({
        path: join(
          EVIDENCE_SCREENSHOT_DIRECTORY,
          `shuffle-dialog-${viewport.name}-${EVIDENCE_LABEL}.png`,
        ),
        animations: 'disabled',
      })
      await dialog.getByRole('button', { name: 'Cancel' }).click()
      await expect(dialog).toBeHidden()
    }

    // Sidebar variants keep navigation and its quiet log-out control reachable.
    await authenticatedWithThreadsPage.setViewportSize({ width: 1440, height: 900 })
    await authenticatedWithThreadsPage.goto('/', { waitUntil: 'domcontentloaded' })
    const sidebar = authenticatedWithThreadsPage.getByRole('navigation', {
      name: 'Desktop navigation',
    })
    await expect(sidebar).toBeVisible()
    for (const state of ['expanded', 'collapsed'] as const) {
      if (state === 'collapsed') {
        await authenticatedWithThreadsPage.getByRole('button', { name: 'Collapse navigation' }).click()
        await expect(sidebar).toHaveAttribute('data-nav-collapsed', 'true')
      }
      await settle(authenticatedWithThreadsPage)
      const background = await sidebar.evaluate(
        (element) => getComputedStyle(element).backgroundColor,
      )
      const logout = sidebar.getByRole('button', { name: 'Log out' })
      const label = `navigation-${state}-1440x900-${EVIDENCE_LABEL}`
      followupMeasurements[label] = { background }
      expect(background, `${state} navigation surface`).toBe('rgb(27, 31, 39)')
      if (!BASELINE) {
        expect((await computed(authenticatedWithThreadsPage, logout)).background).toBe(
          'rgba(0, 0, 0, 0)',
        )
      }
      await sidebar.screenshot({
        path: join(EVIDENCE_SCREENSHOT_DIRECTORY, `${label}.png`),
        animations: 'disabled',
      })
    }

    await writeFile(FOLLOWUP_MEASUREMENTS_PATH, `${JSON.stringify(followupMeasurements, null, 2)}\n`)
  })
})
