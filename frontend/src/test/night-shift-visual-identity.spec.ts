/**
 * Issue #5980 browser acceptance: Night Shift is the only visual identity.
 *
 * Captures desktop and mobile evidence for the main authenticated surfaces and
 * representative dialogs, asserts the approved Dark palette resolves from the
 * central semantic variables, and proves that an identified legacy dark
 * choice stays Dark while a stale `data-theme` attribute cannot change
 * rendering. These tests pin the explicit Dark preference (#6639); System,
 * Light, corrupt-storage and Settings scenarios live in
 * issue-6639-appearance-mode.spec.ts.
 */
import { mkdir, rm } from 'node:fs/promises'
import { join } from 'node:path'
import { expect, test } from './fixtures'
import { pinDarkAppearance, pinLegacyDarkAppearance, settle } from './harness/appearance'
import { loadWithoutStoredReaderCache } from './harness/readerCache'

const DESKTOP_VIEWPORT = { width: 1280, height: 900 }
const MOBILE_VIEWPORT = { width: 390, height: 844 }
const OUTPUT_DIRECTORY = join(process.cwd(), 'test-results', 'night-shift-audit')
const SCREENSHOT_DIRECTORY = join(OUTPUT_DIRECTORY, 'screenshots')

const PALETTE_TOKENS = [
  '--theme-bg-page',
  '--theme-bg-nav',
  '--theme-bg-panel',
  '--theme-bg-hover',
  '--theme-text-primary',
  '--theme-text-muted',
  '--theme-comic-accent',
  '--theme-continuity-accent',
  '--theme-border',
  '--theme-primary-action',
  '--theme-primary-action-text',
  '--die-light',
  '--die-dark',
  '--die-edge',
] as const

type Palette = Record<(typeof PALETTE_TOKENS)[number], string>

const EXPECTED_PALETTE: Palette = {
  '--theme-bg-page': '#14171d',
  '--theme-bg-nav': '#1b1f27',
  '--theme-bg-panel': '#222832',
  '--theme-bg-hover': '#2b3340',
  '--theme-text-primary': '#eef1f4',
  '--theme-text-muted': '#b2bdcb',
  '--theme-comic-accent': '#9cdbe9',
  '--theme-continuity-accent': '#c1a7f5',
  '--theme-border': '#363e4c',
  '--theme-primary-action': '#9cdbe9',
  '--theme-primary-action-text': '#111111',
  '--die-light': '#c2e9f1',
  '--die-dark': '#658e97',
  '--die-edge': '#161c24',
}

async function readPalette(page: import('@playwright/test').Page): Promise<Palette> {
  const values = await page.evaluate((names) => {
    const styles = getComputedStyle(document.documentElement)
    return names.map((name) => {
      const value = styles.getPropertyValue(name).trim().toLowerCase()
      // CSSOM serializes #111111 as #111; normalize for the contract comparison.
      return /^#[0-9a-f]{3}$/.test(value)
        ? `#${value[1]}${value[1]}${value[2]}${value[2]}${value[3]}${value[3]}`
        : value
    })
  }, PALETTE_TOKENS)
  // SAFETY: PALETTE_TOKENS and values are parallel arrays.
  return Object.fromEntries(PALETTE_TOKENS.map((name, index) => [name, values[index]])) as Palette
}

/** Pin explicit Dark (#6639); the legacy variant simulates a pre-#5980 dark choice. */
async function controlContrast(
  locator: import('@playwright/test').Locator,
): Promise<number> {
  return locator.evaluate((element) => {
    const luminance = (color: string) => {
      const channels = color.match(/[\d.]+/g)?.slice(0, 3).map(Number) ?? []
      const linear = channels.map((channel) => {
        const value = channel / 255
        return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4
      })
      return 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2]
    }
    const style = getComputedStyle(element)
    const foreground = luminance(style.color)
    const background = luminance(style.backgroundColor)
    const light = Math.max(foreground, background)
    const dark = Math.min(foreground, background)
    return (light + 0.05) / (dark + 0.05)
  })
}

type RenderedRgb = [number, number, number]
type RenderedDiePixels = {
  face: RenderedRgb
  rim: RenderedRgb
  faceToCoinRatio: number
  bandPixels: number
}

/** Wait for the WebGL die to stop animating without an arbitrary fixed sleep. */
async function waitForStableCanvas(
  page: import('@playwright/test').Page,
  canvas: import('@playwright/test').Locator,
): Promise<void> {
  let previous = await canvas.screenshot()
  for (let frame = 0; frame < 120; frame++) {
    await page.evaluate(() => new Promise<void>((resolve) => requestAnimationFrame(() => resolve())))
    const next = await canvas.screenshot()
    if (next.equals(previous)) return
    previous = next
  }
  throw new Error('Die canvas did not settle into a stable rendered frame')
}

/**
 * Decode an actual rendered WebGL frame and separate the coin's lit face from
 * its rim. Source-string assertions cannot prove the atlas margin is sampled.
 * The page behind the transparent canvas is opaque, so locate the coin with
 * rays from the bright face centroid out to the surrounding background. A rim
 * sampled from a lit tile has no dark band and the face reaches the silhouette.
 */
async function renderedDiePixels(
  page: import('@playwright/test').Page,
  canvas: import('@playwright/test').Locator,
): Promise<RenderedDiePixels> {
  const pngBase64 = (await canvas.screenshot()).toString('base64')
  return page.evaluate(async (base64): Promise<RenderedDiePixels> => {
    const image = new Image()
    image.src = `data:image/png;base64,${base64}`
    await image.decode()
    const surface = document.createElement('canvas')
    surface.width = image.naturalWidth
    surface.height = image.naturalHeight
    const ctx = surface.getContext('2d')
    if (!ctx) throw new Error('Unable to decode rendered die pixels')
    ctx.drawImage(image, 0, 0)
    const pixels = ctx.getImageData(0, 0, surface.width, surface.height).data
    const luminance = (r: number, g: number, b: number) =>
      0.2126 * r + 0.7152 * g + 0.0722 * b
    const background = [pixels[0], pixels[1], pixels[2]]

    const bright: Array<{ x: number; y: number; color: [number, number, number] }> = []
    for (let y = 0; y < surface.height; y++) {
      for (let x = 0; x < surface.width; x++) {
        const index = (y * surface.width + x) * 4
        const color: [number, number, number] = [pixels[index], pixels[index + 1], pixels[index + 2]]
        if (luminance(...color) > 60) bright.push({ x, y, color })
      }
    }
    if (!bright.length) throw new Error('Die canvas rendered no lit face pixels')
    const centerX = bright.reduce((sum, point) => sum + point.x, 0) / bright.length
    const centerY = bright.reduce((sum, point) => sum + point.y, 0) / bright.length
    const face: [number, number, number] = [
      bright.reduce((sum, point) => sum + point.color[0], 0) / bright.length,
      bright.reduce((sum, point) => sum + point.color[1], 0) / bright.length,
      bright.reduce((sum, point) => sum + point.color[2], 0) / bright.length,
    ]

    const faceToCoinRatios: number[] = []
    const bandColors: Array<[number, number, number]> = []
    for (let ray = 0; ray < 72; ray++) {
      const angle = (ray / 72) * 2 * Math.PI
      let lastBright = 0
      let lastCoin = 0
      // Walk to the canvas edge. The hero coin is wider than 200 pixels (#7747),
      // so a fixed cap stops on the lit face and never reaches the rim.
      for (let radius = 1; radius < Math.max(surface.width, surface.height); radius++) {
        const x = Math.round(centerX + radius * Math.cos(angle))
        const y = Math.round(centerY + radius * Math.sin(angle))
        if (x < 0 || y < 0 || x >= surface.width || y >= surface.height) break
        const index = (y * surface.width + x) * 4
        const color: [number, number, number] = [pixels[index], pixels[index + 1], pixels[index + 2]]
        if (color.every((value, channel) => Math.abs(value - background[channel]) <= 3)) break
        lastCoin = radius
        if (luminance(...color) > 60) lastBright = radius
      }
      if (lastCoin > 0) faceToCoinRatios.push(lastBright / lastCoin)
      for (let radius = lastBright + 2; radius < lastCoin; radius++) {
        const x = Math.round(centerX + radius * Math.cos(angle))
        const y = Math.round(centerY + radius * Math.sin(angle))
        const index = (y * surface.width + x) * 4
        bandColors.push([pixels[index], pixels[index + 1], pixels[index + 2]])
      }
    }
    faceToCoinRatios.sort((a, b) => a - b)
    if (!faceToCoinRatios.length) throw new Error('Die coin silhouette was not rendered')
    const rim: [number, number, number] = bandColors.length
      ? [
          bandColors.reduce((sum, color) => sum + color[0], 0) / bandColors.length,
          bandColors.reduce((sum, color) => sum + color[1], 0) / bandColors.length,
          bandColors.reduce((sum, color) => sum + color[2], 0) / bandColors.length,
        ]
      : [0, 0, 0]
    return {
      face,
      rim,
      faceToCoinRatio: faceToCoinRatios[Math.floor(faceToCoinRatios.length / 2)],
      bandPixels: bandColors.length,
    }
  }, pngBase64)
}

test.describe('Night Shift single visual identity (#5980)', () => {
  test.beforeAll(async () => {
    await rm(OUTPUT_DIRECTORY, { recursive: true, force: true })
    await mkdir(SCREENSHOT_DIRECTORY, { recursive: true })
  })

  test('authenticated surfaces and the actual die render the approved palette at desktop and mobile', async ({
    authenticatedWithThreadsPage,
  }) => {
    const page = authenticatedWithThreadsPage
    await pinDarkAppearance(page)
    const routes = [
      ['roll', '/'],
      ['queue', '/queue'],
      ['reading-lists', '/reading-lists'],
      ['history', '/history'],
    ] as const

    for (const [viewportName, viewport] of [
      ['desktop', DESKTOP_VIEWPORT],
      ['mobile', MOBILE_VIEWPORT],
    ] as const) {
      await page.setViewportSize(viewport)
      for (const [label, route] of routes) {
        await page.goto(route, { waitUntil: 'domcontentloaded' })
        await page.locator('main').waitFor({ state: 'visible' })
        // The startup shell has its own <main>; measure the app, not the shell.
        await expect(page.locator('#bootstrap-shell')).toHaveCount(0)
        await settle(page)

        expect(await readPalette(page), `${label} palette at ${viewportName}`).toEqual(EXPECTED_PALETTE)
        const navigationBackgrounds = await page.evaluate(() => {
          const background = (selector: string) => {
            const element = document.querySelector(selector)
            return element ? getComputedStyle(element).backgroundColor : null
          }
          return {
            desktop: background('nav[aria-label="Desktop navigation"]'),
            mobile: background('nav[aria-label="Mobile navigation"]'),
          }
        })
        expect(navigationBackgrounds.desktop, `${label} desktop nav at ${viewportName}`).toBe(
          'rgb(27, 31, 39)',
        )
        expect(navigationBackgrounds.mobile, `${label} mobile nav at ${viewportName}`).toBe(
          'rgb(27, 31, 39)',
        )
        expect(
          await page.evaluate(() => document.documentElement.getAttribute('data-theme')),
        ).toBeNull()
        if (label === 'queue') {
          expect(
            await controlContrast(page.getByRole('button', { name: 'Add series', exact: true }).first()),
          ).toBeGreaterThanOrEqual(4.5)
          await page.getByTestId('queue-more-actions').click()
          expect(
            await controlContrast(page.getByRole('menuitem', { name: 'Shuffle', exact: true })),
          ).toBeGreaterThanOrEqual(4.5)
          await page.keyboard.press('Escape')
          await expect(page.getByRole('button', { name: 'Position', exact: true })).toHaveAttribute(
            'aria-pressed',
            'true',
          )
        }
        if (label === 'reading-lists') {
          expect(
            await controlContrast(page.getByRole('link', { name: 'Add reading list', exact: true })),
          ).toBeGreaterThanOrEqual(4.5)
        }

        await page.screenshot({
          path: join(SCREENSHOT_DIRECTORY, `${label}-${viewportName}.png`),
          fullPage: true,
          animations: 'disabled',
          caret: 'hide',
        })
      }

      await page.goto('/', { waitUntil: 'domcontentloaded' })
      const die = page.getByTestId('main-die-3d')
      await expect(die).toBeVisible()
      await settle(page)
      expect(await readPalette(page)).toEqual(EXPECTED_PALETTE)
      await die.screenshot({
        path: join(SCREENSHOT_DIRECTORY, `die-${viewportName}.png`),
        animations: 'disabled',
      })
    }
  })

  test('the d2 rim renders the dark edge material instead of the lit face', async ({
    authenticatedWithThreadsPage,
  }) => {
    const page = authenticatedWithThreadsPage
    await pinDarkAppearance(page)
    // The idle die now turns without stopping (#7233), so a stable frame
    // needs reduced motion.
    await page.emulateMedia({ reducedMotion: 'reduce' })
    await page.setViewportSize(DESKTOP_VIEWPORT)
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await page.locator('main').waitFor({ state: 'visible' })

    await page.getByTestId('roll-die-size-trigger').click()
    await page.getByRole('menuitemradio', { name: 'd2', exact: true }).click()
    const die = page.locator('#main-die-3d')
    await expect(die).toHaveAttribute('aria-label', 'Flip the coin')
    const canvas = die.locator('canvas')
    await expect(canvas).toBeVisible()
    await waitForStableCanvas(page, canvas)

    const pixels = await renderedDiePixels(page, canvas)
    await canvas.screenshot({
      path: join(SCREENSHOT_DIRECTORY, 'die-rim-edge-desktop.png'),
      animations: 'disabled',
    })
    const luminance = (rgb: RenderedRgb) =>
      0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]

    expect(luminance(pixels.face), 'the face must stay lit').toBeGreaterThan(50)
    expect(pixels.bandPixels, 'the coin must have a distinct dark rim band').toBeGreaterThan(0)
    expect(pixels.faceToCoinRatio, 'the lit face must stop before the coin edge').toBeLessThan(0.96)
    expect(luminance(pixels.rim), 'the rim must sample --die-edge, not a lit tile').toBeLessThan(
      luminance(pixels.face) * 0.7,
    )
  })

  test('a representative modal uses Night Shift surfaces on desktop and mobile', async ({
    authenticatedWithThreadsPage,
  }) => {
    const page = authenticatedWithThreadsPage
    await pinDarkAppearance(page)
    await page.setViewportSize(DESKTOP_VIEWPORT)
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await page.locator('main').waitFor({ state: 'visible' })

    await page.getByRole('button', { name: 'Send feedback' }).first().click()
    const dialog = page.getByRole('dialog')
    await expect(dialog).toBeVisible()
    await settle(page)
    expect(await readPalette(page)).toEqual(EXPECTED_PALETTE)
    await dialog.screenshot({
      path: join(SCREENSHOT_DIRECTORY, 'feedback-dialog-desktop.png'),
      animations: 'disabled',
    })

    await page.setViewportSize(MOBILE_VIEWPORT)
    await settle(page)
    await dialog.screenshot({
      path: join(SCREENSHOT_DIRECTORY, 'feedback-dialog-mobile.png'),
      animations: 'disabled',
    })
  })

  test('a legacy dark choice stays Dark and a stale data-theme attribute cannot change rendering', async ({
    authenticatedWithThreadsPage,
  }) => {
    const page = authenticatedWithThreadsPage
    await pinLegacyDarkAppearance(page)
    await page.setViewportSize(DESKTOP_VIEWPORT)
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await page.locator('main').waitFor({ state: 'visible' })
    await settle(page)

    // Identified existing choice (#6639): the retired ink-gold palette was a
    // dark scheme, so this browser resolves to explicit Dark Night Shift.
    expect(await readPalette(page)).toEqual(EXPECTED_PALETTE)
    await expect(page.locator('html')).toHaveAttribute('data-appearance-preference', 'dark')
    await expect(page.locator('html')).toHaveAttribute('data-appearance-mode', 'dark')
    await expect(page.locator('html')).not.toHaveAttribute('data-theme', /.*/)

    await page.evaluate(() => document.documentElement.setAttribute('data-theme', 'command-center'))
    await settle(page)
    expect(await readPalette(page)).toEqual(EXPECTED_PALETTE)

    await page.reload({ waitUntil: 'domcontentloaded' })
    await page.locator('main').waitFor({ state: 'visible' })
    await settle(page)
    expect(await readPalette(page)).toEqual(EXPECTED_PALETTE)
    await expect(page.locator('html')).toHaveAttribute('data-appearance-mode', 'dark')
  })

  test('no appearance selector is exposed in the shell chrome and queue states stay semantic', async ({
    authenticatedWithThreadsPage,
  }) => {
    const page = authenticatedWithThreadsPage
    await pinDarkAppearance(page)
    await page.setViewportSize(DESKTOP_VIEWPORT)
    await page.goto('/', { waitUntil: 'domcontentloaded' })

    const sidebar = page.getByRole('navigation', { name: 'Desktop navigation' })
    await expect(sidebar).toBeVisible()
    await expect(sidebar.getByRole('group', { name: /appearance/i })).toHaveCount(0)
    await expect(sidebar.locator('[data-theme]')).toHaveCount(0)
    await expect(sidebar.getByRole('button', { name: /classic|ink.gold|command.center/i })).toHaveCount(0)
    // Settings owns the appearance control; the shell chrome must not expose
    // a second selector, so capture the remaining user controls.
    await sidebar.screenshot({
      path: join(SCREENSHOT_DIRECTORY, 'settings-shell-desktop.png'),
      animations: 'disabled',
    })

    await page.setViewportSize(MOBILE_VIEWPORT)
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await page.getByRole('navigation', { name: 'Mobile navigation' }).getByRole('button', { name: 'More pages' }).click()
    const tray = page.getByRole('navigation', { name: 'More pages' })
    await expect(tray).toBeVisible()
    await expect(tray.locator('[data-theme]')).toHaveCount(0)
    await expect(tray.getByText(/appearance/i)).toHaveCount(0)
    await tray.screenshot({
      path: join(SCREENSHOT_DIRECTORY, 'settings-tray-mobile.png'),
      animations: 'disabled',
    })

    const loadingPage = await page.context().newPage()
    await loadingPage.setViewportSize(DESKTOP_VIEWPORT)
    let releaseThreads: (() => void) | undefined
    const threadsGate = new Promise<void>((resolve) => {
      releaseThreads = resolve
    })
    await loadingPage.route('**/api/v2/threads*', async (route) => {
      await threadsGate
      await route.continue()
    })
    await loadingPage.goto('/queue', { waitUntil: 'domcontentloaded' })
    await loadingPage.locator('main').waitFor({ state: 'visible' })
    await settle(loadingPage)
    expect(await readPalette(loadingPage)).toEqual(EXPECTED_PALETTE)
    await loadingPage.screenshot({
      path: join(SCREENSHOT_DIRECTORY, 'queue-loading-desktop.png'),
      fullPage: true,
      animations: 'disabled',
    })
    const threadsResponse = loadingPage.waitForResponse((response) =>
      response.url().includes('/api/v2/threads'),
    )
    releaseThreads?.()
    await threadsResponse
    await loadingPage.close()

    const errorPage = await page.context().newPage()
    await errorPage.setViewportSize(DESKTOP_VIEWPORT)
    // The error state is what a reader with nothing stored sees.
    await loadWithoutStoredReaderCache(errorPage)
    await errorPage.route('**/api/v2/threads*', (route) =>
      route.fulfill({ status: 503, json: { detail: 'Temporarily unavailable' } }),
    )
    await errorPage.goto('/queue', { waitUntil: 'domcontentloaded' })
    await expect(errorPage.getByText('Series count unavailable.')).toBeVisible()
    await settle(errorPage)
    expect(await readPalette(errorPage)).toEqual(EXPECTED_PALETTE)
    await errorPage.screenshot({
      path: join(SCREENSHOT_DIRECTORY, 'queue-error-desktop.png'),
      fullPage: true,
      animations: 'disabled',
    })
    await errorPage.close()

    const focusPage = await page.context().newPage()
    await focusPage.setViewportSize(DESKTOP_VIEWPORT)
    await focusPage.goto('/queue', { waitUntil: 'domcontentloaded' })
    const search = focusPage.getByRole('textbox', { name: 'Search series' })
    await search.focus()
    await expect(search).toBeFocused()
    await settle(focusPage)
    await focusPage.screenshot({
      path: join(SCREENSHOT_DIRECTORY, 'queue-focus-desktop.png'),
      fullPage: true,
      animations: 'disabled',
    })
    await focusPage.close()
  })

  test('unauthenticated shell uses Night Shift at desktop and mobile sizes', async ({ page }) => {
    await pinDarkAppearance(page)
    for (const [viewportName, viewport] of [
      ['desktop', DESKTOP_VIEWPORT],
      ['mobile', MOBILE_VIEWPORT],
    ] as const) {
      await page.setViewportSize(viewport)
      await page.goto('/login', { waitUntil: 'domcontentloaded' })
      await page.locator('main').waitFor({ state: 'visible' })
      await settle(page)
      expect(await readPalette(page)).toEqual(EXPECTED_PALETTE)
      await page.screenshot({
        path: join(SCREENSHOT_DIRECTORY, `login-${viewportName}.png`),
        fullPage: true,
        animations: 'disabled',
      })
    }
  })
})
