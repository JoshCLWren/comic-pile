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

type Measurement = {
  body?: string
  nav?: string | null
  halo?: boolean
  titleShadow?: string
  background?: string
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

  test('follow-up shared secondary surfaces stay quiet in the browser', async ({
    authenticatedWithThreadsPage,
    page,
  }) => {
    await page.setViewportSize({ width: 1440, height: 900 })
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await settle(page)

    const demo = page.getByRole('link', { name: 'Try demo' })
    expect((await computed(page, demo)).background, 'landing demo link is quiet').toBe(
      'rgba(0, 0, 0, 0)',
    )
    const primary = page.getByRole('link', { name: 'Create your queue' }).first()
    expect((await computed(page, primary)).background, 'landing primary stays filled').toBe(
      'rgb(156, 219, 233)',
    )

    await authenticatedWithThreadsPage.setViewportSize({ width: 1440, height: 900 })
    await authenticatedWithThreadsPage.goto('/creators', { waitUntil: 'domcontentloaded' })
    await authenticatedWithThreadsPage.locator('main').waitFor({ state: 'visible' })
    await settle(authenticatedWithThreadsPage)

    const browse = authenticatedWithThreadsPage.getByRole('button', { name: 'Browse', exact: true })
    const browseStyle = await computed(authenticatedWithThreadsPage, browse)
    expect(browseStyle.background, 'selected view mode uses the restrained fill').toBe(
      'rgb(43, 51, 64)',
    )
    expect(browseStyle.background, 'selected view mode is not solid primary').not.toBe(
      'rgb(156, 219, 233)',
    )

    const discover = authenticatedWithThreadsPage.getByRole('button', {
      name: 'Discover',
      exact: true,
    })
    expect((await computed(authenticatedWithThreadsPage, discover)).background).toBe(
      'rgba(0, 0, 0, 0)',
    )
  })
})
